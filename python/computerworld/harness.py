"""Properly Decoupled ``Harness`` Base Class + Concrete Subclasses + Transport Executors.

Architecture (exact mirror of ``cloud/src/core/harness.ts`` and ``js/harnesses.mjs``):
- **Single source of truth:** ``packages/harnesses.json`` (matching live ``GET /v1/harnesses``).
- **Abstract Base ``Harness``:** defines identity (``id``, ``name``, ``kind``, ``owner``,
  ``base_id``), editable ``config``, declarative ``facts``, and the uniform 3-method lifecycle
  (``decide``, ``snapshot``, ``restore``) + ``to_record()`` / ``clone()``.
- **Decoupled Subclasses (one per decider algorithm, zero transport logic inside):**
  - ``ScriptedHarness`` — deterministic steps or seeded social rule policy (just one subclass!)
  - ``VlmHarness`` — multimodal VLM operator (``computatrum-*``, ``gemini-flash-*``, org clones)
  - ``CompiledHarness`` — compiled deterministic rules (``compiled-operation-*``, org clones)
  - ``EnergyHarness`` — psychometric / open / distilled / TRIBE v2 energy models
  - ``PersonaHarness`` — DOM-anchored psychometric visitor cohort harness
  - ``CallableHarness`` — adapts any local Python callable ``fn(obs, ctx) -> action``
- **Decoupled Transport (``HarnessExecutor``):**
  - ``LocalOperatorExecutor`` — runs ComputaCo's compiled ``operator`` binary locally
  - ``CloudExecutor`` — delegates ``decide()`` to ``POST /v1/harnesses/:id/decide`` via any cloud client
"""
from __future__ import annotations

import copy
import json
import os
import pathlib
import re
import shutil
import subprocess
from abc import ABC, abstractmethod
from typing import Any, Callable

from .action import normalize_action, to_engine_actions

LOOP_VERBS: tuple[str, ...] = ("done", "fail", "ask_user", "tell", "switch_computer", "wait")
DEFAULT_BUDGET_S: int = 600

_UUID_RE = re.compile(r"^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$")
_ORG_ID_RE = re.compile(
    r"^(scripted|vlm|compiled|neurosymbolic|energy|persona)-([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})$"
)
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
    """Parse any canonical system or org-owned harness id."""
    s = str(harness_id or "")
    om = _ORG_ID_RE.match(s)
    if om:
        kind, uid = om.group(1), om.group(2)
        return {"family": kind, "kind": kind, **({"script": uid} if kind == "scripted" else {"uuid": uid})}
    vm = _VERSIONED_RE.match(s)
    if vm:
        return {"family": vm.group(1), "version": vm.group(2), "effort": vm.group(3)}
    return None


def harness_facts(entry: dict[str, Any] | None, *, runs: str = "local") -> dict[str, Any]:
    """Canonical declarative facts dict (identical across platform, Python, and JS/TS)."""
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
    """Return all canonical harness records (from live ``client.harnesses()`` if given, else ``packages/harnesses.json``)."""
    if client is not None:
        res = client.harnesses()
        return list(res["harnesses"] if isinstance(res, dict) else res)
    return [copy.deepcopy(h) for h in _load_catalog()["harnesses"]]


def get_harness(harness_id: str, *, client: Any = None) -> dict[str, Any]:
    """Return one canonical harness record by id."""
    if client is not None:
        return dict(client.harness(harness_id))
    for h in _load_catalog()["harnesses"]:
        if h["id"] == harness_id:
            return copy.deepcopy(h)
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


# ---------------------------------------------------------------------------
# Decoupled Execution Transports (`HarnessExecutor`)
# ---------------------------------------------------------------------------


class HarnessExecutor(ABC):
    """Execution backend injected into harnesses that delegate matching/inference."""

    @abstractmethod
    def decide(self, record: dict[str, Any], observation: dict[str, Any], context: dict[str, Any]) -> Any:
        """Execute one decision step and return an action / decision."""

    def close(self) -> None:
        pass


