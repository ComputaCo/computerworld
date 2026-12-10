// A service's questions for a model, answered (docs/runs.md § Services that ask;
// scripts/run/runner.py answer_open and serve_asks).
//
// A service that asks keeps two things in its state: `asks`, the open questions by id
// ({purpose, model?, as?, messages}), and `wake_at`, the earliest tick at which telling it
// `wake` would do something (a person's look, a plan, another site's answer). Whoever
// serves it answers what is open from a journal, tells each reply (`ask:<id>`, on behalf of
// the person the question names in `as`), and moves the clock to each `wake_at` in turn.
// A run's runner does this inside its rounds; an environment with no run does it
// through POST /v1/environments/{id}/asks (src/world.ts asksServe).

import type { Message } from "./observe.ts";
import { get, sorted } from "./py.ts";
import { journalKey, replyOf } from "./runner.ts";
import type { Journal, Pending } from "./runner.ts";

/** The parts of the engine's World that serving asks uses. */
export interface AskWorld {
  serviceState?(service: string): any;
  tellService?(service: string, token: string, data: any, actor?: string): void;
  tick(): string | number | bigint;
  advance?(ticks: any): void;
}

/** One serving: whose questions, with which model, and what has been answered so far. */
export interface Serving {
  services: string[];
  model: string;
  /** How the model reasons: `none`, or an effort. */
  effort: string;
  /** The most questions answered in this serving. */
  cap: number;
  asked: number;
  /** Questions the journal had no reply for: left open, and not asked twice. */
  waiting: Set<string>;
  journal: Journal | null;
  /** A hosted serving with no run stops at a miss instead of going on in time. */
  stopOnPending?: boolean;
  answered(record: { service: string; ask: string; purpose: string | null; key: string }): void;
  pending(p: Omit<Pending, "arm" | "round">, ask: string): void;
}

const need = (world: AskWorld) => {
  if (!world.tellService || !world.serviceState) throw new Error("this engine build cannot answer a service's questions");
};

/** Tell every named service that time has passed. */
export function wakeAll(world: AskWorld, services: string[]): void {
  need(world);
  for (const service of services) world.tellService!(service, "wake", {});
}

/** Answer what the services have open now, reading again while a reply raised the next question. */
export function answerOpen(world: AskWorld, sv: Serving): number {
  need(world);
  let total = 0;
  for (let pass = 0; pass < 8; pass++) {
    let answered = 0;
    for (const service of sv.services) {
      const asks = get(world.serviceState!(service), "asks") || {};
      for (const id of sorted(Object.keys(asks))) {
        if (sv.asked >= sv.cap) break;
        if (sv.waiting.has(`${service}/${id}`)) continue;
        const ask = asks[id];
        const messages: Message[] = ask.messages.map((m: any) => ({ role: m.role, content: m.content }));
        const model = ask.model || sv.model;
        const key = journalKey(model, messages, 0);
        const reply = replyOf(sv.journal?.get(key));
        sv.asked += 1;
        if (reply === undefined) {
          // No answer yet: the question stays open, and the caller asks the model.
          sv.waiting.add(`${service}/${id}`);
          sv.pending({ person: `service:${service}`, key, sample: 0, model, messages, effort: sv.effort }, id);
          continue;
        }
        world.tellService!(service, `ask:${id}`, { reply }, ask.as || undefined);
        sv.answered({ service, ask: id, purpose: get(ask, "purpose", null), key });
        answered += 1;
      }
    }
    if (!answered) break;
    total += answered;
  }
  return total;
}

/** The earliest `wake_at` among the services, and which are due by then; null when none plans anything. */
function nextWake(world: AskWorld, services: string[]): { at: number; due: Array<[number, string]> } | null {
  const due: Array<[number, string]> = [];
  for (const service of services) {
    const at = Number(get(world.serviceState!(service), "wake_at") || 0);
    if (at) due.push([at, service]);
  }
  if (!due.length) return null;
  return { at: Math.min(...due.map(([at]) => at)), due };
}

/**
 * Answer what is open, then move the clock to each tick at which a service says something is
 * due, up to `until` (a tick; null: do not move the clock): there it is told `wake`, and what
 * it then asks is answered. So a reply comes at its own time, not when a round starts.
 */
export function serveAsks(world: AskWorld, sv: Serving, until: number | null, canAdvance: boolean): void {
  let last = -1;
  for (let i = 0; i < 64; i++) {
    answerOpen(world, sv);
    if (until === null || !canAdvance || (sv.stopOnPending && sv.waiting.size)) return;
    const next = nextWake(world, sv.services);
    if (!next || next.at > until || next.at <= last) return;
    last = next.at;
    const now = Number(world.tick());
    if (next.at > now) world.advance!(String(next.at - now));
    for (const [at, service] of next.due) if (at <= Number(world.tick())) world.tellService!(service, "wake", {});
  }
}
