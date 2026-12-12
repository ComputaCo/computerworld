"""Canonical Action & Observation Dialect (Python mirror of ``cloud/src/core/action.ts``).

Eliminates the 4-way translation split between:
1. ComputerWorld engine native (``{family, op, payload}``)
2. ``@computaco/core/agent`` verbs (``{verb, ...}``)
3. ``cw_matcher`` / ``operator`` actions (``{do: "click"|"type_into"|...}``)
4. Multi-agent run gestures (``{gesture, target, text}``)
"""
from __future__ import annotations

from typing import Any


def resolve_target_point(
    target: dict[str, Any] | None, scene: dict[str, Any] | None = None
) -> tuple[float, float] | None:
    """Resolve a target dict (``interaction`` / ``label`` / ``x,y``) against a scene."""
    if not isinstance(target, dict):
        return None
    if isinstance(target.get("x"), (int, float)) and isinstance(target.get("y"), (int, float)):
        return (float(target["x"]), float(target["y"]))
    nodes = scene.get("nodes") if isinstance(scene, dict) else None
    if not isinstance(nodes, list):
        return None
    wanted_inter = target.get("interaction")
    wanted_label = target.get("label")
    for node in nodes:
        if not isinstance(node, dict):
            continue
        if wanted_inter and node.get("interaction") == wanted_inter:
            b = node.get("bounds") or node.get("rect") or {}
            return (
                float(b.get("x", 0.0)) + float(b.get("width", b.get("w", 0.0))) / 2.0,
                float(b.get("y", 0.0)) + float(b.get("height", b.get("h", 0.0))) / 2.0,
            )
        if wanted_label and (
            node.get("label") == wanted_label
            or node.get("name") == wanted_label
            or node.get("text") == wanted_label
        ):
            b = node.get("bounds") or node.get("rect") or {}
            return (
                float(b.get("x", 0.0)) + float(b.get("width", b.get("w", 0.0))) / 2.0,
                float(b.get("y", 0.0)) + float(b.get("height", b.get("h", 0.0))) / 2.0,
            )
    return None


def normalize_action(raw: Any) -> dict[str, Any]:
    """Normalize any dialect action dict into one canonical ``{kind, ...}`` dict."""
    if not isinstance(raw, dict):
        return {"kind": "done"}
    if isinstance(raw.get("kind"), str):
        return dict(raw)
    if raw.get("done") is True:
        out: dict[str, Any] = {"kind": "done"}
        if isinstance(raw.get("summary"), str):
            out["summary"] = raw["summary"]
        return out
    if raw.get("wait") is not None:
        return {"kind": "wait", "ms": int(raw["wait"]) if isinstance(raw["wait"], (int, float)) else 100}

    # Dialect 1: Engine native `{family, op, payload}`
    if isinstance(raw.get("family"), str) and isinstance(raw.get("op"), str):
        fam, op = raw["family"], raw["op"]
        p = raw.get("payload") if isinstance(raw.get("payload"), dict) else {}
        if fam == "pointer.v1" and op in ("click", "double_click"):
            res: dict[str, Any] = {"kind": "click", "x": float(p.get("x", 0.0)), "y": float(p.get("y", 0.0))}
            if op == "double_click":
                res["double"] = True
            return res
        if fam == "pointer.v1" and op == "scroll":
            res = {"kind": "scroll", "dx": float(p.get("dx", 0.0)), "dy": float(p.get("dy", 0.0))}
            if "x" in p and "y" in p:
                res["x"], res["y"] = float(p["x"]), float(p["y"])
            return res
        if fam == "pointer.v1" and op == "drag":
            return {
                "kind": "drag",
                "from": {"x": float(p.get("from_x", 0.0)), "y": float(p.get("from_y", 0.0))},
                "to": {"x": float(p.get("to_x", 0.0)), "y": float(p.get("to_y", 0.0))},
            }
        if fam == "keyboard.v1" and op in ("type", "type_text"):
            return {"kind": "type", "text": str(p.get("text", ""))}
        if fam == "keyboard.v1" and op in ("key", "press_key"):
            return {"kind": "key", "key": str(p.get("key", ""))}
        return {"kind": "raw", "family": fam, "op": op, "payload": dict(p)}

    # Dialect 2: `@computaco/core/agent` `{verb, ...}`
    if isinstance(raw.get("verb"), str):
        v = raw["verb"].lower()
        if v in ("click", "press"):
            res = {"kind": "click"}
            if isinstance(raw.get("x"), (int, float)) and isinstance(raw.get("y"), (int, float)):
                res["x"], res["y"] = float(raw["x"]), float(raw["y"])
            if raw.get("id") or raw.get("target") or raw.get("element"):
                tgt: dict[str, Any] = {}
                if raw.get("id"):
                    tgt["interaction"] = str(raw["id"])
                if isinstance(raw.get("target"), str):
                    tgt["label"] = raw["target"]
                elif isinstance(raw.get("element"), dict) and raw["element"].get("name"):
                    tgt["label"] = str(raw["element"]["name"])
                res["target"] = tgt
            if raw.get("double"):
                res["double"] = True
            return res
        if v in ("type", "set_text"):
            res = {"kind": "type", "text": str(raw.get("text", raw.get("value", "")))}
            if raw.get("id"):
                res["target"] = {"interaction": str(raw["id"])}
            if v == "set_text":
                res["clear"] = True
            return res
        if v == "key":
            return {"kind": "key", "key": str(raw.get("key", raw.get("keys", "")))}
        if v == "scroll":
            return {"kind": "scroll", "dx": float(raw.get("dx", 0.0)), "dy": float(raw.get("dy", 0.0))}
        if v == "wait":
            ms = int(raw["ms"]) if "ms" in raw else int(float(raw.get("seconds", 0.1)) * 1000)
            return {"kind": "wait", "ms": ms, **({"reason": str(raw["reason"])} if raw.get("reason") else {})}
        if v == "done":
            return {"kind": "done", **({"summary": str(raw.get("summary") or raw.get("text"))} if (raw.get("summary") or raw.get("text")) else {})}
        if v == "fail":
            return {"kind": "fail", "reason": str(raw.get("reason") or raw.get("why") or raw.get("text") or "")}
        if v == "ask_user":
            return {"kind": "ask_user", "question": str(raw.get("question", "")), "options": list(raw.get("options") or [])}
        if v == "tell":
            return {"kind": "tell", "to": str(raw.get("to", "")), "text": str(raw.get("text", ""))}
        if v == "switch_computer":
            return {"kind": "switch_computer", "computer": str(raw.get("computer", ""))}

    # Dialect 3: `cw_matcher` / `operator` `{do: ...}`
    if isinstance(raw.get("do"), str):
        do = raw["do"]
        if do == "click":
            return {"kind": "click", "target": {"interaction": str(raw.get("interaction", ""))}}
        if do == "type_into":
            return {"kind": "type", "text": str(raw.get("text", "")), "target": {"interaction": str(raw.get("interaction", ""))}}
        if do == "type":
            return {"kind": "type", "text": str(raw.get("text", ""))}
        if do == "key":
            return {"kind": "key", "key": str(raw.get("key", ""))}
        if do == "swipe":
            return {
                "kind": "drag",
                "from": {"x": float(raw.get("x", 0.0)), "y": float(raw.get("y", 0.0))},
                "to": {"x": float(raw.get("x", 0.0)) + float(raw.get("dx", 0.0)), "y": float(raw.get("y", 0.0)) + float(raw.get("dy", 0.0))},
                **({"target": {"interaction": str(raw["interaction"])}} if raw.get("interaction") else {}),
            }

    # Dialect 4: Multi-agent gesture `{gesture, target, text}`
    if isinstance(raw.get("gesture"), str):
        g = raw["gesture"]
        t = raw.get("target") if isinstance(raw.get("target"), dict) else None
        if g == "click":
            return {"kind": "click", **({"target": t} if t else {})}
        if g in ("type", "reply"):
            return {"kind": "type", "text": str(raw.get("text", "")), **({"target": t} if t else {})}

    return {"kind": "done"}


