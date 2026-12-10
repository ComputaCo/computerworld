// Python semantics the run runner's hashes and prompts depend on.
//
// The runner keys model responses by sha256(json.dumps(..., sort_keys=True)) and
// writes persona text with str() of sampled values, so a TypeScript port reaches the
// same keys and the same prompts only if it serializes and formats exactly as
// CPython does: ", " and ": " separators, ASCII-only output with lowercase \u
// escapes, floats in repr form ("1.0", "1e-07"), round-half-even, str.strip's
// whitespace set, str.splitlines' line breaks, and slicing by code point.

/** A number Python holds as a float (it prints as "1.0", not "1"). */
export class PyFloat {
  value: number;
  constructor(value: number) {
    this.value = value;
  }
  valueOf(): number {
    return this.value;
  }
  toJSON(): number {
    return this.value;
  }
}

export function num(value: unknown): number {
  return value instanceof PyFloat ? value.value : Number(value);
}

/** repr(float) — the shortest round-trip digits, in Python's layout. */
export function floatRepr(x: number): string {
  if (Number.isNaN(x)) return "NaN";
  if (x === Infinity) return "Infinity";
  if (x === -Infinity) return "-Infinity";
  if (x === 0) return Object.is(x, -0) ? "-0.0" : "0.0";
  const [mantissa, expText] = x.toExponential().split("e");
  const exp = Number(expText);
  const negative = mantissa.startsWith("-");
  const digits = mantissa.replace("-", "").replace(".", "");
  const sign = negative ? "-" : "";
  if (exp < -4 || exp >= 16) {
    const m = digits.length > 1 ? `${digits[0]}.${digits.slice(1)}` : digits;
    const e = Math.abs(exp);
    return `${sign}${m}e${exp < 0 ? "-" : "+"}${e < 10 ? "0" : ""}${e}`;
  }
  if (exp >= 0) {
    const whole = digits.length > exp + 1 ? digits.slice(0, exp + 1) : digits.padEnd(exp + 1, "0");
    const frac = digits.length > exp + 1 ? digits.slice(exp + 1) : "0";
    return `${sign}${whole}.${frac}`;
  }
  return `${sign}0.${"0".repeat(-exp - 1)}${digits}`;
}

function strRepr(s: string): string {
  const quote = s.includes("'") && !s.includes('"') ? '"' : "'";
  let out = quote;
  for (const ch of s) {
    const cp = ch.codePointAt(0)!;
    if (ch === "\\") out += "\\\\";
    else if (ch === quote) out += "\\" + quote;
    else if (ch === "\n") out += "\\n";
    else if (ch === "\r") out += "\\r";
    else if (ch === "\t") out += "\\t";
    else if (cp < 0x20 || cp === 0x7f) out += "\\x" + cp.toString(16).padStart(2, "0");
    else out += ch;
  }
  return out + quote;
}

/** repr() of a JSON value, as Python prints a list or dict of it. */
export function pyRepr(value: unknown): string {
  if (typeof value === "string") return strRepr(value);
  if (Array.isArray(value)) return "[" + value.map(pyRepr).join(", ") + "]";
  if (value && typeof value === "object" && !(value instanceof PyFloat)) {
    return "{" + Object.keys(value).map((k) => `${strRepr(k)}: ${pyRepr((value as any)[k])}`).join(", ") + "}";
  }
  return pyStr(value);
}

/** str() of a JSON value. */
export function pyStr(value: unknown): string {
  if (value === null || value === undefined) return "None";
  if (value === true) return "True";
  if (value === false) return "False";
  if (value instanceof PyFloat) return floatRepr(value.value);
  if (typeof value === "number") return Number.isInteger(value) ? String(value) : floatRepr(value);
  if (typeof value === "bigint") return value.toString();
  if (typeof value === "string") return value;
  return pyRepr(value);
}

/** Python truthiness of a JSON value. */
export function truthy(value: unknown): boolean {
  if (value === null || value === undefined || value === false || value === 0 || value === "") return false;
  if (value instanceof PyFloat) return value.value !== 0;
  if (Array.isArray(value)) return value.length > 0;
  if (typeof value === "object") return Object.keys(value as object).length > 0;
  return true;
}

