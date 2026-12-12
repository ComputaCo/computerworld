# ComputerWorld

Deterministic synthetic computer worlds for RL, agent training, and multi-agent simulation — **all applications, all 36 synthetic-internet services, all 9 template worlds, all 59 tasks & multi-agent runs, and local WebAssembly Browser Computers (`unkernel`), MIT-licensed.**

One Rust engine runs locally in Python, Rust, and WebAssembly (Node + browser), and scales serverlessly on <https://computaco.ai>. Every run is a pure function of `(engine, world, seed, action_sequence, viewport)`: replay it on any platform and get identical bytes.

## Core ontology

Five clean, transport-independent primitives cover single-agent RL, SFT/DPO data generation, Browser VMs, hosted APIs, and multi-agent counterfactuals:

- **`Action` & `Observation`** — one canonical dialect (`{kind: "click" | "type" | "key" | "scroll" | "drag" | "app" | "browser" | "shell" | "fs" | "wait" | "done" | ...}`) with bidirectional normalization across engine actions, agent verbs, compiled operators, and multi-agent gestures.
- **`Computer`** — one abstract base interface (`observe`, `render`, `act`, `snapshot`, `restore`, `close`) implemented uniformly by `SimComputer`, `BrowserComputer` / `BrowserVMComputer`, and `CloudComputer`.
- **`Harness`** — abstract base class + decoupled concrete subclasses (`ScriptedHarness`, `VlmHarness`, `CompiledHarness`, `EnergyHarness`, `PersonaHarness`, `CallableHarness`) backed by a single source of truth ([`packages/harnesses.json`](packages/harnesses.json) / `GET /v1/harnesses`) and injectable `HarnessExecutor` transports (`LocalOperatorExecutor`, `CloudExecutor`). Every harness kind is uniformly clonable and editable (`clone()`, `POST/PUT/PATCH/DELETE /v1/harnesses`). Install `computerworld-harnesses` to run `CompiledHarness` locally with zero cloud calls.
- **`Actor` & `World`** — every participant (`{id, computers, harness, channels, rules}`) interacts with simulated computers (`macos`, `windows`, `ubuntu`, `ios`, `android`), the full desktop application suite (KiCad, FreeCAD, LibreOffice Calc/Excel/Database, Visual Studio Code, Clipchamp/iMovie/Kdenlive, GIMP/Paint/Pinta/Pixelmator, Music, Maps, browser, terminal, mail, calendar, docs, files), and a 36-service synthetic internet.
- **`Run`** — one deterministic execution of a `World`, producing a flat raw action trajectory with grounded reference projection (`project()` / `replay()`), microsecond copy-on-write `snapshot()` / `fork()` (isolating harness state across treatment arms), programmatic verification (`evaluate()`), and matched-fork A/B `compare()`.

## Quickstart (Python)

```sh
pip install computerworld
```

```python
import computerworld as cw
from computerworld import Harness, Run, ScriptedHarness, rl

# 1. Single-agent RL (Gymnasium-compatible, microsecond CoW resets)
env = rl.GymEnv("pro-workstation/cad-l-bracket", seed=42)
obs, info = env.reset(seed=42)
obs, reward, terminated, truncated, info = env.step({"kind": "done"})

# 2. Verified SFT + corrupted negative trajectory generation
run = Run.from_template("pro-workstation/cad-l-bracket", seed=1)
result = run.replay(run.project(mode="gui"))
assert result["reward"] == 1.0

# 3. Decoupled Harness base + subclasses (single source of truth with GET /v1/harnesses)
h = Harness.from_id("compiled-operation-2026-11-19-normal")  # CompiledHarness via local binary wheel
edited_vlm = Harness.from_id("computatrum-1.1-normal").clone(name="strict", config={"system_prompt": "Double-check formulas."})
scripted = ScriptedHarness({"steps": [{"action": {"kind": "key", "key": "Return"}}], "done": "ok"})

# 4. Multi-agent clocked run & matched-fork A/B counterfactual
base = Run.from_template("company-2026/rumor-cascade", seed=7)
arm = base.fork(ops=[{"op": "append_rule", "select": {"population": "residents"}, "text": "Verify before reposting."}])
base.step_round(); arm.step_round()
print(base.compare({"norm-all": arm}))

# 5. Local Browser Computer (real Linux / Windows Wine+Box64 / macOS GNUstep Wasm VM via unkernel)
with cw.BrowserComputer("linux") as vm:
    print(vm.uname, vm.exec("sh", ["-c", "echo $((21*2))"]))
    frame = vm.render()
```

## JavaScript / Node / Browser

```sh
npm install computerworld
```

- Hosted API client (`Client`, `Environment`, `Agent`, `Browser`): `import { Client } from 'computerworld'`
- Canonical `Action` normalizer (`normalizeAction`, `toEngineActions`): `import { normalizeAction } from 'computerworld/action'`
- Abstract `Computer` base + `BrowserVMComputer` / `CloudComputer`: `import { Computer, BrowserVMComputer, CloudComputer } from 'computerworld/computer'`
- Decoupled `Harness` base + subclasses (`Harness`, `ScriptedHarness`, `VlmHarness`, `CompiledHarness`, `EnergyHarness`, `PersonaHarness`, `CallableHarness`): `import { Harness, ScriptedHarness, listHarnesses } from 'computerworld/harnesses'`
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
