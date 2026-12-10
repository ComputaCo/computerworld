// What a person sees and how a model's answer becomes a gesture
// (scripts/run/runner.py observe/first_object/messages_for and
// scripts/run/policy.py SYSTEM/painted/gesture_for). The text is byte-for-byte
// Python's, because it is hashed into journal keys.

import { head, isPyInt, pyStr, rawDecode, strip } from "./py.ts";

export const MAX_CONTROLS = 80;
export const MAX_TEXT = 120;
export const SKIP_ROLES = new Set([
  "generic", "main", "banner", "navigation", "article", "form", "region",
  "contentinfo", "complementary", "group", "list", "listitem",
]);

export const SYSTEM = `You are a person using your own computer or phone. You see your screen as a list of
windows, numbered controls and the text painted on it. Act as this person would, toward
what they want right now, one action at a time. Reply with JSON only, one of:
{"do": "click", "control": <number>}
{"do": "double_click", "control": <number>}
{"do": "type", "text": "<text>"}            (types into whatever has focus; click a field first)
{"do": "key", "key": "Enter" | "Escape" | "Backspace" | "Tab" | "Ctrl+s" ...}
{"do": "scroll", "control": <number>, "delta_y": 360}
{"do": "wait"}                                (nothing to do now)
{"do": "done"}                                (finished what you set out to do)
Add "why": "<a few words>" to every reply.`;

export interface SceneSource {
  scene(width: number, height: number): any;
}

export function painted(node: any): string | null {
  const primitive = node.primitive || {};
  if ("kind" in primitive) return primitive.text ?? null;
  for (const kind of ["Text", "UiText", "UiTextBold"]) {
    if (kind in primitive) return primitive[kind]?.text ?? null;
  }
  return null;
}

function truthyObject(v: any): boolean {
  return v !== null && v !== undefined && (typeof v !== "object" || Object.keys(v).length > 0);
}

/** policy.observe without container nodes, and only what is on screen. Returns the
 * text a model is shown and the interaction id of each numbered control. */
export function observe(env: SceneSource, width: number, height: number): [string, string[]] {
  const scene = env.scene(width, height);
  const visible = (node: any): boolean => {
    const b = node.bounds;
    const t = node.transform || {};
    if (!truthyObject(b)) return true;
    const sx = (t.a ?? 1024) / 1024;
    const sy = (t.d ?? 1024) / 1024;
    const x0 = b.x * sx + (t.tx ?? 0);
    const y0 = b.y * sy + (t.ty ?? 0);
    const x1 = x0 + b.width * sx;
    const y1 = y0 + b.height * sy;
    const boxes: [number, number, number, number][] = [[0, 0, width, height]];
    if (truthyObject(node.clip)) {
      const c = node.clip;
      boxes.push([c.x, c.y, c.x + c.width, c.y + c.height]);
    }
    return boxes.every(([bx0, by0, bx1, by1]) => x0 < bx1 && x1 > bx0 && y0 < by1 && y1 > by0);
  };
  const lines: string[] = [];
  for (const window of scene.windows ?? []) {
    if (!window.minimized) {
      lines.push(`window: ${pyStr(window.title)} (${pyStr(window.app)})` + (window.focused ? " [focused]" : ""));
    }
  }
  const controls: string[] = [];
  const seen = new Set<string>();
  const nodes: any[] = scene.nodes;
  const byZ = nodes.map((n, i) => [n, i] as const).sort((a, b) => -(a[0].z ?? 0) - -(b[0].z ?? 0) || a[1] - b[1]);
  for (const [node] of byZ) {
    const interaction = node.interaction;
    const semantic = node.semantic || {};
    if (!interaction || interaction.includes(":resize:") || semantic.disabled) continue;
    if (SKIP_ROLES.has(semantic.role) || !visible(node)) continue;
    const label: string = semantic.label || painted(node) || "";
    const key = `${interaction}\u0000${label}`;
    if (seen.has(key) || !strip(label)) continue;
    seen.add(key);
    controls.push(interaction);
    const value = semantic.value;
    lines.push(`[${controls.length - 1}] ${semantic.role || "control"} "${head(label, 60)}"` + (value ? ` value="${head(value, 60)}"` : ""));
    if (controls.length >= MAX_CONTROLS) break;
  }
  const text: string[] = [];
  const shown = new Set<string>();
  for (const node of nodes) {
    const t = painted(node);
    if (t && strip(t) && !shown.has(t) && !node.interaction && visible(node)) {
      shown.add(t);
      text.push(head(strip(t), 120));
    }
  }
  lines.push("text on screen:");
  for (const t of text.slice(0, MAX_TEXT)) lines.push("  " + t);
  return [lines.join("\n"), controls];
}

export type Message = { role: string; content: string };

/** The prompt LanguagePolicy.decide sends, for one person. */
export function messagesFor(persona: string, observation: string, intent: string, memory: string[]): Message[] {
  return [
    { role: "system", content: SYSTEM },
    {
      role: "user",
      content: `Who you are:\n${persona}\n\nWhat you want now:\n${intent}\n\n` +
        "What you remember doing:\n" + (memory.slice(-12).join("\n") || "(nothing yet)") +
        `\n\nYour screen:\n${observation}`,
    },
  ];
}

/** The first JSON object with a "do" in a reply, or a wait. */
export function firstObject(reply: unknown): Record<string, any> {
  const text = typeof reply === "string" ? reply : "";
  let start = text.indexOf("{");
  while (start !== -1) {
    const decoded = rawDecode(text, start);
    if (decoded && decoded.value && typeof decoded.value === "object" && !Array.isArray(decoded.value) && "do" in (decoded.value as object)) {
      return decoded.value as Record<string, any>;
    }
    start = text.indexOf("{", start + 1);
  }
  return { do: "wait", why: "unreadable reply" };
}

/** int(x) for a value from a model's JSON. */
function pyInt(value: unknown): number {
  if (typeof value === "boolean") return value ? 1 : 0;
  if (typeof value === "number") {
    if (!Number.isFinite(value)) throw new Error(`int(${value})`);
    return Math.trunc(value);
  }
  if (typeof value === "string" && /^\s*[-+]?\d+\s*$/.test(value)) return parseInt(value, 10);
  throw new Error(`invalid literal for int(): ${JSON.stringify(value)}`);
}

/** The control index a decision names, if it is an int (True is 1, as in Python). */
export function controlIndex(decision: Record<string, any>): number | null {
  if (!("control" in decision) || !isPyInt(decision, "control")) return null;
  const v = decision.control;
  return typeof v === "boolean" ? (v ? 1 : 0) : v;
}

/** The procedure gesture a decision names, or null for wait/done/invalid. */
export function gestureFor(decision: Record<string, any>, controls: string[]): Record<string, any> | null {
  const kind = decision.do;
  if (kind === "click" || kind === "double_click" || kind === "scroll") {
    const index = controlIndex(decision);
    if (index === null || !(index >= 0 && index < controls.length)) return null;
    const target = { interaction: controls[index] };
    if (kind === "scroll") return { do: "scroll", target, delta_y: pyInt("delta_y" in decision ? decision.delta_y : 360) };
    return { do: kind, target };
  }
  if (kind === "type" && typeof decision.text === "string") return { do: "type", text: decision.text };
  if (kind === "key" && typeof decision.key === "string") return { do: "key", key: decision.key };
  return null;
}
