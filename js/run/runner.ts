// One arm of a run on the world clock (scripts/run/runner.py, Run).
//
// Round r owns the ticks [base + r·quantum, base + (r+1)·quantum). At its start the
// injections due are written and the work whose trigger fired is projected; then the
// people active this round act one after another, the k-th in the round's order at
// exactly base + r·quantum + (k+1)·slot. Activation and order are drawn from named
// streams of the seed alone, so every arm activates the same people at the same ticks.
//
// An ArmRunner owns one World (one Durable Object). Its state() is JSON: a fork is the
// world's exportSnapshot() (bytes) imported into a new World, plus that JSON given to a
// new ArmRunner over it (sessions are reconnected with world.session(id)).
//
// Language-model people are served from a journal only. A journal miss does not call
// a model: the person stops for this activation and runRound returns a `pending`
// entry with the prompt and its key. The round is then incomplete; the caller answers
// the pending prompts into the journal, restores the checkpoint it took before the
// round, and runs the round again (see `checkpoint`).
//
// A person decided by a harness (`policy.kind: "harness"`, docs/harnesses.md) is not decided
// here: their activation pauses the round and runRound returns the `turn` to take. The caller
// runs the agent loop (computatrum's createAgent, the one a hosted agent runs) over the
// person's session, records each action with turnAct and the end with endTurn, and calls
// runRound again, which goes on with the next person of the round. The pause is in the
// runner's state, so a checkpoint taken after the turn resumes there.

import { evaluate, Context } from "./metrics.ts";
import { controlIndex, firstObject, gestureFor, messagesFor, observe } from "./observe.ts";
import type { Message } from "./observe.ts";
import { deepCopy, dumps, get, pyEq, pyRound, pyStr, sorted, splitlines, truthy } from "./py.ts";
import { sha256Hex } from "./sha256.ts";
import { Stream, u64, uniform } from "./streams.ts";
import { SpecError, duration } from "./compile.ts";
import type { Instantiate, Plan } from "./compile.ts";
import { serveAsks, wakeAll } from "./asks.ts";
import type { Serving } from "./asks.ts";

/** The engine's actor handle (Environment in the binding). */
export interface EnvironmentLike {
  readonly id: string;
  step(actions: any): any;
  scene(width: number, height: number): any;
}

/** The parts of the engine's World (the Wasm binding's owner handle) the runner uses. */
export interface WorldLike {
  environment(config: any): EnvironmentLike;
  session(id: string): EnvironmentLike;
  perform(session: string, gesture: any, options: any): any;
  project(sessions: any, instance: any, options: any): any;
  stage(instance: any): void;
  inspect(): any;
  stateHash(): string;
  tick(): string | number | bigint;
  advance?(ticks: any): void;
  serviceState(service: string): any;
  patchServiceState(service: string, patch: any): void;
  /** Tell a service something under a token: `wake`, or `ask:<id>` with a model's reply. */
  tellService?(service: string, token: string, data: any, actor?: string): void;
  exportSnapshot(): Uint8Array;
  importSnapshot(bytes: Uint8Array): void;
}

/** Model replies by key: a Map from the journal file's lines works. */
export interface Journal {
  get(key: string): string | { reply: string } | undefined | null;
}

export interface Pending {
  arm: string;
  round: number;
  person: string;
  key: string;
  sample: number;
  model: string;
  messages: Message[];
  /** A service's question says how the model reasons: `none` or an effort. A person's is the caller's default. */
  effort?: string;
}

export interface RoundResult {
  /** null while the round waits for a harness person's turn. */
  roundEnd: any;
  trace: any[];
  pending: Pending[];
  journal: { hits: number; misses: number };
  /** The harness turn the round waits for, when it waits for one. */
  turn?: Turn;
}

/** A harness person's turn: who acts, on which session and screen, with which harness, and for what. */
export interface Turn {
  arm: string;
  round: number;
  person: string;
  session: string;
  machine: string;
  width: number;
  height: number;
  harness: string;
  /** The task the loop is given: the person's persona, rules and intent. */
  task: string;
  /** The most decisions the loop takes in this turn. */
  max_steps: number;
}

/** Where a round paused for a harness turn: the next person in its order, and the person acting (null once their turn ended). */
export interface Paused {
  round: number;
  next: number;
  aligned: boolean;
  person: string | null;
  acted: number;
}

export interface PersonState {
  id: string;
  rules: string[];
  policy: any;
  memory: string[];
  considered: string[];
  asked: Record<string, number>;
  actions: number;
  activations: number;
  session: string | null;
  persona: string;
}

export interface RunnerState {
  arm: string;
  round: number;
  base_tick: number;
  can_advance: boolean;
  people: Record<string, PersonState>;
  work_done: Record<string, { round: number; completed: boolean; verified: boolean }>;
  /** Present only while a round is paused for a harness turn. */
  paused?: Paused;
}

