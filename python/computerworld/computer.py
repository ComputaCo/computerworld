"""Abstract ``Computer`` base class + concrete runtime implementations.

Every interactive runtime in ComputerWorld — deterministic simulated desktops (``wasm-sim``),
local WebAssembly OS VMs (``browser-vm`` via ``unkernel``), and remote hosted computers
(``CloudComputer``) — implements one uniform ``Computer`` contract:
``observe()``, ``render()``, ``act()``, plus ``snapshot()`` / ``restore()`` when capable.
"""
from __future__ import annotations

from abc import ABC, abstractmethod
from dataclasses import dataclass
from typing import Any

from .action import normalize_action, to_engine_actions


@dataclass(frozen=True)
class ComputerCapabilities:
    can_rewind: bool
    can_fork: bool
    can_snapshot: bool
    can_stream_pixels: bool
    can_read_ux_graph: bool
    label: str


CAPABILITIES: dict[str, ComputerCapabilities] = {
    "wasm-sim": ComputerCapabilities(True, True, True, True, True, "ComputerWorld Sim"),
    "browser-vm": ComputerCapabilities(True, True, True, True, False, "Browser Wasm VM"),
    "container": ComputerCapabilities(True, True, True, True, True, "Cloud Linux Container"),
    "computatrum": ComputerCapabilities(False, False, False, True, True, "Computatrum Desktop"),
    "live-web": ComputerCapabilities(False, False, False, True, True, "Live Web Browser"),
    "device": ComputerCapabilities(False, False, False, True, False, "Real Device"),
}


class Computer(ABC):
    """Abstract base class for every ComputaCo computer runtime."""

    def __init__(self, computer_id: str, runtime: str):
        self.id = computer_id
        self.runtime = runtime
        self.capabilities = CAPABILITIES.get(
            runtime,
            ComputerCapabilities(False, False, False, True, False, runtime),
        )

    @abstractmethod
    def observe(
        self,
        *,
        pixels: bool = True,
        scene: bool = False,
        semantic: bool = False,
        width: int = 1280,
        height: int = 800,
    ) -> dict[str, Any]:
        """Return a canonical Observation dict."""

    @abstractmethod
    def render(self, width: int = 1280, height: int = 800) -> dict[str, Any]:
        """Return a rendered frame dict ``{width, height, format, bytes/rgba}``."""

    @abstractmethod
    def act(self, action: dict[str, Any] | list[dict[str, Any]]) -> dict[str, Any]:
        """Execute one or more canonical (or native) actions on this computer."""

    def snapshot(self) -> Any:
        if not self.capabilities.can_snapshot:
            raise NotImplementedError(f"Computer {self.id!r} ({self.runtime}) does not support snapshotting.")
        raise NotImplementedError

    def restore(self, snapshot: Any) -> None:
        if not self.capabilities.can_rewind:
            raise NotImplementedError(f"Computer {self.id!r} ({self.runtime}) does not support rewind/restore.")
        raise NotImplementedError

    def close(self) -> None:
        pass

    def __enter__(self) -> "Computer":
        return self

    def __exit__(self, *_: Any) -> None:
        self.close()


class SimComputer(Computer):
    """Deterministic local ComputerWorld simulated machine (``wasm-sim``)."""

    def __init__(self, computer_id: str, world: Any, session: Any, *, width: int = 1280, height: int = 800):
        super().__init__(computer_id, "wasm-sim")
        self.world = world
        self.session = session
        self.width = width
        self.height = height

    def observe(
        self,
        *,
        pixels: bool = True,
        scene: bool = False,
        semantic: bool = False,
        width: int | None = None,
        height: int | None = None,
    ) -> dict[str, Any]:
        w, h = width or self.width, height or self.height
        obs: dict[str, Any] = {"computer_id": self.id, "tick": self.world.tick()}
        if pixels:
            obs["frame"] = self.session.render(w, h)
        if scene:
            obs["scene"] = self.session.scene(w, h)
        if semantic:
            obs["semantic"] = self.session.observe()
        return obs

    def render(self, width: int | None = None, height: int | None = None) -> dict[str, Any]:
        return self.session.render(width or self.width, height or self.height)

    def act(self, action: dict[str, Any] | list[dict[str, Any]]) -> dict[str, Any]:
        items = action if isinstance(action, list) else [action]
        scene = None
        engine_actions: list[dict[str, Any]] = []
        for item in items:
            if isinstance(item, dict) and "family" in item:
                act_item = dict(item)
                act_item.setdefault("machine", self.id)
                engine_actions.append(act_item)
                continue
            canon = normalize_action(item)
            if canon.get("target") and scene is None:
                scene = self.session.scene(self.width, self.height)
            for compiled in to_engine_actions(canon, scene):
                payload = dict(compiled.get("payload") or {})
                if compiled.get("family") == "pointer.v1":
                    payload.setdefault("width", self.width)
                    payload.setdefault("height", self.height)
                engine_actions.append({
                    "family": compiled["family"],
                    "op": compiled["op"],
                    "machine": self.id,
                    "payload": payload,
                })
        if not engine_actions:
            return {"ok": True, "outcomes": [], "state_hash": self.world.state_hash()}
        res = self.session.step(engine_actions)
        return {"ok": True, "outcomes": res.get("outcomes", []), "state_hash": self.world.state_hash()}

    def snapshot(self) -> Any:
        return self.world.snapshot()

    def restore(self, snapshot: Any) -> None:
        self.world.restore(snapshot)


