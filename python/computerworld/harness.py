"""Unified Harness abstractions: every actor in a World Run is driven by a Harness.

All harnesses share one contract: ``decide(observation, context) -> action | list[action] | None``.
"""
from __future__ import annotations

import json
import os
import shutil
import subprocess
from abc import ABC, abstractmethod
from typing import Any, Callable


class Harness(ABC):
    """Base interface for any decider driving an actor in a ComputerWorld Run."""

    kind: str = "custom"

    @abstractmethod
    def decide(self, observation: dict[str, Any], context: dict[str, Any]) -> Any:
        """Return an action dict, a list of action dicts, ``{"done": True}``, or ``None``."""


class IdleHarness(Harness):
    """No-op harness: the actor does nothing on every activation."""

    kind = "idle"

    def decide(self, observation: dict[str, Any], context: dict[str, Any]) -> Any:
        return {"done": True}


class PolicyHarness(Harness):
    """Wrap any Python callable ``fn(observation, context) -> action`` (PyTorch, vLLM, LLM, RL)."""

    kind = "policy"

    def __init__(self, fn: Callable[[dict[str, Any], dict[str, Any]], Any], name: str = "policy"):
        if not callable(fn):
            raise TypeError("PolicyHarness requires a callable fn(observation, context)")
        self._fn = fn
        self.name = name

    def decide(self, observation: dict[str, Any], context: dict[str, Any]) -> Any:
        return self._fn(observation, context)


class OracleHarness(Harness):
    """Grounded symbolic oracle harness.

    Resolves a task's symbolic recipe against the live scene (``mode="gui"``) or direct tool calls
    (``mode="tool"``) to emit raw, byte-exact replayable actions.

    Set ``drop_step`` (0-based index of a state-writing step) or ``corrupt_seed`` to produce
    verified-failing negative trajectories for DPO / RLHF / verifier testing.
    """

    kind = "oracle"

    def __init__(
        self,
        *,
        mode: str = "gui",
        typing: str = "text",
        width: int = 1280,
        height: int = 800,
        drop_step: int | None = None,
    ):
        if mode not in ("gui", "tool"):
            raise ValueError(f"OracleHarness mode must be 'gui' or 'tool', got {mode!r}")
        if typing not in ("text", "keys"):
            raise ValueError(f"OracleHarness typing must be 'text' or 'keys', got {typing!r}")
        self.mode = mode
        self.typing = typing
        self.width = width
        self.height = height
        self.drop_step = drop_step
        self._queue: list[dict[str, Any]] | None = None
        self._index: int = 0

    def reset(self, actions: list[dict[str, Any]] | None = None) -> None:
        self._queue = list(actions) if actions is not None else None
        self._index = 0

    def options(self) -> dict[str, Any]:
        return {
            "width": self.width,
            "height": self.height,
            "mode": self.mode,
            "typing": self.typing,
        }

    def decide(self, observation: dict[str, Any], context: dict[str, Any]) -> Any:
        if self._queue is None:
            return {"done": True}
        if self._index >= len(self._queue):
            return {"done": True}
        action = self._queue[self._index]
        self._index += 1
        return action