/** Python ==: True == 1, 1 == 1.0, lists and dicts by value. */
export function pyEq(a: unknown, b: unknown): boolean {
  if (a instanceof PyFloat) a = a.value;
  if (b instanceof PyFloat) b = b.value;
  const numeric = (v: unknown) => typeof v === "number" || typeof v === "boolean";
  if (numeric(a) && numeric(b)) return Number(a) === Number(b);
  if (a === null || a === undefined) return b === null || b === undefined;
  if (typeof a !== "object" || typeof b !== "object" || b === null || b === undefined) return a === b;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  if (Array.isArray(a)) {
    const bb = b as unknown[];
    return a.length === bb.length && a.every((v, i) => pyEq(v, bb[i]));
  }
  const ka = Object.keys(a as object);
  const kb = Object.keys(b as object);
  if (ka.length !== kb.length) return false;
  return ka.every((k) => Object.prototype.hasOwnProperty.call(b, k) && pyEq((a as any)[k], (b as any)[k]));
}

/** Code-point string order, as Python compares str. */
export function cmpStr(a: string, b: string): number {
  if (a === b) return 0;
  const ia = a[Symbol.iterator]();
  const ib = b[Symbol.iterator]();
  for (;;) {
    const x = ia.next();
    const y = ib.next();
    if (x.done) return y.done ? 0 : -1;
    if (y.done) return 1;
    const cx = x.value.codePointAt(0)!;
    const cy = y.value.codePointAt(0)!;
    if (cx !== cy) return cx < cy ? -1 : 1;
  }
}

/** Python's sort order for JSON-ish values: numbers, strings, and tuples of them. */
export function pyCmp(a: unknown, b: unknown): number {
  if (Array.isArray(a) && Array.isArray(b)) {
    for (let i = 0; i < Math.min(a.length, b.length); i++) {
      const c = pyCmp(a[i], b[i]);
      if (c) return c;
    }
    return a.length - b.length;
  }
  if (typeof a === "string" && typeof b === "string") return cmpStr(a, b);
  const x = num(a);
  const y = num(b);
  return x < y ? -1 : x > y ? 1 : 0;
}

export function sorted<T>(items: Iterable<T>, key?: (item: T) => unknown): T[] {
  const list = [...items];
  return key ? list.sort((a, b) => pyCmp(key(a), key(b))) : list.sort(pyCmp);
}

// Whitespace as str.isspace() sees it.
const SPACE = new Set([
  0x09, 0x0a, 0x0b, 0x0c, 0x0d, 0x1c, 0x1d, 0x1e, 0x1f, 0x20, 0x85, 0xa0, 0x1680, 0x2000, 0x2001,
  0x2002, 0x2003, 0x2004, 0x2005, 0x2006, 0x2007, 0x2008, 0x2009, 0x200a, 0x2028, 0x2029, 0x202f,
  0x205f, 0x3000,
]);

export function isSpace(ch: string): boolean {
  return SPACE.has(ch.codePointAt(0)!);
}

export function strip(s: string): string {
  let start = 0;
  let end = s.length;
  while (start < end && SPACE.has(s.charCodeAt(start))) start++;
  while (end > start && SPACE.has(s.charCodeAt(end - 1))) end--;
  return s.slice(start, end);
}

/** str.split() with no separator. */
export function splitWords(s: string): string[] {
  const out: string[] = [];
  let word = "";
  for (const ch of s) {
    if (isSpace(ch)) {
      if (word) out.push(word);
      word = "";
    } else word += ch;
  }
  if (word) out.push(word);
  return out;
}

const LINE_BREAKS = new Set([0x0a, 0x0b, 0x0c, 0x0d, 0x1c, 0x1d, 0x1e, 0x85, 0x2028, 0x2029]);