class CloudExecutor(HarnessExecutor):
    """Delegates any harness's ``decide()`` to ``POST /v1/harnesses/:id/decide`` via a cloud client."""

    def __init__(self, client: Any):
        self.client = client

    def decide(self, record: dict[str, Any], observation: dict[str, Any], context: dict[str, Any]) -> Any:
        payload: dict[str, Any] = {
            "task": context.get("goal") or observation.get("instruction") or context.get("intent") or "",
            "step": context.get("step", 0),
            "scene": observation.get("scene"),
        }
        if observation.get("semantic") is not None:
            payload["tree"] = observation["semantic"]
        if context.get("app"):
            payload["app"] = context["app"]
        if context.get("theme"):
            payload["theme"] = context["theme"]
        return self.client.decide_harness(record["id"], payload)


class LocalOperatorExecutor(HarnessExecutor):
    """Executes ``CompiledHarness`` locally over the compiled ``operator serve`` JSON-lines binary."""

    def __init__(self, binary: str | None = None):
        self.binary = binary or _discover_operator_binary()
        self._proc: subprocess.Popen[str] | None = None
        self._step = 0

    def _ensure_proc(self) -> subprocess.Popen[str]:
        if not self.binary:
            raise FileNotFoundError(
                "Compiled operator binary not found. Install `computerworld-harnesses` or set CW_OPERATOR_BIN."
            )
        if self._proc is None or self._proc.poll() is not None:
            self._proc = subprocess.Popen(
                [self.binary, "serve"],
                stdin=subprocess.PIPE,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
                text=True,
            )
            self._step = 0
        return self._proc

    def decide(self, record: dict[str, Any], observation: dict[str, Any], context: dict[str, Any]) -> Any:
        proc = self._ensure_proc()
        assert proc.stdin is not None and proc.stdout is not None
        cfg = record.get("config") or {}
        req: dict[str, Any] = {
            "step": context.get("step", self._step),
            "goal": context.get("goal") or observation.get("instruction") or context.get("intent") or "",
            "scene": observation.get("scene"),
        }
        app = context.get("app") or cfg.get("app")
        theme = context.get("theme") or cfg.get("theme")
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
            raise RuntimeError(f"LocalOperatorExecutor ({self.binary} serve) exited: {stderr.strip()}")
        reply = json.loads(line)
        decision = reply.get("decision")
        if decision in ("done", "ask"):
            return {"done": True, "_operator": reply}
        if decision == "wait":
            return {"wait": "100ms", "_operator": reply}
        if decision == "act" and "action" in reply:
            engine = to_engine_actions(normalize_action(reply["action"]), observation.get("scene"))
            if len(engine) == 1:
                return engine[0]
            if len(engine) > 1:
                return engine
            return reply["action"]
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


# ---------------------------------------------------------------------------
# Abstract Base `Harness` + Clean Decoupled Subclasses
# ---------------------------------------------------------------------------


