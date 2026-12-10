"""Deterministic multi-agent world compilation, clock, metrics, and fork comparison.

All randomness derives from SHA-256 keyed streams over ``(seed, label, index)`` so every
platform and language binding compiles identical populations, follow graphs, activation
schedules, and metric summaries.
"""
from __future__ import annotations

import copy
import datetime
import hashlib
import itertools
import json
import math
import re
from typing import Any


# ---------------------------------------------------------------------------
# Deterministic streams (compatible with Rust/TS SHA-256 streams)
# ---------------------------------------------------------------------------

def u64(seed: int, stream: str, index: int = 0) -> int:
    h = hashlib.sha256(f"{seed}:{stream}:{index}".encode("utf-8")).digest()
    return int.from_bytes(h[:8], "little", signed=False)


def uniform(seed: int, stream: str, index: int = 0) -> float:
    return (u64(seed, stream, index) >> 11) / float(1 << 53)


def deterministic_shuffle(items: list[Any], seed: int, stream: str) -> list[Any]:
    out = list(items)
    for i in range(len(out) - 1, 0, -1):
        j = u64(seed, stream, i) % (i + 1)
        out[i], out[j] = out[j], out[i]
    return out


# ---------------------------------------------------------------------------
# Duration & propensity parsing
# ---------------------------------------------------------------------------

_DUR_RE = re.compile(r"^\s*(\d+(?:\.\d+)?)\s*(us|ms|s|m|h|d)?\s*$", re.I)
_UNITS_US = {
    None: 1,
    "us": 1,
    "ms": 1_000,
    "s": 1_000_000,
    "m": 60_000_000,
    "h": 3_600_000_000,
    "d": 86_400_000_000,
}


def duration_ticks(value: int | float | str) -> int:
    """Convert a duration string (``'30s'``, ``'2m'``, ``'1h'``, ``'1d'``) or int to ticks (us)."""
    if isinstance(value, (int, float)):
        return int(value)
    m = _DUR_RE.match(str(value))
    if not m:
        raise ValueError(f"Invalid duration {value!r}")
    num = float(m.group(1))
    unit = m.group(2).lower() if m.group(2) else None
    return int(round(num * _UNITS_US[unit]))


def propensity(expr: float | int | str | dict[str, Any], hour: int) -> float:
    """Evaluate an activation propensity expression at ``hour`` (0..23)."""
    if isinstance(expr, (int, float)):
        return float(expr)
    if isinstance(expr, dict):
        return propensity(expr.get("propensity", 1.0), hour)
    s = str(expr).strip()
    m = re.match(r"^hours\((.*)\)$", s)
    if not m:
        return float(s)
    default_val = 0.0
    for part in m.group(1).split(","):
        part = part.strip()
        if not part or ":" not in part:
            continue
        lhs, rhs = part.split(":", 1)
        lhs = lhs.strip()
        val = float(rhs.strip())
        if lhs == "else":
            default_val = val
        elif "-" in lhs:
            lo, hi = (int(x.strip()) for x in lhs.split("-", 1))
            if (lo <= hi and lo <= hour <= hi) or (lo > hi and (hour >= lo or hour <= hi)):
                return val
        else:
            if int(lhs) == hour:
                return val
    return default_val


# ---------------------------------------------------------------------------
# Procedural population, graph, and world-run compiler
# ---------------------------------------------------------------------------

def merge_patch(target: Any, patch: Any) -> Any:
    """RFC 7386 JSON Merge Patch."""
    if not isinstance(patch, dict):
        return copy.deepcopy(patch)
    base = copy.deepcopy(target) if isinstance(target, dict) else {}
    for k, v in patch.items():
        if v is None:
            base.pop(k, None)
        else:
            base[k] = merge_patch(base.get(k), v)
    return base


