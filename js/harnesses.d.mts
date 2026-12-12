export type HarnessRunMode = 'local' | 'scripted' | 'remote' | 'compiled';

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
}

export type ParsedHarnessId =
  | { family: 'scripted'; script: string }
  | { family: string; version: string; effort: string };

export declare const DEFAULT_HARNESS: string;
export declare const DEFAULT_BUDGET_S: number;
export declare const LOOP_VERBS: readonly string[];

export declare function parseHarnessId(id: string | null | undefined): ParsedHarnessId | null;
export declare function harnessFacts(entry: Partial<HarnessCatalogEntry> | null | undefined, runs?: HarnessRunMode): HarnessFacts;
export declare function listHarnesses(): HarnessCatalogEntry[];
export declare function getHarness(id: string): HarnessCatalogEntry;
