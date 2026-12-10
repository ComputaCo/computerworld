"""ComputerWorld — Deterministic synthetic computer worlds for RL, evals, and multi-agent runs.

Core primitives:
- ``World``: deterministic simulated computers, full desktop app suite, and synthetic internet.
- ``Harness``: decider interface (``OracleHarness``, ``PolicyHarness``, ``ScriptedHarness``,
  ``IdleHarness``, ``CompiledHarness``).
- ``Run``: unified execution of a World (single-agent RL, gold/negative demo generation, or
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
    CompiledHarness,
    Harness,
    IdleHarness,
    OracleHarness,
    PolicyHarness,
    ScriptedHarness,
    coerce_harness,
)
from .run import Run

__all__ = [
    "__version__",
    "engine_version",
    "World",
    "Environment",
    "Snapshot",
    "Harness",
    "OracleHarness",
    "PolicyHarness",
    "ScriptedHarness",
    "IdleHarness",
    "CompiledHarness",
    "coerce_harness",
    "Run",
    "BrowserComputer",
    "cloud",
    "rl",
    "worlds",
    "instantiate",
    "install_package",
]
