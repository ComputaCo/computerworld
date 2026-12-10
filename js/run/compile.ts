// A run spec compiled down to ComputerWorld's own primitives
// (scripts/run/schema.py, compile_spec).
//
// devices -> computers, network nodes and links, desktop_themes, device_presentations
// and desktop_apps added to a copy of the base definition; accounts, follow graphs and
// round-0 posts -> internet_overlays[site].initial_state merge patches; each person ->
// one EnvironmentConfig; populations sampled with the engine's own `instantiate` on a
// pseudo-procedure, seeded exactly as Python seeds it, so the draws are the same.
//
// The result is { definition, plan }: the world definition to boot, and a plan that is
// pure JSON (it is stored) holding everything the runner and the summary need. The
// plan's fields are Python's compiled dict without `definition`, plus `model` (the
// journal's model name) and `procedures` (procedure files resolved at compile time).

import { PyFloat, cmpStr, deepCopy, dumps, get, pyRound, pyStr, sorted, splitWords, title, truthy } from "./py.ts";
import { Stream, u64 } from "./streams.ts";

export class SpecError extends Error {}

export type Instantiate = (procedure: any, seed: string, overrides?: any) => any;

export interface CompileOptions {
  /** The spec's seed when omitted. */
  seed?: number;
  /** The engine's instantiate (computerworld.instantiate); seeds are decimal strings. */
  instantiate: Instantiate;
  /** worlds/internet/world.json: the sites every world joins and their seed state. */
  internet?: any;
  /** Resolves a procedure path (`work[].procedure`, a `procedure` policy's path). */
  loadProcedure?: (ref: string) => any;
  /** What the plan records as the base world (Python: its path under the repo). */
  base?: string;
  /** The journal's model (Python: the first `policy.model` of an llm person, else
   * DEEPSEEK_MODEL, default deepseek-flash). */
  model?: string;
}

export interface Plan {
  id: string;
  seed: number;
  spec: any;
  base: string | null;
  people: any[];
  sessions: Record<string, any>;
  handles: Record<string, string>;
  graphs: Record<string, [string, string][]>;
  injections: any[];
  uncompiled: string[];
  work: any[];
  groups: Record<string, string[]>;
  model: string;
  procedures: Record<string, any>;
  /** The account that chose the people's harnesses, whose access is read again at each turn: set by the Worker that boots the run, never by a spec. */
  harness_by?: string | null;
}

// Device profiles: the OS profile a machine is given and the shell it is drawn with.
const PROFILES: Record<string, [any, string, string]> = {
  ios: [{ id: "virtual-ios-18", name: "iOS 18", family: "ios", home: "/var/mobile", case_sensitive: true, shell: "posix" }, "virtual-ios-18", "phone"],
  android: [{ id: "virtual-android-15", name: "Android 15", family: "android", home: "/data/user/{user}", case_sensitive: true, shell: "posix" }, "virtual-android-15", "phone"],
  macos: [{ id: "virtual-macos-golden-gate", name: "macOS", family: "macos", home: "/Users/{user}", case_sensitive: false, shell: "posix" }, "virtual-macos-golden-gate", "desktop"],
  windows: [{ id: "virtual-windows-11", name: "Windows 11", family: "windows", home: "C:/Users/{user}", case_sensitive: false, shell: "powershell" }, "virtual-windows-11", "desktop"],
  ubuntu: [{ id: "virtual-ubuntu-24", name: "Ubuntu 24", family: "linux", home: "/home/{user}", case_sensitive: true, shell: "posix" }, "virtual-ubuntu-24", "laptop"],
};
const ALIASES: Record<string, string> = {
  "virtual-ios-18": "ios", iphone: "ios", "virtual-android-15": "android", "virtual-android-12": "android",
  mac: "macos", "virtual-macos-golden-gate": "macos", "virtual-windows-11": "windows", linux: "ubuntu",
  "virtual-ubuntu-24": "ubuntu",
};
export const BUILTIN_APPS = new Set([
  "browser", "terminal", "files", "editor", "notes", "calculator", "clock", "photos", "settings", "calendar",
  "mail", "messages", "docs", "contacts", "music", "maps", "weather", "code", "freecad", "kicad", "spreadsheet",
]);
const VIEWPORTS: Record<string, [number, number]> = { phone: [390, 844], desktop: [1280, 800], laptop: [1280, 800] };
const DEFAULT_FAMILIES = ["application.v1", "pointer.v1", "keyboard.v1", "browser.v1"];
const WORK_FAMILIES = ["application.v1", "pointer.v1", "keyboard.v1", "browser.v1", "filesystem.v1", "terminal.v1"];
const QUANTA: Record<string, number> = { s: 1_000_000, m: 60_000_000, h: 3_600_000_000, d: 86_400_000_000 };

/** '90s', '15m', '1h', '2d' (or a bare number of ticks) in world ticks (µs). */
export function duration(text: unknown): number {
  if (typeof text === "number") return Math.trunc(text);
  const match = /^\s*(\d+(?:\.\d+)?)\s*([smhd])\s*$/.exec(String(text));
  if (!match) throw new SpecError(`not a duration: ${JSON.stringify(text)} (expected e.g. 30m, 1h, 2d)`);
  return Math.trunc(Number(match[1]) * QUANTA[match[2]]);
}

