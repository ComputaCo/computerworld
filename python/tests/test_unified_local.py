"""End-to-end tests for the unified local ComputerWorld Python SDK
(Action + Computer + Actor + decoupled Harness hierarchy + World + Run + RL)."""
from __future__ import annotations

import pathlib
import tempfile

import pytest

import computerworld as cw
from computerworld import (
    DEFAULT_HARNESS,
    Actor,
    CallableHarness,
    CompiledHarness,
    Computer,
    EnergyHarness,
    Harness,
    NeurosymbolicHarness,
    PersonaHarness,
    Run,
    ScriptedHarness,
    SimComputer,
    VlmHarness,
    World,
    get_harness,
    harness_facts,
    list_harnesses,
    normalize_action,
    parse_harness_id,
    resolve_harness,
    rl,
    to_engine_actions,
    worlds,
)


def test_all_worlds_and_runs_discoverable():
    ws = worlds.list_worlds()
    for expected in (
        "agent-desktop",
        "browser",
        "company-2026",
        "internet",
        "lantern-media",
        "oss-web",
        "pro-workstation",
        "robotics-co",
        "unrelated-lab",
    ):
        assert expected in ws, f"Missing built-in world {expected}"

    runs = worlds.list_runs()
    assert len(runs) >= 59, f"Expected >=59 built-in runs, got {len(runs)}"
    assert "pro-workstation/cad-l-bracket" in runs
    assert "pro-workstation/eda-voltage-divider" in runs
    assert "company-2026/rumor-cascade" in runs
    assert "robotics-co/rover-launch" in runs
    assert "agent-desktop/accounting-card-reconciliation" in runs


def test_previously_gated_pro_apps_boot_locally():
    # pro-workstation carries FreeCAD, KiCad, Calc, VS Code, Kdenlive, Music, Maps
    defn = worlds.load_world("pro-workstation")
    w = World(defn, seed=7)
    comp = defn["computers"][0]
    env = w.environment({
        "actor": comp["user"],
        "machines": [comp["id"]],
        "actions": ["application.v1", "pointer.v1", "keyboard.v1"],
        "observations": ["semantic.v1"],
    })
    res = env.step([{"family": "application.v1", "op": "list", "machine": comp["id"], "payload": {}}])
    val = res["outcomes"][0]["value"]
    items = val["applications"] if isinstance(val, dict) else val
    apps = {a["id"] if isinstance(a, dict) else a for a in items}
    for must_have in ("freecad", "kicad", "spreadsheet", "code", "kdenlive", "music", "maps"):
        assert must_have in apps, f"Expected {must_have} open locally, got {sorted(apps)}"


def test_decoupled_harness_base_subclasses_and_single_source_of_truth():
    # Old ad-hoc Python-only wrapper classes must not exist
    for gone in ("IdleHarness", "PolicyHarness", "OracleHarness"):
        assert not hasattr(cw, gone), f"{gone} should remain dissolved"

    # Base Harness is genuinely abstract
    with pytest.raises(TypeError):
        Harness(id="bad")  # type: ignore[abstract]

    catalog = list_harnesses()
    assert len(catalog) == 24
    assert DEFAULT_HARNESS == "computatrum-1.1-normal"
    for h in catalog:
        assert h["owner"] == "system"
        assert h["base_id"] is None
        assert h["kind"] in ("vlm", "compiled", "neurosymbolic", "energy", "persona")
        assert isinstance(h["config"], dict)

    # parse_harness_id supports system versioned IDs and all 5 org-owned <kind>-<uuid> IDs
    assert parse_harness_id("compiled-operation-2026-11-19-normal") == {
        "family": "compiled-operation",
        "version": "2026-11-19",
        "effort": "normal",
    }
    uid = "3a77f8e1-5d3a-476f-9588-62494cbfd955"
    assert parse_harness_id(f"scripted-{uid}") == {"family": "scripted", "kind": "scripted", "script": uid}
    assert parse_harness_id(f"vlm-{uid}") == {"family": "vlm", "kind": "vlm", "uuid": uid}
    assert parse_harness_id(f"energy-{uid}") == {"family": "energy", "kind": "energy", "uuid": uid}

    # Harness.from_id instantiates the exact decoupled subclass per kind
    vlm = Harness.from_id("computatrum-1.1-normal")
    assert isinstance(vlm, VlmHarness) and isinstance(vlm, Harness)
    assert vlm.kind == "vlm" and vlm.owner == "system"

    # Any harness (not just scripted!) can be cloned and edited uniformly
    vlm_clone = vlm.clone(name="my-vlm", config={"system_prompt": "Always verify formulas."})
    assert isinstance(vlm_clone, VlmHarness)
    assert vlm_clone.owner == "local"
    assert vlm_clone.base_id == "computatrum-1.1-normal"
    assert vlm_clone.config["system_prompt"] == "Always verify formulas."

    energy = Harness.from_id("tribe-v2-energy-2026-11-23-xhigh")
    assert isinstance(energy, EnergyHarness)
    assert energy.facts["runs"] == "remote"
    assert energy.facts["requires"] == ["noncommercial-research", "vetted"]
    assert energy.facts["budget_s"] == 3600

    # ScriptedHarness is just one normal subclass of Harness with snapshot/restore & clone
    scripted = ScriptedHarness(
        {"steps": [{"action": {"kind": "key", "key": "Return"}}, {"action": {"kind": "type", "text": "hi"}}], "done": "ok"},
        name="two-step",
    )
    assert isinstance(scripted, Harness) and scripted.kind == "scripted"
    d1 = scripted.decide({})
    assert d1 == {"kind": "key", "key": "Return"}
    snap = scripted.snapshot()
    assert snap["cursor"] == 1
    assert scripted.decide({}) == {"kind": "type", "text": "hi"}
    assert scripted.decide({}) == {"done": True, "summary": "ok"}
    scripted.restore(snap)
    assert scripted.decide({}) == {"kind": "type", "text": "hi"}

    # CallableHarness adapts any Python function to the base Harness contract
    custom = resolve_harness(lambda obs, ctx: {"kind": "done"})
    assert isinstance(custom, CallableHarness) and isinstance(custom, Harness)
    assert custom.family == "custom"
    assert custom.decide({}, {}) == {"kind": "done"}


