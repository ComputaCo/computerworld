"""End-to-end tests for the unified local ComputerWorld Python SDK (World + Harness + Run + RL)."""
from __future__ import annotations

import json
import pathlib
import tempfile

import computerworld as cw
from computerworld import (
    DEFAULT_HARNESS,
    Harness,
    Run,
    World,
    get_harness,
    harness_facts,
    list_harnesses,
    parse_harness_id,
    rl,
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


def test_single_canonical_harness_source_of_truth():
    # Old ad-hoc Python-only harness classes must not exist
    for gone in ("IdleHarness", "PolicyHarness", "OracleHarness", "ScriptedHarness", "CompiledHarness"):
        assert not hasattr(cw, gone), f"{gone} should be dissolved"

    catalog = list_harnesses()
    assert len(catalog) == 21
    assert DEFAULT_HARNESS == "computatrum-1.1-normal"
    ids = [h["id"] for h in catalog]
    assert "compiled-operation-2026-11-19-normal" in ids
    assert "psych-energy-2026-11-23-normal" in ids
    assert "tribe-v2-energy-2026-11-23-xhigh" in ids

    parsed = parse_harness_id("compiled-operation-2026-11-19-normal")
    assert parsed == {"family": "compiled-operation", "version": "2026-11-19", "effort": "normal"}
    assert parse_harness_id("scripted-3a77f8e1-5d3a-476f-9588-62494cbfd955") == {
        "family": "scripted",
        "script": "3a77f8e1-5d3a-476f-9588-62494cbfd955",
    }

    entry = get_harness("tribe-v2-energy-2026-11-23-xhigh")
    facts = harness_facts(entry)
    assert facts["runs"] == "remote"
    assert facts["requires"] == ["noncommercial-research", "vetted"]
    assert facts["budget_s"] == 3600

    # Custom callable shims uniformly into Harness
    custom = Harness(lambda obs, ctx: {"done": True})
    assert custom.family == "custom"
    assert custom.decide({}, {}) == {"done": True}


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

    # Attach a scripted policy via canonical Harness to all residents and fork a treatment arm
    for aid in base.actors:
        base.attach_harness(aid, Harness({"kind": "scripted", "repost": 0.4, "like": 0.5}))

    arm = base.fork(ops=[{
        "op": "append_rule",
        "select": {"population": "residents"},
        "text": "Verify before reposting.",
    }])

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
        import pytest

        pytest.skip("computerworld-harnesses binary wheel not installed")

    h = cwh.harness()
    assert isinstance(h, Harness)
    assert h.id == "compiled-operation-2026-11-19-normal"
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