export function slug(text: string): string {
  return text.toLowerCase().replace(/[^a-z0-9]+/g, "") || "x";
}

/** '{name}' and '{{name}}' replaced from `values`; unknown names are an error. */
export function fill(template: unknown, values: Record<string, unknown>): unknown {
  if (typeof template !== "string") return template;
  return template.replace(/\{\{\s*([\w.-]+)\s*\}\}|\{([\w.-]+)\}/g, (_, a, b) => {
    const name = a ?? b;
    if (!Object.prototype.hasOwnProperty.call(values, name)) {
      throw new SpecError(`unknown name {${name}} in ${JSON.stringify(template)}`);
    }
    const value = values[name];
    return Array.isArray(value) ? value.map(pyStr).join(", ") : pyStr(value);
  });
}

export function fillDeep(value: unknown, values: Record<string, unknown>): any {
  if (typeof value === "string") return fill(value, values);
  if (Array.isArray(value)) return value.map((v) => fillDeep(v, values));
  if (value && typeof value === "object" && !(value instanceof PyFloat)) {
    const out: Record<string, unknown> = {};
    for (const [k, v] of Object.entries(value)) out[k] = fillDeep(v, values);
    return out;
  }
  return value;
}

function isDict(v: unknown): v is Record<string, any> {
  return v !== null && typeof v === "object" && !Array.isArray(v) && !(v instanceof PyFloat);
}

/** RFC 7396: objects merge key by key, null deletes, anything else replaces. */
export function mergePatch(target: unknown, patch: unknown): any {
  if (!isDict(patch)) return deepCopy(patch);
  const result: Record<string, any> = isDict(target) ? { ...target } : {};
  for (const [key, value] of Object.entries(patch)) {
    if (value === null || value === undefined) delete result[key];
    else result[key] = mergePatch(result[key], value);
  }
  return result;
}

// ---------------------------------------------------------------------------------
// Populations: sampled through instantiate.

function combinations<T>(pool: T[], k: number): T[][] {
  const out: T[][] = [];
  const index = Array.from({ length: k }, (_, i) => i);
  if (k > pool.length) return out;
  for (;;) {
    out.push(index.map((i) => pool[i]));
    let i = k - 1;
    while (i >= 0 && index[i] === i + pool.length - k) i--;
    if (i < 0) return out;
    index[i]++;
    for (let j = i + 1; j < k; j++) index[j] = index[j - 1] + 1;
    if (out.length > 20000) return out;
  }
}

type Decode = [string, (values: Record<string, any>) => unknown];

/** The pseudo-procedure params for a `sample` block, and how to read each value back. */
export function sampleParams(sample: Record<string, any>): [any[], Decode[]] {
  const params: any[] = [];
  const decode: Decode[] = [];
  for (const [name, rule] of Object.entries(sample)) {
    if (!isDict(rule)) {
      decode.push([name, () => rule]);
      continue;
    }
    const dist = get(rule, "dist");
    if ("choose" in rule) {
      const pool = [...rule.from];
      const k = Math.trunc(Number(rule.choose));
      const combos = combinations(pool, k);
      if (!(0 < k && k <= pool.length) || combos.length > 20000) {
        throw new SpecError(`sample ${name}: choose ${k} from ${pool.length} is out of range`);
      }
      params.push({ name, kind: "choice", choices: combos.map((c) => dumps(c)) });
      decode.push([name, (values) => JSON.parse(values[name])]);
    } else if ("choice" in rule || ("from" in rule && !truthy(dist))) {
      let pool: unknown[] = [...get(rule, "choice", get(rule, "from"))];
      const weights = get(rule, "weights");
      if (truthy(weights)) {
        if (weights.length !== pool.length || weights.some((w: number) => Math.trunc(w) !== w || w < 0)) {
          throw new SpecError(`sample ${name}: weights must be whole numbers, one per choice`);
        }
        pool = pool.flatMap((c, i) => Array.from({ length: Math.trunc(weights[i]) }, () => c));
      }
      params.push({ name, kind: "choice", choices: pool.map((c) => dumps(c)) });
      decode.push([name, (values) => JSON.parse(values[name])]);
    } else if (dist === "uniform" || dist === "integer") {
      params.push({ name, kind: "integer", min: Math.trunc(rule.min), max: Math.trunc(rule.max) });
      decode.push([name, (values) => Math.trunc(Number(values[name]))]);
    } else if (dist === "normal") {
      // A sum of four uniform integers (Irwin-Hall) with the requested mean and sd.
      const mean = Number(rule.mean);
      const sd = Number(rule.sd);
      const scale = sd >= 5 ? 1 : 100;
      const width = Math.max(1, pyRound(Math.sqrt(3 * (sd * scale) ** 2 + 1) - 1));
      const parts = [0, 1, 2, 3].map((i) => `${name}__${i}`);
      for (const p of parts) params.push({ name: p, kind: "integer", min: 0, max: width });
      decode.push([name, (values) => {
        let x = mean + (parts.reduce((s, p) => s + Math.trunc(Number(values[p])), 0) - 2 * width) / scale;
        // max(lo, min(hi, x)), which returns the bound itself (an int, from JSON)
        // where Python's min and max pick it.
        const lo = "min" in rule ? rule.min : -Infinity;
        const hi = "max" in rule ? rule.max : Infinity;
        let clampedTo: number | null = null;
        if (!(x < hi)) {
          x = hi;
          clampedTo = hi;
        }
        if (!(x > lo)) {
          x = lo;
          clampedTo = lo;
        }
        if (scale === 1) return pyRound(x);
        // round(x, 2) keeps an int bound an int; a float stays a float.
        if (clampedTo !== null && Number.isInteger(clampedTo)) return clampedTo;
        return new PyFloat(pyRound(x, 2));
      }]);
    } else if ("format" in rule) {
      decode.push([name, () => rule.format]);
    } else {
      throw new SpecError(`sample ${name}: unknown rule ${dumps(rule)}`);
    }
  }
  return [params, decode];
}