class ScriptedHarness(Harness):
    """Deterministic seeded probabilistic policy for background web/social actors."""

    kind = "scripted"

    def __init__(
        self,
        *,
        repost: float = 0.0,
        like: float = 0.0,
        reply: float = 0.0,
        reply_text: str = "",
        avoid_repost: list[str] | None = None,
    ):
        self.repost = float(repost)
        self.like = float(like)
        self.reply = float(reply)
        self.reply_text = reply_text
        self.avoid_repost = set(avoid_repost or [])

    def to_spec(self) -> dict[str, Any]:
        return {
            "kind": "scripted",
            "repost": self.repost,
            "like": self.like,
            "reply": self.reply,
            "reply_text": self.reply_text,
            "avoid_repost": sorted(self.avoid_repost),
        }

    def decide(self, observation: dict[str, Any], context: dict[str, Any]) -> Any:
        from ._runtime import uniform

        seed = int(context.get("seed", 0))
        actor = str(context.get("actor", "actor"))
        seen: set[str] = context.setdefault("_scripted_seen", set())
        scene = observation.get("scene") or {}
        nodes = scene.get("nodes") or []
        for node in nodes:
            inter = node.get("interaction") or ""
            if not inter.startswith("post:") and ":post:" not in inter:
                continue
            post_id = inter.split(":")[-1]
            if not post_id or post_id in seen:
                continue
            seen.add(post_id)
            roll = uniform(seed, f"policy/{actor}/{post_id}", 0)
            if post_id not in self.avoid_repost and roll < self.repost:
                return {"gesture": "click", "target": {"interaction": f"*repost*{post_id}*"}}
            if roll < self.repost + self.like:
                return {"gesture": "click", "target": {"interaction": f"*like*{post_id}*"}}
            if self.reply > 0 and roll < self.repost + self.like + self.reply:
                return {
                    "gesture": "reply",
                    "target": {"interaction": f"*reply*{post_id}*"},
                    "text": self.reply_text,
                }
        return {"done": True}


