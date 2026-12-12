"""Canonical Harness shim — single source of truth shared across platform, Python SDK, and JS/TS SDK.

Every ComputaCo harness is defined once in ``packages/harnesses.json`` (matching live
``GET /v1/harnesses``) and identified by its canonical id:

- ``<family>-<version>-<effort>`` (e.g. ``computatrum-1.1-normal``,
  ``compiled-operation-2026-11-19-normal``, ``psych-energy-2026-11-23-normal``,
  ``open-energy-2026-11-23-normal``, ``distilled-energy-2026-11-23-normal``,
  ``tribe-v2-energy-2026-11-23-xhigh``, ``gemini-flash-1.1-normal``)
- ``scripted-<uuid>`` (an organization's stored deterministic script)

There are no separate local-only harness classes. One ``Harness`` shim wraps any canonical
harness id (executing locally via ``computerworld-harnesses`` when ``family == "compiled-operation"``,
locally for deterministic scripts, or via ``POST /v1/harnesses/{id}/decide`` through a cloud client),
or any user Python callable ``fn(observation, context) -> action``. Passing ``None`` means idle.
"""
from __future__ import annotations

import json
import os
import pathlib
import re
import shutil
import subprocess
from typing import Any, Callable

LOOP_VERBS: tuple[str, ...] = ("done", "fail", "ask_user", "tell", "switch_computer", "wait")
DEFAULT_BUDGET_S: int = 600