class Harness(ABC):
    """Abstract base class for every ComputaCo Harness.

    Every concrete subclass shares the exact same metadata (``id``, ``name``, ``kind``,
    ``owner``, ``base_id``, ``config``, ``facts``) and lifecycle (``decide``, ``snapshot``,
    ``restore``, ``to_record``, ``clone``).
    """

    kind: str = "custom"

    def __init__(
        self,
        *,
        id: str,
        name: str | None = None,
        owner: str = "local",
        base_id: str | None = None,
        summary: str = "",
        config: dict[str, Any] | None = None,
        facts: dict[str, Any] | None = None,
        family: str | None = None,
        version: str | None = None,
        effort: str | None = None,
        executor: HarnessExecutor | None = None,
    ):
        self.id = id
        self.name = name or id
        self.owner = owner
        self.base_id = base_id
        self.summary = summary
        self.config: dict[str, Any] = copy.deepcopy(config) if config is not None else {}
        self.facts: dict[str, Any] = harness_facts(facts) if facts is not None else harness_facts({"runs": "local"})
        self.family = family or self.kind
        self.version = version
        self.effort = effort
        self._executor = executor

    @abstractmethod
    def decide(self, observation: dict[str, Any], context: dict[str, Any] | None = None) -> Any:
        """Produce the next action / decision for ``(observation, context)``."""

    def snapshot(self) -> Any:
        return None

    def restore(self, state: Any) -> None:
        pass

    def to_record(self) -> dict[str, Any]:
        return {
            "id": self.id,
            "name": self.name,
            "kind": self.kind,
            "family": self.family,
            "version": self.version,
            "effort": self.effort,
            "owner": self.owner,
            "base_id": self.base_id,
            "summary": self.summary,
            "config": copy.deepcopy(self.config),
            "facts": copy.deepcopy(self.facts),
        }

    def clone(
        self,
        *,
        name: str | None = None,
        config: dict[str, Any] | None = None,
        executor: HarnessExecutor | None = None,
    ) -> "Harness":
        """Create an editable copy of ANY harness kind with merged ``config`` overrides."""
        rec = self.to_record()
        rec["base_id"] = self.base_id or (self.id if self.owner == "system" else None)
        rec["owner"] = "local"
        if name is not None:
            rec["name"] = name
        if config is not None:
            rec["config"] = {**rec["config"], **copy.deepcopy(config)}
        return harness_from_record(rec, executor=executor or self._executor)

    def close(self) -> None:
        if self._executor is not None:
            self._executor.close()

    def __repr__(self) -> str:
        return f"{type(self).__name__}(id={self.id!r}, kind={self.kind!r}, owner={self.owner!r})"

    @classmethod
    def from_id(
        cls,
        harness_id: str = DEFAULT_HARNESS,
        *,
        client: Any = None,
        binary: str | None = None,
        executor: HarnessExecutor | None = None,
        config: dict[str, Any] | None = None,
    ) -> "Harness":
        """Instantiate the right decoupled ``Harness`` subclass for any canonical id."""
        parsed = parse_harness_id(harness_id)
        if not parsed:
            raise ValueError(
                f"{harness_id!r} is not a canonical harness id "
                f"(expected '<family>-<version>-<effort>' or '<kind>-<uuid>')"
            )
        if parsed.get("kind") and client is None:
            rec: dict[str, Any] = {
                "id": harness_id,
                "name": harness_id,
                "kind": parsed["kind"],
                "family": parsed["family"],
                "owner": "local",
                "config": copy.deepcopy(config or {}),
            }
        else:
            rec = get_harness(harness_id, client=client)
            if config:
                rec["config"] = {**(rec.get("config") or {}), **copy.deepcopy(config)}
        return harness_from_record(rec, client=client, binary=binary, executor=executor)


class ScriptedHarness(Harness):
    """Deterministic scripted harness — one normal subclass of ``Harness``, editable like any other."""

    kind = "scripted"

    def __init__(
        self,
        config: dict[str, Any] | None = None,
        *,
        id: str = "scripted-local",
        name: str | None = None,
        owner: str = "local",
        base_id: str | None = None,
        summary: str = "",
        facts: dict[str, Any] | None = None,
        **rule_kwargs: Any,
    ):
        merged = {**(config or {}), **rule_kwargs}
        super().__init__(
            id=id,
            name=name or id,
            owner=owner,
            base_id=base_id,
            summary=summary,
            config=merged,
            facts=facts or {"runs": "scripted", "hears": False, "pixels": False},
            family="scripted",
        )
        self._cursor = 0
        self._seen: set[str] = set()

    def decide(self, observation: dict[str, Any], context: dict[str, Any] | None = None) -> Any:
        ctx = context or {}
        steps = self.config.get("steps")
        if isinstance(steps, list):
            if self._cursor >= len(steps):
                return {"done": True, **({"summary": self.config["done"]} if self.config.get("done") else {})}
            item = steps[self._cursor]
            self._cursor += 1
            return item.get("action", item) if isinstance(item, dict) else item

        # Deterministic seeded social/web rule policy
        from ._runtime import uniform

        repost = float(self.config.get("repost", 0.0))
        like = float(self.config.get("like", 0.0))
        reply_p = float(self.config.get("reply", 0.0))
        reply_text = str(self.config.get("reply_text", ""))
        avoid_repost = set(self.config.get("avoid_repost") or [])

        seed = int(ctx.get("seed", 0))
        actor = str(ctx.get("actor", "actor"))
        scene = observation.get("scene") or {}
        for node in scene.get("nodes") or []:
            inter = node.get("interaction") or ""
            if not inter.startswith("post:") and ":post:" not in inter:
                continue
            post_id = inter.split(":")[-1]
            if not post_id or post_id in self._seen:
                continue
            self._seen.add(post_id)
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

    def snapshot(self) -> dict[str, Any]:
        return {"cursor": self._cursor, "seen": sorted(self._seen)}

    def restore(self, state: Any) -> None:
        if isinstance(state, dict):
            if isinstance(state.get("cursor"), int):
                self._cursor = state["cursor"]
            if isinstance(state.get("seen"), list):
                self._seen = set(state["seen"])


