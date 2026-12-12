"""ComputerWorld — Deterministic synthetic computer worlds for RL, evals, and multi-agent runs.

Core primitives (exact mirror of ``cloud/src/core/`` and ``js/``):
- ``Action`` (``normalize_action``, ``to_engine_actions``, ``resolve_target_point``): one canonical
  action dialect across simulated desktops, browser VMs, operators, and cloud agents.
- ``Computer`` (``SimComputer``, ``BrowserVMComputer``, ``CloudComputer``): one uniform interface
  (``observe``, ``render``, ``act``, ``snapshot``, ``restore``, ``close``) across runtimes.
- ``Harness`` (``ScriptedHarness``, ``VlmHarness``, ``CompiledHarness``, ``EnergyHarness``,
  ``PersonaHarness``, ``CallableHarness``) + decoupled ``HarnessExecutor`` (``LocalOperatorExecutor``,
  ``CloudExecutor``): single source of truth from ``packages/harnesses.json`` / ``GET /v1/harnesses``.
- ``Actor``: unified participant ``{id, computers, harness, channels, rules}``.
- ``World`` & ``Run``: deterministic simulated worlds and unified execution (single-agent RL,
  grounded task projection/replay, clocked multi-agent runs, matched-fork A/B comparisons).
- ``rl``: ``GymEnv``, ``VectorEnv``, and ``generate_dataset``.
- ``BrowserComputer``: local WebAssembly Linux/Windows/macOS VMs via ``unkernel``.
- ``worlds``: discovery & loading of all built-in template worlds and run specs.
"""
from __future__ import annotations

from ._native import (
    Environment,
    Snapshot,
    World,
    __version__,
    engine_version,
    install_package,
    instantiate,
)
from . import action, actor, cloud, computer, rl, worlds
from .action import normalize_action, resolve_target_point, to_engine_actions
from .actor import Actor
from .browser import BrowserComputer
from .computer import (
    CAPABILITIES,
    BrowserVMComputer,
    CloudComputer,
    Computer,
    ComputerCapabilities,
    SimComputer,
)
from .harness import (
    DEFAULT_BUDGET_S,
    DEFAULT_HARNESS,
    LOOP_VERBS,
    CallableHarness,
    CloudExecutor,
    CompiledHarness,
    NeurosymbolicHarness,
    EnergyHarness,
    Harness,
    HarnessExecutor,
    LocalOperatorExecutor,
    PersonaHarness,
    ScriptedHarness,
    VlmHarness,
    get_harness,
    harness_facts,
    harness_from_record,
    list_harnesses,
    parse_harness_id,
    resolve_harness,
)
from .run import Run

__all__ = [
    "__version__",
    "engine_version",
    "World",
    "Environment",
    "Snapshot",
    "action",
    "normalize_action",
    "resolve_target_point",
    "to_engine_actions",
    "computer",
    "Computer",
    "ComputerCapabilities",
    "CAPABILITIES",
    "SimComputer",
    "BrowserVMComputer",
    "CloudComputer",
    "actor",
    "Actor",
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
    "list_harnesses",
    "get_harness",
    "parse_harness_id",
    "harness_facts",
    "harness_from_record",
    "resolve_harness",
    "Run",
    "BrowserComputer",
    "cloud",
    "rl",
    "worlds",
    "instantiate",
    "install_package",
]
