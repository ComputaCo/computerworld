// The run runner, ported from scripts/run/ to run inside a Durable Object.
// docs/runs.md describes the spec, the rounds and the matched-fork design.

export { compileRun, duration, fill, generateEdges, mergePatch, sampleParams, samplePopulation, SpecError } from "./compile.ts";
export type { CompileOptions, Instantiate, Plan } from "./compile.ts";
export { ArmRunner, journalKey, mergeDiff, parseJournal, propensity } from "./runner.ts";
export type { EnvironmentLike, Journal, Paused, Pending, PersonState, RoundResult, RunnerOptions, RunnerState, Turn, WorldLike } from "./runner.ts";
export { Context, check as checkMetric, evaluate as evaluateMetric } from "./metrics.ts";
export { compare, preregistration, summarize } from "./summary.ts";
export type { SummaryInput } from "./summary.ts";
export { roundOf, runExperiment } from "./experiment.ts";
export type { ExperimentOptions } from "./experiment.ts";
export { firstObject, gestureFor, messagesFor, observe, SYSTEM } from "./observe.ts";
export { Stream, u64, uniform } from "./streams.ts";
export { sha256Hex } from "./sha256.ts";
export { dumps as pythonJsonDumps } from "./py.ts";
