"""ComputerWorld — Deterministic synthetic computer worlds for RL, evals, and multi-agent runs.

Core primitives:
- ``World``: deterministic simulated computers, full desktop app suite, and synthetic internet.
- ``Harness``: single canonical decider shim around ``packages/harnesses.json`` / ``GET /v1/harnesses``
  (plus any user Python callable ``fn(obs, ctx) -> action``).
- ``Run``: unified execution of a World (single-agent RL, grounded task projection/replay, or
  clocked multi-agent runs with matched-fork A/B comparisons).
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
from . import cloud, rl, worlds
from .browser import BrowserComputer
from .harness import (
    DEFAULT_HARNESS,
    LOOP_VERBS,
    Harness,
    get_harness,
    harness_facts,
    list_harnesses,
    parse_harness_id,
)
from .run import Run

__all__ = [
    "__version__",
    "engine_version",
    "World",
    "Environment",
    "Snapshot",
    "DEFAULT_HARNESS",
    "LOOP_VERBS",
    "Harness",
    "list_harnesses",
    "get_harness",
    "parse_harness_id",
    "harness_facts",
    "Run",
    "BrowserComputer",
    "cloud",
    "rl",
    "worlds",
    "instantiate",
    "install_package",
]