export interface RunnerOptions {
  /** computerworld.instantiate, for `procedure` people and work items. */
  instantiate?: Instantiate;
}

const sha = sha256Hex;
const CONTROL_LINE = /^\[(\d+)\] (\S+) "(.*?)"/;

/** The RFC 7386 merge patch that turns `before` into `after`. */
export function mergeDiff(before: any, after: any): any {
  const dict = (v: any) => v !== null && typeof v === "object" && !Array.isArray(v);
  if (!(dict(before) && dict(after))) return after;
  const patch: Record<string, any> = {};
  for (const k of Object.keys(before)) if (!(k in after)) patch[k] = null;
  for (const [k, v] of Object.entries(after)) {
    if (!(k in before)) patch[k] = v;
    else if (!pyEq(before[k], v)) patch[k] = mergeDiff(before[k], v);
  }
  return patch;
}

/** A per-round activation chance: a number, 24 hourly numbers, or
 * hours(9-12:0.6, 13-18:0.5, else:0.02). */
export function propensity(rule: any, hour: number): number {
  if (rule === null || rule === undefined) return 1.0;
  if (typeof rule === "number") return rule;
  if (Array.isArray(rule)) return Number(rule[hour % 24]);
  const match = /^\s*hours\((.*)\)\s*$/s.exec(String(rule));
  if (!match) throw new SpecError(`unknown propensity ${JSON.stringify(rule)}`);
  let fallback = 0.0;
  for (const part of match[1].split(",")) {
    const [rawSpan, value] = part.split(":");
    const span = rawSpan.trim();
    if (span === "else") {
      fallback = Number(value);
      continue;
    }
    const [lo, hi] = span.includes("-") ? span.split("-").map((x) => parseInt(x, 10)) : [parseInt(span, 10), parseInt(span, 10)];
    if (lo <= hour && hour <= hi) return Number(value);
  }
  return fallback;
}

/** The journal key: sha256 of (model, prompt messages) and, for the n-th time one
 * person meets the same prompt (n > 0), n — as runner.Model.key computes it. */
export function journalKey(model: string, messages: Message[], sample = 0): string {
  return sha(dumps(sample ? [model, messages, sample] : [model, messages], true));
}

/** journal.jsonl text as a Journal. */
export function parseJournal(text: string): Map<string, string> {
  const map = new Map<string, string>();
  for (const line of text.split("\n")) {
    if (!line.trim()) continue;
    const entry = JSON.parse(line);
    map.set(entry.key, entry.reply);
  }
  return map;
}

export function replyOf(entry: string | { reply: string } | undefined | null): string | undefined {
  if (entry === undefined || entry === null) return undefined;
  return typeof entry === "string" ? entry : entry.reply;
}

export class ArmRunner {
  plan: Plan;
  arm: string;
  world: WorldLike;
  options: RunnerOptions;
  quantum: number;
  slot: number;
  rounds: number;
  startMinutes: number;
  perActivation: number;
  perSession: number;
  context: Context;
  workMode: string;
  workSeed: number | null;
  /** The services whose questions this run's model answers, and how (the spec's `asks`). */
  askServices: string[];
  askModel: string | null;
  askEffort: string;
  askCap: number;
  round: number;
  baseTick: number;
  canAdvance: boolean;
  people: Record<string, PersonState>;
  workDone: RunnerState["work_done"];
  paused: Paused | null;
  private byId: Map<string, any>;
  private records: any[];
  private pending: Pending[];
  private journal: Journal | null;
  private hits: number;
  private misses: number;
  private asksServing: Serving | null = null;

  constructor(plan: Plan, armId: string, world: WorldLike, state?: RunnerState | null, options: RunnerOptions = {}) {
    this.plan = plan;
    this.arm = armId;
    this.world = world;
    this.options = options;
    const spec = plan.spec;
    const clock = get(spec, "clock", {});
    this.quantum = duration(get(clock, "quantum", "1h"));
    this.slot = duration(get(clock, "slot", "2m"));
    this.rounds = Math.trunc(get(clock, "rounds") || Math.floor(duration(get(clock, "horizon", "8h")) / this.quantum));
    const start = /T(\d\d):(\d\d)/.exec(get(clock, "start", "T09:00"));
    this.startMinutes = start ? Number(start[1]) * 60 + Number(start[2]) : 9 * 60;
    const operation = get(spec, "operation", {});
    this.perActivation = Math.trunc(get(operation, "max_actions_per_activation", 4));
    this.perSession = Math.trunc(get(operation, "max_actions_per_session", 2 ** 30));
    this.workMode = get(operation, "work_mode", "gui");
    this.workSeed = get(operation, "work_seed");
    const asks = get(spec, "asks") || {};
    this.askServices = [...(get(asks, "services") || [])];
    this.askModel = get(asks, "model") || null;
    this.askEffort = get(asks, "reasoning", "none");
    this.askCap = Math.trunc(get(asks, "max_per_round", 60));
    this.context = new Context(plan);
    this.byId = new Map(plan.people.map((p) => [p.id, p]));
    this.round = state?.round ?? 0;
    this.baseTick = state?.base_tick ?? 0;
    this.canAdvance = state?.can_advance ?? typeof world.advance === "function";
    this.people = state ? deepCopy(state.people) : {};
    this.workDone = state ? deepCopy(state.work_done) : {};
    this.paused = state?.paused ? deepCopy(state.paused) : null;
    this.records = [];
    this.pending = [];
    this.journal = null;
    this.hits = 0;
    this.misses = 0;
  }