/** One dict of values per member, from the engine's seeded parameter draws. */
export function samplePopulation(population: any, seed: number, instantiate: Instantiate): Record<string, any>[] {
  const sample = get(population, "sample", {});
  const [params, decode] = sampleParams(sample);
  const procedure = { id: `population-${population.id}`, instruction: "", params, phases: [], verify: [] };
  const members: Record<string, any>[] = [];
  const count = Math.trunc(Number(population.count));
  for (let index = 0; index < count; index++) {
    const memberSeed = u64(seed, `population/${population.id}`, index);
    const drawn = params.length ? instantiate(procedure, memberSeed.toString()).values : {};
    const values: Record<string, any> = { index, population: population.id };
    for (const [name, read] of decode) values[name] = read(drawn);
    for (const [name, rule] of Object.entries(sample)) {
      if (isDict(rule) && "format" in rule) values[name] = fill(rule.format, values);
    }
    members.push(values);
  }
  return members;
}

// ---------------------------------------------------------------------------------
// Graphs.

/** Directed (follower, followee) pairs over `nodes` (person or account ids). */
export function generateEdges(graph: any, nodes: string[], seed: number, groups: (ref: any) => string[]): [string, string][] {
  const gen = get(graph, "generator", "bernoulli");
  const rng = new Stream(seed, `graph/${graph.id}`);
  const edges = new Map<string, [string, string]>();
  const add = (a: string, b: string) => edges.set(`${a}\u0000${b}`, [a, b]);
  const n = nodes.length;
  if (gen === "watts_strogatz") {
    const k = Math.trunc(Number(get(graph, "k", 4)));
    const p = Number(get(graph, "p", 0.1));
    const pair = (a: number, b: number) => (a < b ? `${a},${b}` : `${b},${a}`);
    const undirected = new Set<string>();
    for (let i = 0; i < n; i++) for (let j = 1; j <= Math.floor(k / 2); j++) undirected.add(pair(i, (i + j) % n));
    for (let i = 0; i < n; i++) {
      for (let j = 1; j <= Math.floor(k / 2); j++) {
        const edge = pair(i, (i + j) % n);
        if (undirected.has(edge) && rng.random() < p) {
          const candidates: number[] = [];
          for (let t = 0; t < n; t++) if (t !== i && !undirected.has(pair(i, t))) candidates.push(t);
          if (candidates.length) {
            undirected.delete(edge);
            undirected.add(pair(i, rng.choice(candidates)));
          }
        }
      }
    }
    const list = [...undirected].map((e) => e.split(",").map(Number) as [number, number]);
    for (const [a, b] of sorted(list)) {
      add(nodes[a], nodes[b]);
      add(nodes[b], nodes[a]);
    }
  } else if (gen === "barabasi_albert") {
    const m = Math.trunc(Number(get(graph, "m", 2)));
    const reciprocal = Number(get(graph, "reciprocal", 0));
    const degree = new Map<number, number>();
    for (let i = 0; i < n; i++) {
      const targets = new Set<number>();
      const pool = Array.from({ length: i }, (_, t) => t);
      while (targets.size < Math.min(m, i)) {
        const total = pool.filter((t) => !targets.has(t)).reduce((s, t) => s + (degree.get(t) ?? 0) + 1, 0);
        let pick = rng.random() * total;
        for (const t of pool) {
          if (targets.has(t)) continue;
          pick -= (degree.get(t) ?? 0) + 1;
          if (pick < 0) {
            targets.add(t);
            break;
          }
        }
      }
      for (const t of sorted(targets)) {
        add(nodes[i], nodes[t]);
        degree.set(t, (degree.get(t) ?? 0) + 1);
        degree.set(i, (degree.get(i) ?? 0) + 1);
        if (rng.random() < reciprocal) add(nodes[t], nodes[i]);
      }
    }
  } else if (gen === "bernoulli" || gen === "complete") {
    const p = gen === "complete" ? 1.0 : Number(get(graph, "p", 0.1));
    const sources = "from" in graph ? groups(graph.from) : nodes;
    const targets = "to" in graph ? groups(graph.to) : nodes;
    for (const a of sources) for (const b of targets) if (a !== b && rng.random() < p) add(a, b);
  } else {
    throw new SpecError(`graph ${graph.id}: unknown generator ${gen}`);
  }
  return sorted(edges.values());
}