/** str.splitlines(). */
export function splitlines(s: string): string[] {
  const out: string[] = [];
  let start = 0;
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (!LINE_BREAKS.has(c)) continue;
    out.push(s.slice(start, i));
    if (c === 0x0d && s.charCodeAt(i + 1) === 0x0a) i++;
    start = i + 1;
  }
  if (start < s.length) out.push(s.slice(start));
  return out;
}

/** s[:n], counting code points as Python does. */
export function head(s: string, n: number): string {
  let i = 0;
  let count = 0;
  while (i < s.length && count < n) {
    const c = s.charCodeAt(i);
    i += c >= 0xd800 && c <= 0xdbff && i + 1 < s.length ? 2 : 1;
    count++;
  }
  return s.slice(0, i);
}

/** str.title(). */
export function title(s: string): string {
  let out = "";
  let previousCased = false;
  for (const ch of s) {
    const cased = ch.toLowerCase() !== ch.toUpperCase();
    out += cased ? (previousCased ? ch.toLowerCase() : ch.toUpperCase()) : ch;
    previousCased = cased;
  }
  return out;
}

/** round(x) and round(x, n): half to even on the exact binary value. */
export function pyRound(x: number, ndigits?: number): number {
  if (ndigits === undefined) {
    const floor = Math.floor(x);
    const diff = x - floor;
    if (diff > 0.5) return floor + 1;
    if (diff < 0.5) return floor;
    return floor % 2 === 0 ? floor : floor + 1;
  }
  if (!Number.isFinite(x)) return x;
  // The exact decimal expansion of the double, then half-even at `ndigits`.
  const exact = Math.abs(x).toFixed(100);
  const [whole, frac] = exact.split(".");
  const kept = frac.slice(0, ndigits);
  const rest = frac.slice(ndigits);
  let digits = BigInt(whole + kept);
  const first = rest[0] ?? "0";
  const beyond = /[1-9]/.test(rest.slice(1));
  if (first > "5" || (first === "5" && (beyond || digits % 2n === 1n))) digits += 1n;
  const text = digits.toString().padStart(ndigits + 1, "0");
  const cut = text.length - ndigits;
  return (x < 0 ? -1 : 1) * Number(ndigits ? `${text.slice(0, cut)}.${text.slice(cut)}` : text);
}

function escapeString(s: string): string {
  let out = '"';
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    if (c === 0x22) out += '\\"';
    else if (c === 0x5c) out += "\\\\";
    else if (c === 0x0a) out += "\\n";
    else if (c === 0x0d) out += "\\r";
    else if (c === 0x09) out += "\\t";
    else if (c === 0x08) out += "\\b";
    else if (c === 0x0c) out += "\\f";
    else if (c < 0x20 || c > 0x7e) out += "\\u" + c.toString(16).padStart(4, "0");
    else out += s[i];
  }
  return out + '"';
}

/** json.dumps(value, sort_keys=sortKeys) with Python's default separators and
 * ensure_ascii. PyFloat values print as floats; other integral numbers as ints. */
export function dumps(value: unknown, sortKeys = false): string {
  if (value === null || value === undefined) return "null";
  if (value === true) return "true";
  if (value === false) return "false";
  if (value instanceof PyFloat) return floatRepr(value.value);
  if (typeof value === "number") return Number.isInteger(value) && Math.abs(value) < 1e16 ? String(value) : floatRepr(value);
  if (typeof value === "bigint") return value.toString();
  if (typeof value === "string") return escapeString(value);
  if (Array.isArray(value)) return "[" + value.map((v) => dumps(v, sortKeys)).join(", ") + "]";
  const keys = Object.keys(value as object);
  if (sortKeys) keys.sort(cmpStr);
  return "{" + keys.map((k) => `${escapeString(k)}: ${dumps((value as any)[k], sortKeys)}`).join(", ") + "}";
}

export function deepCopy<T>(value: T): T {
  return value === undefined ? value : (JSON.parse(JSON.stringify(value)) as T);
}

/** dict.get(key, default): the default only when the key is absent. */
export function get(object: unknown, key: string, fallback: any = null): any {
  if (object && typeof object === "object" && Object.prototype.hasOwnProperty.call(object, key)) {
    const value = (object as any)[key];
    return value === undefined ? null : value;
  }
  return fallback;
}

