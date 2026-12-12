export interface Point {
  x: number;
  y: number;
}

export interface Target {
  interaction?: string;
  label?: string;
  role?: string;
  x?: number;
  y?: number;
}

export type CanonicalAction =
  | { kind: 'click'; target?: Target; x?: number; y?: number; button?: 'left' | 'right' | 'middle'; double?: boolean }
  | { kind: 'type'; text: string; target?: Target; clear?: boolean }
  | { kind: 'key'; key: string; modifiers?: string[] }
  | { kind: 'scroll'; dx?: number; dy?: number; x?: number; y?: number }
  | { kind: 'drag'; from: Point; to: Point }
  | { kind: 'app'; op: 'open' | 'close' | 'focus' | 'list'; app?: string }
  | { kind: 'browser'; op: 'navigate' | 'back' | 'forward' | 'reload'; url?: string }
  | { kind: 'shell'; command: string }
  | { kind: 'fs'; op: 'read' | 'write' | 'list'; path: string; content?: string }
  | { kind: 'wait'; ms?: number; reason?: string }
  | { kind: 'ask_user'; question: string; options?: string[] }
  | { kind: 'tell'; to: string; text: string }
  | { kind: 'switch_computer'; computer: string }
  | { kind: 'done'; summary?: string }
  | { kind: 'fail'; reason?: string }
  | { kind: 'raw'; family: string; op: string; payload: Record<string, unknown> };

export interface CanonicalObservation {
  computer_id?: string;
  actor_id?: string;
  instruction?: string;
  tick?: number;
  step?: number;
  frame?: { width: number; height: number; format: string; bytes?: Uint8Array };
  scene?: Record<string, unknown> | null;
  ux_graph?: Record<string, unknown> | null;
  semantic?: Record<string, unknown> | null;
  focused?: string | null;
}

export interface CanonicalDecision {
  actions: CanonicalAction[];
  thought?: string;
  confidence?: number;
  meta?: Record<string, unknown>;
}

export declare function resolveTargetPoint(target: Target | undefined, scene: Record<string, unknown> | null | undefined): Point | null;
export declare function normalizeAction(raw: unknown): CanonicalAction;
export declare function toEngineActions(
  action: CanonicalAction | Record<string, unknown>,
  scene?: Record<string, unknown> | null,
): Array<{ family: string; op: string; payload: Record<string, unknown> }>;