class VlmHarness(Harness):
    """Multimodal VLM operator harness (``computatrum-*``, ``gemini-flash-*``, or org-edited clones)."""

    kind = "vlm"

    def __init__(self, **kwargs: Any):
        super().__init__(**kwargs)
        self._step = 0

    def decide(self, observation: dict[str, Any], context: dict[str, Any] | None = None) -> Any:
        if self._executor is None:
            raise RuntimeError(f"VlmHarness {self.id!r} requires a `client=` or `executor=`.")
        ctx = {"step": self._step, **(context or {})}
        self._step += 1
        return self._executor.decide(self.to_record(), observation, ctx)

    def snapshot(self) -> dict[str, Any]:
        return {"step": self._step}

    def restore(self, state: Any) -> None:
        if isinstance(state, dict) and isinstance(state.get("step"), int):
            self._step = state["step"]


class CompiledHarness(Harness):
    """Compiled rule-first harness (``compiled-operation-*``); runs via ``LocalOperatorExecutor`` or ``CloudExecutor``."""

    kind = "compiled"

    def __init__(self, **kwargs: Any):
        super().__init__(**kwargs)
        self._step = 0

    def decide(self, observation: dict[str, Any], context: dict[str, Any] | None = None) -> Any:
        if self._executor is None:
            raise RuntimeError(
                f"CompiledHarness {self.id!r} needs either `computerworld-harnesses` installed locally "
                "or a cloud `client=` / `executor=`."
            )
        ctx = {"step": self._step, **(context or {})}
        self._step += 1
        return self._executor.decide(self.to_record(), observation, ctx)

    def snapshot(self) -> dict[str, Any]:
        return {"step": self._step}

    def restore(self, state: Any) -> None:
        if isinstance(state, dict) and isinstance(state.get("step"), int):
            self._step = state["step"]


class EnergyHarness(Harness):
    """Psychometric / open / distilled / TRIBE v2 energy harness."""

    kind = "energy"

    def decide(self, observation: dict[str, Any], context: dict[str, Any] | None = None) -> Any:
        if self._executor is None:
            raise RuntimeError(f"EnergyHarness {self.id!r} requires a `client=` or `executor=`.")
        return self._executor.decide(self.to_record(), observation, context or {})


class PersonaHarness(Harness):
    """DOM-anchored psychometric visitor cohort harness."""

    kind = "persona"

    def decide(self, observation: dict[str, Any], context: dict[str, Any] | None = None) -> Any:
        if self._executor is None:
            raise RuntimeError(f"PersonaHarness {self.id!r} requires a `client=` or `executor=`.")
        return self._executor.decide(self.to_record(), observation, context or {})


