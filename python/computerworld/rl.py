"""Reinforcement Learning environments and verified SFT/DPO dataset generation."""
from __future__ import annotations

import concurrent.futures
import json
import pathlib
from typing import Any

from .harness import OracleHarness
from .run import Run

try:
    import gymnasium as _gym  # type: ignore[import-not-found]

    _BaseEnv = _gym.Env
except ImportError:
    _BaseEnv = object


class GymEnv(_BaseEnv):  # type: ignore[misc]
    """Gymnasium-compatible RL environment backed by a local deterministic ComputerWorld Run.

    Works out of the box whether or not ``gymnasium`` is installed (subclasses ``gymnasium.Env``
    when available). Every reset uses copy-on-write ``fork()`` in microseconds.
    """

    metadata = {"render_modes": ["rgb_array"]}

    def __init__(
        self,
        template_or_spec: str | pathlib.Path | dict[str, Any],
        *,
        seed: int = 0,
        width: int = 1280,
        height: int = 800,
        max_steps: int = 200,
        pixels: bool = True,
        scene: bool = False,
        gui_only: bool = True,
        render_mode: str = "rgb_array",
    ):
        self.render_mode = render_mode
        self.width = width
        self.height = height
        self.pixels = pixels
        self.scene = scene
        self.gui_only = gui_only
        self.run = Run(
            template_or_spec,
            seed=seed,
            width=width,
            height=height,
            max_steps=max_steps,
        )
        self._last_obs: dict[str, Any] | None = None

    def reset(
        self,
        *,
        seed: int | None = None,
        options: dict[str, Any] | None = None,
    ) -> tuple[dict[str, Any], dict[str, Any]]:
        obs = self.run.reset(seed=seed, pixels=self.pixels, scene=self.scene)
        self._last_obs = obs
        return obs, {"seed": self.run.seed, "state_hash": self.run.state_hash()}

    def step(
        self, action: dict[str, Any]
    ) -> tuple[dict[str, Any], float, bool, bool, dict[str, Any]]:
        obs, reward, done, info = self.run.step(
            action, pixels=self.pixels, scene=self.scene, gui_only=self.gui_only
        )
        self._last_obs = obs
        terminated = bool(action.get("done"))
        truncated = bool(done and not terminated)
        return obs, reward, terminated, truncated, info

    def render(self) -> dict[str, Any]:
        return self.run.observe(pixels=True, scene=False)["frame"]

    def fork(self) -> "GymEnv":
        child = object.__new__(GymEnv)
        child.render_mode = self.render_mode
        child.width = self.width
        child.height = self.height
        child.pixels = self.pixels
        child.scene = self.scene
        child.gui_only = self.gui_only
        child.run = self.run.fork()
        child._last_obs = self._last_obs
        return child

    def oracle_actions(self, *, mode: str = "gui", typing: str = "text", drop_step: int | None = None) -> list[dict[str, Any]]:
        """Generate the grounded raw action sequence for the current seed via ``OracleHarness``."""
        oracle = OracleHarness(
            mode=mode, typing=typing, width=self.width, height=self.height, drop_step=drop_step
        )
        return self.run._project_oracle_actions(oracle)

    def close(self) -> None:
        pass


class VectorEnv:
    """Parallel multi-world RL runner executing N independent ComputerWorld envs across threads.

    Rust releases the Python GIL during ``step()``, ``render()``, ``scene()``, and ``advance()``,
    so independent worlds scale cleanly across CPU cores inside one process.
    """

    def __init__(
        self,
        template_or_spec: str | pathlib.Path | dict[str, Any],
        num_envs: int = 8,
        *,
        base_seed: int = 0,
        width: int = 1280,
        height: int = 800,
        max_steps: int = 200,
        pixels: bool = True,
        scene: bool = False,
        gui_only: bool = True,
        max_workers: int | None = None,
    ):
        self.num_envs = int(num_envs)
        self.envs = [
            GymEnv(
                template_or_spec,
                seed=base_seed + i,
                width=width,
                height=height,
                max_steps=max_steps,
                pixels=pixels,
                scene=scene,
                gui_only=gui_only,
            )
            for i in range(self.num_envs)
        ]
        self._pool = concurrent.futures.ThreadPoolExecutor(max_workers=max_workers or self.num_envs)

    def reset(self, seeds: list[int] | None = None) -> tuple[list[dict[str, Any]], list[dict[str, Any]]]:
        seed_list = seeds if seeds is not None else [e.run.seed for e in self.envs]
        results = list(
            self._pool.map(lambda pair: pair[0].reset(seed=pair[1]), zip(self.envs, seed_list))
        )
        return [r[0] for r in results], [r[1] for r in results]

    def step(
        self, actions: list[dict[str, Any]]
    ) -> tuple[list[dict[str, Any]], list[float], list[bool], list[bool], list[dict[str, Any]]]:
        results = list(self._pool.map(lambda pair: pair[0].step(pair[1]), zip(self.envs, actions)))
        return (
            [r[0] for r in results],
            [r[1] for r in results],
            [r[2] for r in results],
            [r[3] for r in results],
            [r[4] for r in results],
        )

    def close(self) -> None:
        self._pool.shutdown(wait=True)

    def __enter__(self) -> "VectorEnv":
        return self

    def __exit__(self, *_: Any) -> None:
        self.close()


def generate_dataset(
    template_or_spec: str | pathlib.Path | dict[str, Any],
    seeds: list[int] | range,
    *,
    output_dir: str | pathlib.Path | None = None,
    mode: str = "gui",
    typing: str = "text",
    width: int = 1280,
    height: int = 800,
    corruptions_per_seed: int = 1,
) -> list[dict[str, Any]]:
    """Generate verified SFT demonstrations and verified-failing negative episodes locally."""
    episodes: list[dict[str, Any]] = []
    for seed in seeds:
        # 1. Verified positive episode
        oracle = OracleHarness(mode=mode, typing=typing, width=width, height=height)
        run = Run(template_or_spec, seed=int(seed), width=width, height=height)
        run.attach_harness(run.actors[0], oracle)
        res = run.run_to_end(pixels=False)
        episodes.append({
            "seed": int(seed),
            "corrupted": False,
            "instruction": run.instruction,
            "mode": mode,
            "steps": res["steps"],
            "reward": res["reward"],
            "passed": bool(res["evaluation"].get("passed")),
            "state_hash": res["state_hash"],
            "trajectory": run.trajectory(),
        })
        # 2. Corrupted negative episodes
        for c_idx in range(int(corruptions_per_seed)):
            bad_oracle = OracleHarness(
                mode=mode, typing=typing, width=width, height=height, drop_step=c_idx
            )
            bad_run = Run(template_or_spec, seed=int(seed), width=width, height=height)
            bad_run.attach_harness(bad_run.actors[0], bad_oracle)
            bad_res = bad_run.run_to_end(pixels=False)
            episodes.append({
                "seed": int(seed),
                "corrupted": True,
                "drop_step": c_idx,
                "instruction": bad_run.instruction,
                "mode": mode,
                "steps": bad_res["steps"],
                "reward": bad_res["reward"],
                "passed": bool(bad_res["evaluation"].get("passed")),
                "state_hash": bad_res["state_hash"],
                "trajectory": bad_run.trajectory(),
            })

    if output_dir is not None:
        out = pathlib.Path(output_dir)
        out.mkdir(parents=True, exist_ok=True)
        with (out / "episodes.jsonl").open("w", encoding="utf-8") as f:
            for ep in episodes:
                f.write(json.dumps(ep) + "\n")
    return episodes