  /** A runner over a world restored from a snapshot (a fork, or a restart of the
   * Durable Object): every person's session is reconnected with world.session(id). */
  static restore(plan: Plan, armId: string, world: WorldLike, state: RunnerState, options: RunnerOptions = {}): ArmRunner {
    const runner = new ArmRunner(plan, armId, world, state, options);
    for (const person of Object.values(runner.people)) if (person.session) world.session(person.session);
    return runner;
  }

  /** The runner's state as JSON, to persist or to copy across a fork. */
  state(): RunnerState {
    return deepCopy({
      arm: this.arm, round: this.round, base_tick: this.baseTick, can_advance: this.canAdvance,
      people: this.people, work_done: this.workDone, ...(this.paused ? { paused: this.paused } : {}),
    });
  }

  /** The world's snapshot and the runner's state: what restores this arm exactly. */
  checkpoint(): { snapshot: Uint8Array; state: RunnerState } {
    return { snapshot: this.world.exportSnapshot(), state: this.state() };
  }

  /** Back to a checkpoint (the world's snapshot imported into this arm's world). */
  restoreCheckpoint(checkpoint: { snapshot: Uint8Array; state: RunnerState }): void {
    this.world.importSnapshot(checkpoint.snapshot);
    const s = checkpoint.state;
    this.round = s.round;
    this.baseTick = s.base_tick;
    this.canAdvance = s.can_advance;
    this.people = deepCopy(s.people);
    this.workDone = deepCopy(s.work_done);
    this.paused = s.paused ? deepCopy(s.paused) : null;
  }

  private write(record: any): void {
    this.records.push(record);
  }

  private take(): any[] {
    const out = this.records;
    this.records = [];
    return out;
  }

  // -- boot -----------------------------------------------------------------------

  /** Grant every person with a device their session, launch the apps they open, and
   * record the base tick. The world must be new: World(definition, plan.seed). */
  boot(): { trace: any[] } {
    const plan = this.plan;
    if (plan.people.length * this.slot >= this.quantum) {
      throw new SpecError(`${plan.people.length} people at one slot of ${this.slot} ticks do not fit a quantum of ${this.quantum}`);
    }
    for (const person of plan.people) {
      const state: PersonState = {
        id: person.id, rules: [...(person.rules ?? [])], policy: deepCopy(get(person, "policy", { kind: "idle" })),
        memory: [], considered: [], asked: {}, actions: 0, activations: 0, session: null, persona: person.persona_text,
      };
      if (person.id in plan.sessions) {
        const env = this.world.environment(plan.sessions[person.id]);
        state.session = env.id;
        for (const machine of person.machines) {
          for (const app of machine.open) {
            env.step([{ family: "application.v1", op: "launch", machine: machine.machine, payload: { kind: app } }]);
          }
        }
      }
      this.people[person.id] = state;
    }
    this.baseTick = this.tick();
    this.canAdvance = typeof this.world.advance === "function";
    this.write({
      type: "boot", arm: this.arm, run: plan.id, seed: plan.seed, tick: this.baseTick,
      state_hash: this.world.stateHash(), people: plan.people.length,
      clock: this.canAdvance ? "advance" : "action-driven", uncompiled: plan.uncompiled,
    });
    return { trace: this.take() };
  }

  tick(): number {
    return Number(this.world.tick());
  }

  private advanceTo(target: number): boolean {
    let now = this.tick();
    if (now < target && this.canAdvance) {
      this.world.advance!(String(target - now));
      now = this.tick();
    }
    return now === target;
  }

  // -- owner writes ---------------------------------------------------------------

  /** Owner writes to service state: each edit is [service, JSON Pointer, value], sent
   * as one RFC 7386 merge patch per service. */
  writeState(edits: [string, string, any][]): void {
    const states = new Map<string, [any, any]>();
    const read = (service: string) => this.world.serviceState(service);
    for (const [service, pointer, value] of edits) {
      if (!states.has(service)) states.set(service, [read(service), null]);
      const [before, after0] = states.get(service)!;
      const after = after0 === null ? deepCopy(before) : after0;
      let node = after;
      const parts = pointer.replace(/^\/+|\/+$/g, "").split("/").map((p) => p.replaceAll("~1", "/").replaceAll("~0", "~"));
      for (const part of parts.slice(0, -1)) {
        if (Array.isArray(node)) node = node[Number(part)];
        else node = (node[part] ??= {});
      }
      const last = parts[parts.length - 1];
      if (Array.isArray(node)) node[Number(last)] = value;
      else node[last] = value;
      states.set(service, [before, after]);
    }
    for (const [service, [before, after]] of states) {
      this.world.patchServiceState(service, mergeDiff(before, after));
    }
  }