class NeurosymbolicHarness(Harness):
    """Unified omni-modal neurosymbolic harness (backed by ``neurosymbolic-harness`` locally or ``CloudExecutor`` remotely)."""

    kind = "neurosymbolic"

    def __init__(self, *, executor: HarnessExecutor | None = None, **kwargs: Any):
        super().__init__(**kwargs)
        self._executor = executor
        self._engine: Any = None
        self._state: Any = None

    def _ensure_local_engine(self) -> Any:
        if self._engine is not None:
            return self._engine
        try:
            from neurosymbolic_harness import NeurosymbolicHarness as _Engine
        except ImportError:
            return None
        cfg = self.config or {}
        if self._state is not None:
            self._engine = _Engine.restore(self._state)
        elif cfg.get("snapshot"):
            self._engine = _Engine.restore(cfg["snapshot"])
        else:
            self._engine = _Engine(
                harness_id=self.id,
                name=self.name,
                dim=int(cfg.get("dim", 32)),
                rank=int(cfg.get("rank", 8)),
                hops=int(cfg.get("hops", 2)),
                assoc_threshold=float(cfg.get("assoc_threshold", 0.35)),
                confidence_threshold=float(cfg.get("confidence_threshold", 0.45)),
                max_plan_steps=int(cfg.get("max_plan_steps", 1)),
                library=cfg.get("library"),
                associator=cfg.get("associator"),
            )
        return self._engine

    def decide(self, observation: dict[str, Any], context: dict[str, Any] | None = None) -> Any:
        ctx = context or {}
        if self._executor is not None:
            return self._executor.decide(self.to_record(), observation, ctx)
        engine = self._ensure_local_engine()
        if engine is None:
            raise RuntimeError(
                f"NeurosymbolicHarness {self.id!r} requires either a `client=`/`executor=` "
                "or `pip install git+https://github.com/CommandAGI/neurosymbolic-harness.git`."
            )
        obs = observation or {}
        omni: dict[str, Any] = {}
        for k in ("image", "saccades", "tokens", "parseTree", "parse_tree", "world", "queryEmbedding", "query_embedding", "queryLabel", "outputModes"):
            if k in obs:
                omni[k] = obs[k]
        goal = obs.get("sentence") or obs.get("goal") or obs.get("instruction") or ctx.get("goal")
        if goal:
            omni["sentence"] = str(goal)
        ux = obs.get("ux") or obs.get("scene") or obs.get("semantic")
        if ux:
            omni["ux"] = ux
        res = engine.decide(omni)
        out = res.get("output")
        if out and out.get("kind") == "action":
            actions = [normalize_action(out["payload"])]
        elif out:
            actions = [{"kind": "done", "summary": json.dumps({"kind": out["kind"], "payload": out["payload"]})}]
        else:
            actions = [{"kind": "wait", "ms": 200}]
        return {"actions": actions, "thought": out["motifName"] if out else "", "state": res}

    def snapshot(self) -> Any:
        return self._engine.snapshot() if self._engine is not None else self._state

    def restore(self, state: Any) -> None:
        self._state = state
        self._engine = None


class CallableHarness(Harness):
    """Adapts any local Python callable ``fn(observation, context) -> action`` to the base ``Harness`` contract."""

    kind = "custom"

    def __init__(self, fn: Callable[[dict[str, Any], dict[str, Any]], Any], *, name: str | None = None):
        if not callable(fn):
            raise TypeError("CallableHarness requires a callable fn(observation, context)")
        label = name or getattr(fn, "__name__", "custom")
        super().__init__(id=label, name=label, owner="local", family="custom", facts={"runs": "local"})
        self._fn = fn

    def decide(self, observation: dict[str, Any], context: dict[str, Any] | None = None) -> Any:
        return self._fn(observation, context or {})

    def clone(
        self,
        *,
        name: str | None = None,
        config: dict[str, Any] | None = None,
        executor: HarnessExecutor | None = None,
    ) -> "CallableHarness":
        return CallableHarness(self._fn, name=name or self.name)


