import type { CanonicalAction, CanonicalDecision, CanonicalObservation } from './action.d.mts';

export type HarnessRunMode = 'local' | 'scripted' | 'remote' | 'compiled';
export type CanonicalHarnessKind = 'vlm' | 'compiled' | 'neurosymbolic' | 'energy' | 'scripted' | 'persona' | 'custom';

export interface HarnessLatency {
  cold_s: number;
  per: string;
}

export interface HarnessSend {
  what: string;
  to: string;
}

export interface HarnessLicence {
  name: string;
  of: string;
  url?: string;
}

export interface HarnessFacts {
  runs: HarnessRunMode;
  emits: string[] | null;
  sends: HarnessSend[];
  latency: HarnessLatency | null;
  hears: boolean;
  budget_s: number;
  requires: string[];
  licence: HarnessLicence | null;
}

export interface HarnessCatalogEntry {
  id: string;
  name: string;
  kind: CanonicalHarnessKind;
  owner: 'system' | string;
  base_id: string | null;
  family: string;
  version: string;
  effort: string;
  title: string;
  summary: string;
  runs: HarnessRunMode;
  emits: string[] | null;
  latency: HarnessLatency | null;
  budget_s: number;
  requires: string[];
  licence: HarnessLicence | null;
  pixels: boolean;
  chooser?: string | null;
  config: Record<string, unknown>;
}

export type ParsedHarnessId =
  | { family: 'scripted'; kind: 'scripted'; script: string }
  | { family: 'vlm' | 'compiled' | 'neurosymbolic' | 'energy' | 'persona'; kind: 'vlm' | 'compiled' | 'neurosymbolic' | 'energy' | 'persona'; uuid: string }
  | { family: string; version: string; effort: string };

export interface HarnessExecutor {
  decide(record: Record<string, unknown>, observation: CanonicalObservation, context?: Record<string, unknown>): Promise<CanonicalDecision | any>;
}

export declare const DEFAULT_HARNESS: string;
export declare const DEFAULT_BUDGET_S: number;
export declare const LOOP_VERBS: readonly string[];

export declare function parseHarnessId(id: string | null | undefined): ParsedHarnessId | null;
export declare function harnessFacts(entry: Partial<HarnessCatalogEntry> | null | undefined, runs?: HarnessRunMode): HarnessFacts;
export declare function listHarnesses(): HarnessCatalogEntry[];
export declare function getHarness(id: string): HarnessCatalogEntry;

export declare class CloudExecutor implements HarnessExecutor {
  readonly client: any;
  constructor(client: any);
  decide(record: Record<string, unknown>, observation: CanonicalObservation, context?: Record<string, unknown>): Promise<any>;
}

export declare abstract class Harness {
  readonly id: string;
  readonly name: string;
  readonly kind: CanonicalHarnessKind;
  readonly owner: string;
  readonly baseId: string | null;
  readonly summary: string;
  readonly config: Record<string, unknown>;
  readonly facts: HarnessFacts;
  readonly family: string;
  readonly version: string | null;
  readonly effort: string | null;
  abstract decide(observation: CanonicalObservation, context?: Record<string, unknown>): Promise<CanonicalDecision | any>;
  snapshot(): unknown;
  restore(state: unknown): void;
  toRecord(): Record<string, unknown>;
  clone(opts?: { name?: string; config?: Record<string, unknown>; executor?: HarnessExecutor | null }): Harness;
  static fromId(id?: string, opts?: { client?: any; executor?: HarnessExecutor | null; config?: Record<string, unknown> | null }): Harness;
}

export declare class ScriptedHarness extends Harness {
  readonly kind: 'scripted';
  constructor(record: Record<string, unknown>);
}

export declare class VlmHarness extends Harness {
  readonly kind: 'vlm';
  constructor(record: Record<string, unknown>, executor?: HarnessExecutor | null);
}

export declare class CompiledHarness extends Harness {
  readonly kind: 'compiled';
  constructor(record: Record<string, unknown>, executor?: HarnessExecutor | null);
}

export declare class NeurosymbolicHarness extends Harness {
  readonly kind: 'neurosymbolic';
  constructor(record: Record<string, unknown>, executor?: HarnessExecutor | null);
}

export declare class EnergyHarness extends Harness {
  readonly kind: 'energy';
  constructor(record: Record<string, unknown>, executor?: HarnessExecutor | null);
}

export declare class PersonaHarness extends Harness {
  readonly kind: 'persona';
  constructor(record: Record<string, unknown>, executor?: HarnessExecutor | null);
}

export declare class CallableHarness extends Harness {
  readonly kind: 'custom';
  constructor(fn: (observation: CanonicalObservation, context: Record<string, unknown>) => CanonicalDecision | CanonicalAction | Promise<CanonicalDecision | CanonicalAction>, name?: string);
}

export declare function instantiateHarness(record: Record<string, unknown>, executor?: HarnessExecutor | null): Harness;