  private inject(injection: any): void {
    const post = { ...injection.post, tick: this.tick() };
    this.writeState([[injection.site, `/posts/${post.id}`, post]]);
    this.write({ type: "inject", arm: this.arm, round: this.round, site: injection.site, post: post.id, author: post.author });
  }

  // -- interventions --------------------------------------------------------------

  /** The ids of the people a `select` names (experiment.py select). */
  select(rule: any, salt: string): string[] {
    const chosen: string[] = [];
    for (const person of this.plan.people) {
      const sampled = get(person, "sampled", {});
      let ok = true;
      for (const [key, want] of Object.entries(rule || {})) {
        if (key === "population") ok = ok && person.group === want;
        else if (key === "people") ok = ok && (want as string[]).includes(person.id);
        else if (key === "group") ok = ok && (want === "everyone" || person.group === want);
        else if (key === "fraction") continue;
        else {
          const have = get(sampled, key, get(person.persona, key));
          ok = ok && (Array.isArray(have) ? have.some((h) => pyEq(h, want)) : pyEq(have, want));
        }
      }
      if (ok && rule && "fraction" in rule) ok = uniform(this.plan.seed, `select/${salt}/${person.id}`) < Number(rule.fraction);
      if (ok) chosen.push(person.id);
    }
    return chosen;
  }

  /** An arm's ops (experiment.py apply_ops): append_rule, set_policy, set_state. */
  applyArmOps(ops: any[]): { applied: any[]; trace: any[] } {
    const applied: any[] = [];
    (ops ?? []).forEach((op, index) => {
      const kind = op.op;
      if (kind === "append_rule") {
        const ids = this.select(get(op, "select"), `${this.arm}/${index}`);
        for (const pid of ids) this.people[pid].rules.push(op.text);
        applied.push({ op: kind, people: ids, text: op.text });
      } else if (kind === "set_policy") {
        const ids = this.select(get(op, "select"), `${this.arm}/${index}`);
        for (const pid of ids) Object.assign(this.people[pid].policy, deepCopy(op.set));
        applied.push({ op: kind, people: ids, set: op.set });
      } else if (kind === "set_state") {
        this.writeState([[op.service, op.pointer, op.value]]);
        applied.push({ op: kind, service: op.service, pointer: op.pointer });
      } else {
        throw new SpecError(`arm ${this.arm}: unknown op ${kind}`);
      }
    });
    this.write({ type: "intervention", arm: this.arm, round: this.round, ops: applied, state_hash: this.world.stateHash() });
    return { applied, trace: this.take() };
  }

  // -- one round ------------------------------------------------------------------

  hour(r: number): number {
    return Math.floor((this.startMinutes + Math.floor((r * this.quantum) / 60_000_000)) / 60) % 24;
  }

  active(r: number): string[] {
    const chosen = this.plan.people
      .filter((p) => p.id in this.plan.sessions &&
        uniform(this.plan.seed, `activation/${p.id}`, r) < propensity(get(get(p, "activation") || {}, "propensity"), this.hour(r)))
      .map((p) => p.id);
    return new Stream(this.plan.seed, `order/${r}`).shuffle(sorted(chosen));
  }

  /** Run round `r` (which must be the next one). */
  async runRound(r: number, journal?: Journal | null): Promise<RoundResult> {
    if (r !== this.round) throw new Error(`arm ${this.arm} is at round ${this.round}, not ${r}`);
    this.journal = journal ?? null;
    this.pending = [];
    this.hits = this.misses = 0;
    const roundStart = this.baseTick + r * this.quantum;
    const order = this.active(r);
    const resume = this.paused?.round === r ? this.paused : null;
    this.paused = null;
    let aligned: boolean;
    if (resume) {
      aligned = resume.aligned;
      // A turn the caller never ended (the platform restarted mid-turn): it stopped there.
      if (resume.person) this.writeTurnEnd(resume.person, r, { status: "failed", summary: "The platform restarted during this turn, and it stopped there.", steps: resume.acted, interrupted: true });
    } else {
      aligned = this.advanceTo(roundStart);
      for (const injection of this.plan.injections) if (injection.round === r) this.inject(injection);
      this.runWork(r);
      this.write({ type: "round_start", arm: this.arm, round: r, active: order, tick: this.tick(), aligned });
      if (this.askServices.length) wakeAll(this.world, this.askServices);
    }
    this.asksServing = null;
    for (let k = resume ? resume.next : 0; k < order.length; k++) {
      this.serveAsks(r, roundStart + (k + 1) * this.slot);
      aligned = this.advanceTo(roundStart + (k + 1) * this.slot) && aligned;
      const turn = this.activate(order[k], r);
      if (turn) {
        this.paused = { round: r, next: k + 1, aligned, person: turn.person, acted: 0 };
        return { roundEnd: null, trace: this.take(), pending: this.pending, journal: { hits: this.hits, misses: this.misses }, turn };
      }
    }
    // What is due in the rest of the round, and what its last person asked (AI Mode).
    this.serveAsks(r, roundStart + this.quantum - 1);
    const metrics = this.measure();
    const screens = this.screens();
    const roundEnd = {
      type: "round_end", arm: this.arm, round: r, tick: this.tick(), aligned,
      state_hash: this.world.stateHash(), screens, metrics,
    };
    this.write(roundEnd);
    this.round += 1;
    return { roundEnd, trace: this.take(), pending: this.pending, journal: { hits: this.hits, misses: this.misses } };
  }