def _sample_value(rule: Any, seed: int, stream: str, idx: int, drawn: dict[str, Any]) -> Any:
    if not isinstance(rule, dict):
        return rule
    if "choice" in rule:
        choices = list(rule["choice"])
        weights = rule.get("weights")
        if weights:
            expanded: list[Any] = []
            for c, w in zip(choices, weights):
                expanded.extend([c] * int(w))
            choices = expanded
        return choices[u64(seed, stream, idx) % len(choices)]
    if "choose" in rule and "from" in rule:
        k = int(rule["choose"])
        combos = list(itertools.combinations(rule["from"], k))
        return list(combos[u64(seed, stream, idx) % len(combos)])
    if "dist" in rule:
        dist = rule["dist"]
        if dist == "uniform":
            lo, hi = int(rule["min"]), int(rule["max"])
            return lo + (u64(seed, stream, idx) % (hi - lo + 1))
        if dist == "normal":
            mean = float(rule["mean"])
            sd = float(rule["sd"])
            # Irwin-Hall approximation (sum of 4 uniform draws, deterministic)
            z = sum(uniform(seed, f"{stream}:ih", idx * 4 + j) for j in range(4)) - 2.0
            val = mean + z * sd * math.sqrt(3.0)
            if "min" in rule:
                val = max(float(rule["min"]), val)
            if "max" in rule:
                val = min(float(rule["max"]), val)
            return int(round(val)) if sd >= 5 else round(val, 2)
    if "format" in rule:
        return str(rule["format"]).format(**drawn)
    return copy.deepcopy(rule)


def _fill_templates(obj: Any, ctx: dict[str, Any]) -> Any:
    if isinstance(obj, str):
        try:
            return obj.format(**ctx)
        except Exception:
            return obj
    if isinstance(obj, list):
        return [_fill_templates(x, ctx) for x in obj]
    if isinstance(obj, dict):
        return {k: _fill_templates(v, ctx) for k, v in obj.items()}
    return obj


def _slug(text: str) -> str:
    return re.sub(r"[^a-z0-9_]+", "_", text.lower()).strip("_")


