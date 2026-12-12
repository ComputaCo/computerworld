"""Unified World Run abstraction.

One ``Run`` primitive handles:
- Single-agent RL episodes (``reset(seed)`` / ``step(action)`` / ``evaluate()``)
- Grounded task reference projection & corrupted negative generation via ``Run.project()`` / ``Run.replay()``
- Clocked multi-agent simulations with procedural populations, social graphs, exogenous events,
  pluggable actor harnesses, replayable journals, and matched-fork A/B counterfactuals
- Raw exploratory stepping on any ``World`` definition

Every mode records the exact same canonical raw action sequence in ``world.trajectory()``,
with byte-exact replay and copy-on-write ``fork()`` at any tick.
"""
from __future__ import annotations

import copy
import json
import pathlib
from typing import Any

from . import _native
from . import worlds as _worlds
from ._runtime import (
    compile_world_run,
    deterministic_shuffle,
    duration_ticks,
    evaluate_metric,
    merge_patch,
    propensity,
    uniform,
)
from .action import normalize_action, to_engine_actions
from .actor import Actor
from .computer import SimComputer
from .harness import Harness, resolve_harness

GUI_FAMILIES = ("pointer.v1", "keyboard.v1")
DEFAULT_ACTIONS = ("application.v1", "pointer.v1", "keyboard.v1", "browser.v1", "terminal.v1", "filesystem.v1")


def _default_grants(actor: str, machine: str, actions: tuple[str, ...] = DEFAULT_ACTIONS) -> dict[str, Any]:
    return {
        "actor": actor,
        "machines": [machine],
        "actions": list(actions),
        "observations": ["semantic.v1"],
    }


