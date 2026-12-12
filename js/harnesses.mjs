// Single-source-of-truth canonical Harness base class + decoupled subclasses (JS/TS).
// Reads `packages/harnesses.json` — the exact same definitions served by `GET /v1/harnesses`
// and consumed by the Python SDK (`computerworld.harness`) and `cloud/src/core/harness.ts`.
import { readFileSync } from 'node:fs';
import { normalizeAction } from './action.mjs';

const CATALOG = JSON.parse(readFileSync(new URL('../packages/harnesses.json', import.meta.url), 'utf8'));

export const DEFAULT_HARNESS = CATALOG.default;
export const DEFAULT_BUDGET_S = 600;
export const LOOP_VERBS = Object.freeze(['done', 'fail', 'ask_user', 'tell', 'switch_computer', 'wait']);

const ORG_ID = /^(scripted|vlm|compiled|energy|persona)-([0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12})$/;
const VERSIONED = /^([a-z][a-z0-9]*(?:-[a-z0-9]+)*?)-(\d{4}-\d{2}-\d{2}|\d+(?:\.\d+)+)-([a-z]+)$/;
const RUNS = new Set(['local', 'scripted', 'remote', 'compiled']);

export function parseHarnessId(id) {
  const s = String(id ?? '');
  const om = ORG_ID.exec(s);
  if (om) return { family: om[1], kind: om[1], ...(om[1] === 'scripted' ? { script: om[2] } : { uuid: om[2] }) };
  const m = VERSIONED.exec(s);
  return m ? { family: m[1], version: m[2], effort: m[3] } : null;
}

export function harnessFacts(entry, runs = 'local') {
  const e = entry && typeof entry === 'object' ? entry : {};
  const emits = Array.isArray(e.emits)
    ? [...new Set(e.emits.map((v) => (typeof v === 'string' ? v.trim().toLowerCase() : '')).filter(Boolean))]
    : null;
  const sends = (Array.isArray(e.sends) ? e.sends : [])
    .map((s) => ({ what: typeof s?.what === 'string' ? s.what.trim() : '', to: typeof s?.to === 'string' ? s.to.trim() : '' }))
    .filter((s) => s.what && s.to);
  const latency =
    e.latency && Number.isFinite(Number(e.latency.cold_s))
      ? { cold_s: Number(e.latency.cold_s), per: typeof e.latency.per === 'string' ? e.latency.per.trim() : '' }
      : null;
  const budget = Number(e.budget_s);
  const kind = RUNS.has(e.runs) ? e.runs : runs;
  return {
    runs: kind,
    emits,
    sends,
    latency,
    hears: typeof e.hears === 'boolean' ? e.hears : kind !== 'scripted',
    budget_s: Number.isFinite(budget) && budget > 0 ? budget : DEFAULT_BUDGET_S,
    requires: Array.isArray(e.requires) ? e.requires.filter((v) => typeof v === 'string') : [],
    licence: e.licence ?? null,
  };
}

export function listHarnesses() {
  return CATALOG.harnesses.map((h) => structuredClone(h));
}

export function getHarness(id) {
  const found = CATALOG.harnesses.find((h) => h.id === id);
  if (!found) throw new Error(`Unknown canonical harness id ${JSON.stringify(id)}`);
  return structuredClone(found);
}

// ---------------------------------------------------------------------------
// Decoupled Execution Transport (`CloudExecutor`)
// ---------------------------------------------------------------------------

export class CloudExecutor {
  constructor(client) {
    this.client = client;
  }

  async decide(record, observation, context = {}) {
    const input = {
      task: context.goal ?? observation?.instruction ?? '',
      step: context.step ?? 0,
      scene: observation?.scene ?? null,
      ...(observation?.semantic ? { tree: observation.semantic } : {}),
      ...(context.app ? { app: context.app } : {}),
      ...(context.theme ? { theme: context.theme } : {}),
    };
    return this.client.decideHarness(record.id, input);
  }
}

// ---------------------------------------------------------------------------
// Abstract Base `Harness` + Concrete Decoupled Subclasses
// ---------------------------------------------------------------------------

export class Harness {
  constructor(record) {
    if (new.target === Harness) throw new TypeError('Harness is abstract; instantiate a concrete subclass or call Harness.fromId().');
    this.id = record.id;
    this.name = record.name ?? record.title ?? record.id;
    this.owner = record.owner ?? 'local';
    this.baseId = record.base_id ?? null;
    this.summary = record.summary ?? '';
    this.config = structuredClone(record.config ?? {});
    this.facts = harnessFacts(record.facts ?? record, record.runs ?? 'local');
    this.family = record.family ?? this.kind;
    this.version = record.version ?? null;
    this.effort = record.effort ?? null;
  }

  async decide(_observation, _context = {}) {
    throw new Error('decide() not implemented');
  }

  snapshot() {
    return null;
  }

  restore(_state) {}

  toRecord() {
    return {
      id: this.id,
      name: this.name,
      kind: this.kind,
      family: this.family,
      version: this.version,
      effort: this.effort,
      owner: this.owner,
      base_id: this.baseId,
      summary: this.summary,
      config: structuredClone(this.config),
      facts: structuredClone(this.facts),
    };
  }

  clone({ name, config, executor } = {}) {
    const rec = this.toRecord();
    rec.base_id = this.baseId || (this.owner === 'system' ? this.id : null);
    rec.owner = 'local';
    if (name !== undefined) rec.name = name;
    if (config !== undefined) rec.config = { ...rec.config, ...structuredClone(config) };
    return instantiateHarness(rec, executor ?? this._executor ?? null);
  }