  /** What serving the named services' questions needs (src/run/asks.ts), for round `r`. */
  private serving(r: number): Serving {
    return this.asksServing ??= {
      services: this.askServices, model: this.askModel || this.plan.model, effort: this.askEffort, cap: this.askCap,
      asked: 0, waiting: new Set<string>(), journal: this.journal,
      answered: (a) => {
        this.hits += 1;
        this.write({
          type: "ask", arm: this.arm, round: r, service: a.service, ask: a.ask, purpose: a.purpose,
          prompt: a.key.slice(0, 16), input: a.key.slice(0, 16), tick: this.tick(),
        });
      },
      pending: (p, ask) => {
        this.misses += 1;
        this.pending.push({ arm: this.arm, round: r, ...p });
        this.write({ type: "pending", arm: this.arm, round: r, person: p.person, ask, prompt: p.key.slice(0, 16) });
      },
    };
  }

  /** Answer what the services have open, and what comes due up to the tick `until` (runner.py serve_asks). */
  private serveAsks(r: number, until: number): void {
    if (!this.askServices.length) return;
    serveAsks(this.world, this.serving(r), until, this.canAdvance);
  }

  /** Every outcome and check over world.inspect(). */
  measure(): Record<string, number> {
    const inspected = this.world.inspect();
    const out: Record<string, number> = {};
    const block = get(this.plan.spec, "outcomes", {});
    for (const item of [...get(block, "preregistered", []), ...get(block, "secondary", []), ...get(this.plan.spec, "checks", [])]) {
      out[item.id] = evaluate(item.metric, inspected, this.context);
    }
    return out;
  }

  /** Each person's screen digest: a hash of what they would see now. */
  screens(): Record<string, string> {
    const out: Record<string, string> = {};
    for (const person of this.plan.people) {
      const state = this.people[person.id];
      if (!state.session) continue;
      const env = this.world.session(state.session);
      const machine = person.machines[0];
      out[person.id] = sha(observe(env, machine.width, machine.height)[0]).slice(0, 16);
    }
    return out;
  }

  private person(pid: string): any {
    return this.byId.get(pid);
  }

  /** Activate one person; a harness person's activation answers the turn the round waits for. */
  private activate(pid: string, r: number): Turn | null {
    const person = this.person(pid);
    const state = this.people[pid];
    const env = this.world.session(state.session!);
    const machine = person.machines[0];
    state.activations += 1;
    if (truthy(machine.url) && get(person, "refresh", true)) {
      env.step([{ family: "browser.v1", op: "navigate", machine: machine.machine, payload: { url: machine.url } }]);
    }
    const kind = get(state.policy, "kind", "idle");
    const harness = kind === "harness" ? String(get(state.policy, "harness")) : null;
    this.write({ type: "activate", arm: this.arm, round: r, person: pid, policy: kind, ...(harness ? { harness } : {}), tick: this.tick() });
    if (kind === "llm") this.actLlm(person, state, env, machine, r);
    else if (kind === "scripted") this.actScripted(person, state, env, machine, r);
    else if (kind === "procedure" && truthy(get(state.policy, "procedure"))) this.actProcedure(person, state, machine, r);
    else if (harness) {
      const intent = get(state.policy, "intent") || get(person.persona, "goal") || "Do what you would normally do.";
      return {
        arm: this.arm, round: r, person: pid, session: state.session!, machine: machine.machine, width: machine.width, height: machine.height,
        harness, task: `${this.personaOf(state)}\n\nWhat you want to do now: ${intent}`,
        max_steps: Math.max(0, Math.min(this.perActivation, this.perSession - state.actions)),
      };
    }
    return null;
  }

  /** The person's persona with the rules they follow now (an arm's `append_rule` adds to them). */
  private personaOf(state: PersonState): string {
    return !state.rules.length ? state.persona
      : state.persona.split("\nRules you follow:")[0] + "\nRules you follow:\n" + state.rules.map((rule) => `- ${rule}`).join("\n");
  }

