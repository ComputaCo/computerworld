# ComputerWorld

Deterministic synthetic computer worlds for RL, agent training, and multi-agent simulation — **all applications, all 36 synthetic-internet services, all 9 template worlds, all 59 tasks & multi-agent runs, and local WebAssembly Browser Computers (`unkernel`), MIT-licensed.**

One Rust engine runs locally in Python, Rust, and WebAssembly (Node + browser), and scales serverlessly on <https://computaco.ai>. Every run is a pure function of `(engine, world, seed, action_sequence, viewport)`: replay it on any platform and get identical bytes.

## Core ontology

Three primitives cover single-agent RL, SFT/DPO data generation, and multi-agent counterfactuals:

- **`World`** — simulated computers (`macos`, `windows`, `ubuntu`, `ios`, `android`), the full desktop application suite (KiCad, FreeCAD, LibreOffice Calc/Excel/Database, Visual Studio Code, Clipchamp/iMovie/Kdenlive, GIMP/Paint/Pinta/Pixelmator, Music, Maps, browser, terminal, mail, calendar, docs, files), and a 36-service synthetic internet (Slack, Discord, GitHub, bank, finance rails, shop, social, gov, press, media, search, wiki, mail).
- **`Harness`** — single canonical decider shim around [`packages/harnesses.json`](packages/harnesses.json) / `GET /v1/harnesses`: pass any canonical harness id (`"computatrum-1.1-normal"`, `"compiled-operation-2026-11-19-normal"`, `"psych-energy-2026-11-23-normal"`, `"scripted-<uuid>"`, …) or any Python callable `fn(obs, ctx) -> action` (PyTorch, vLLM, RL policy). Install `computerworld-harnesses` to run `compiled-operation-*` locally with zero cloud calls.
- **`Run`** — one deterministic execution of a `World`, producing a flat raw action trajectory with grounded reference projection (`project()` / `replay()`), microsecond copy-on-write `snapshot()` / `fork()`, programmatic verification (`evaluate()`), and matched-fork A/B `compare()`.

## Quickstart (Python)

```sh
pip install computerworld
```

```python
import computerworld as cw
from computerworld import Harness, Run, rl

# 1. Single-agent RL (Gymnasium-compatible, microsecond CoW resets)
env = rl.GymEnv("pro-workstation/cad-l-bracket", seed=42)
obs, info = env.reset(seed=42)
obs, reward, terminated, truncated, info = env.step({"done": True})

# 2. Verified SFT + corrupted negative trajectory generation
run = Run.from_template("pro-workstation/cad-l-bracket", seed=1)
result = run.replay(run.project(mode="gui"))
assert result["reward"] == 1.0

# 3. Canonical Harness shim (same ids as GET /v1/harnesses, or any Python callable)
h = Harness("compiled-operation-2026-11-19-normal")  # runs locally via computerworld-harnesses binary wheel

# 4. Multi-agent clocked run & matched-fork A/B counterfactual
base = Run.from_template("company-2026/rumor-cascade", seed=7)
arm = base.fork(ops=[{"op": "append_rule", "select": {"population": "residents"}, "text": "Verify before reposting."}])
base.step_round(); arm.step_round()
print(base.compare({"norm-all": arm}))

# 5. Local Browser Computer (real Linux / Windows Wine+Box64 / macOS GNUstep Wasm VM via unkernel)
with cw.BrowserComputer("linux") as vm:
    print(vm.uname, vm.exec("sh", ["-c", "echo $((21*2))"]))
    frame = vm.screenshot()
```

## JavaScript / Node / Browser

```sh
npm install computerworld
```

- Hosted API client (`Client`, `Environment`, `Agent`, `Browser`): `import { Client } from 'computerworld'`
- Canonical harness catalog & facts (`listHarnesses`, `getHarness`, `parseHarnessId`, `harnessFacts`): `import { listHarnesses } from 'computerworld/harnesses'`
- Local Browser Computers (`linux`, `windows`, `macos` on `unkernel`): `import { createBrowserComputer } from 'computerworld/browser-computer'`
- Local Wasm engine: build with `bash scripts/build-wasm.sh`

## Built-in template worlds (`worlds/`)

- `agent-desktop` — single workstation (legal & accounting tasks)
- `pro-workstation` — Ubuntu workstation with FreeCAD, KiCad, Calc, SQLite, VS Code, GIMP, Kdenlive, Music, Maps (19 CAD/EDA/SPICE/media/office tasks)
- `company-2026` — 5 computers across 3 OS families + 17 services (14 SWE/gov/ops/marketing tasks + `rumor-cascade`)
- `robotics-co` — 9 computers across Halyard Robotics, contract manufacturer, and customer (18 CAD/EDA/firmware/Alibaba/finance/sales tasks + `rover-launch`, `alibaba-trade`)
- `lantern-media` — 5 computers across a media newsroom (3 podcast/newsroom/video tasks)
- `oss-web`, `internet`, `browser`, `unrelated-lab`

## License

MIT License ([LICENSE](LICENSE)). Third-party font and asset attributions are in [ATTRIBUTION.md](ATTRIBUTION.md).