// ---------------------------------------------------------------------------------
// The compiler.

function internetSites(internet: any): Map<string, [string, string, any]> {
  const sites = new Map<string, [string, string, any]>();
  for (const s of internet?.services ?? []) sites.set(s.id, [s.kind, s.domains[0], get(s, "initial_state", {})]);
  return sites;
}

function trigger(entry: any, where: string): any {
  if ("at" in entry) {
    const at = entry.at;
    return { round: Math.trunc(isDict(at) ? at.round : at) };
  }
  const on = get(entry, "on");
  if (on === null) return { round: 0 };
  if ("procedure" in on) {
    const event = get(on, "event", "verified");
    if (event !== "verified" && event !== "completed") throw new SpecError(`${where}: a procedure trigger fires on verified or completed`);
    return { procedure: on.procedure, event };
  }
  if (get(on, "event") !== "message" || !("service" in on)) throw new SpecError(`${where}: unknown trigger ${dumps(on)}`);
  return { ...on };
}

function personaText(person: any): string {
  const p = person.persona;
  const lines: string[] = [];
  if (truthy(get(p, "name"))) lines.push(`You are ${pyStr(p.name)}` + (truthy(get(p, "title")) ? `, ${pyStr(p.title)}.` : "."));
  else if (truthy(get(p, "title"))) lines.push(`You are a ${pyStr(p.title)}.`);
  const fields: [string, string][] = [["age", "Age"], ["location", "Lives in"], ["interests", "Interests"], ["temperament", "Temperament"], ["backstory", "Background"], ["goal", "Goal"], ["strategy", "How you go about it"]];
  for (const [field, label] of fields) {
    const value = get(p, field);
    if (value === null || value === "" || (Array.isArray(value) && value.length === 0)) continue;
    lines.push(`${label}: ${Array.isArray(value) ? value.map(pyStr).join(", ") : pyStr(value)}`);
  }
  for (const [name, value] of Object.entries(get(p, "knows") || {})) lines.push(`You know: ${name.replaceAll("_", " ")} = ${pyStr(value)}`);
  for (const line of person.org_lines ?? []) lines.push(line);
  const accounts = person.accounts ?? {};
  if (truthy(accounts)) {
    const names = person.site_names ?? {};
    lines.push("Your accounts: " + sorted(Object.entries(accounts) as [string, string][]).map(([s, h]) => `@${pyStr(h)} on ${names[s] ?? s}`).join(", "));
  }
  if (truthy(person.rules)) {
    lines.push("Rules you follow:");
    for (const rule of person.rules) lines.push(`- ${pyStr(rule)}`);
  }
  return lines.join("\n");
}

function expandPeople(spec: any, seed: number, instantiate: Instantiate): any[] {
  const people: any[] = [];
  for (const person of get(spec, "people", [])) {
    const record = deepCopy(person);
    if (!("persona" in record)) record.persona = {};
    if (!("rules" in record)) record.rules = [];
    record.group = "people";
    people.push(record);
  }
  for (const population of get(spec, "populations", [])) {
    for (const values of samplePopulation(population, seed, instantiate)) {
      const pid = fill(get(population, "id_format", "{population}-{index}"), values) as string;
      values.id = pid;
      if (!("handle" in values)) values.handle = slug(splitWords(pyStr(get(values, "name", pid)))[0]) + pyStr(values.index);
      const record: any = {
        id: pid,
        group: population.id,
        sampled: { ...values },
        persona: fillDeep(get(population, "persona", {}), values),
        rules: fillDeep([...get(population, "rules", [])], values),
        policy: deepCopy(get(population, "policy", { kind: "idle" })),
        activation: deepCopy(get(population, "activation", {})),
        accounts: fillDeep(get(population, "accounts", {}), values),
      };
      const device = get(population, "device") || {};
      const listed = get(population, "devices");
      const devices = truthy(listed) ? listed : truthy(device) ? [device] : [];
      record.devices = devices.map((d: any) => fillDeep({ ...d, machine: get(d, "machine", "{id}-" + get(d, "presentation", "phone")) }, values));
      for (const field of ["name", "age"]) {
        if (field in values && !(field in record.persona)) record.persona[field] = values[field];
      }
      people.push(record);
    }
  }
  const ids = people.map((p) => p.id);
  if (new Set(ids).size !== ids.length) throw new SpecError("two people share an id");
  return people;
}

function orgLines(spec: any, people: any[]): void {
  const byId = new Map(people.map((p) => [p.id, p]));
  for (const org of get(spec, "orgs", [])) {
    const units = new Map<string, any>((get(org, "units", []) as any[]).map((u) => [u.id, u]));
    for (const person of people) {
      const unit = units.get(get(person, "unit"));
      if (unit) {
        const lead = get(unit, "lead");
        (person.org_lines ??= []).push(
          `You work at ${get(org, "name", org.id)} in the ${get(unit, "name", unit.id)} unit` + (truthy(lead) && lead !== person.id ? `, led by ${lead}.` : "."));
      }
      const manager = (get(org, "reports_to") || {})[person.id];
      if (truthy(manager)) {
        const name = get(get(byId.get(manager) ?? {}, "persona", {}), "name", manager);
        (person.org_lines ??= []).push(`You report to ${pyStr(name)}.`);
      }
    }
  }
}