  /** The person whose harness turn the round waits for, or null. */
  turnPerson(): string | null {
    return this.paused?.person ?? null;
  }

  /**
   * One action of a harness turn, sent: its trace record is a `decision` like any person's, with
   * no `input` (a harness's answers are not journaled, so the matched-fork check does not pair them).
   */
  turnAct(pid: string, note: { verb: string; intent?: string | null; action: any; screen: string | null }, actions: any[], outcomes: any[]): void {
    const paused = this.paused;
    if (!paused || paused.person !== pid) throw new Error(`${pid} is not taking a turn`);
    const state = this.people[pid];
    state.actions += outcomes.length;
    this.write({
      type: "decision", arm: this.arm, round: paused.round, person: pid, step: paused.acted, screen: note.screen,
      decision: { do: note.verb, ...(note.intent ? { why: note.intent } : {}), harness: get(state.policy, "harness") }, gesture: note.action,
      steps: actions.map((x: any, i: number) => ({ action: `${x.family}:${x.op}`, target: null, scene: null, success: outcomes[i]?.success ?? null })),
      ...(outcomes.some((o: any) => !o.success) ? { error: outcomes.find((o: any) => !o.success)?.error?.code ?? "failed" } : {}),
    });
    paused.acted += 1;
  }

  /** The end of a harness turn: how the loop ended (or why it could not start), in the trace. */
  endTurn(pid: string, result: { status: string; summary: string; steps: number; code?: string }): { trace: any[] } {
    const paused = this.paused;
    if (!paused || paused.person !== pid) throw new Error(`${pid} is not taking a turn`);
    this.writeTurnEnd(pid, paused.round, result);
    paused.person = null;
    return { trace: this.take() };
  }

  /** Records written by turnAct since the last take. */
  turnTrace(): any[] {
    return this.take();
  }

  private writeTurnEnd(pid: string, r: number, result: { status: string; summary: string; steps: number; code?: string; interrupted?: boolean }): void {
    this.write({ type: "turn_end", arm: this.arm, round: r, person: pid, harness: get(this.people[pid].policy, "harness"), ...result, tick: this.tick() });
  }

  private perform(state: PersonState, machine: any, gesture: any, record: any): boolean {
    const options = { width: machine.width, height: machine.height };
    try {
      const steps = this.world.perform(state.session!, gesture, options);
      record.steps = steps.map((s: any) => ({
        action: s.action.family + ":" + s.action.op, target: (s.target || {}).interaction ?? null,
        // A u64 scene digest; a decimal string so the trace stays JSON.
        scene: s.scene === null || s.scene === undefined ? null : String(s.scene), success: s.success ?? null,
      }));
      state.actions += steps.length;
      return true;
    } catch (error) {
      if (gesture.do === "scroll") {
        // Nothing a click reaches is the post itself: wheel over the middle of the screen.
        const payload = { x: Math.floor(machine.width / 2), y: Math.floor(machine.height / 2), delta_y: Math.trunc(get(gesture, "delta_y", 360)), ...options };
        const result = this.world.session(state.session!).step([{ family: "pointer.v1", op: "wheel", machine: machine.machine, payload }]);
        const outcome = result.outcomes[0];
        record.steps = [{ action: "pointer.v1:wheel", target: null, scene: null, success: outcome.success ?? null }];
        state.actions += 1;
        return truthy(outcome.success);
      }
      record.error = error instanceof Error ? error.message : String(error);
      return false;
    }
  }

  private actLlm(person: any, state: PersonState, env: EnvironmentLike, machine: any, r: number): void {
    const intent = get(state.policy, "intent") || get(person.persona, "goal") || "Do what you would normally do.";
    const persona = this.personaOf(state);
    for (let step = 0; step < this.perActivation; step++) {
      if (state.actions >= this.perSession) break;
      const [text, controls] = observe(env, machine.width, machine.height);
      const labels = new Map<number, string>();
      for (const line of splitlines(text)) {
        const m = CONTROL_LINE.exec(line);
        if (m) labels.set(Number(m[1]), m[3]);
      }
      const messages = messagesFor(persona, text, intent, state.memory);
      const prompt = sha(dumps(messages, true));
      const sample = state.asked[prompt] ?? 0;
      const key = journalKey(this.plan.model, messages, sample);
      const reply = replyOf(this.journal?.get(key));
      if (reply === undefined) {
        // No answer yet: this person waits, and the caller asks the model.
        this.misses += 1;
        this.pending.push({ arm: this.arm, round: r, person: person.id, key, sample, model: this.plan.model, messages });
        this.write({ type: "pending", arm: this.arm, round: r, person: person.id, step, prompt: key.slice(0, 16) });
        return;
      }
      this.hits += 1;
      state.asked[prompt] = sample + 1;
      const decision = firstObject(reply);
      const gesture = gestureFor(decision, controls);
      const record: any = {
        type: "decision", arm: this.arm, round: r, person: person.id, step, screen: sha(text).slice(0, 16),
        prompt: key.slice(0, 16), input: key.slice(0, 16), decision, gesture,
      };
      const done = decision.do === "done" || decision.do === "wait";
      let ok = false;
      if (gesture !== null) ok = this.perform(state, machine, gesture, record);
      this.write(record);
      const index = controlIndex(decision);
      const label = index !== null ? labels.get(index) : undefined;
      const what = pyStr(get(decision, "do", "?")) + (label ? ` "${label}"` : "") +
        (decision.do === "type" ? ` "${pyStr(decision.text)}"` : "") + (decision.do === "key" ? ` ${pyStr(decision.key)}` : "");
      const note = ok || done ? "" : " (nothing happened)";
      state.memory.push(`round ${r}: ${what}${note}` + (truthy(get(decision, "why")) ? ` (${pyStr(decision.why)})` : ""));
      if (done) break;
    }
  }