class Run:
    """One deterministic execution of a ComputerWorld.

    Construct from a template world (``"pro-workstation"``), a built-in task or multi-agent run
    spec (``"pro-workstation/cad-l-bracket"``, ``"robotics-co/rover-launch"``,
    ``"company-2026/rumor-cascade"``), a JSON file path, or a raw world definition dict.
    """

    def __init__(
        self,
        source: str | pathlib.Path | dict[str, Any],
        *,
        seed: int = 0,
        harnesses: dict[str, Any] | None = None,
        width: int = 1280,
        height: int = 800,
        max_steps: int = 200,
        journal: list[tuple[str, str]] | dict[str, str] | str | None = None,
        rule: str | None = None,
    ):
        self.width = int(width)
        self.height = int(height)
        self.max_steps = int(max_steps)
        self.seed = int(seed)
        self._source = source
        self._kind: str = "raw"  # "raw" | "task" | "multi_agent"
        self._task_spec: dict[str, Any] | None = None
        self._task_instance: dict[str, Any] | None = None
        self._plan: dict[str, Any] | None = None
        self._base_definition: dict[str, Any]
        self._compiled_definition: dict[str, Any]
        self._spec_path: pathlib.Path | None = None

        self._harnesses: dict[str, Harness] = {}
        self._harness_initial_states: dict[str, Any] = {}
        self._sessions: dict[str, Any] = {}
        self._computers: dict[str, SimComputer] = {}
        self._actors: dict[str, Actor] = {}
        self._actor_machines: dict[str, str] = {}
        self._primary_actor: str | None = None
        self._steps: int = 0
        self._round: int = 0
        self._trace: list[dict[str, Any]] = []
        self._journal: dict[str, str] = {}
        self._actor_rules: dict[str, list[str]] = {}
        self._actor_contexts: dict[str, dict[str, Any]] = {}
        self._forked_at: int | None = None

        # Resolve source
        if isinstance(source, dict):
            if "populations" in source or "people" in source or "clock" in source:
                self._kind = "multi_agent"
                base_ref = source.get("world") or "company-2026"
                base_name = pathlib.Path(base_ref).name if "/" in str(base_ref) else str(base_ref)
                self._base_definition = _worlds.load_world(base_name)
                self._compiled_definition, self._plan = compile_world_run(
                    source, self._base_definition, seed=self.seed
                )
            elif "verify" in source or "phases" in source:
                self._kind = "task"
                self._task_spec = copy.deepcopy(source)
                self._base_definition = _worlds.load_world("agent-desktop")
                self._compiled_definition = self._prepare_task_definition(self._base_definition, self._task_spec)
            else:
                self._kind = "raw"
                self._base_definition = copy.deepcopy(source)
                self._compiled_definition = copy.deepcopy(source)
        else:
            ref = str(source)
            if "/" in ref or pathlib.Path(ref).is_file():
                kind, spec, spec_path = _worlds.load_run_spec(ref)
                self._spec_path = spec_path
                self._kind = kind
                if kind == "multi_agent":
                    base_ref = spec.get("world") or spec_path.parent.parent.name
                    base_name = pathlib.Path(base_ref).name if "/" in str(base_ref) else str(base_ref)
                    self._base_definition = _worlds.load_world(base_name)
                    self._compiled_definition, self._plan = compile_world_run(
                        spec, self._base_definition, seed=self.seed
                    )
                else:
                    self._task_spec = spec
                    world_name = spec_path.parent.parent.name
                    self._base_definition = _worlds.load_world(world_name)
                    self._compiled_definition = self._prepare_task_definition(self._base_definition, spec)
            else:
                self._kind = "raw"
                self._base_definition = _worlds.load_world(ref)
                self._compiled_definition = copy.deepcopy(self._base_definition)

        # Load journal if given
        if journal == "builtin" and self._spec_path is not None:
            for k, v in _worlds.load_builtin_journal(self._spec_path):
                self._journal[k] = v
        elif isinstance(journal, dict):
            self._journal.update({str(k): str(v) for k, v in journal.items()})
        elif isinstance(journal, list):
            for k, v in journal:
                self._journal[str(k)] = str(v)

        # Boot base world and take clean initial snapshot for fast CoW reset()
        self._base_world = _native.World(self._compiled_definition, self.seed)
        self._base_snapshot = self._base_world.snapshot()
        self.world = self._base_world.fork(self._base_snapshot)

        # Initialize sessions & harnesses
        self._setup_actors(harnesses or {}, rule=rule)
        if self._kind == "task" and self._task_spec is not None:
            self._stage_task(self.seed)

    @classmethod
    def from_template(cls, ref: str, *, seed: int = 0, **kwargs: Any) -> "Run":
        return cls(ref, seed=seed, **kwargs)

    @staticmethod
    def _prepare_task_definition(base_def: dict[str, Any], spec: dict[str, Any]) -> dict[str, Any]:
        defn = copy.deepcopy(base_def)
        if spec.get("desktops"):
            defn.setdefault("metadata", {}).setdefault("desktop_themes", {}).update(spec["desktops"])
        return defn

    def _bind_actor(
        self,
        aid: str,
        machine: str,
        env: Any,
        *,
        rules: list[str] | None = None,
        context: dict[str, Any] | None = None,
        harness_spec: Any = None,
    ) -> None:
        self._actor_machines[aid] = machine
        self._sessions[aid] = env
        comp = SimComputer(machine, self.world, env, width=self.width, height=self.height)
        self._computers[aid] = comp
        self._actor_rules[aid] = list(rules or [])
        self._actor_contexts[aid] = dict(context or {"actor": aid, "seed": self.seed})
        resolved = resolve_harness(harness_spec) if harness_spec is not None else self._harnesses.get(aid)
        if resolved is not None:
            self._harnesses[aid] = resolved
            if aid not in self._harness_initial_states:
                self._harness_initial_states[aid] = resolved.snapshot()
        self._actors[aid] = Actor(
            id=aid,
            computers=[comp],
            harness=resolved,
            rules=self._actor_rules[aid],
            metadata=self._actor_contexts[aid],
        )

    def _setup_actors(self, user_harnesses: dict[str, Any], *, rule: str | None = None) -> None:
        self._sessions.clear()
        self._computers.clear()
        self._actors.clear()
        self._actor_machines.clear()
        self._actor_rules.clear()
        self._actor_contexts.clear()

        if self._kind == "multi_agent" and self._plan is not None:
            for actor in self._plan["actors"]:
                aid = actor["id"]
                devs = actor.get("devices") or []
                machine = devs[0]["machine"] if devs else self._compiled_definition["computers"][0]["id"]
                env = self.world.environment(_default_grants(aid, machine))
                rules = list(actor.get("rules") or [])
                if rule:
                    rules.append(rule)
                ctx = {"actor": aid, "seed": self.seed, "persona": actor.get("persona") or {}}
                h_spec: Any = None
                if aid in user_harnesses:
                    h_spec = user_harnesses[aid]
                else:
                    pol = actor.get("policy") or {}
                    pk = pol.get("kind", "idle")
                    if pk in ("scripted", "compiled", "vlm", "energy", "persona") or isinstance(pol.get("harness"), str):
                        h_spec = pol
                self._bind_actor(aid, machine, env, rules=rules, context=ctx, harness_spec=h_spec)
            if self._plan["actors"]:
                self._primary_actor = self._plan["actors"][0]["id"]
        elif self._kind == "task" and self._task_spec is not None:
            roles = self._task_spec.get("roles") or {}
            if roles:
                for role_name, rinfo in roles.items():
                    machine = rinfo["machine"]
                    user = rinfo["user"]
                    env = self.world.environment(_default_grants(user, machine))
                    ctx = {"actor": role_name, "user": user, "seed": self.seed}
                    self._bind_actor(
                        role_name,
                        machine,
                        env,
                        context=ctx,
                        harness_spec=user_harnesses.get(role_name),
                    )
                self._primary_actor = next(iter(roles))
            else:
                machine = self._task_spec.get("machine") or self._compiled_definition["computers"][0]["id"]
                comp = next(c for c in self._compiled_definition["computers"] if c["id"] == machine)
                user = comp["user"]
                env = self.world.environment(_default_grants(user, machine))
                self._primary_actor = user
                h_spec = user_harnesses.get(user)
                if h_spec is None:
                    h_spec = user_harnesses.get("default")
                self._bind_actor(user, machine, env, context={"actor": user, "seed": self.seed}, harness_spec=h_spec)
        else:
            for comp in self._compiled_definition.get("computers") or []:
                user = comp.get("user", "user")
                mid = comp["id"]
                aid = user if user not in self._sessions else mid
                env = self.world.environment(_default_grants(user, mid))
                self._bind_actor(
                    aid,
                    mid,
                    env,
                    context={"actor": aid, "seed": self.seed},
                    harness_spec=user_harnesses.get(aid),
                )
            if self._sessions:
                self._primary_actor = next(iter(self._sessions))

    def _stage_task(self, seed: int) -> None:
        assert self._task_spec is not None
        self._task_instance = _native.instantiate(self._task_spec, int(seed))
        self.world.stage(self._task_instance)

    def project(
        self,
        *,
        mode: str = "gui",
        typing: str = "text",
        drop_step: int | None = None,
    ) -> list[dict[str, Any]]:
        """Project the task spec into grounded raw actions on a clean copy-on-write fork.

        Set ``drop_step`` (0-based index of a state-writing step) to produce a verified-failing
        corrupted action sequence for DPO / RLHF / verifier training.
        """
        if self._kind != "task" or self._task_spec is None or self._task_instance is None:
            raise ValueError("Run.project() requires a task run spec.")
        if mode not in ("gui", "tool"):
            raise ValueError(f"mode must be 'gui' or 'tool', got {mode!r}")
        if typing not in ("text", "keys"):
            raise ValueError(f"typing must be 'text' or 'keys', got {typing!r}")
        fork_world = self._base_world.fork(self._base_snapshot)
        spec_for_proj = copy.deepcopy(self._task_spec)
        if drop_step is not None:
            phases = spec_for_proj.get("phases") or []
            writable = [i for i, p in enumerate(phases) if p.get("tool") or p.get("owner")]
            if writable:
                drop_idx = writable[drop_step % len(writable)]
                spec_for_proj["phases"] = [p for i, p in enumerate(phases) if i != drop_idx]
        inst = _native.instantiate(spec_for_proj, self.seed)
        fork_world.stage(inst)
        opts = {"width": self.width, "height": self.height, "mode": mode, "typing": typing}
        roles = spec_for_proj.get("roles") or {}
        if roles:
            sess_map = {
                r: fork_world.environment(_default_grants(info["user"], info["machine"])).id
                for r, info in roles.items()
            }
            shown = fork_world.project(sess_map, inst, opts)
        else:
            machine = spec_for_proj.get("machine") or self._compiled_definition["computers"][0]["id"]
            comp = next(c for c in self._compiled_definition["computers"] if c["id"] == machine)
            env = fork_world.environment(_default_grants(comp["user"], machine))
            shown = fork_world.project(env.id, inst, opts)
        out: list[dict[str, Any]] = []
        for s in shown.get("steps") or []:
            if s.get("advance"):
                out.append({"wait": s["advance"]})
            elif s.get("owner"):
                out.append({"owner": s["owner"]})
            elif s.get("action"):
                act = s["action"]
                item: dict[str, Any] = {
                    "family": act["family"],
                    "op": act["op"],
                    "payload": act.get("payload", {}),
                }
                if s.get("role"):
                    item["actor"] = s["role"]
                out.append(item)
        return out

    # ------------------------------------------------------------------
    # Unified properties & actor access
    # ------------------------------------------------------------------

    @property
    def actors(self) -> list[str]:
        return list(self._sessions.keys())

    @property
    def instruction(self) -> str:
        if self._task_instance is not None:
            return str(self._task_instance["procedure"]["instruction"])
        if self._plan is not None:
            return str((self._plan.get("spec") or {}).get("structure", {}).get("description", ""))
        return ""

    @property
    def round(self) -> int:
        return self._round

    @property
    def total_rounds(self) -> int:
        return int(self._plan["clock"]["rounds"]) if self._plan else 0

    def attach_harness(self, actor: str, harness: Any) -> None:
        resolved = resolve_harness(harness)
        if resolved is None:
            self._harnesses.pop(actor, None)
            self._harness_initial_states.pop(actor, None)
        else:
            self._harnesses[actor] = resolved
            self._harness_initial_states[actor] = resolved.snapshot()
        if actor in self._actors:
            self._actors[actor].harness = resolved

    def actor(self, actor: str | None = None) -> Actor:
        aid = actor or self._primary_actor
        if aid is None or aid not in self._actors:
            raise KeyError(f"Unknown actor {aid!r}; available: {self.actors}")
        return self._actors[aid]

    def computer(self, actor: str | None = None) -> SimComputer:
        aid = actor or self._primary_actor
        if aid is None or aid not in self._computers:
            raise KeyError(f"Unknown actor {aid!r}; available: {self.actors}")
        return self._computers[aid]

    def replay(
        self,
        actions: list[dict[str, Any]],
        *,
        pixels: bool = False,
        gui_only: bool = False,
    ) -> dict[str, Any]:
        """Execute a raw action sequence through ``step()`` and return the evaluation summary."""
        for act in actions:
            target_actor = act.get("actor") if isinstance(act, dict) else None
            self.step(act, actor=target_actor, pixels=pixels, scene=False, gui_only=gui_only)
        _, reward, _, info = self.step({"done": True}, pixels=pixels, scene=False, gui_only=gui_only)
        return {
            "steps": self._steps,
            "reward": reward,
            "evaluation": info.get("evaluation") or self.evaluate(),
            "state_hash": self.world.state_hash(),
        }

    def session(self, actor: str | None = None) -> Any:
        aid = actor or self._primary_actor
        if aid is None or aid not in self._sessions:
            raise KeyError(f"Unknown actor {aid!r}; available: {self.actors}")
        return self._sessions[aid]

    # ------------------------------------------------------------------
    # Unified RL / direct stepping interface
    # ------------------------------------------------------------------

    def reset(self, seed: int | None = None, *, pixels: bool = True, scene: bool = False) -> dict[str, Any]:
        """Reset the run via microsecond copy-on-write fork from the clean base snapshot."""
        if seed is not None:
            self.seed = int(seed)
        self.world = self._base_world.fork(self._base_snapshot)
        self._steps = 0
        self._round = 0
        self._trace = []
        for aid, h in self._harnesses.items():
            if aid in self._harness_initial_states:
                h.restore(self._harness_initial_states[aid])
        self._setup_actors(self._harnesses)
        if self._kind == "task" and self._task_spec is not None:
            self._stage_task(self.seed)
        return self.observe(pixels=pixels, scene=scene)

    def observe(
        self,
        actor: str | None = None,
        *,
        pixels: bool = True,
        scene: bool = False,
        semantic: bool = False,
    ) -> dict[str, Any]:
        aid = actor or self._primary_actor
        env = self.session(aid)
        obs: dict[str, Any] = {
            "actor": aid,
            "instruction": self.instruction,
            "tick": self.world.tick(),
            "step": self._steps,
        }
        if pixels:
            obs["frame"] = env.render(self.width, self.height)
        if scene:
            obs["scene"] = env.scene(self.width, self.height)
        if semantic:
            obs["semantic"] = env.observe()
        return obs

    def step(
        self,
        action: dict[str, Any],
        actor: str | None = None,
        *,
        pixels: bool = True,
        scene: bool = False,
        gui_only: bool = False,
    ) -> tuple[dict[str, Any], float, bool, dict[str, Any]]:
        """Apply one raw action (or wait/owner/done control) and return ``(obs, reward, done, info)``."""
        self._steps += 1
        aid = action.get("actor") or actor or self._primary_actor
        if action.get("wait") is not None:
            ticks = duration_ticks(action["wait"])
            self.world.advance(ticks)
            return self.observe(aid, pixels=pixels, scene=scene), 0.0, False, {"waited": ticks}
        if action.get("owner"):
            ow = action["owner"]
            self.world.patch_service_state(ow["service"], ow["patch"])
            return self.observe(aid, pixels=pixels, scene=scene), 0.0, False, {"owner": ow}
        if action.get("done") or action.get("kind") in ("done", "fail") or self._steps >= self.max_steps:
            verdict = self.evaluate()
            reward = 1.0 if verdict.get("passed") else 0.0
            return self.observe(aid, pixels=pixels, scene=scene), reward, True, {"evaluation": verdict}
        if action.get("kind") == "wait":
            ticks = duration_ticks(f"{int(action.get('ms', 100))}ms")
            self.world.advance(ticks)
            return self.observe(aid, pixels=pixels, scene=scene), 0.0, False, {"waited": ticks}

        env = self.session(aid)
        if "gesture" in action:
            res = self.world.perform(env.id, action, {"width": self.width, "height": self.height})
            return self.observe(aid, pixels=pixels, scene=scene), 0.0, False, {"gesture": res}

        machine = action.get("machine") or self._actor_machines[aid]
        if isinstance(action.get("family"), str):
            raw_list = [{
                "family": action["family"],
                "op": action["op"],
                "machine": machine,
                "payload": dict(action.get("payload") or {}),
            }]
        else:
            canon = normalize_action(action)
            if canon.get("kind") in ("done", "fail"):
                verdict = self.evaluate()
                reward = 1.0 if verdict.get("passed") else 0.0
                return self.observe(aid, pixels=pixels, scene=scene), reward, True, {"evaluation": verdict}
            if canon.get("kind") == "wait":
                ticks = duration_ticks(f"{int(canon.get('ms', 100))}ms")
                self.world.advance(ticks)
                return self.observe(aid, pixels=pixels, scene=scene), 0.0, False, {"waited": ticks}
            scene_for_target = env.scene(self.width, self.height) if canon.get("target") else None
            compiled = to_engine_actions(canon, scene_for_target)
            raw_list = [
                {
                    "family": item["family"],
                    "op": item["op"],
                    "machine": machine,
                    "payload": dict(item.get("payload") or {}),
                }
                for item in compiled
            ]

        if not raw_list:
            return self.observe(aid, pixels=pixels, scene=scene), 0.0, False, {"outcome": None}

        for item in raw_list:
            family = item.get("family")
            if gui_only and family not in GUI_FAMILIES:
                raise ValueError(f"gui_only=True requires action family in {GUI_FAMILIES}, got {family!r}")
            if family == "pointer.v1":
                item["payload"].setdefault("width", self.width)
                item["payload"].setdefault("height", self.height)
        outcomes = env.step(raw_list)["outcomes"]
        return self.observe(aid, pixels=pixels, scene=scene), 0.0, False, {"outcome": outcomes[-1] if outcomes else None, "outcomes": outcomes}

    # ------------------------------------------------------------------
    # Clocked multi-agent execution & run_to_end
    # ------------------------------------------------------------------

    def advance(self, ticks_or_duration: int | str) -> None:
        self.world.advance(duration_ticks(ticks_or_duration))

    def step_round(self) -> dict[str, Any]:
        """Advance one clocked multi-agent round, firing exogenous events and active actor harnesses."""
        if self._plan is None:
            raise RuntimeError("step_round() requires a clocked multi-agent run spec")
        r = self._round
        clock = self._plan["clock"]
        quantum = clock["quantum"]
        slot = clock["slot"]
        hour = (clock["start_hour"] + r) % 24

        # Fire scheduled exogenous events for round r
        for ev in self._plan["events"]:
            if int(ev.get("at", -1)) == r:
                do = ev.get("do") or {}
                svc = do.get("service")
                post = do.get("post")
                if svc and post:
                    pid = str(post.get("id", f"exo-{r}-{len(self._trace)}"))
                    pobj = copy.deepcopy(post)
                    pobj.setdefault("author", ev.get("as"))
                    pobj.setdefault("tick", self.world.tick())
                    self.world.patch_service_state(svc, {"posts": {pid: pobj}})
                    self._trace.append({"type": "event", "round": r, "service": svc, "post": pid})

        # Deterministic activation & ordering
        actors = self._plan["actors"]
        active = [
            a for a in actors
            if uniform(self.seed, f"activation/{a['id']}", r) < propensity(a.get("activation", 1.0), hour)
        ]
        order = deterministic_shuffle(active, self.seed, f"order/{r}")
        self._trace.append({"type": "round_start", "round": r, "active": [a["id"] for a in order]})

        max_per_act = int((self._plan.get("operation") or {}).get("max_actions_per_activation", 4))
        for k, actor in enumerate(order):
            aid = actor["id"]
            if slot > 0:
                self.world.advance(slot)
            harness = self._harnesses.get(aid)
            if harness is None:
                continue
            ctx = dict(self._actor_contexts.get(aid) or {})
            ctx.update({
                "round": r,
                "rules": list(self._actor_rules.get(aid) or []),
                "intent": (actor.get("policy") or {}).get("intent", ""),
                "journal": self._journal,
            })
            for act_idx in range(max_per_act):
                obs = self.observe(aid, pixels=False, scene=True)
                ctx["activation_step"] = act_idx
                decision = harness.decide(obs, ctx)
                if decision is None or (isinstance(decision, dict) and decision.get("done")):
                    break
                actions = decision if isinstance(decision, list) else [decision]
                for act in actions:
                    if isinstance(act, dict) and (act.get("done") or act.get("kind") in ("done", "fail")):
                        break
                    if isinstance(act, dict) and "gesture" in act:
                        res = self.world.perform(self.session(aid).id, act, {"width": self.width, "height": self.height})
                        self._trace.append({"type": "action", "round": r, "actor": aid, "gesture": act, "result": res})
                    elif isinstance(act, dict) and ("family" in act or "kind" in act or "verb" in act or "do" in act):
                        _, _, _, info = self.step(act, actor=aid, pixels=False, scene=False)
                        self._trace.append({"type": "action", "round": r, "actor": aid, "action": act, "info": info})

        # Advance remainder of round quantum
        used = len(order) * slot
        if quantum > used:
            self.world.advance(quantum - used)

        metrics = self.metrics()
        rec = {
            "type": "round_end",
            "round": r,
            "tick": self.world.tick(),
            "state_hash": self.world.state_hash(),
            "metrics": metrics,
        }
        self._trace.append(rec)
        self._round += 1
        return rec

    def run_rounds(self, count: int = 1) -> list[dict[str, Any]]:
        return [self.step_round() for _ in range(int(count))]

    def run_to_end(self, *, pixels: bool = False) -> dict[str, Any]:
        """Run attached harnesses to completion (either all task steps or all clocked rounds)."""
        if self._kind == "multi_agent" and self._plan is not None:
            remaining = max(0, self.total_rounds - self._round)
            records = self.run_rounds(remaining)
            return {
                "rounds": self._round,
                "records": records,
                "evaluation": self.evaluate(),
                "metrics": self.metrics(),
                "state_hash": self.state_hash(),
            }

        aid = self._primary_actor
        assert aid is not None
        harness = self._harnesses.get(aid)
        if harness is None:
            raise RuntimeError(f"No harness attached to actor {aid!r}; pass harnesses={{{aid!r}: ...}}")
        obs = self.observe(aid, pixels=pixels, scene=not pixels)
        info: dict[str, Any] = {}
        reward = 0.0
        for _ in range(self.max_steps):
            ctx = dict(self._actor_contexts.get(aid) or {})
            ctx["step"] = self._steps
            decision = harness.decide(obs, ctx)
            if decision is None:
                decision = {"done": True}
            obs, reward, done, info = self.step(decision, actor=aid, pixels=pixels, scene=not pixels)
            if done:
                break
        return {
            "steps": self._steps,
            "reward": reward,
            "evaluation": info.get("evaluation") or self.evaluate(),
            "state_hash": self.state_hash(),
        }

    # ------------------------------------------------------------------
    # Snapshots, forks, interventions, evaluation & trajectory
    # ------------------------------------------------------------------

    def snapshot(self) -> Any:
        return self.world.snapshot()

    def restore(self, snapshot: Any) -> None:
        self.world.restore(snapshot)

    def fork(
        self,
        *,
        snapshot: Any = None,
        ops: list[dict[str, Any]] | None = None,
        harnesses: dict[str, Any] | None = None,
    ) -> "Run":
        """Copy-on-write fork of this run at the current state (or ``snapshot``), with optional arm ops."""
        snap = snapshot if snapshot is not None else self.world.snapshot()
        child = object.__new__(Run)
        child.width = self.width
        child.height = self.height
        child.max_steps = self.max_steps
        child.seed = self.seed
        child._source = self._source
        child._kind = self._kind
        child._task_spec = copy.deepcopy(self._task_spec)
        child._task_instance = copy.deepcopy(self._task_instance)
        child._plan = copy.deepcopy(self._plan)
        child._base_definition = self._base_definition
        child._compiled_definition = self._compiled_definition
        child._spec_path = self._spec_path
        child._base_world = self._base_world
        child._base_snapshot = self._base_snapshot
        child.world = self.world.fork(snap)
        child._actor_machines = dict(self._actor_machines)
        child._sessions = {aid: child.world.session(env.id) for aid, env in self._sessions.items()}
        child._primary_actor = self._primary_actor
        child._steps = self._steps
        child._round = self._round
        child._trace = copy.deepcopy(self._trace)
        child._journal = dict(self._journal)
        child._actor_rules = copy.deepcopy(self._actor_rules)
        child._actor_contexts = copy.deepcopy(self._actor_contexts)
        child._harnesses = {}
        child._harness_initial_states = {}
        for aid, h in self._harnesses.items():
            # Preserve isolated harness cursor/state across forked treatment arms
            try:
                cloned = h.clone()
                cloned.restore(h.snapshot())
                child._harnesses[aid] = cloned
            except Exception:
                child._harnesses[aid] = h
            child._harness_initial_states[aid] = child._harnesses[aid].snapshot()
        child._forked_at = self._round
        if harnesses:
            for aid, h in harnesses.items():
                resolved = resolve_harness(h)
                if resolved is None:
                    child._harnesses.pop(aid, None)
                    child._harness_initial_states.pop(aid, None)
                else:
                    child._harnesses[aid] = resolved
                    child._harness_initial_states[aid] = resolved.snapshot()
        child._computers = {
            aid: SimComputer(child._actor_machines[aid], child.world, env, width=child.width, height=child.height)
            for aid, env in child._sessions.items()
        }
        child._actors = {
            aid: Actor(
                id=aid,
                computers=[child._computers[aid]],
                harness=child._harnesses.get(aid),
                rules=child._actor_rules.get(aid, []),
                metadata=child._actor_contexts.get(aid, {}),
            )
            for aid in child._sessions
        }
        if ops:
            child._apply_ops(ops)
        return child

    def _apply_ops(self, ops: list[dict[str, Any]]) -> None:
        for op in ops:
            kind = op.get("op")
            selected = self._select_actors(op.get("select") or {})
            if kind == "append_rule":
                text = str(op.get("text", "")).strip()
                if text:
                    for aid in selected:
                        self._actor_rules.setdefault(aid, []).append(text)
                        if aid in self._actors:
                            self._actors[aid].rules = self._actor_rules[aid]
            elif kind == "set_policy":
                pol = op.get("set") or {}
                for aid in selected:
                    self.attach_harness(aid, None if pol.get("kind") == "idle" else pol)
            elif kind == "patch_service":
                self.world.patch_service_state(op["service"], op["patch"])

    def _select_actors(self, select: dict[str, Any]) -> list[str]:
        if not select:
            return list(self.actors)
        out = list(self.actors)
        if "population" in select and self._plan:
            pop_members = set(self._plan["groups"].get(f"populations.{select['population']}", []))
            out = [a for a in out if a in pop_members]
        if "actors" in select:
            allow = set(select["actors"])
            out = [a for a in out if a in allow]
        if "fraction" in select:
            frac = float(select["fraction"])
            k = max(0, int(round(len(out) * frac)))
            out = deterministic_shuffle(out, self.seed, "select/fraction")[:k]
        return out

    def evaluate(self) -> dict[str, Any]:
        """Run deterministic verifiers (for tasks) or checks (for multi-agent runs)."""
        if self._kind == "task" and self._task_instance is not None:
            return self.world.verify(self._task_instance)
        if self._kind == "multi_agent" and self._plan is not None:
            insp = self.world.inspect()
            groups = self._plan["groups"]
            handles = self._plan["actor_handles"]
            checks_out = []
            passed = True
            for chk in self._plan.get("checks") or []:
                val = evaluate_metric(chk["metric"], insp, groups, handles)
                ok = True
                if "min" in chk and val < chk["min"]:
                    ok = False
                if "max" in chk and val > chk["max"]:
                    ok = False
                passed = passed and ok
                checks_out.append({"id": chk["id"], "value": val, "passed": ok})
            return {"passed": passed, "checks": checks_out}
        return {"passed": True, "checks": []}

    def metrics(self) -> dict[str, float]:
        """Evaluate all declared preregistered and secondary metrics over ``world.inspect()``."""
        if self._plan is None:
            return {}
        insp = self.world.inspect()
        groups = self._plan["groups"]
        handles = self._plan["actor_handles"]
        outcomes = self._plan.get("outcomes") or {}
        out: dict[str, float] = {}
        for bucket in ("preregistered", "secondary"):
            for item in outcomes.get(bucket) or []:
                out[item["id"]] = evaluate_metric(item["metric"], insp, groups, handles)
        return out

    def compare(self, forks: dict[str, "Run"]) -> dict[str, Any]:
        """Compare this run (control) against named forked treatment arms."""
        base_m = self.metrics()
        arms = {}
        for name, arm in forks.items():
            arm_m = arm.metrics()
            arms[name] = {
                "state_hash": arm.state_hash(),
                "metrics": arm_m,
                "delta": {k: arm_m.get(k, 0.0) - base_m.get(k, 0.0) for k in set(base_m) | set(arm_m)},
            }
        return {
            "control": {"state_hash": self.state_hash(), "metrics": base_m},
            "arms": arms,
        }

    def trajectory(self) -> list[dict[str, Any]]:
        return self.world.trajectory()

    def trace(self) -> list[dict[str, Any]]:
        return list(self._trace)

    def state_hash(self) -> str:
        return self.world.state_hash()

    def inspect(self) -> dict[str, Any]:
        return self.world.inspect()
