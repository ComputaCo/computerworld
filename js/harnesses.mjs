// Single-source-of-truth canonical Harness shim (JS/TS).
// Reads `packages/harnesses.json` — the exact same definitions served by `GET /v1/harnesses`
// and consumed by the Python SDK (`computerworld.harness`) and `@computaco/core/agent`.
import { readFileSync } from 'node:fs';

const CATALOG = JSON.parse(readFileSync(new URL('../packages/harnesses.json', import.meta.url), 'utf8'));

export const DEFAULT_HARNESS = CATALOG.default;
export const DEFAULT_BUDGET_S = 600;
export const LOOP_VERBS = Object.freeze(['done', 'fail', 'ask_user', 'tell', 'switch_computer', 'wait']);

const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/;
const VERSIONED = /^([a-z][a-z0-9]*(?:-[a-z0-9]+)*?)-(\d{4}-\d{2}-\d{2}|\d+(?:\.\d+)+)-([a-z]+)$/;
const RUNS = new Set(['local', 'scripted', 'remote', 'compiled']);

export function parseHarnessId(id) {
  const s = String(id ?? '');
  if (s.startsWith('scripted-')) return UUID.test(s.slice(9)) ? { family: 'scripted', script: s.slice(9) } : null;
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
  return CATALOG.harnesses.map((h) => ({ ...h }));
}

export function getHarness(id) {
  const found = CATALOG.harnesses.find((h) => h.id === id);
  if (!found) throw new Error(`Unknown canonical harness id ${JSON.stringify(id)}`);
  return { ...found };
}