_UUID_RE = re.compile(r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$")
_VERSIONED_RE = re.compile(
    r"^([a-z][a-z0-9]*(?:-[a-z0-9]+)*?)-(\d{4}-\d{2}-\d{2}|\d+(?:\.\d+)+)-([a-z]+)$"
)
_RUNS_VALUES = frozenset({"local", "scripted", "remote", "compiled"})

_CATALOG_CACHE: dict[str, Any] | None = None


def _catalog_path() -> pathlib.Path:
    env_path = os.environ.get("COMPUTERWORLD_HARNESSES_FILE")
    if env_path:
        p = pathlib.Path(env_path)
        if p.is_file():
            return p
    here = pathlib.Path(__file__).resolve()
    for parent in (here.parent, here.parent.parent, here.parent.parent.parent):
        cand = parent / "packages" / "harnesses.json"
        if cand.is_file():
            return cand
    raise FileNotFoundError(
        "Could not locate canonical packages/harnesses.json. "
        "Set COMPUTERWORLD_HARNESSES_FILE or reinstall computerworld."
    )


def _load_catalog() -> dict[str, Any]:
    global _CATALOG_CACHE
    if _CATALOG_CACHE is None:
        _CATALOG_CACHE = json.loads(_catalog_path().read_text(encoding="utf-8"))
    return _CATALOG_CACHE


DEFAULT_HARNESS: str = _load_catalog()["default"]


def parse_harness_id(harness_id: str | None) -> dict[str, str] | None:
    """Parse a canonical harness id into ``{family, version, effort}`` or ``{family: 'scripted', script}``."""
    s = str(harness_id or "")
    if s.startswith("scripted-"):
        tail = s[9:]
        return {"family": "scripted", "script": tail} if _UUID_RE.match(tail) else None
    m = _VERSIONED_RE.match(s)
    if not m:
        return None
    return {"family": m.group(1), "version": m.group(2), "effort": m.group(3)}


def harness_facts(entry: dict[str, Any] | None, *, runs: str = "local") -> dict[str, Any]:
    """Canonical facts dict matching ``@computaco/core/src/agent/facts.mjs``."""
    e = entry if isinstance(entry, dict) else {}
    raw_emits = e.get("emits")
    emits = (
        list(dict.fromkeys(str(v).strip().lower() for v in raw_emits if isinstance(v, str) and v.strip()))
        if isinstance(raw_emits, list)
        else None
    )
    raw_sends = e.get("sends") if isinstance(e.get("sends"), list) else []
    sends = [
        {"what": str(s.get("what", "")).strip(), "to": str(s.get("to", "")).strip()}
        for s in raw_sends
        if isinstance(s, dict) and str(s.get("what", "")).strip() and str(s.get("to", "")).strip()
    ]
    raw_lat = e.get("latency")
    latency = (
        {"cold_s": float(raw_lat["cold_s"]), "per": str(raw_lat.get("per", "")).strip()}
        if isinstance(raw_lat, dict) and raw_lat.get("cold_s") is not None
        else None
    )
    raw_budget = e.get("budget_s")
    budget_s = int(raw_budget) if isinstance(raw_budget, (int, float)) and raw_budget > 0 else DEFAULT_BUDGET_S
    kind = e.get("runs") if e.get("runs") in _RUNS_VALUES else runs
    hears = e["hears"] if isinstance(e.get("hears"), bool) else (kind != "scripted")
    requires = [v for v in (e.get("requires") or []) if isinstance(v, str)]
    return {
        "runs": kind,
        "emits": emits,
        "sends": sends,
        "latency": latency,
        "hears": hears,
        "budget_s": budget_s,
        "requires": requires,
        "licence": e.get("licence"),
    }


def list_harnesses(*, client: Any = None) -> list[dict[str, Any]]:
    """Return canonical harness catalog entries (from live ``client.harnesses()`` if given, else ``packages/harnesses.json``)."""
    if client is not None:
        res = client.harnesses()
        return list(res["harnesses"] if isinstance(res, dict) else res)
    return [dict(h) for h in _load_catalog()["harnesses"]]


def get_harness(harness_id: str, *, client: Any = None) -> dict[str, Any]:
    """Return one canonical harness catalog entry by id."""
    if client is not None:
        return dict(client.harness(harness_id))
    for h in _load_catalog()["harnesses"]:
        if h["id"] == harness_id:
            return dict(h)
    raise KeyError(f"Unknown canonical harness id {harness_id!r}; call list_harnesses() to inspect available ids.")


def _discover_operator_binary() -> str | None:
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
    return None


class Harness:
    """Single canonical Harness shim for ComputerWorld.

    Wraps:
    - Any canonical platform harness id from ``packages/harnesses.json`` or ``GET /v1/harnesses``
      (e.g. ``"compiled-operation-2026-11-19-normal"``, ``"computatrum-1.1-normal"``,
      ``"psych-energy-2026-11-23-normal"``, ``"scripted-<uuid>"``).
    - Any user Python callable ``fn(observation, context) -> action`` (PyTorch, vLLM, RL policy).
    - An inline deterministic run-spec policy dict (e.g. ``{"kind": "scripted", ...}``).
    """

    def __init__(
        self,
        spec: str | Callable[[dict[str, Any], dict[str, Any]], Any] | dict[str, Any] = DEFAULT_HARNESS,
        *,
        client: Any = None,
        binary: str | None = None,
        app: str | None = None,
        theme: str | None = None,
        script: dict[str, Any] | None = None,
        timeout: float = 30.0,
    ):
        self._client = client
        self._binary = binary
        self._app = app
        self._theme = theme
        self._timeout = float(timeout)
        self._proc: subprocess.Popen[str] | None = None
        self._step: int = 0
        self._fn: Callable[[dict[str, Any], dict[str, Any]], Any] | None = None
        self._script: dict[str, Any] | None = script
        self._inline_rule: dict[str, Any] | None = None

        if isinstance(spec, Harness):
            self.id = spec.id
            self.family = spec.family
            self.version = spec.version
            self.effort = spec.effort
            self.entry = dict(spec.entry)
            self.facts = dict(spec.facts)
            self._client = client or spec._client
            self._binary = binary or spec._binary
            self._app = app if app is not None else spec._app
            self._theme = theme if theme is not None else spec._theme
            self._fn = spec._fn
            self._script = script if script is not None else spec._script
            self._inline_rule = dict(spec._inline_rule) if spec._inline_rule else None
            return

        if callable(spec):
            name = getattr(spec, "__name__", "custom")
            self.id = name
            self.family = "custom"
            self.version = None
            self.effort = None
            self.entry = {"id": name, "family": "custom", "runs": "local"}
            self.facts = harness_facts(self.entry, runs="local")
            self._fn = spec
            return

        if isinstance(spec, dict):
            if "harness" in spec and isinstance(spec["harness"], str):
                self._init_from_id(spec["harness"])
                return
            if spec.get("kind") == "compiled":
                self._init_from_id("compiled-operation-2026-11-19-normal")
                return
            if spec.get("kind") == "scripted" or "steps" in spec:
                self.id = str(spec.get("id") or "scripted-inline")
                self.family = "scripted"
                self.version = None
                self.effort = None
                self.entry = {"id": self.id, "family": "scripted", "runs": "scripted"}
                self.facts = harness_facts(self.entry, runs="scripted")
                if "steps" in spec:
                    self._script = spec
                else:
                    self._inline_rule = dict(spec)
                return
            raise TypeError(f"Unsupported harness spec dict: {spec!r}")

        if isinstance(spec, str):
            self._init_from_id(spec)
            return

        raise TypeError(f"Cannot build Harness from {type(spec).__name__}: expected canonical id, callable, or dict")

    def _init_from_id(self, harness_id: str) -> None:
        parsed = parse_harness_id(harness_id)
        if not parsed:
            raise ValueError(
                f"{harness_id!r} is not a canonical harness id "
                f"(expected '<family>-<version>-<effort>' such as {DEFAULT_HARNESS!r}, or 'scripted-<uuid>')"
            )
        self.id = harness_id
        self.family = parsed["family"]
        self.version = parsed.get("version")
        self.effort = parsed.get("effort")
        if self.family == "scripted":
            if self._client is not None:
                self.entry = dict(self._client.harness(harness_id))
                if self._script is None and isinstance(self.entry.get("script"), dict):
                    self._script = self.entry["script"]
            else:
                self.entry = {"id": harness_id, "family": "scripted", "runs": "scripted"}
            self.facts = harness_facts(self.entry, runs="scripted")
        else:
            self.entry = get_harness(harness_id, client=self._client)
            self.facts = harness_facts(self.entry, runs=str(self.entry.get("runs") or "local"))
            if self.family == "compiled-operation" and self._binary is None:
                self._binary = _discover_operator_binary()

    # ------------------------------------------------------------------
    # Compiled operator subprocess transport (`operator serve`)
    # ------------------------------------------------------------------

    def _ensure_operator_proc(self) -> subprocess.Popen[str]:
        if not self._binary:
            raise FileNotFoundError(
                f"Harness {self.id!r} needs either the local binary wheel "
                "(`pip install computerworld-harnesses` / CW_OPERATOR_BIN) or a cloud `client=`."
            )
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

    def _decide_compiled_local(self, observation: dict[str, Any], context: dict[str, Any]) -> Any:
        proc = self._ensure_operator_proc()
        assert proc.stdin is not None and proc.stdout is not None
        req: dict[str, Any] = {
            "step": context.get("step", self._step),
            "goal": context.get("goal") or observation.get("instruction") or context.get("intent") or "",
            "scene": observation.get("scene"),
        }
        app = self._app or context.get("app")
        theme = self._theme or context.get("theme")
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
            raise RuntimeError(f"Harness {self.id} ({self._binary} serve) exited: {stderr.strip()}")
        reply = json.loads(line)
        decision = reply.get("decision")
        if decision in ("done", "ask"):
            return {"done": True, "_operator": reply}
        if decision == "wait":
            return {"wait": "100ms", "_operator": reply}
        if decision == "act" and "action" in reply:
            return self._translate_operator_action(reply["action"], observation.get("scene"))
        return reply

    def _decide_scripted(self, observation: dict[str, Any], context: dict[str, Any]) -> Any:
        if self._script is not None:
            steps = self._script.get("steps") or []
            if self._step >= len(steps):
                return {"done": True}
            item = steps[self._step]
            self._step += 1
            return item.get("action", item) if isinstance(item, dict) else item

        if self._inline_rule is not None:
            from ._runtime import uniform

            rule = self._inline_rule
            repost = float(rule.get("repost", 0.0))
            like = float(rule.get("like", 0.0))
            reply_p = float(rule.get("reply", 0.0))
            reply_text = str(rule.get("reply_text", ""))
            avoid_repost = set(rule.get("avoid_repost") or [])

            seed = int(context.get("seed", 0))
            actor = str(context.get("actor", "actor"))
            seen: set[str] = context.setdefault("_scripted_seen", set())
            scene = observation.get("scene") or {}
            for node in scene.get("nodes") or []:
                inter = node.get("interaction") or ""
                if not inter.startswith("post:") and ":post:" not in inter:
                    continue
                post_id = inter.split(":")[-1]
                if not post_id or post_id in seen:
                    continue
                seen.add(post_id)
                roll = uniform(seed, f"policy/{actor}/{post_id}", 0)
                if post_id not in avoid_repost and roll < repost:
                    return {"gesture": "click", "target": {"interaction": f"*repost*{post_id}*"}}
                if roll < repost + like:
                    return {"gesture": "click", "target": {"interaction": f"*like*{post_id}*"}}
                if reply_p > 0 and roll < repost + like + reply_p:
                    return {
                        "gesture": "reply",
                        "target": {"interaction": f"*reply*{post_id}*"},
                        "text": reply_text,
                    }
        return {"done": True}

    def decide(self, observation: dict[str, Any], context: dict[str, Any] | None = None) -> Any:
        """Compute the next action for ``(observation, context)``."""
        ctx = context if context is not None else {}
        if self._fn is not None:
            return self._fn(observation, ctx)
        if self.family == "scripted":
            return self._decide_scripted(observation, ctx)
        if self.family == "compiled-operation" and self._binary:
            return self._decide_compiled_local(observation, ctx)
        if self._client is not None:
            payload: dict[str, Any] = {
                "task": ctx.get("goal") or observation.get("instruction") or ctx.get("intent") or "",
                "step": ctx.get("step", self._step),
                "scene": observation.get("scene"),
            }
            if observation.get("semantic") is not None:
                payload["tree"] = observation["semantic"]
            if self._app or ctx.get("app"):
                payload["app"] = self._app or ctx.get("app")
            if self._theme or ctx.get("theme"):
                payload["theme"] = self._theme or ctx.get("theme")
            self._step += 1
            return self._client.decide_harness(self.id, payload)
        raise RuntimeError(
            f"Harness {self.id!r} (runs={self.facts['runs']!r}) requires a cloud `client=` "
            "(or `pip install computerworld-harnesses` for compiled-operation harnesses)."
        )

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

    def __repr__(self) -> str:
        return f"Harness({self.id!r}, runs={self.facts['runs']!r})"


__all__ = [
    "DEFAULT_HARNESS",
    "DEFAULT_BUDGET_S",
    "LOOP_VERBS",
    "Harness",
    "parse_harness_id",
    "list_harnesses",
    "get_harness",
    "harness_facts",
]