/** Floats that a JSON parse marks: `raw_decode` keeps which numbers were written as
 * floats, for `isinstance(x, int)` checks on a model's reply. */
export const FLOAT_KEYS: WeakMap<object, Set<string>> = new WeakMap();

/** JSONDecoder.raw_decode(text, start): the value at `start` and where it ends, or
 * null where Python raises. Accepts NaN, Infinity and -Infinity as Python does. */
export function rawDecode(text: string, start: number): { value: unknown; end: number } | null {
  let i = start;
  const ws = () => {
    while (i < text.length && " \t\n\r".includes(text[i])) i++;
  };
  const fail = (): never => {
    throw new SyntaxError("json");
  };
  const parseString = (): string => {
    i++;
    let out = "";
    for (;;) {
      if (i >= text.length) fail();
      const c = text[i];
      if (c === '"') {
        i++;
        return out;
      }
      if (c === "\\") {
        const e = text[i + 1];
        const map: Record<string, string> = { '"': '"', "\\": "\\", "/": "/", b: "\b", f: "\f", n: "\n", r: "\r", t: "\t" };
        if (e in map) {
          out += map[e];
          i += 2;
        } else if (e === "u") {
          const hex = text.slice(i + 2, i + 6);
          if (!/^[0-9a-fA-F]{4}$/.test(hex)) fail();
          out += String.fromCharCode(parseInt(hex, 16));
          i += 6;
        } else fail();
      } else {
        if (c.charCodeAt(0) < 0x20) fail(); // strict mode: no control characters
        out += c;
        i++;
      }
    }
  };
  const parseValue = (): { v: unknown; float: boolean } => {
    ws();
    const c = text[i];
    if (c === "{") {
      i++;
      const obj: Record<string, unknown> = {};
      const floats = new Set<string>();
      ws();
      if (text[i] === "}") {
        i++;
        return { v: obj, float: false };
      }
      for (;;) {
        ws();
        if (text[i] !== '"') fail();
        const k = parseString();
        ws();
        if (text[i] !== ":") fail();
        i++;
        const { v, float } = parseValue();
        obj[k] = v;
        if (float) floats.add(k);
        else floats.delete(k);
        ws();
        if (text[i] === ",") {
          i++;
          continue;
        }
        if (text[i] === "}") {
          i++;
          break;
        }
        fail();
      }
      if (floats.size) FLOAT_KEYS.set(obj, floats);
      return { v: obj, float: false };
    }
    if (c === "[") {
      i++;
      const arr: unknown[] = [];
      ws();
      if (text[i] === "]") {
        i++;
        return { v: arr, float: false };
      }
      for (;;) {
        arr.push(parseValue().v);
        ws();
        if (text[i] === ",") {
          i++;
          continue;
        }
        if (text[i] === "]") {
          i++;
          break;
        }
        fail();
      }
      return { v: arr, float: false };
    }
    if (c === '"') return { v: parseString(), float: false };
    for (const [word, v, float] of [["null", null, false], ["true", true, false], ["false", false, false], ["NaN", NaN, true], ["Infinity", Infinity, true], ["-Infinity", -Infinity, true]] as const) {
      if (text.startsWith(word, i)) {
        i += word.length;
        return { v, float };
      }
    }
    const m = /^-?(?:0|[1-9]\d*)(\.\d+)?([eE][-+]?\d+)?/.exec(text.slice(i, i + 400));
    if (!m) fail();
    i += m![0].length;
    return { v: Number(m![0]), float: Boolean(m![1] || m![2]) };
  };
  try {
    const { v } = parseValue();
    return { value: v, end: i };
  } catch {
    return null;
  }
}

/** isinstance(object[key], int) for an object from rawDecode (bool counts, as in Python). */
export function isPyInt(object: object, key: string): boolean {
  const v = (object as any)[key];
  if (typeof v === "boolean") return true;
  return typeof v === "number" && Number.isInteger(v) && !FLOAT_KEYS.get(object)?.has(key);
}
