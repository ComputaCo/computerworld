"""Unified ``Actor`` primitive — every participant in a World Run is one Actor.

Whether driven externally (``harness=None``), by a hosted VLM, a compiled operator, a scripted
program, an energy/persona model, or a user PyTorch policy, every actor shares one shape:
``{id, computers, harness, channels, rules}``.
"""
from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any

from .computer import Computer
from .harness import Harness


@dataclass
class Actor:
    """One participant attached to one or more ``Computer``s in a World."""

    id: str
    computers: list[Computer] = field(default_factory=list)
    harness: Harness | None = None
    channels: dict[str, Any] = field(default_factory=lambda: {"person": False, "peers": []})
    rules: list[str] = field(default_factory=list)
    metadata: dict[str, Any] = field(default_factory=dict)

    @property
    def primary_computer(self) -> Computer | None:
        return self.computers[0] if self.computers else None


__all__ = ["Actor"]