/** The compiled run: the world definition and the runner's plan. */
export function compileRun(spec: any, baseDefinition: any, opts: CompileOptions): { definition: any; plan: Plan } {
  if (get(spec, "schema_version", 1) !== 1) throw new SpecError(`schema_version ${get(spec, "schema_version")} is not 1`);
  if (spec.world_overlay) throw new SpecError("world_overlay: apply the entities overlay to the base definition before compiling");
  const seed = Math.trunc(opts.seed ?? get(spec, "seed", 0));
  const instantiate = opts.instantiate;
  const sites = internetSites(opts.internet);
  const definition = deepCopy(baseDefinition);
  const uncompiled: string[] = [];
  const procedures: Record<string, any> = {};
  const loadProcedure = (ref: any) => {
    if (isDict(ref)) return deepCopy(ref);
    if (!(ref in procedures)) {
      if (!opts.loadProcedure) throw new SpecError(`procedure ${ref}: no loadProcedure to read it with`);
      procedures[ref] = opts.loadProcedure(ref);
    }
    return deepCopy(procedures[ref]);
  };

  const siteOf = (site: string): [string | null, string | null, boolean] => {
    for (const service of get(definition, "services", [])) if (service.id === site) return [service.kind, service.domains[0], false];
    if (sites.has(site) && get(definition, "internet", true)) {
      const [kind, domain] = sites.get(site)!;
      return [kind, domain, true];
    }
    return [null, null, false];
  };

  const people = expandPeople(spec, seed, instantiate);
  orgLines(spec, people);
  const operation = get(spec, "operation", {});

  // Devices -> computers, nodes, links, themes, presentations, app aliases.
  const profiles = new Set<string>(get(definition, "profiles", []).map((p: any) => p.id));
  const used = new Set<string>(get(definition, "computers", []).map((c: any) => c.address));
  const networkNodes = get(get(definition, "network", {}), "nodes", []);
  for (const n of networkNodes) used.add(n.address);
  const nodeIds = new Set<string>(networkNodes.map((n: any) => n.id));
  const hub = get(get(spec, "network", {}), "hub", nodeIds.has("app-server") ? "app-server" : null);
  const metadata = (definition.metadata ??= {});
  const themes = (metadata.desktop_themes ??= {});
  const presentations = (metadata.device_presentations ??= {});
  const appsMeta: any[] = (metadata.desktop_apps ??= []);
  const aliasIds = new Set<string>(appsMeta.map((a) => a.id));
  let addressIndex = 0;
  const nextAddress = () => {
    for (;;) {
      const i = addressIndex++;
      const a = `10.${20 + Math.floor(i / 240)}.0.${10 + (i % 240)}`;
      if (!used.has(a)) return a;
    }
  };
  const sessions: Record<string, any> = {};
  for (const person of people) {
    if (!("accounts" in person)) person.accounts = {};
    person.declared_actor = get(person, "actor");
    person.actor = get(person, "actor") || person.id.toLowerCase().replace(/[^a-z0-9-]/g, "");
    const machines: any[] = [];
    for (const device of get(person, "devices", [])) {
      if (truthy(get(device, "existing"))) {
        machines.push(existingDevice(definition, person, device, operation, siteOf));
        continue;
      }
      const profileName = get(device, "profile", "ios");
      const kind = ALIASES[profileName] ?? profileName;
      if (!(kind in PROFILES)) throw new SpecError(`${person.id}: unknown device profile ${get(device, "profile")}`);
      const [profile, theme, defaultPresentation] = PROFILES[kind];
      const presentation = get(device, "presentation", defaultPresentation);
      if (!profiles.has(profile.id)) {
        (definition.profiles ??= []).push(deepCopy(profile));
        profiles.add(profile.id);
      }
      const machine = device.machine;
      const address = nextAddress();
      used.add(address);
      const installed = ["browser"];
      const opens: string[] = [];
      for (const app of get(device, "apps", [])) {
        if (BUILTIN_APPS.has(app)) {
          installed.push(app);
          continue;
        }
        const [siteKind, domain] = siteOf(app);
        if (siteKind === null) throw new SpecError(`${person.id}: app ${app} is neither a built-in application nor a site`);
        if (!aliasIds.has(app)) {
          const first = domain!.split(".")[0];
          appsMeta.push({ id: app, label: get(get(device, "labels", {}), app, first.length <= 2 ? first.toUpperCase() : title(first)), kind: "browser", url: `http://${domain}/`, icon: app });
          aliasIds.add(app);
        }
        installed.push(app);
      }
      const apps = get(device, "apps");
      const open = get(device, "open", truthy(apps) ? apps[0] : null);
      if (truthy(open)) opens.push(open);
      (definition.computers ??= []).push({
        id: machine, profile: profile.id, address, user: person.actor,
        initial_files: get(device, "files", {}), installed_apps: [...new Set(installed)], packages: ["coreutils"],
      });
      const network = (definition.network ??= { nodes: [], links: [], dns: [], routes: [], gateway: { allow_local: true, allow_internet: true, allow_host: false } });
      (network.nodes ??= []).push({ id: machine, address, zone: "local" });
      if (truthy(hub)) (network.links ??= []).push({ from: hub, to: machine, bidirectional: true, latency_us: 10, loss_per_million: 0 });
      themes[machine] = theme;
      presentations[machine] = presentation;
      const [width, height] = get(device, "viewport", get(operation, "viewport_" + presentation, VIEWPORTS[presentation] ?? [1280, 800]));
      const urls: Record<string, any> = {};
      for (const a of appsMeta) urls[a.id] = a.url ?? null;
      machines.push({ machine, open: opens, width, height, url: opens.length ? (urls[opens[0]] ?? null) : null });
    }
    person.machines = machines;
    if (!("policy" in person)) person.policy = { kind: "idle" };
    const policy = person.policy;
    if (machines.length) {
      const families = [...get(policy, "families", DEFAULT_FAMILIES)];
      if (truthy(get(person, "work"))) for (const f of WORK_FAMILIES) if (!families.includes(f)) families.push(f);
      const config: any = {
        actor: person.actor, machines: machines.map((m) => m.machine), actions: families,
        observations: get(operation, "observation", "semantic") !== "pixels" ? ["semantic.v1"] : ["pixels.v1"],
      };
      if (truthy(get(operation, "max_actions_per_session")) && !truthy(get(person, "work"))) {
        config.action_budget = Math.trunc(operation.max_actions_per_session) + 64;
      }
      sessions[person.id] = config;
    }
  }

  // Accounts -> social site state, merged into what the site already holds.
  const overlays = new Map<string, any>();
  const bases = new Map<string, any>();
  const handles = new Map<string, [string, string, string]>(); // key -> [site, id, handle]
  const hkey = (site: string, id: string) => `${site}\u0000${id}`;
  const handleOf = (site: string, id: string) => handles.get(hkey(site, id))?.[2] ?? null;

  const baseSiteState = (site: string) => {
    for (const service of get(definition, "services", [])) if (service.id === site) return get(service, "initial_state", {});
    const seedState = sites.has(site) ? sites.get(site)![2] : {};
    const overlay = get(get(get(definition, "internet_overlays") || {}, site, {}), "initial_state", {});
    return mergePatch(seedState, overlay);
  };
  const siteState = (site: string) => {
    const [kind] = siteOf(site);
    if (kind === null) throw new SpecError(`no site ${site} in this world`);
    if (kind !== "social") return null;
    if (!bases.has(site)) bases.set(site, baseSiteState(site));
    if (!overlays.has(site)) overlays.set(site, { accounts: {}, posts: {}, follows: {} });
    return overlays.get(site);
  };
  const accountPatch = (site: string, handle: string, fields: Record<string, any>) => {
    const state = overlays.get(site);
    const base = get(get(bases.get(site), "accounts", {}), handle);
    if (base === null) {
      state.accounts[handle] = fields;
      return;
    }
    const patch = (state.accounts[handle] ??= {});
    for (const [key, value] of Object.entries(fields)) {
      if ((get(base, key) === null || get(base, key) === "") && value !== null && value !== "" && key === "actor") patch[key] = value;
    }
    if (truthy(get(base, "actor")) && truthy(fields.actor) && base.actor !== fields.actor) {
      throw new SpecError(`${site} account @${handle} is ${base.actor}'s in the base world, not ${fields.actor}'s`);
    }
  };

  for (const person of people) {
    for (const [site, handle] of sorted(Object.entries(person.accounts) as [string, string][])) {
      const state = siteState(site);
      if (state === null) {
        uncompiled.push(`${person.id}.accounts.${site} (a ${siteOf(site)[0]} service)`);
        continue;
      }
      const p = person.persona;
      accountPatch(site, handle, {
        handle, name: get(p, "name", person.id), actor: person.actor, bio: get(p, "bio", get(p, "title", "")),
        location: get(p, "location", ""), followers: 0, following: 0, verified: truthy(get(p, "verified", false)),
      });
      handles.set(hkey(site, person.id), [site, person.id, handle]);
    }
  }
  for (const account of get(spec, "accounts", [])) {
    siteState(account.site);
    handles.set(hkey(account.site, "@" + account.handle), [account.site, "@" + account.handle, account.handle]);
    if (truthy(get(account, "existing"))) {
      if (!(account.handle in get(bases.get(account.site), "accounts", {}))) {
        throw new SpecError(`${account.site} has no account @${account.handle} to name as existing`);
      }
      continue;
    }
    accountPatch(account.site, account.handle, {
      handle: account.handle, name: get(account, "name", account.handle), actor: null, bio: get(account, "bio", ""),
      location: get(account, "location", ""), followers: Math.trunc(get(account, "followers", 0)),
      following: Math.trunc(get(account, "following", 0)), verified: truthy(get(account, "verified", false)),
    });
  }

  const groupsOf: Record<string, string[]> = {};
  for (const person of people) (groupsOf[person.group] ??= []).push(person.id);
  const group = (ref: any): string[] => {
    if (Array.isArray(ref)) return ref.flatMap(group);
    if (ref === "people") return groupsOf.people ?? [];
    if (ref.startsWith("people.")) return [ref.slice(7)];
    if (ref.startsWith("populations.")) return groupsOf[ref.slice(12)] ?? [];
    if (ref.startsWith("accounts.")) return ["@" + ref.slice(9)];
    if (ref === "everyone") return people.map((p) => p.id);
    throw new SpecError(`unknown group ${ref}`);
  };

  const actorOf = new Map(people.map((p) => [p.id, p.actor]));
  const graphEdges: Record<string, [string, string][]> = {};
  for (const graph of get(spec, "graphs", [])) {
    const site = graph.service;
    const state = siteState(site);
    if (state === null) {
      uncompiled.push(`graphs.${graph.id} (not a social site)`);
      continue;
    }
    const nodes = group(get(graph, "over", "everyone")).filter((n) => handles.has(hkey(site, n)));
    const edges = generateEdges(graph, nodes, seed, (ref) => group(ref).filter((n) => handles.has(hkey(site, n))));
    graphEdges[graph.id] = edges;
    for (const [follower, followee] of edges) {
      if (follower.startsWith("@")) continue;
      const actor = actorOf.get(follower);
      const follows = (state.follows[actor] ??= [...get(get(bases.get(site), "follows", {}), actor, [])]);
      const handle = handleOf(site, followee)!;
      if (!follows.includes(handle)) follows.push(handle);
    }
  }
  for (const [site, state] of overlays) {
    const base = bases.get(site);
    const addedOut = new Map<string, number>();
    const addedIn = new Map<string, number>();
    for (const [actor, followed] of Object.entries(state.follows) as [string, string[]][]) {
      const before = new Set(get(get(base, "follows", {}), actor, []));
      followed.sort(cmpStr);
      const added = [...new Set(followed)].filter((h) => !before.has(h));
      addedOut.set(actor, added.length);
      for (const handle of added) addedIn.set(handle, (addedIn.get(handle) ?? 0) + 1);
    }
    const baseAccounts = get(base, "accounts", {});
    const accounts: Record<string, any> = { ...baseAccounts };
    for (const [h, a] of Object.entries(state.accounts)) accounts[h] = { ...get(baseAccounts, h, {}), ...(a as object) };
    for (const [handle, account] of Object.entries(accounts)) {
      const out = truthy(get(account, "actor")) ? (addedOut.get(account.actor) ?? 0) : 0;
      if (out || addedIn.get(handle)) {
        const patch = (state.accounts[handle] ??= {});
        patch.following = Math.trunc(get(account, "following", 0)) + out;
        patch.followers = Math.trunc(get(account, "followers", 0)) + (addedIn.get(handle) ?? 0);
      }
    }
  }

  // Exogenous injections: round 0 into the initial state; later ones at their round.
  const injections: any[] = [];
  (get(spec, "exogenous", []) as any[]).forEach((item, index) => {
    const act = get(item, "do", {});
    const site = get(act, "service", get(item, "service"));
    const author: string = item.as;
    const bare = author.replace(/^@+/, "");
    let handle = handleOf(site, author) || handleOf(site, "@" + bare);
    if (handle === null && [...handles.values()].some(([s, , h]) => s === site && h === bare)) handle = bare;
    if (handle === null) throw new SpecError(`exogenous[${index}]: ${author} has no account on ${site}`);
    if (!("post" in act)) {
      uncompiled.push(`exogenous[${index}].do (only post is compiled)`);
      return;
    }
    const post = { ...act.post };
    if (!("id" in post)) post.id = `x-${index}`;
    const record = {
      id: post.id, author: handle, text: post.text, likes: Math.trunc(get(post, "likes", 0)),
      reposts: Math.trunc(get(post, "reposts", 0)), reply_to: get(post, "reply_to"), quoted: get(post, "quoted"), image: "",
    };
    const at = Math.trunc(get(item, "at", 0));
    if (at === 0) siteState(site).posts[post.id] = { ...record, tick: Math.trunc(get(post, "tick", 0)) };
    else injections.push({ round: at, site, post: record });
  });

  for (const [site, state] of overlays) {
    const internetOverlays = (definition.internet_overlays ??= {});
    const overlay = (internetOverlays[site] ??= {});
    if (siteOf(site)[2]) {
      overlay.initial_state = mergePatch(get(overlay, "initial_state", {}), state);
    } else {
      const service = definition.services.find((s: any) => s.id === site);
      service.initial_state = mergePatch(get(service, "initial_state", {}), state);
      delete internetOverlays[site];
    }
  }

  const work = compileWork(people, uncompiled, loadProcedure);
  // A `procedure` policy's file, read now so the plan carries it.
  for (const person of people) {
    const ref = get(person.policy, "procedure");
    if (person.policy.kind === "procedure" && typeof ref === "string") loadProcedure(ref);
    // A harness person's harness is checked, and given its default, by the Worker (src/run.ts).
    if (person.policy.kind === "harness" && person.policy.harness != null && typeof person.policy.harness !== "string") throw new SpecError(`${person.id}: policy.harness is a harness id`);
  }

  for (const org of get(spec, "orgs", []) || []) {
    if (truthy(get(org, "channels"))) uncompiled.push(`orgs.${org.id}.channels (not compiled to service state yet)`);
    if (truthy(get(org, "repos"))) uncompiled.push(`orgs.${org.id}.repos (not compiled to service state yet)`);
  }
  for (const person of people) {
    const names: Record<string, string> = {};
    for (const site of Object.keys(person.accounts ?? {})) names[site] = siteOf(site)[1] || site;
    person.site_names = names;
    person.persona_text = personaText(person);
  }
  definition.id = `${get(definition, "id", "world")}+${spec.id}`;

  const handleRecord: Record<string, string> = {};
  for (const [site, id, handle] of handles.values()) handleRecord[`${site}:${id}`] = handle;
  const models = people.filter((p) => get(p.policy, "kind") === "llm").map((p) => get(p.policy, "model")).filter(truthy);
  const plan: Plan = {
    id: spec.id, seed, spec, base: opts.base ?? null, people, sessions, handles: handleRecord, graphs: graphEdges,
    injections, uncompiled, work, groups: groupsOf, model: opts.model ?? models[0] ?? "deepseek-flash", procedures,
  };
  // Pure JSON: sampled floats become plain numbers here (their text is already made).
  return { definition: JSON.parse(JSON.stringify(definition)), plan: JSON.parse(JSON.stringify(plan)) };
}