def to_engine_actions(
    action: dict[str, Any], scene: dict[str, Any] | None = None
) -> list[dict[str, Any]]:
    """Compile one canonical action (or any legacy dialect) into engine ``{family, op, payload}[]``."""
    a = normalize_action(action)
    kind = a.get("kind")
    if kind == "raw":
        return [{"family": a["family"], "op": a["op"], "payload": dict(a.get("payload") or {})}]
    if kind == "click":
        pt = (
            (float(a["x"]), float(a["y"]))
            if isinstance(a.get("x"), (int, float)) and isinstance(a.get("y"), (int, float))
            else resolve_target_point(a.get("target"), scene)
        )
        if pt is None:
            return []
        return [{"family": "pointer.v1", "op": "double_click" if a.get("double") else "click", "payload": {"x": pt[0], "y": pt[1]}}]
    if kind == "type":
        out: list[dict[str, Any]] = []
        pt = resolve_target_point(a.get("target"), scene)
        if pt is not None:
            out.append({"family": "pointer.v1", "op": "click", "payload": {"x": pt[0], "y": pt[1]}})
        out.append({"family": "keyboard.v1", "op": "type_text", "payload": {"text": str(a.get("text", ""))}})
        return out
    if kind == "key":
        return [{"family": "keyboard.v1", "op": "press_key", "payload": {"key": str(a.get("key", ""))}}]
    if kind == "scroll":
        payload: dict[str, Any] = {"dx": float(a.get("dx", 0.0)), "dy": float(a.get("dy", 0.0))}
        if "x" in a and "y" in a:
            payload["x"], payload["y"] = float(a["x"]), float(a["y"])
        return [{"family": "pointer.v1", "op": "scroll", "payload": payload}]
    if kind == "drag":
        pt_from = resolve_target_point(a.get("target"), scene) if a.get("target") else None
        if pt_from is not None:
            dx = float(a["to"]["x"]) - float(a["from"]["x"])
            dy = float(a["to"]["y"]) - float(a["from"]["y"])
            return [{"family": "pointer.v1", "op": "drag", "payload": {"from_x": pt_from[0], "from_y": pt_from[1], "to_x": pt_from[0] + dx, "to_y": pt_from[1] + dy}}]
        return [{"family": "pointer.v1", "op": "drag", "payload": {"from_x": float(a["from"]["x"]), "from_y": float(a["from"]["y"]), "to_x": float(a["to"]["x"]), "to_y": float(a["to"]["y"])}}]
    if kind == "app":
        return [{"family": "application.v1", "op": str(a.get("op", "open")), "payload": {"app": a["app"]} if a.get("app") else {}}]
    if kind == "browser":
        return [{"family": "browser.v1", "op": str(a.get("op", "navigate")), "payload": {"url": a["url"]} if a.get("url") else {}}]
    if kind == "shell":
        return [{"family": "terminal.v1", "op": "exec", "payload": {"command": str(a.get("command", ""))}}]
    if kind == "fs":
        payload = {"path": str(a.get("path", ""))}
        if a.get("content") is not None:
            payload["content"] = a["content"]
        return [{"family": "filesystem.v1", "op": str(a.get("op", "read")), "payload": payload}]
    return []


__all__ = ["resolve_target_point", "normalize_action", "to_engine_actions"]