class BrowserVMComputer(Computer):
    """Adapter wrapping a ``BrowserComputer`` (or duck-typed Wasm VM handle) behind ``Computer``."""

    def __init__(self, vm: Any, computer_id: str | None = None):
        os_name = getattr(vm, "os", getattr(vm, "os_kind", "linux"))
        super().__init__(computer_id or f"browser-vm-{os_name}", "browser-vm")
        self.vm = vm

    def observe(
        self,
        *,
        pixels: bool = True,
        scene: bool = False,
        semantic: bool = False,
        width: int = 1024,
        height: int = 640,
    ) -> dict[str, Any]:
        obs: dict[str, Any] = {"computer_id": self.id}
        if pixels:
            obs["frame"] = self.render(width, height)
        return obs

    def render(self, width: int = 1024, height: int = 640) -> dict[str, Any]:
        return self.vm.screenshot() or {"width": width, "height": height, "bytes": 0, "rgba": b""}

    def act(self, action: dict[str, Any] | list[dict[str, Any]]) -> dict[str, Any]:
        items = action if isinstance(action, list) else [action]
        outcomes: list[Any] = []
        for item in items:
            a = normalize_action(item)
            if a.get("kind") == "shell" and hasattr(self.vm, "exec"):
                outcomes.append(self.vm.exec("sh", ["-c", str(a.get("command", ""))]))
            elif hasattr(self.vm, "act"):
                outcomes.append(self.vm.act(a))
        return {"ok": True, "outcomes": outcomes}

    def close(self) -> None:
        if hasattr(self.vm, "close"):
            self.vm.close()
        elif hasattr(self.vm, "stop"):
            self.vm.stop()


class CloudComputer(Computer):
    """Remote hosted ComputerWorld machine driven via a ``computerworld_cloud.Agent`` handle."""

    def __init__(self, agent: Any, computer_id: str = "cloud"):
        super().__init__(computer_id, "wasm-sim")
        self.agent = agent

    def observe(
        self,
        *,
        pixels: bool = True,
        scene: bool = False,
        semantic: bool = False,
        width: int = 1280,
        height: int = 800,
    ) -> dict[str, Any]:
        obs: dict[str, Any] = {"computer_id": self.id}
        if pixels:
            obs["frame"] = self.render(width, height)
        if scene:
            obs["scene"] = self.agent.scene(width=width, height=height)
        if semantic:
            obs["semantic"] = self.agent.observe()
        return obs

    def render(self, width: int = 1280, height: int = 800) -> dict[str, Any]:
        return self.agent.render(width=width, height=height)

    def act(self, action: dict[str, Any] | list[dict[str, Any]]) -> dict[str, Any]:
        items = action if isinstance(action, list) else [action]
        engine_actions: list[dict[str, Any]] = []
        for item in items:
            if isinstance(item, dict) and "family" in item:
                engine_actions.append(item)
            else:
                engine_actions.extend(to_engine_actions(normalize_action(item)))
        if not engine_actions:
            return {"ok": True, "outcomes": []}
        return self.agent.step(engine_actions)


__all__ = [
    "ComputerCapabilities",
    "CAPABILITIES",
    "Computer",
    "SimComputer",
    "BrowserVMComputer",
    "CloudComputer",
]