def test_canonical_action_dialect_and_computer_actor_primitives():
    scene = {
        "nodes": [
            {"interaction": "btn:save", "label": "Save", "bounds": {"x": 100, "y": 50, "width": 40, "height": 20}},
        ]
    }
    # All 4 legacy dialects normalize into one canonical Action shape
    a1 = normalize_action({"family": "pointer.v1", "op": "click", "payload": {"x": 12, "y": 34}})
    a2 = normalize_action({"verb": "click", "id": "btn:save"})
    a3 = normalize_action({"do": "type_into", "interaction": "btn:save", "text": "abc"})
    a4 = normalize_action({"gesture": "click", "target": {"interaction": "btn:save"}})

    assert a1 == {"kind": "click", "x": 12.0, "y": 34.0}
    assert a2 == {"kind": "click", "target": {"interaction": "btn:save"}}
    assert a3 == {"kind": "type", "text": "abc", "target": {"interaction": "btn:save"}}
    assert a4 == {"kind": "click", "target": {"interaction": "btn:save"}}

    # Compiles cleanly back to engine actions with target geometry resolution
    assert to_engine_actions(a2, scene) == [{"family": "pointer.v1", "op": "click", "payload": {"x": 120.0, "y": 60.0}}]
    assert to_engine_actions(a3, scene) == [
        {"family": "pointer.v1", "op": "click", "payload": {"x": 120.0, "y": 60.0}},
        {"family": "keyboard.v1", "op": "type_text", "payload": {"text": "abc"}},
    ]

    # Run exposes unified Actor & SimComputer primitives and accepts canonical actions directly
    run = Run.from_template("agent-desktop", seed=1)
    actor = run.actor()
    comp = run.computer()
    assert isinstance(actor, Actor)
    assert isinstance(comp, SimComputer) and isinstance(comp, Computer)
    assert comp.capabilities.can_rewind is True
    assert actor.primary_computer is comp

    obs, reward, done, info = run.step({"kind": "key", "key": "Return"}, pixels=False)
    assert not done and reward == 0.0 and info["outcome"] is not None
    res = comp.act({"kind": "click", "x": 10, "y": 10})
    assert res["ok"] is True


def test_unified_run_with_projection_and_corruption_on_pro_app():
    # Calc / Spreadsheet task (previously failed in open-core)
    run = Run.from_template("agent-desktop/accounting-card-reconciliation", seed=1)
    actions = run.project(mode="gui")
    assert len(actions) > 0
    result = run.replay(actions, pixels=False)
    assert result["reward"] == 1.0, result
    assert result["evaluation"]["passed"] is True
    assert len(run.trajectory()) > 0

    # FreeCAD B-rep geometry verification task (previously closed pro-workstation)
    cad_run = Run.from_template("pro-workstation/cad-l-bracket", seed=1)
    cad_res = cad_run.replay(cad_run.project(mode="gui"), pixels=False)
    assert cad_res["reward"] == 1.0, cad_res
    assert cad_res["evaluation"]["passed"] is True

    # Corrupted negative run must fail verification
    bad_run = Run.from_template("agent-desktop/legal-engagement", seed=1)
    bad_res = bad_run.replay(bad_run.project(mode="gui", drop_step=0), pixels=False)
    assert bad_res["reward"] == 0.0
    assert bad_res["evaluation"]["passed"] is False