  /** For each post on screen not yet considered, a draw decides repost, like, reply
   * or pass. Parameters: like, repost, reply (chances), reply_text, avoid_repost. */
  private actScripted(person: any, state: PersonState, env: EnvironmentLike, machine: any, r: number): void {
    const params = state.policy;
    let gestures = 0;
    for (let step = 0; step < this.perActivation * 4; step++) {
      if (gestures >= this.perActivation || state.actions >= this.perSession) break;
      const [text, controls] = observe(env, machine.width, machine.height);
      const posts: string[] = [];
      for (const control of controls) {
        const match = /content:(.+)-like$/.exec(control);
        if (match && !posts.includes(match[1])) posts.push(match[1]);
      }
      const fresh = posts.filter((p) => !state.considered.includes(p));
      if (!fresh.length) break;
      const post = fresh[0];
      state.considered.push(post);
      const u = uniform(this.plan.seed, `policy/${person.id}/${post}`, 0);
      let repost = Number(get(params, "repost", 0));
      const like = Number(get(params, "like", 0));
      const reply = Number(get(params, "reply", 0));
      if ((get(params, "avoid_repost", []) as string[]).includes(post)) repost = 0.0;
      let gesture: any;
      if (u < repost) gesture = { do: "click", target: { interaction: `*content:${post}-repost` } };
      else if (u < repost + like) gesture = { do: "click", target: { interaction: `*content:${post}-like` } };
      else if (u < repost + like + reply) gesture = { do: "click", target: { interaction: `*content:${post}-replies` } };
      else continue;
      const record: any = {
        type: "decision", arm: this.arm, round: r, person: person.id, step, screen: sha(text).slice(0, 16),
        decision: { do: gesture.do, post, u: pyRound(u, 6) }, gesture,
        input: sha(dumps([text, params, state.considered], true)).slice(0, 16),
      };
      const ok = this.perform(state, machine, gesture, record);
      if (ok && gesture.target.interaction.endsWith("-replies")) {
        const replyText = get(params, "reply_text", "Is there a source for this?");
        for (const extra of [
          { do: "click", target: { interaction: "*content:reply-text" } },
          { do: "type", text: replyText },
          { do: "click", target: { interaction: "*content:reply-submit" } },
        ]) this.perform(state, machine, extra, record);
      }
      this.write(record);
      gestures += 1;
    }
  }

  private instantiate(procedure: any, seed: bigint | number, overrides: any): any {
    if (!this.options.instantiate) throw new Error("a procedure needs options.instantiate (computerworld.instantiate)");
    return this.options.instantiate(procedure, String(seed), overrides ?? undefined);
  }

  private procedureOf(ref: any): any {
    if (typeof ref !== "string") return ref;
    const procedure = this.plan.procedures?.[ref];
    if (!procedure) throw new Error(`procedure ${ref} is not in the plan`);
    return procedure;
  }

  private actProcedure(person: any, state: PersonState, machine: any, r: number): void {
    const spec = state.policy;
    let procedure = deepCopy(this.procedureOf(spec.procedure));
    procedure = { ...procedure, machine: procedure.machine || machine.machine };
    const seed = u64(this.plan.seed, `procedure/${person.id}`, r);
    const instance = this.instantiate(procedure, seed, get(spec, "overrides"));
    this.world.stage(instance);
    const demo = this.world.project(state.session, instance, { width: machine.width, height: machine.height, ...get(spec, "options", {}) });
    state.actions += demo.steps.length;
    this.write({
      type: "procedure", arm: this.arm, round: r, person: person.id, procedure: procedure.id, seed: seed.toString(),
      completed: demo.completed, passed: demo.verification.passed, steps: demo.steps.length, state_hash: demo.state_hash,
    });
  }

  // -- work -----------------------------------------------------------------------

  private triggered(item: any, r: number): boolean {
    const trigger = item.trigger;
    if ("round" in trigger) return trigger.round <= r;
    if ("procedure" in trigger) {
      const done = this.workDone[trigger.procedure];
      return Boolean(done && done[trigger.event === "verified" ? "verified" : "completed"]);
    }
    return this.messageArrived(trigger);
  }

