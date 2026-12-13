"""Local Browser Computers: real Linux, Windows (Wine+Box64), and macOS (GNUstep/Ambrosia)
running inside a real WebAssembly Linux 7.x kernel (``unkernel``) on Node 24+ at $0 cloud cost.
"""
from __future__ import annotations

import base64
import json
import os
import pathlib
import shutil
import subprocess
from typing import Any

from .action import normalize_action
from .computer import Computer


def _find_bridge() -> pathlib.Path:
    here = pathlib.Path(__file__).resolve()
    for parent in (here.parent, here.parent.parent, here.parent.parent.parent):
        cand = parent / "browser-computer" / "bridge.mjs"
        if cand.is_file():
            return cand
    raise FileNotFoundError("Could not locate browser-computer/bridge.mjs")


class BrowserComputer(Computer):
    """Drive a local WebAssembly OS VM (``linux``, ``windows``, or ``macos``) from Python."""

    def __init__(
        self,
        os_kind: str = "linux",
        *,
        width: int = 1024,
        height: int = 640,
        memory_mib: int = 1024,
        image_url: str | None = None,
        start_desktop: bool = True,
        stepped: bool = False,
        initial_epoch_ms: int | float | None = None,
        ns_per_insn: int | None = None,
        seed: int | str | None = None,
        node_bin: str | None = None,
        node_path: str | None = None,
    ):
        if os_kind not in ("linux", "windows", "macos"):
            raise ValueError(f"os_kind must be 'linux', 'windows', or 'macos', got {os_kind!r}")
        super().__init__(f"browser-vm-{os_kind}", "browser-vm")
        node = node_bin or shutil.which("node")
        if not node:
            raise RuntimeError("Node 24+ is required to run local BrowserComputer Wasm VMs.")
        bridge = _find_bridge()
        env = dict(os.environ)
        if node_path:
            env["NODE_PATH"] = node_path
        self._proc = subprocess.Popen(
            [node, str(bridge)],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            env=env,
        )
        self._req_id = 0
        self.width = width
        self.height = height
        boot_params: dict[str, Any] = {
            "os": os_kind,
            "width": width,
            "height": height,
            "memoryMiB": memory_mib,
            "imageUrl": image_url,
            "startDesktop": start_desktop,
            "stepped": bool(stepped),
        }
        if initial_epoch_ms is not None:
            boot_params["initialEpochMs"] = initial_epoch_ms
        if ns_per_insn is not None:
            boot_params["nsPerInsn"] = int(ns_per_insn)
        if seed is not None:
            boot_params["seed"] = seed
        self.info = self._call("boot", boot_params)
        self.os = os_kind
        self.uname: str = self.info.get("uname", "")
        self.boot_ms: float = float(self.info.get("boot_ms", 0))
        self.stepped: bool = bool(self.info.get("stepped", stepped))

    def _call(self, method: str, params: dict[str, Any] | None = None) -> dict[str, Any]:
        assert self._proc.stdin is not None and self._proc.stdout is not None
        self._req_id += 1
        req = {"id": self._req_id, "method": method, "params": params or {}}
        self._proc.stdin.write(json.dumps(req) + "\n")
        self._proc.stdin.flush()
        line = self._proc.stdout.readline()
        if not line:
            stderr = self._proc.stderr.read() if self._proc.stderr else ""
            raise RuntimeError(f"BrowserComputer bridge closed unexpectedly: {stderr.strip()}")
        resp = json.loads(line)
        if "error" in resp:
            raise RuntimeError(f"BrowserComputer.{method} failed: {resp['error']}")
        return resp["result"]

    def screenshot(self) -> dict[str, Any] | None:
        res = self._call("screenshot")
        if res.get("shot") is None and "rgba_b64" not in res:
            return None
        return {
            "width": res["width"],
            "height": res["height"],
            "bytes": res["bytes"],
            "rgba": base64.b64decode(res["rgba_b64"]),
        }

    def render(self, width: int = 1024, height: int = 640) -> dict[str, Any]:
        return self.screenshot() or {"width": width, "height": height, "bytes": 0, "rgba": b""}

    def observe(
        self,
        *,
        pixels: bool = True,
        scene: bool = False,
        semantic: bool = False,
        width: int = 1024,
        height: int = 640,
    ) -> dict[str, Any]:
        obs: dict[str, Any] = {"computer_id": self.id, "os": self.os}
        if pixels:
            obs["frame"] = self.render(width, height)
        return obs

    def act(self, action: dict[str, Any] | list[dict[str, Any]]) -> dict[str, Any]:
        items = action if isinstance(action, list) else [action]
        outcomes: list[Any] = []
        for item in items:
            if isinstance(item, dict) and "kind" in item:
                a = normalize_action(item)
                if a.get("kind") == "shell":
                    outcomes.append(self.exec("sh", ["-c", str(a.get("command", ""))]))
                    continue
                outcomes.append(self._call("act", {"action": a}))
            else:
                outcomes.append(self._call("act", {"action": item}))
        return outcomes[0] if len(outcomes) == 1 else {"ok": True, "outcomes": outcomes}

    def exec(self, cmd: str, args: list[str] | None = None) -> dict[str, Any]:
        return self._call("exec", {"cmd": cmd, "args": args or []})

    def step(self, dt_ms: float) -> dict[str, Any]:
        return self._call("step", {"dt_ms": float(dt_ms)})

    def pause(self) -> dict[str, Any]:
        return self._call("pause")

    def resume(self) -> dict[str, Any]:
        return self._call("resume")

    def clock(self) -> dict[str, Any]:
        return self._call("clock")

    def stop(self) -> None:
        if self._proc.poll() is None:
            try:
                self._call("stop")
            except Exception:
                pass
            self._proc.terminate()
            try:
                self._proc.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self._proc.kill()

    def close(self) -> None:
        self.stop()

    def __enter__(self) -> "BrowserComputer":
        return self

    def __exit__(self, *_: Any) -> None:
        self.stop()
