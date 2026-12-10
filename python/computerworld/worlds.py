"""Built-in template worlds, tasks, and multi-agent run specs."""
from __future__ import annotations

import json
import os
import pathlib
from typing import Any


def _candidate_roots() -> list[pathlib.Path]:
    roots: list[pathlib.Path] = []
    env_dir = os.environ.get("COMPUTERWORLD_WORLDS_DIR")
    if env_dir:
        roots.append(pathlib.Path(env_dir))
    here = pathlib.Path(__file__).resolve()
    # Installed wheel (data/worlds beside package or repo root)
    for parent in (here.parent, here.parent.parent, here.parent.parent.parent):
        cand = parent / "worlds"
        if cand.is_dir():
            roots.append(cand)
    return roots


def worlds_dir() -> pathlib.Path:
    for root in _candidate_roots():
        if root.is_dir():
            return root
    raise FileNotFoundError(
        "Could not locate ComputerWorld template worlds directory. "
        "Set COMPUTERWORLD_WORLDS_DIR or install the computerworld package."
    )


def list_worlds() -> list[str]:
    """Return sorted names of all built-in template worlds."""
    root = worlds_dir()
    return sorted(
        p.name
        for p in root.iterdir()
        if p.is_dir() and (p / "world.json").is_file()
    )


def world_path(name: str) -> pathlib.Path:
    p = worlds_dir() / name / "world.json"
    if not p.is_file():
        raise FileNotFoundError(f"Unknown template world {name!r}; available: {list_worlds()}")
    return p


def load_world(name: str) -> dict[str, Any]:
    """Load a built-in template world definition JSON dict."""
    return json.loads(world_path(name).read_text(encoding="utf-8"))


def list_runs(world: str | None = None) -> list[str]:
    """List all built-in run specs as '<world>/<id>' (both task specs and multi-agent runs)."""
    root = worlds_dir()
    targets = [world] if world is not None else list_worlds()
    out: list[str] = []
    for w in targets:
        wdir = root / w
        for sub in ("runs", "procedures"):
            sdir = wdir / sub
            if sdir.is_dir():
                for f in sorted(sdir.glob("*.json")):
                    out.append(f"{w}/{f.stem}")
    return sorted(set(out))


def load_run_spec(ref: str) -> tuple[str, dict[str, Any], pathlib.Path]:
    """Load a built-in run spec by '<world>/<id>' or filesystem path.

    Returns ``(kind, spec_dict, path)`` where ``kind`` is ``"multi_agent"`` or ``"task"``.
    """
    direct = pathlib.Path(ref)
    if direct.is_file():
        spec = json.loads(direct.read_text(encoding="utf-8"))
        kind = "multi_agent" if ("populations" in spec or "people" in spec or "clock" in spec) else "task"
        return kind, spec, direct

    if "/" not in ref:
        raise ValueError(
            f"Run reference {ref!r} must be '<world>/<id>' or a JSON file path. "
            f"Available: {list_runs()[:10]}..."
        )
    world_name, spec_id = ref.split("/", 1)
    wdir = worlds_dir() / world_name
    for sub, default_kind in (("runs", "multi_agent"), ("procedures", "task")):
        p = wdir / sub / f"{spec_id}.json"
        if p.is_file():
            spec = json.loads(p.read_text(encoding="utf-8"))
            kind = "multi_agent" if ("populations" in spec or "people" in spec or "clock" in spec) else default_kind
            return kind, spec, p
    raise FileNotFoundError(
        f"Unknown run spec {ref!r}; available for {world_name!r}: {list_runs(world_name)}"
    )


def load_builtin_journal(spec_path: pathlib.Path) -> list[tuple[str, str]]:
    """Load the recorded model journal beside a multi-agent run spec, if present."""
    jpath = spec_path.with_suffix(".journal.jsonl")
    if not jpath.is_file():
        return []
    entries: list[tuple[str, str]] = []
    for line in jpath.read_text(encoding="utf-8").splitlines():
        if not line.strip():
            continue
        row = json.loads(line)
        if row.get("type") == "header" or "key" not in row:
            continue
        reply = row["reply"]
        entries.append((str(row["key"]), reply if isinstance(reply, str) else json.dumps(reply)))
    return entries
