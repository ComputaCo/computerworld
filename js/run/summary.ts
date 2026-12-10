// An experiment's summary from its arms' traces (scripts/run/experiment.py
// summarize, preregistration, compare): per-arm outcomes and checks, paired effects
// against the first arm, per-round divergence, and the common-random-numbers check.

import { dumps, get, pyEq, sorted } from "./py.ts";
import { sha256Hex } from "./sha256.ts";
import type { Plan } from "./compile.ts";

/** A hash of what was decided before the run: outcomes, checks and arms. */
export function preregistration(spec: any): string {
  const material: Record<string, unknown> = {};
  for (const k of ["outcomes", "checks", "interventions"]) material[k] = get(spec, k);
  return sha256Hex(dumps(material, true));
}

export interface SummaryInput {
  /** The prefix runner's trace (boot and the rounds before the fork). */
  prefix: any[];
  /** Each arm's trace from the fork on, in arm order (the first is the control). */
  arms: Record<string, any[]>;
  /** Rounds in a run (ArmRunner.rounds). */
  rounds: number;
  /** The round the arms forked at. */
  forkAt: number;
  /** Outcomes measured now, for an arm that ran no round (Python: run.measure()). */
  measure?: (arm: string) => Record<string, number>;
}

type Key = string; // round \0 person \0 step

function decisionKey(r: any): Key {
  return `${r.round}\u0000${r.person}\u0000${r.step}`;
}

export function summarize(plan: Plan, input: SummaryInput): any {
  const spec = plan.spec;
  const ids = Object.keys(input.arms);
  const control = ids[0];
  const ends: Record<string, Map<number, any>> = {};
  const decisions: Record<string, Map<Key, any>> = {};
  const activations: Record<string, number> = {};
  for (const [arm, records] of Object.entries(input.arms)) {
    ends[arm] = new Map(records.filter((r) => r.type === "round_end").map((r) => [r.round, r]));
    decisions[arm] = new Map(records.filter((r) => r.type === "decision").map((r) => [decisionKey(r), r]));
    activations[arm] = records.filter((r) => r.type === "activate").length;
  }
  const boot = input.prefix.find((r) => r.type === "boot");
  const summary: any = {
    run: plan.id, seed: plan.seed, people: plan.people.length, rounds: input.rounds, fork_at: input.forkAt,
    uncompiled: plan.uncompiled, preregistration: preregistration(spec), clock: boot?.clock ?? "advance",
    prefix: input.prefix.filter((r) => r.type === "round_end").map((r) => ({ round: r.round, state_hash: r.state_hash })),
    arms: {},
  };
  const block = get(spec, "outcomes", {});
  const preregistered: any[] = get(block, "preregistered", []);
  for (const arm of ids) {
    const rounds = sorted(ends[arm].keys());
    const final = rounds.length ? ends[arm].get(rounds[rounds.length - 1]) : null;
    const outcomes = final ? final.metrics : (input.measure?.(arm) ?? {});
    const perRound: Record<string, any> = {};
    for (const r of rounds) perRound[String(r)] = ends[arm].get(r).metrics;
    const checks: Record<string, boolean> = {};
    for (const c of get(spec, "checks", [])) {
      const v = final ? final.metrics[c.id] : 0;
      checks[c.id] = get(c, "min", -Infinity) <= v && v <= get(c, "max", Infinity);
    }
    summary.arms[arm] = {
      outcomes, per_round: perRound, state_hashes: rounds.map((r) => ends[arm].get(r).state_hash),
      aligned: [...ends[arm].values()].every((e) => e.aligned), decisions: decisions[arm].size,
      activations: activations[arm],
      actions: [...decisions[arm].values()].reduce((n, d) => n + (d.steps ?? []).length, 0),
      checks,
    };
  }
  // Paired outcomes against the first arm.
  summary.effects = {};
  for (const item of [...preregistered, ...get(block, "secondary", [])]) {
    const base = summary.arms[control].outcomes[item.id];
    const arms: Record<string, any> = {};
    for (const a of ids) {
      const value = summary.arms[a].outcomes[item.id];
      arms[a] = { value, difference: value - base };
    }
    summary.effects[item.id] = {
      direction: get(item, "direction"), preregistered: preregistered.some((p) => pyEq(p, item)), arms,
    };
  }
  // Divergence and the common-random-numbers property.
  summary.divergence = {};
  summary.crn = {};
  for (const arm of ids.slice(1)) {
    const rows: any[] = [];
    const reached = new Set<string>();
    const keys = new Set([...decisions[control].keys(), ...decisions[arm].keys()]);
    for (const r of sorted(ends[control].keys())) {
      const a = ends[control].get(r);
      const b = ends[arm].get(r);
      if (!b) continue;
      for (const key of keys) {
        const [round, person] = key.split("\u0000");
        if (Number(round) !== r) continue;
        const x = decisions[control].get(key);
        const y = decisions[arm].get(key);
        if (!x || !y || x.screen !== y.screen || x.input !== y.input) reached.add(person);
      }
      const screens = Object.keys(a.screens).filter((p) => a.screens[p] !== b.screens[p]);
      rows.push({
        round: r, same_state: a.state_hash === b.state_hash, screens_differ: screens.length,
        people_reached: reached.size, reached: sorted(reached),
      });
    }
    summary.divergence[arm] = rows;
    let pairs = 0;
    let sameScreen = 0;
    let sameInput = 0;
    let sameResponse = 0;
    const mismatches: any[] = [];
    for (const [key, x] of decisions[control]) {
      const y = decisions[arm].get(key);
      if (!y) continue;
      pairs += 1;
      if (x.screen === y.screen) sameScreen += 1;
      if (x.input !== undefined && x.input !== null && x.input === y.input) {
        sameInput += 1;
        if (pyEq(x.decision, y.decision) && pyEq(x.gesture ?? null, y.gesture ?? null)) sameResponse += 1;
        else {
          const [round, person, step] = key.split("\u0000");
          mismatches.push([Number(round), person, Number(step)]);
        }
      }
    }
    const untouched = plan.people.map((p) => p.id).filter((p) => !reached.has(p));
    summary.crn[arm] = {
      paired_decisions: pairs, same_screen: sameScreen, same_input: sameInput,
      same_decision_given_same_input: sameResponse, violations: sorted(mismatches),
      people_never_reached: untouched.length, holds: mismatches.length === 0,
    };
  }
  return summary;
}

/** Differences between two summaries in everything a replay must reproduce. */
export function compare(summary: any, expected: any): string[] {
  const problems: string[] = [];
  if (!pyEq(summary.prefix, expected.prefix)) problems.push("prefix state hashes differ");
  for (const [arm, data] of Object.entries(expected.arms) as [string, any][]) {
    const got = summary.arms[arm];
    if (!got) {
      problems.push(`arm ${arm} missing`);
      continue;
    }
    if (!pyEq(got.state_hashes, data.state_hashes)) problems.push(`arm ${arm}: state hashes differ`);
    if (!pyEq(got.outcomes, data.outcomes)) problems.push(`arm ${arm}: outcomes differ`);
    if (got.decisions !== data.decisions) problems.push(`arm ${arm}: decision counts differ`);
  }
  return problems;
}