class CompiledHarness(Harness):
    """Run ComputaCo's compiled closed-source harness binary locally (no source code required).

    Speaks the persistent ``operator serve`` JSON-lines protocol over stdin/stdout so every
    decision runs in-process-like latency on CPU with zero network calls.

    Discovers the binary from (in order):
    1. Explicit ``binary=...`` path.
    2. The optional ``computerworld-harnesses`` binary wheel (``computerworld_harnesses.binary_path()``).
    3. ``CW_OPERATOR_BIN`` environment variable or ``cw-operator`` / ``operator`` on ``PATH``.
    """

    kind = "compiled"

    def __init__(
        self,
        harness_id: str = "operator",
        *,
        binary: str | None = None,
        app: str | None = None,
        theme: str | None = None,
        timeout: float = 30.0,
    ):
        self.harness_id = harness_id
        self.app = app
        self.theme = theme
        self.timeout = timeout
        self._binary = binary or self._discover_binary()
        self._proc: subprocess.Popen[str] | None = None
        self._step = 0

    @staticmethod
    def _discover_binary() -> str:
        try:
            import computerworld_harnesses  # type: ignore[import-not-found]

            path = computerworld_harnesses.binary_path()
            if path and os.path.isfile(path):
                return path
        except ImportError:
            pass
        for env_key in ("CW_OPERATOR_BIN", "COMPUTERWORLD_HARNESS_BIN"):
            cand = os.environ.get(env_key)
            if cand and os.path.isfile(cand):
                return cand
        for name in ("cw-operator", "computerworld-operator", "operator"):
            found = shutil.which(name)
            if found:
                return found
        raise FileNotFoundError(
            "CompiledHarness binary not found. Install the binary wheel "
            "(`pip install computerworld-harnesses`) or set CW_OPERATOR_BIN."
        )

    @property
    def binary_path(self) -> str:
        return self._binary

    def _ensure_proc(self) -> subprocess.Popen[str]:
        if self._proc is None or self._proc.poll() is not None:
            self._proc = subprocess.Popen(
                [self._binary, "serve"],
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
            )
            self._step = 0
        return self._proc

    @staticmethod
    def _find_interaction_center(scene: Any, interaction: str) -> tuple[float, float] | None:
        if not isinstance(scene, dict):
            return None
        for node in scene.get("nodes") or []:
            if node.get("interaction") == interaction:
                bounds = node.get("bounds") or {}
                x = float(bounds.get("x", 0.0)) + float(bounds.get("width", 0.0)) / 2.0
                y = float(bounds.get("y", 0.0)) + float(bounds.get("height", 0.0)) / 2.0
                return (x, y)
        return None

    @classmethod
    def _translate_operator_action(cls, act: Any, scene: Any) -> Any:
        if not isinstance(act, dict) or "family" in act:
            return act
        kind = act.get("do")
        if kind == "click":
            pt = cls._find_interaction_center(scene, str(act.get("interaction", "")))
            if pt is not None:
                return {"family": "pointer.v1", "op": "click", "payload": {"x": pt[0], "y": pt[1]}}
            return {"gesture": "click", "target": {"interaction": act.get("interaction", "")}}
        if kind == "type_into":
            pt = cls._find_interaction_center(scene, str(act.get("interaction", "")))
            text = str(act.get("text", ""))
            if pt is not None:
                return [
                    {"family": "pointer.v1", "op": "click", "payload": {"x": pt[0], "y": pt[1]}},
                    {"family": "keyboard.v1", "op": "type_text", "payload": {"text": text}},
                ]
            return {"gesture": "type", "target": {"interaction": act.get("interaction", "")}, "text": text}
        if kind == "key":
            return {"family": "keyboard.v1", "op": "press_key", "payload": {"key": str(act.get("key", ""))}}
        if kind == "type":
            return {"family": "keyboard.v1", "op": "type_text", "payload": {"text": str(act.get("text", ""))}}
        if kind == "swipe":
            pt = cls._find_interaction_center(scene, str(act.get("interaction", "")))
            dx = float(act.get("dx", 0))
            dy = float(act.get("dy", 0))
            if pt is not None:
                return {
                    "family": "pointer.v1",
                    "op": "drag",
                    "payload": {"from_x": pt[0], "from_y": pt[1], "to_x": pt[0] + dx, "to_y": pt[1] + dy},
                }
        return act

    def decide(self, observation: dict[str, Any], context: dict[str, Any]) -> Any:
        proc = self._ensure_proc()
        assert proc.stdin is not None and proc.stdout is not None
        req: dict[str, Any] = {
            "step": context.get("step", self._step),
            "goal": context.get("goal") or observation.get("instruction") or context.get("intent") or "",
            "scene": observation.get("scene"),
        }
        app = self.app or context.get("app")
        theme = self.theme or context.get("theme")
        if app:
            req["app"] = app
        if theme:
            req["theme"] = theme
        if context.get("primitive") is not None:
            req["primitive"] = context["primitive"]
        proc.stdin.write(json.dumps(req) + "\n")
        proc.stdin.flush()
        self._step += 1
        line = proc.stdout.readline()
        if not line:
            stderr = proc.stderr.read() if proc.stderr else ""
            raise RuntimeError(f"CompiledHarness ({self._binary} serve) exited: {stderr.strip()}")
        reply = json.loads(line)
        decision = reply.get("decision")
        if decision == "done" or decision == "ask":
            return {"done": True, "_operator": reply}
        if decision == "wait":
            return {"wait": "100ms", "_operator": reply}
        if decision == "act" and "action" in reply:
            return self._translate_operator_action(reply["action"], observation.get("scene"))
        return reply

    def close(self) -> None:
        if self._proc is not None and self._proc.poll() is None:
            if self._proc.stdin:
                try:
                    self._proc.stdin.close()
                except Exception:
                    pass
            self._proc.terminate()
            try:
                self._proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                self._proc.kill()
        self._proc = None

    def __del__(self) -> None:
        try:
            self.close()
        except Exception:
            pass


def coerce_harness(value: Any) -> Harness:
    """Accept a Harness instance, a callable, or a spec dict."""
    if isinstance(value, Harness):
        return value
    if callable(value):
        return PolicyHarness(value)
    if isinstance(value, dict):
        kind = value.get("kind", "idle")
        if kind == "idle":
            return IdleHarness()
        if kind == "oracle" or kind == "procedure":
            return OracleHarness(
                mode=value.get("mode", "gui"),
                typing=value.get("typing", "text"),
            )
        if kind == "scripted":
            return ScriptedHarness(
                repost=value.get("repost", 0.0),
                like=value.get("like", 0.0),
                reply=value.get("reply", 0.0),
                reply_text=value.get("reply_text", ""),
                avoid_repost=value.get("avoid_repost"),
            )
        if kind == "compiled":
            return CompiledHarness(harness_id=value.get("harness", "operator"))
    raise TypeError(f"Cannot coerce {type(value).__name__} to Harness")