  private names(pid: string): Set<string> {
    const person = this.person(pid);
    return new Set([person.actor, ...Object.values(person.accounts ?? {}) as string[]]);
  }

  private messageArrived(trigger: any): boolean {
    const services = this.world.inspect().state.services;
    const state = get(get(services, trigger.service) || {}, "state") || {};
    const senders = truthy(get(trigger, "from")) ? this.names(trigger.from) : null;
    const recipients = truthy(get(trigger, "to")) ? this.names(trigger.to) : null;
    let mention: Set<string> | null = null;
    if (truthy(get(trigger, "mentions"))) {
      mention = this.byId.has(trigger.mentions)
        ? new Set([...this.names(trigger.mentions)].map((n) => n.toLowerCase()))
        : new Set([String(trigger.mentions).toLowerCase()]);
    }
    let messages: any;
    if (truthy(get(trigger, "channel"))) {
      const channel = get(get(state, "channels") || {}, trigger.channel.replace(/^#+/, "")) || {};
      messages = get(channel, "messages", []);
    } else {
      messages = get(state, "messages", {});
      messages = Array.isArray(messages) ? messages : messages && typeof messages === "object" ? Object.values(messages) : messages;
    }
    for (const message of messages ?? []) {
      if (!message || typeof message !== "object" || Array.isArray(message)) continue;
      const sender = message.sender || message.from || message.author;
      if (senders !== null && !senders.has(sender)) continue;
      if (recipients !== null) {
        const to = new Set<string>([...(message.to || []), ...(message.cc || [])]);
        const boxes = message.mailboxes || {};
        const inbox = Object.entries(boxes).filter(([, box]: [string, any]) => (box.folders || []).includes("inbox")).map(([who]) => who);
        if (![...recipients].some((x) => to.has(x) || inbox.includes(x))) continue;
      }
      if (mention !== null) {
        const text = pyStr(message.text || message.body || "").toLowerCase();
        if (![...mention].some((m) => text.includes(m))) continue;
      }
      return true;
    }
    return false;
  }

  private closeWindows(pid: string): number {
    const state = this.people[pid];
    const person = this.person(pid);
    const env = this.world.session(state.session!);
    const machine = person.machines[0];
    let closed = 0;
    for (const window of env.scene(machine.width, machine.height).windows ?? []) {
      const result = env.step([{ family: "application.v1", op: "close", machine: machine.machine, payload: { window: window.id } }]);
      closed += truthy(result.outcomes[0].success) ? 1 : 0;
    }
    return closed;
  }

  private runWork(r: number): void {
    for (;;) {
      const ready = (this.plan.work ?? []).filter((i) => !(i.id in this.workDone) && this.triggered(i, r));
      if (!ready.length) return;
      const next = sorted(ready, (i) => [("round" in i.trigger) ? 0 : 1, i.order])[0];
      this.doWork(next, r);
    }
  }

  private doWork(item: any, r: number): void {
    const procedure = { ...item.procedure };
    const owner = this.person(item.owner);
    if (!truthy(procedure.roles) && !truthy(procedure.machine)) procedure.machine = owner.machines[0].machine;
    const seed = item.seed !== null && item.seed !== undefined ? BigInt(item.seed)
      : this.workSeed !== null && this.workSeed !== undefined ? BigInt(this.workSeed) : u64(this.plan.seed, `work/${item.id}`);
    const instance = this.instantiate(procedure, seed, truthy(item.overrides) ? item.overrides : null);
    this.world.stage(instance);
    const people = sorted(new Set(Object.values(item.roles) as string[]));
    const closed: Record<string, number> = {};
    for (const pid of people) closed[pid] = this.closeWindows(pid);
    let sessions: any;
    if (truthy(procedure.roles)) {
      sessions = {};
      for (const [role, pid] of Object.entries(item.roles) as [string, string][]) sessions[role] = this.people[pid].session;
    } else sessions = this.people[item.owner].session;
    const machine = owner.machines[0];
    const demo = this.world.project(sessions, instance, { width: machine.width, height: machine.height, mode: item.mode || this.workMode });
    const verified = demo.verification.passed;
    this.workDone[item.id] = { round: r, completed: demo.completed, verified };
    for (const pid of people) {
      this.people[pid].actions += demo.steps.filter((step: any) => step.session === this.people[pid].session).length;
    }
    this.write({
      type: "work", arm: this.arm, round: r, procedure: item.id, roles: item.roles, trigger: item.trigger,
      seed: seed.toString(), closed_windows: closed, completed: demo.completed, verified, failure: demo.failure ?? null,
      failed_checks: demo.verification.checks.map((c: any, i: number) => [c, i]).filter(([c]: any) => !c.passed).map(([c, i]: any) => c.name || c.check || i),
      actions: demo.counts?.actions ?? null, state_hash: demo.state_hash,
    });
  }
}