function existingDevice(definition: any, person: any, device: any, operation: any, siteOf: (s: string) => [string | null, string | null, boolean]): any {
  const machine = device.machine;
  const computer = get(definition, "computers", []).find((c: any) => c.id === machine);
  if (!computer) throw new SpecError(`${person.id}: existing device ${machine} is not a computer in the base world`);
  if (truthy(person.declared_actor) && person.declared_actor !== computer.user) {
    throw new SpecError(`${person.id}: ${machine}'s user is ${computer.user}, not ${person.declared_actor}`);
  }
  person.actor = computer.user;
  let presentation = get(get(get(definition, "metadata", {}), "device_presentations") || {}, machine, "desktop");
  if (isDict(presentation)) presentation = get(presentation, "kind", "desktop");
  presentation = get(computer, "presentation") || presentation;
  let url: string | null = null;
  for (const app of get(device, "apps", [])) {
    if (BUILTIN_APPS.has(app)) continue;
    const [kind, domain] = siteOf(app);
    if (kind === null) throw new SpecError(`${person.id}: app ${app} is neither a built-in application nor a site`);
    url = url || `http://${domain}/`;
  }
  const viewport = get(device, "viewport", presentation !== "phone" ? get(operation, "viewport") : null);
  const [width, height] = truthy(viewport) ? viewport : (VIEWPORTS[presentation] ?? [1280, 800]);
  return { machine, open: truthy(get(device, "open")) ? [device.open] : [], width, height, url, existing: true };
}

