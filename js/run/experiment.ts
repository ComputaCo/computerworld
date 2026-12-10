// A matched-fork experiment in one process (experiment.py run_experiment), as the
// Durable Objects run it spread out: a prefix arm boots and runs to fork_at; each arm
// is a new World that imports the prefix's snapshot, plus a copy of the prefix
// runner's state, with its ops applied; every arm then runs to the horizon. This is
// the reference the coordinator follows, and what the tests run.

import { ArmRunner } from "./runner.ts";
import type { Journal, Pending, RunnerOptions, WorldLike } from "./runner.ts";
import { duration } from "./compile.ts";
import type { Plan } from "./compile.ts";
import { get } from "./py.ts";
import { preregistration, summarize } from "./summary.ts";

/** `fork_at` as a round: an integer, or a duration from the start ("+2h"). */
export function roundOf(value: unknown, quantum: number): number {
  if (typeof value === "number") return value;
  return Math.floor(duration(String(value).replace(/^\++/, "")) / quantum);
}

export interface ExperimentOptions extends RunnerOptions {
  /** A new World over the compiled definition: new World(definition, String(seed)). */
  createWorld: () => WorldLike;
  journal?: Journal | null;
  /** Stop after this many rounds (a short trial), like --rounds. */
  rounds?: number;
}

export async function runExperiment(plan: Plan, opts: ExperimentOptions): Promise<{ summary: any; traces: Record<string, any[]>; pending: Pending[]; runners: Record<string, ArmRunner> }> {
  const spec = plan.spec;
  const design = get(spec, "interventions") || { design: "matched_fork", arms: [{ id: "baseline" }] };
  if (get(design, "design", "matched_fork") !== "matched_fork") throw new Error(`unknown design ${design.design}`);
  const started = Date.now();
  const prefixTrace: any[] = [{
    type: "preregistration", hash: preregistration(spec), outcomes: get(spec, "outcomes"),
    arms: design.arms.map((a: any) => a.id),
  }];
  const pending: Pending[] = [];
  const base = new ArmRunner(plan, "prefix", opts.createWorld(), null, opts);
  if (opts.rounds) base.rounds = opts.rounds;
  prefixTrace.push(...base.boot().trace);
  const forkAt = roundOf(get(design, "fork_at", 0), base.quantum);
  while (base.round < forkAt) {
    const result = await base.runRound(base.round, opts.journal);
    prefixTrace.push(...result.trace);
    pending.push(...result.pending);
  }
  const snapshot = base.world.exportSnapshot();
  const state = base.state();
  const traces: Record<string, any[]> = {};
  const runners: Record<string, ArmRunner> = {};
  for (const arm of design.arms) {
    const world = opts.createWorld();
    world.importSnapshot(snapshot);
    const runner = ArmRunner.restore(plan, arm.id, world, state, opts);
    runner.rounds = base.rounds;
    traces[arm.id] = runner.applyArmOps(get(arm, "ops", [])).trace;
    runners[arm.id] = runner;
  }
  for (const [id, runner] of Object.entries(runners)) {
    while (runner.round < runner.rounds) {
      const result = await runner.runRound(runner.round, opts.journal);
      traces[id].push(...result.trace);
      pending.push(...result.pending);
    }
  }
  const summary = summarize(plan, {
    prefix: prefixTrace, arms: traces, rounds: base.rounds, forkAt: base.round,
    measure: (arm) => runners[arm].measure(),
  });
  summary.elapsed_s = Math.round((Date.now() - started) / 100) / 10;
  return { summary, traces: { prefix: prefixTrace, ...traces }, pending, runners };
}