  static fromId(id = DEFAULT_HARNESS, { client = null, executor = null, config = null } = {}) {
    const parsed = parseHarnessId(id);
    if (!parsed) throw new Error(`${JSON.stringify(id)} is not a canonical harness id.`);
    const rec = parsed.kind ? { id, name: id, kind: parsed.kind, family: parsed.family, owner: 'local', config: {} } : getHarness(id);
    if (config) rec.config = { ...(rec.config || {}), ...structuredClone(config) };
    const exec = executor ?? (client ? new CloudExecutor(client) : null);
    return instantiateHarness(rec, exec);
  }
}

export class ScriptedHarness extends Harness {
  constructor(record) {
    const rec = record && typeof record === 'object' && ('id' in record || 'config' in record)
      ? record
      : { id: 'scripted-local', name: 'scripted-local', owner: 'local', config: record || {} };
    super({ ...rec, family: 'scripted', runs: 'scripted' });
    this.kind = 'scripted';
    this._cursor = 0;
  }

  async decide(_observation = {}, _context = {}) {
    const steps = Array.isArray(this.config.steps) ? this.config.steps : [];
    if (this._cursor >= steps.length) {
      return { actions: [{ kind: 'done', ...(this.config.done ? { summary: this.config.done } : {}) }] };
    }
    const item = steps[this._cursor++];
    const actions = [normalizeAction(item?.action ?? item)];
    if (Array.isArray(item?.then)) {
      for (const extra of item.then) actions.push(normalizeAction(extra));
    }
    return { actions, ...(item?.say ? { thought: item.say } : {}) };
  }

  snapshot() {
    return { cursor: this._cursor };
  }

  restore(state) {
    if (state && typeof state === 'object' && typeof state.cursor === 'number') this._cursor = state.cursor;
  }
}

export class VlmHarness extends Harness {
  constructor(record, executor = null) {
    super(record);
    this.kind = 'vlm';
    this._executor = executor;
    this._step = 0;
  }

  async decide(observation, context = {}) {
    if (!this._executor) throw new Error(`VlmHarness ${this.id} requires a client or HarnessExecutor.`);
    return this._executor.decide(this.toRecord(), observation, { step: this._step++, ...context });
  }

  snapshot() {
    return { step: this._step };
  }

  restore(state) {
    if (state && typeof state === 'object' && typeof state.step === 'number') this._step = state.step;
  }
}

export class CompiledHarness extends Harness {
  constructor(record, executor = null) {
    super(record);
    this.kind = 'compiled';
    this._executor = executor;
    this._step = 0;
  }

  async decide(observation, context = {}) {
    if (!this._executor) throw new Error(`CompiledHarness ${this.id} requires a local binary or cloud HarnessExecutor.`);
    return this._executor.decide(this.toRecord(), observation, {
      app: this.config.app ?? undefined,
      theme: this.config.theme ?? undefined,
      step: this._step++,
      ...context,
    });
  }

  snapshot() {
    return { step: this._step };
  }

  restore(state) {
    if (state && typeof state === 'object' && typeof state.step === 'number') this._step = state.step;
  }
}

export class EnergyHarness extends Harness {
  constructor(record, executor = null) {
    super(record);
    this.kind = 'energy';
    this._executor = executor;
  }

  async decide(observation, context = {}) {
    if (!this._executor) throw new Error(`EnergyHarness ${this.id} requires a client or HarnessExecutor.`);
    return this._executor.decide(this.toRecord(), observation, context);
  }
}

export class PersonaHarness extends Harness {
  constructor(record, executor = null) {
    super(record);
    this.kind = 'persona';
    this._executor = executor;
  }

  async decide(observation, context = {}) {
    if (!this._executor) throw new Error(`PersonaHarness ${this.id} requires a client or HarnessExecutor.`);
    return this._executor.decide(this.toRecord(), observation, context);
  }
}

export class CallableHarness extends Harness {
  constructor(fn, name = 'custom') {
    if (typeof fn !== 'function') throw new TypeError('CallableHarness requires a function fn(observation, context)');
    super({ id: name, name, owner: 'local', family: 'custom', config: {}, facts: { runs: 'local' } });
    this.kind = 'custom';
    this._fn = fn;
  }

  async decide(observation, context = {}) {
    const out = await this._fn(observation, context);
    if (out && typeof out === 'object' && Array.isArray(out.actions)) return out;
    return { actions: [normalizeAction(out)] };
  }

  clone({ name } = {}) {
    return new CallableHarness(this._fn, name ?? this.name);
  }
}

export function instantiateHarness(record, executor = null) {
  const kind = record?.kind
    || (record?.family === 'scripted' || record?.runs === 'scripted'
      ? 'scripted'
      : record?.family === 'compiled-operation' || record?.runs === 'compiled'
        ? 'compiled'
        : record?.family === 'persona'
          ? 'persona'
          : String(record?.family || '').endsWith('-energy')
            ? 'energy'
            : 'vlm');
  switch (kind) {
    case 'scripted':
      return new ScriptedHarness(record);
    case 'vlm':
      return new VlmHarness(record, executor);
    case 'compiled':
      return new CompiledHarness(record, executor);
    case 'energy':
      return new EnergyHarness(record, executor);
    case 'persona':
      return new PersonaHarness(record, executor);
    default:
      throw new Error(`Unsupported harness kind: ${String(kind)}`);
  }
}
