import type { CanonicalAction, CanonicalObservation } from './action.d.mts';
import type { Harness } from './harnesses.d.mts';

export type ComputerRuntimeKind = 'wasm-sim' | 'browser-vm' | 'container' | 'computatrum' | 'live-web' | 'device';

export interface ComputerCapabilities {
  canRewind: boolean;
  canFork: boolean;
  canSnapshot: boolean;
  canStreamPixels: boolean;
  canReadUxGraph: boolean;
  label: string;
}

export interface Frame {
  width: number;
  height: number;
  format: 'png' | 'rgba' | 'jpeg';
  bytes: Uint8Array;
  stateHash?: string | null;
  tick?: number | null;
}

export interface ActionResult {
  ok: boolean;
  outcomes?: unknown[];
  stateHash?: string | null;
  error?: string;
}

export declare const CAPABILITIES: Readonly<Record<ComputerRuntimeKind, ComputerCapabilities>>;

export declare abstract class Computer {
  readonly id: string;
  readonly runtime: ComputerRuntimeKind;
  readonly capabilities: ComputerCapabilities;
  constructor(id: string, runtime: ComputerRuntimeKind);
  abstract observe(opts?: { pixels?: boolean; scene?: boolean; semantic?: boolean; width?: number; height?: number }): Promise<CanonicalObservation>;
  abstract render(width?: number, height?: number): Promise<Frame>;
  abstract act(action: CanonicalAction | CanonicalAction[]): Promise<ActionResult>;
  snapshot(): Promise<unknown>;
  restore(snapshot: unknown): Promise<void>;
  close(): Promise<void>;
}

export declare class BrowserVMComputer extends Computer {
  readonly vm: any;
  constructor(vm: any, id?: string);
}

export declare class CloudComputer extends Computer {
  readonly agent: any;
  constructor(agent: any, id?: string);
}

export interface Actor {
  id: string;
  computers: Computer[];
  harness: Harness | null;
  channels: { person: boolean; peers: string[] };
  rules: string[];
}
