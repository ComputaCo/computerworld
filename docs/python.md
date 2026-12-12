# Python SDK

`computerworld` ships a native Rust/PyO3 extension (abi3 CPython 3.9+) containing the complete ComputerWorld engine — all 5 OS desktop profiles, all desktop applications (KiCad, FreeCAD, LibreOffice Calc/Excel/Database, Visual Studio Code, Clipchamp/iMovie/Kdenlive, GIMP/Paint/Pinta/Pixelmator, Music, Maps, browser, terminal, mail, docs, calendar, files), all 36 synthetic-internet services, all 9 template worlds, all 59 built-in tasks & multi-agent runs, Gymnasium-compatible RL environments (`GymEnv`, `VectorEnv`), and local WebAssembly Browser Computers (`BrowserComputer`).

No Docker, Chromium, or remote server is required.

## Install

```sh
pip install computerworld
# Optional RL extras (gymnasium, numpy, pillow):
pip install "computerworld[rl]"
# Optional compiled closed-source harnesses (binary-only wheel, runs locally):
pip install computerworld-harnesses
```

Or build from source:

```sh
git clone https://github.com/ComputaCo/computerworld.git
cd computerworld
pip install maturin && maturin develop --release
```

## Quickstart

```python
import computerworld as cw
from computerworld import Harness, Run, rl

# 1. Single-agent RL (Gymnasium-compatible)
env = rl.GymEnv("pro-workstation/cad-l-bracket", seed=42)
obs, info = env.reset(seed=42)
obs, reward, terminated, truncated, info = env.step({"done": True})

# 2. Verified gold SFT demonstrations & corrupted negatives
run = Run.from_template("pro-workstation/cad-l-bracket", seed=1)
res = run.replay(run.project(mode="gui"))
assert res["reward"] == 1.0

# 3. Decoupled Harness base + subclasses (exact same definitions as GET /v1/harnesses)
print([h["id"] for h in cw.list_harnesses()])
h = Harness.from_id("compiled-operation-2026-11-19-normal")

# 4. Multi-agent clocked run & matched-fork counterfactual
base = Run.from_template("company-2026/rumor-cascade", seed=7)
arm = base.fork(ops=[{"op": "append_rule", "select": {"population": "residents"}, "text": "Verify before reposting."}])
base.step_round(); arm.step_round()
print(base.compare({"norm-all": arm}))
```

## Threading & parallel RL

A `World` and every `Environment` minted from it share one Rust lock, and heavy calls (`step`, `render`, `scene`, `advance`) release the Python GIL. For parallel RL rollouts, use `rl.VectorEnv` or give each worker thread/process its own `World` / `Run.fork()`.