/** people[].work[] gathered into one item per procedure. */
function compileWork(people: any[], uncompiled: string[], loadProcedure: (ref: any) => any): any[] {
  const items = new Map<string, any>();
  for (const person of people) {
    (get(person, "work", []) as any[]).forEach((entry, index) => {
      const where = `${person.id}.work[${index}]`;
      const procedure = loadProcedure(entry.procedure);
      if (!items.has(procedure.id)) {
        items.set(procedure.id, { id: procedure.id, procedure, roles: {}, overrides: {}, owner: null, trigger: null, order: items.size, mode: null, seed: null });
      }
      const item = items.get(procedure.id);
      const role = get(entry, "as", "");
      if (role in item.roles && item.roles[role] !== person.id) {
        throw new SpecError(`${where}: role '${role}' of ${procedure.id} is already ${item.roles[role]}'s`);
      }
      item.roles[role] = person.id;
      Object.assign(item.overrides, get(entry, "overrides", {}));
      for (const key of ["mode", "seed"]) if (get(entry, key) !== null) item[key] = entry[key];
      if (truthy(get(entry, "joins"))) {
        if (truthy(get(entry, "on")) || truthy(get(entry, "at"))) uncompiled.push(`${where}.on (a joining entry runs on its owner's trigger)`);
        return;
      }
      if (item.owner !== null) throw new SpecError(`${where}: ${procedure.id} already belongs to ${item.owner}`);
      item.owner = person.id;
      item.trigger = trigger(entry, where);
    });
  }
  for (const item of items.values()) {
    if (item.owner === null) throw new SpecError(`work ${item.id}: every entry joins someone; one must own it`);
    const roles = Object.keys(get(item.procedure, "roles", {}));
    const have = Object.keys(item.roles);
    if (roles.length && !(roles.length === have.length && roles.every((r) => have.includes(r)))) {
      throw new SpecError(`work ${item.id}: roles ${dumps(sorted(have))} do not match the procedure's ${dumps(sorted(roles))}`);
    }
  }
  return sorted(items.values(), (i) => i.order);
}