def generate_edges(
    generator: str,
    nodes: list[str],
    seed: int,
    stream: str,
    *,
    k: int = 4,
    p: float = 0.15,
    m: int = 2,
    reciprocal: bool = False,
    from_nodes: list[str] | None = None,
    to_nodes: list[str] | None = None,
) -> list[tuple[str, str]]:
    edges: set[tuple[str, str]] = set()
    if generator == "complete":
        for a in nodes:
            for b in nodes:
                if a != b:
                    edges.add((a, b))
    elif generator == "bernoulli":
        srcs = from_nodes if from_nodes is not None else nodes
        dsts = to_nodes if to_nodes is not None else nodes
        idx = 0
        for a in srcs:
            for b in dsts:
                if a == b:
                    continue
                if uniform(seed, stream, idx) < p:
                    edges.add((a, b))
                    if reciprocal:
                        edges.add((b, a))
                idx += 1
    elif generator == "watts_strogatz":
        n = len(nodes)
        if n > 1:
            half = max(1, min(k // 2, (n - 1) // 2))
            ring: list[tuple[int, int]] = []
            for i in range(n):
                for d in range(1, half + 1):
                    ring.append((i, (i + d) % n))
            for idx, (i, j) in enumerate(ring):
                target = j
                if uniform(seed, f"{stream}:rewire", idx) < p:
                    target = u64(seed, f"{stream}:target", idx) % n
                    if target == i:
                        target = (i + 1) % n
                edges.add((nodes[i], nodes[target]))
                edges.add((nodes[target], nodes[i]))
    elif generator == "barabasi_albert":
        n = len(nodes)
        m0 = min(max(1, m), n)
        degrees = [0] * n
        for i in range(m0):
            for j in range(i + 1, m0):
                edges.add((nodes[i], nodes[j]))
                edges.add((nodes[j], nodes[i]))
                degrees[i] += 1
                degrees[j] += 1
        step = 0
        for i in range(m0, n):
            chosen: set[int] = set()
            total = sum(degrees[:i]) or 1
            while len(chosen) < min(m, i):
                r = uniform(seed, f"{stream}:ba", step) * total
                step += 1
                acc = 0.0
                for cand in range(i):
                    acc += degrees[cand] if degrees[cand] > 0 else 1
                    if acc >= r and cand not in chosen:
                        chosen.add(cand)
                        break
                else:
                    for cand in range(i):
                        if cand not in chosen:
                            chosen.add(cand)
                            break
            for j in chosen:
                edges.add((nodes[i], nodes[j]))
                if reciprocal:
                    edges.add((nodes[j], nodes[i]))
                degrees[i] += 1
                degrees[j] += 1
    return sorted(edges)


_OS_PROFILES: dict[str, dict[str, Any]] = {
    "ios": {"id": "virtual-ios-18", "name": "iOS 18", "family": "ios", "home": "/var/mobile", "case_sensitive": True, "shell": "posix"},
    "android": {"id": "virtual-android-15", "name": "Android 15", "family": "android", "home": "/data/user/{user}", "case_sensitive": True, "shell": "posix"},
    "macos": {"id": "virtual-macos-golden-gate", "name": "macOS", "family": "macos", "home": "/Users/{user}", "case_sensitive": False, "shell": "posix"},
    "windows": {"id": "virtual-windows-11", "name": "Windows 11", "family": "windows", "home": "C:/Users/{user}", "case_sensitive": False, "shell": "powershell"},
    "ubuntu": {"id": "virtual-ubuntu-24", "name": "Ubuntu 24", "family": "linux", "home": "/home/{user}", "case_sensitive": True, "shell": "posix"},
}
_PROFILE_ALIASES: dict[str, str] = {
    "virtual-ios-18": "ios", "iphone": "ios", "virtual-android-15": "android", "virtual-android-12": "android",
    "mac": "macos", "virtual-macos-golden-gate": "macos", "virtual-windows-11": "windows",
    "linux": "ubuntu", "virtual-ubuntu-24": "ubuntu",
}


def compile_world_run(
    spec: dict[str, Any],
    base_definition: dict[str, Any],
    *,
    seed: int | None = None,
) -> tuple[dict[str, Any], dict[str, Any]]:
    """Compile a multi-agent run spec onto ``base_definition``.

    Returns ``(compiled_world_definition, compiled_run_plan)``.
    """
    defn = copy.deepcopy(base_definition)
    run_seed = int(seed if seed is not None else spec.get("seed", 1))
    run_id = str(spec.get("id", "run"))
    defn["id"] = f"{defn.get('id', 'world')}+{run_id}"

    # Ensure computer/network arrays exist
    computers: list[dict[str, Any]] = defn.setdefault("computers", [])
    existing_ids = {c["id"] for c in computers}
    net = defn.setdefault("network", {})
    nodes: list[dict[str, Any]] = net.setdefault("nodes", [])
    links: list[dict[str, Any]] = net.setdefault("links", [])
    existing_nodes = {n["id"] for n in nodes}
    hub = (spec.get("network") or {}).get("hub")
    if not hub:
        hub = next((n["id"] for n in nodes if n.get("kind") in ("router", "switch", "hub")), None)
        if not hub and nodes:
            hub = nodes[0]["id"]

    # Map org/unit descriptions for persona enrichment
    org_lines: dict[str, list[str]] = {}
    for org in spec.get("orgs") or []:
        org_name = org.get("name", org.get("id", ""))
        units = {u["id"]: u.get("name", u["id"]) for u in org.get("units") or []}
        for person_id, mgr in (org.get("reports_to") or {}).items():
            org_lines.setdefault(person_id, []).append(f"You report to {mgr}.")
        for u in org.get("units") or []:
            if u.get("lead"):
                org_lines.setdefault(u["lead"], []).append(
                    f"You lead {u.get('name', u['id'])} at {org_name}."
                )

    actors: list[dict[str, Any]] = []
    groups: dict[str, list[str]] = {"everyone": [], "people": []}

    def register_actor(entry: dict[str, Any], group_key: str) -> None:
        aid = entry["id"]
        actors.append(entry)
        groups["everyone"].append(aid)
        groups.setdefault(group_key, []).append(aid)
        groups[f"people.{aid}"] = [aid]

        # Ensure devices exist in world definition
        profiles_list: list[dict[str, Any]] = defn.setdefault("profiles", [])
        profile_ids = {p["id"] for p in profiles_list}
        for dev in entry.get("devices") or []:
            mid = dev["machine"]
            if mid not in existing_ids and not dev.get("existing"):
                raw_prof = str(dev.get("profile", "ubuntu"))
                prof_key = _PROFILE_ALIASES.get(raw_prof, raw_prof)
                prof_def = _OS_PROFILES.get(prof_key, _OS_PROFILES["ubuntu"])
                profile_id = prof_def["id"]
                if profile_id not in profile_ids:
                    profiles_list.append(copy.deepcopy(prof_def))
                    profile_ids.add(profile_id)
                user = dev.get("user", _slug(aid) or "user")
                apps = list(dev.get("apps") or ["browser"])
                octet = 20 + len(computers)
                addr = f"10.0.{octet // 250}.{1 + (octet % 250)}"
                comp: dict[str, Any] = {
                    "id": mid,
                    "profile": profile_id,
                    "address": addr,
                    "user": user,
                    "initial_files": dev.get("files") or {},
                    "installed_apps": apps,
                    "packages": [],
                }
                computers.append(comp)
                existing_ids.add(mid)
                if mid not in existing_nodes:
                    nodes.append({"id": mid, "address": addr, "zone": "local"})
                    existing_nodes.add(mid)
                    if hub and hub != mid:
                        links.append({
                            "from": mid,
                            "to": hub,
                            "bidirectional": True,
                            "latency_us": 5000,
                            "loss_per_million": 0,
                        })

    # 1. Named people
    for p in spec.get("people") or []:
        entry = copy.deepcopy(p)
        if not entry.get("devices") and entry.get("device"):
            dev = copy.deepcopy(entry.pop("device"))
            dev.setdefault("machine", f"{entry['id']}-device")
            entry["devices"] = [dev]
        for dev in entry.get("devices") or []:
            dev.setdefault("machine", f"{entry['id']}-device")
        if entry["id"] in org_lines:
            entry.setdefault("persona", {})
            extra = " ".join(org_lines[entry["id"]])
            entry["persona"]["org_context"] = extra
        register_actor(entry, "people")

    # 2. Sampled populations
    for pop in spec.get("populations") or []:
        pop_id = pop["id"]
        count = int(pop["count"])
        id_fmt = pop.get("id_format", f"{pop_id}-{{index}}")
        groups.setdefault(f"populations.{pop_id}", [])
        for i in range(count):
            drawn: dict[str, Any] = {"index": i}
            for k, rule in (pop.get("sample") or {}).items():
                drawn[k] = _sample_value(rule, run_seed, f"population/{pop_id}/{k}", i, drawn)
            name = str(drawn.get("name", f"{pop_id}_{i}"))
            drawn.setdefault("handle", f"{_slug(name)}_{i}")
            actor_id = id_fmt.format(**drawn)
            drawn["id"] = actor_id
            persona = _fill_templates(pop.get("persona") or {}, drawn)
            raw_devs = pop.get("devices") or ([pop["device"]] if pop.get("device") else [])
            devs = []
            for di, rd in enumerate(raw_devs):
                d = _fill_templates(rd, drawn)
                d.setdefault("machine", f"{actor_id}-device" if di == 0 else f"{actor_id}-device-{di}")
                devs.append(d)
            accounts = _fill_templates(pop.get("accounts") or {}, drawn)
            policy = _fill_templates(pop.get("policy") or {"kind": "idle"}, drawn)
            activation = _fill_templates(pop.get("activation") or {"propensity": 1.0}, drawn)
            rules = list(_fill_templates(pop.get("rules") or [], drawn))
            entry = {
                "id": actor_id,
                "population": pop_id,
                "sampled": drawn,
                "persona": persona,
                "devices": devs,
                "accounts": accounts,
                "policy": policy,
                "activation": activation,
                "rules": rules,
            }
            register_actor(entry, f"populations.{pop_id}")

    # 3. Register social accounts + follow graphs + round-0 exogenous posts on services
    svc_by_id = {s["id"]: s for s in defn.setdefault("services", [])}
    actor_handles: dict[str, dict[str, str]] = {}
    for a in actors:
        for site, handle in (a.get("accounts") or {}).items():
            actor_handles.setdefault(site, {})[a["id"]] = handle
            if site in svc_by_id:
                st = svc_by_id[site].setdefault("initial_state", {})
                accts = st.setdefault("accounts", {})
                if handle not in accts:
                    accts[handle] = {
                        "handle": handle,
                        "name": (a.get("persona") or {}).get("name") or a["id"],
                        "bio": (a.get("persona") or {}).get("title") or "",
                        "actor": a["id"],
                    }

    for acct in spec.get("accounts") or []:
        site = acct["site"]
        handle = acct["handle"]
        groups[f"accounts.{handle}"] = [handle]
        if not acct.get("existing") and site in svc_by_id:
            st = svc_by_id[site].setdefault("initial_state", {})
            accts = st.setdefault("accounts", {})
            if handle not in accts:
                accts[handle] = {k: v for k, v in acct.items() if k not in ("site", "existing")}

    def resolve_group(ref: Any, site: str) -> list[str]:
        if ref is None:
            return []
        refs = ref if isinstance(ref, list) else [ref]
        out: list[str] = []
        for r in refs:
            if r in groups:
                for member in groups[r]:
                    out.append(actor_handles.get(site, {}).get(member, member))
            else:
                out.append(actor_handles.get(site, {}).get(str(r), str(r)))
        return out

    for g in spec.get("graphs") or []:
        site = g["service"]
        if site not in svc_by_id:
            continue
        over = resolve_group(g.get("over"), site)
        from_nodes = resolve_group(g.get("from"), site) if g.get("from") is not None else None
        to_nodes = resolve_group(g.get("to"), site) if g.get("to") is not None else None
        edges = generate_edges(
            g["generator"],
            over,
            run_seed,
            f"graph/{g.get('id', site)}",
            k=int(g.get("k", 4)),
            p=float(g.get("p", 0.15)),
            m=int(g.get("m", 2)),
            reciprocal=bool(g.get("reciprocal", False)),
            from_nodes=from_nodes,
            to_nodes=to_nodes,
        )
        st = svc_by_id[site].setdefault("initial_state", {})
        follows = st.setdefault("follows", {})
        for src, dst in edges:
            follows.setdefault(src, [])
            if dst not in follows[src]:
                follows[src].append(dst)

    # Round-0 exogenous events go into initial state; later ones stay scheduled
    scheduled_events: list[dict[str, Any]] = []
    for ev in spec.get("exogenous") or []:
        at = int(ev.get("at", 0))
        if at == 0:
            do = ev.get("do") or {}
            site = do.get("service")
            post = do.get("post")
            if site and post and site in svc_by_id:
                st = svc_by_id[site].setdefault("initial_state", {})
                posts = st.setdefault("posts", {})
                pid = str(post.get("id", f"exo-{len(posts)}"))
                pobj = copy.deepcopy(post)
                pobj.setdefault("author", ev.get("as"))
                posts[pid] = pobj
        else:
            scheduled_events.append(copy.deepcopy(ev))

    clock_raw = spec.get("clock") or {}
    quantum = duration_ticks(clock_raw.get("quantum", "1h"))
    slot = duration_ticks(clock_raw.get("slot", "2m"))
    if "rounds" in clock_raw:
        rounds = int(clock_raw["rounds"])
    elif "horizon" in clock_raw:
        rounds = max(1, duration_ticks(clock_raw["horizon"]) // max(1, quantum))
    else:
        rounds = 1
    start_iso = clock_raw.get("start", "2026-11-05T09:00:00Z")
    try:
        start_dt = datetime.datetime.fromisoformat(start_iso.replace("Z", "+00:00"))
        start_hour = start_dt.hour
    except Exception:
        start_hour = 9

    plan = {
        "id": run_id,
        "seed": run_seed,
        "spec": copy.deepcopy(spec),
        "clock": {
            "start": start_iso,
            "start_hour": start_hour,
            "quantum": quantum,
            "slot": slot,
            "rounds": rounds,
        },
        "actors": actors,
        "groups": groups,
        "actor_handles": actor_handles,
        "events": scheduled_events,
        "checks": copy.deepcopy(spec.get("checks") or []),
        "outcomes": copy.deepcopy(spec.get("outcomes") or {}),
        "interventions": copy.deepcopy(spec.get("interventions") or {}),
        "operation": copy.deepcopy(spec.get("operation") or {}),
    }
    return defn, plan


# ---------------------------------------------------------------------------
# Metric expression evaluator over world.inspect()
# ---------------------------------------------------------------------------

def _resolve_pointer(state: dict[str, Any], path: str) -> Any:
    if path.startswith("/"):
        cur: Any = state
        for seg in path.lstrip("/").split("/"):
            seg = seg.replace("~1", "/").replace("~0", "~")
            if isinstance(cur, dict):
                cur = cur.get(seg)
            elif isinstance(cur, list) and seg.isdigit():
                i = int(seg)
                cur = cur[i] if 0 <= i < len(cur) else None
            else:
                return None
        return cur
    parts = path.split(".")
    svc = parts[0]
    cur = (state.get("services") or {}).get(svc, {}).get("state")
    for p in parts[1:]:
        if isinstance(cur, dict):
            cur = cur.get(p)
        elif isinstance(cur, list) and p.isdigit():
            i = int(p)
            cur = cur[i] if 0 <= i < len(cur) else None
        else:
            return None
    return cur


def _field_val(item: Any, key: Any, field: str) -> Any:
    if field == ".":
        return item
    if field == "@key":
        return key
    cur = item
    for part in field.split("."):
        if isinstance(cur, dict):
            cur = cur.get(part)
        elif isinstance(cur, list) and part.isdigit():
            i = int(part)
            cur = cur[i] if 0 <= i < len(cur) else None
        else:
            return None
    return cur


def _items_of(val: Any) -> list[tuple[Any, Any]]:
    if isinstance(val, dict):
        return list(val.items())
    if isinstance(val, list):
        return list(enumerate(val))
    return []


def _parse_literal(tok: str, groups: dict[str, list[str]], handles: dict[str, dict[str, str]]) -> Any:
    tok = tok.strip()
    if (tok.startswith('"') and tok.endswith('"')) or (tok.startswith("'") and tok.endswith("'")):
        return tok[1:-1]
    if tok.startswith("[") and tok.endswith("]"):
        return json.loads(tok)
    if tok in ("true", "false"):
        return tok == "true"
    if tok == "null":
        return None
    try:
        return int(tok)
    except ValueError:
        try:
            return float(tok)
        except ValueError:
            pass
    if tok in groups:
        vals = set(groups[tok])
        for site_map in handles.values():
            for member in groups[tok]:
                if member in site_map:
                    vals.add(site_map[member])
        return vals
    return tok


def _matches_where(item: Any, key: Any, where: str, groups: dict[str, list[str]], handles: dict[str, dict[str, str]]) -> bool:
    for clause in re.split(r"\s+and\s+", where.strip()):
        m = re.match(r"^(\S+)\s+(=|!=|<=|>=|<|>|contains|in)\s+(.+)$", clause.strip())
        if not m:
            continue
        lhs = _field_val(item, key, m.group(1))
        op = m.group(2)
        rhs = _parse_literal(m.group(3), groups, handles)
        if op == "=":
            ok = lhs == rhs
        elif op == "!=":
            ok = lhs != rhs
        elif op == "<":
            ok = lhs is not None and rhs is not None and lhs < rhs
        elif op == "<=":
            ok = lhs is not None and rhs is not None and lhs <= rhs
        elif op == ">":
            ok = lhs is not None and rhs is not None and lhs > rhs
        elif op == ">=":
            ok = lhs is not None and rhs is not None and lhs >= rhs
        elif op == "contains":
            ok = isinstance(lhs, str) and str(rhs) in lhs
        elif op == "in":
            ok = lhs in rhs if isinstance(rhs, (list, set, tuple, dict)) else False
        else:
            ok = False
        if not ok:
            return False
    return True


def _eval_atom(expr: str, state: dict[str, Any], groups: dict[str, list[str]], handles: dict[str, dict[str, str]]) -> float:
    s = expr.strip()
    try:
        return float(s)
    except ValueError:
        pass
    m = re.match(r"^(count|size|share|sum|min|max|mean|rate)\((.*)\)$", s)
    if not m:
        val = _resolve_pointer(state, s)
        return float(val) if isinstance(val, (int, float)) else 0.0
    fn, inner = m.group(1), m.group(2).strip()
    if fn == "rate":
        a, b = _split_top_level(inner, ",")
        num = evaluate_metric(a, state, groups, handles)
        den = evaluate_metric(b, state, groups, handles)
        return (num / den) if den != 0 else 0.0
    if fn == "size":
        val = _resolve_pointer(state, inner)
        if isinstance(val, dict):
            total = 0
            for v in val.values():
                total += len(v) if isinstance(v, (list, dict, set)) else 1
            return float(total)
        return float(len(val)) if isinstance(val, (list, set)) else 0.0
    if fn in ("sum", "min", "max", "mean"):
        fm = re.match(r"^(\S+)\s+of\s+(.+)$", inner)
        if not fm:
            return 0.0
        field, rest = fm.group(1), fm.group(2)
        src, where = _split_where(rest)
        items = _items_of(_resolve_pointer(state, src))
        vals = [
            float(_field_val(it, k, field))
            for k, it in items
            if (not where or _matches_where(it, k, where, groups, handles))
            and isinstance(_field_val(it, k, field), (int, float))
        ]
        if not vals:
            return 0.0
        if fn == "sum":
            return float(sum(vals))
        if fn == "min":
            return float(min(vals))
        if fn == "max":
            return float(max(vals))
        return float(sum(vals) / len(vals))
    # count / share
    src, where = _split_where(inner)
    val = _resolve_pointer(state, src)
    items = _items_of(val)
    if not where:
        return float(len(items)) if fn == "count" else (1.0 if items else 0.0)
    matched = sum(1 for k, it in items if _matches_where(it, k, where, groups, handles))
    if fn == "count":
        return float(matched)
    return float(matched / len(items)) if items else 0.0


def _split_where(text: str) -> tuple[str, str | None]:
    parts = re.split(r"\s+where\s+", text, maxsplit=1)
    if len(parts) == 2:
        return parts[0].strip(), parts[1].strip()
    return text.strip(), None


def _split_top_level(text: str, sep: str) -> list[str]:
    out: list[str] = []
    depth = 0
    in_str: str | None = None
    buf: list[str] = []
    for ch in text:
        if in_str:
            buf.append(ch)
            if ch == in_str:
                in_str = None
            continue
        if ch in ('"', "'"):
            in_str = ch
            buf.append(ch)
        elif ch == "(":
            depth += 1
            buf.append(ch)
        elif ch == ")":
            depth -= 1
            buf.append(ch)
        elif ch == sep and depth == 0:
            out.append("".join(buf).strip())
            buf = []
        else:
            buf.append(ch)
    if buf:
        out.append("".join(buf).strip())
    return out


def evaluate_metric(
    expr: str,
    inspect_result: dict[str, Any],
    groups: dict[str, list[str]] | None = None,
    handles: dict[str, dict[str, str]] | None = None,
) -> float:
    """Evaluate a metric expression over ``world.inspect()``."""
    state = inspect_result.get("state", inspect_result)
    groups = groups or {}
    handles = handles or {}
    s = expr.strip()
    # Top-level + / -
    for op in ("+", "-"):
        parts = _split_top_level_op(s, op)
        if len(parts) > 1:
            acc = evaluate_metric(parts[0], state, groups, handles)
            for p in parts[1:]:
                v = evaluate_metric(p, state, groups, handles)
                acc = acc + v if op == "+" else acc - v
            return acc
    for op in ("*", "/"):
        parts = _split_top_level_op(s, op)
        if len(parts) > 1:
            acc = evaluate_metric(parts[0], state, groups, handles)
            for p in parts[1:]:
                v = evaluate_metric(p, state, groups, handles)
                acc = (acc * v) if op == "*" else (acc / v if v != 0 else 0.0)
            return acc
    return _eval_atom(s, state, groups, handles)


def _split_top_level_op(text: str, op: str) -> list[str]:
    out: list[str] = []
    depth = 0
    in_str: str | None = None
    buf: list[str] = []
    i = 0
    while i < len(text):
        ch = text[i]
        if in_str:
            buf.append(ch)
            if ch == in_str:
                in_str = None
        elif ch in ('"', "'"):
            in_str = ch
            buf.append(ch)
        elif ch == "(":
            depth += 1
            buf.append(ch)
        elif ch == ")":
            depth -= 1
            buf.append(ch)
        elif (
            depth == 0
            and ch == op
            and i > 0
            and text[i - 1] == " "
            and i + 1 < len(text)
            and text[i + 1] == " "
        ):
            out.append("".join(buf).strip())
            buf = []
        else:
            buf.append(ch)
        i += 1
    if buf:
        out.append("".join(buf).strip())
    return out