def test_multi_agent_run_fork_and_metrics_without_society():
    # rumor-cascade compiles 16 sampled residents on iOS/Android phones over company-2026
    base = Run.from_template("company-2026/rumor-cascade", seed=7)
    assert len(base.actors) == 16
    assert base.total_rounds == 8

    # Attach ScriptedHarness uniformly to all residents and fork a treatment arm
    for aid in base.actors:
        base.attach_harness(aid, ScriptedHarness({"repost": 0.4, "like": 0.5}))
        assert isinstance(base.actor(aid).harness, ScriptedHarness)

    arm = base.fork(ops=[{
        "op": "append_rule",
        "select": {"population": "residents"},
        "text": "Verify before reposting.",
    }])
    # Forked treatment arm clones harness instances so cursors/seen sets never alias
    first = base.actors[0]
    assert arm.actor(first).harness is not base.actor(first).harness

    rec_base = base.step_round()
    rec_arm = arm.step_round()
    assert rec_base["round"] == 0
    assert rec_arm["round"] == 0
    assert isinstance(rec_base["metrics"], dict)
    assert "rumor_reposts" in rec_base["metrics"]

    cmp = base.compare({"norm-all": arm})
    assert "control" in cmp and "norm-all" in cmp["arms"]
    assert "delta" in cmp["arms"]["norm-all"]


def test_gym_env_vector_env_and_dataset_generation():
    env = rl.GymEnv("agent-desktop/legal-engagement", seed=3, pixels=False, scene=True)
    obs, info = env.reset(seed=3)
    assert obs["instruction"]
    assert "scene" in obs

    # Replay projected raw actions through GymEnv
    actions = env.project(mode="gui")
    assert len(actions) > 5
    for act in actions:
        obs, reward, terminated, truncated, info = env.step(act)
        assert not terminated and not truncated
    _, reward, terminated, truncated, info = env.step({"done": True})
    assert terminated and not truncated
    assert reward == 1.0

    # Parallel VectorEnv across 4 independent worlds
    with rl.VectorEnv("agent-desktop/legal-engagement", num_envs=4, pixels=False) as venv:
        obs_list, info_list = venv.reset(seeds=[1, 2, 3, 4])
        assert len(obs_list) == 4
        assert len({i["state_hash"] for i in info_list}) == 4
        _, rewards, terms, _, _ = venv.step([{"done": True}] * 4)
        assert rewards == [0.0, 0.0, 0.0, 0.0]
        assert terms == [True, True, True, True]

    # Dataset generator writes verified positives + failing negatives
    with tempfile.TemporaryDirectory() as tmp:
        eps = rl.generate_dataset(
            "agent-desktop/legal-engagement",
            seeds=[1, 2],
            output_dir=tmp,
            corruptions_per_seed=1,
        )
        assert len(eps) == 4
        assert sum(1 for e in eps if not e["corrupted"] and e["passed"]) == 2
        assert sum(1 for e in eps if e["corrupted"] and not e["passed"]) == 2
        jsonl = pathlib.Path(tmp) / "episodes.jsonl"
        assert len(jsonl.read_text().splitlines()) == 4


def test_compiled_harness_local_binary():
    try:
        import computerworld_harnesses as cwh
    except ImportError:
        pytest.skip("computerworld-harnesses binary wheel not installed")

    h = cwh.harness()
    assert isinstance(h, CompiledHarness) and isinstance(h, Harness)
    ns = Harness.from_id("neurosymbolic-1.0-normal")
    assert isinstance(ns, NeurosymbolicHarness) and isinstance(ns, Harness)
    assert h.id == "compiled-operation-2026-11-19-normal"
    assert h.kind == "compiled"
    assert h.facts["runs"] == "compiled"
    try:
        run = cw.Run("company-2026/ops-meeting-request", seed=1)
        run.reset(pixels=False, scene=True)
        obs = run.observe(pixels=False, scene=True)
        action = h.decide(
            obs,
            {"primitive": {"ops": [{"op": "activate", "target": {"by": "label", "label": "Files"}}]}, "step": 0},
        )
        assert isinstance(action, dict)
        assert action.get("family") == "pointer.v1" and action.get("op") == "click"
        run.step(action)
        assert run._steps == 1
    finally:
        h.close()