def harness_from_record(
    record: dict[str, Any],
    *,
    client: Any = None,
    binary: str | None = None,
    executor: HarnessExecutor | None = None,
) -> Harness:
    """Instantiate the concrete decoupled ``Harness`` subclass for a canonical record."""
    kind = str(record.get("kind") or "")
    if not kind:
        fam = str(record.get("family") or "")
        runs = str(record.get("runs") or "")
        if fam == "scripted" or runs == "scripted":
            kind = "scripted"
        elif fam == "neurosymbolic":
            kind = "neurosymbolic"
        elif fam == "compiled-operation" or runs == "compiled":
            kind = "compiled"
        elif fam == "persona":
            kind = "persona"
        elif fam.endswith("-energy"):
            kind = "energy"
        else:
            kind = "vlm"

    common = {
        "id": str(record.get("id") or f"{kind}-local"),
        "name": str(record.get("name") or record.get("title") or record.get("id") or kind),
        "owner": str(record.get("owner") or "system"),
        "base_id": record.get("base_id"),
        "summary": str(record.get("summary") or ""),
        "config": dict(record.get("config") or {}),
        "facts": harness_facts(record.get("facts") or record, runs=str(record.get("runs") or "local")),
        "family": str(record.get("family") or kind),
        "version": record.get("version"),
        "effort": record.get("effort"),
    }

    if kind == "scripted":
        return ScriptedHarness(
            config=common["config"],
            id=common["id"],
            name=common["name"],
            owner=common["owner"],
            base_id=common["base_id"],
            summary=common["summary"],
            facts=common["facts"],
        )

    exec_inst = executor
    if exec_inst is None:
        if kind == "compiled":
            bin_path = binary or _discover_operator_binary()
            if bin_path:
                exec_inst = LocalOperatorExecutor(bin_path)
            elif client is not None:
                exec_inst = CloudExecutor(client)
        elif client is not None:
            exec_inst = CloudExecutor(client)

    if kind == "compiled":
        return CompiledHarness(**common, executor=exec_inst)
    if kind == "neurosymbolic":
        return NeurosymbolicHarness(**common, executor=exec_inst)
    if kind == "energy":
        return EnergyHarness(**common, executor=exec_inst)
    if kind == "persona":
        return PersonaHarness(**common, executor=exec_inst)
    if kind == "vlm":
        return VlmHarness(**common, executor=exec_inst)
    raise ValueError(f"Unknown harness kind {kind!r}")


def resolve_harness(
    spec: Any,
    *,
    client: Any = None,
    binary: str | None = None,
    executor: HarnessExecutor | None = None,
) -> Harness | None:
    """Resolve ``None`` (idle), a ``Harness`` subclass, a canonical id, a callable, or a record dict."""
    if spec is None:
        return None
    if isinstance(spec, Harness):
        return spec
    if callable(spec):
        return CallableHarness(spec)
    if isinstance(spec, str):
        return Harness.from_id(spec, client=client, binary=binary, executor=executor)
    if isinstance(spec, dict):
        if spec.get("kind") == "idle":
            return None
        if isinstance(spec.get("harness"), str):
            return Harness.from_id(spec["harness"], client=client, binary=binary, executor=executor)
        if spec.get("kind") == "scripted" or "steps" in spec:
            cfg = dict(spec.get("config") if isinstance(spec.get("config"), dict) else spec)
            return ScriptedHarness(config=cfg, id=str(spec.get("id") or "scripted-inline"), name=spec.get("name"))
        if spec.get("kind") in ("vlm", "compiled", "neurosymbolic", "energy", "persona"):
            return harness_from_record(spec, client=client, binary=binary, executor=executor)
        raise TypeError(f"Unsupported harness spec dict: {spec!r}")
    raise TypeError(f"Cannot resolve Harness from {type(spec).__name__}")


__all__ = [
    "DEFAULT_HARNESS",
    "DEFAULT_BUDGET_S",
    "LOOP_VERBS",
    "HarnessExecutor",
    "CloudExecutor",
    "LocalOperatorExecutor",
    "Harness",
    "ScriptedHarness",
    "VlmHarness",
    "CompiledHarness",
    "NeurosymbolicHarness",
    "EnergyHarness",
    "PersonaHarness",
    "CallableHarness",
    "parse_harness_id",
    "harness_facts",
    "list_harnesses",
    "get_harness",
    "harness_from_record",
    "resolve_harness",
]
