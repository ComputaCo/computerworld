// The metric language of scripts/run/metrics.py, over world.inspect().
//
//   count(x-social.reposts.rumor)
//   size(x-social.likes)
//   count(x-social.posts where author in populations.town and text contains "bridge")
//   sum(likes of x-social.posts where author = "metro_alerts")      (also min, max, mean)
//   share(x-social.posts where reply_to = "rumor")
//   rate(count(x-social.reposts.rumor), 16)
//   count(x-social.reposts.rumor) / 16
//
// A source is a JSON Pointer into inspect().state, or <service>.<key>... for
// /services/<service>/state/<key>/.... Numbers in the text are Python floats.

import { PyFloat, floatRepr, pyEq, strip } from "./py.ts";

type Token = [kind: "num" | "str" | "word" | "op", value: any];

const TOKEN =
  /\s*(?:(?<num>-?\d+(?:\.\d+)?)|(?<str>"(?:[^"\\]|\\.)*")|(?<word>\/[A-Za-z~_][^\s()\[\],]*)|(?<op><=|>=|!=|[()\[\],=<>+\-*/])|(?<bare>[^\s()\[\],=<>!+*/"]+))/y;
const FUNCS = new Set(["count", "size", "sum", "share", "rate", "min", "max", "mean"]);

export function tokens(text: string): Token[] {
  const out: Token[] = [];
  let pos = 0;
  while (pos < text.length) {
    TOKEN.lastIndex = pos;
    const match = TOKEN.exec(text);
    if (!match || TOKEN.lastIndex === pos) {
      if (strip(text.slice(pos)) === "") break;
      throw new Error(`cannot read metric at ${JSON.stringify(text.slice(pos))}`);
    }
    pos = TOKEN.lastIndex;
    const groups = match.groups!;
    if (groups.num !== undefined) out.push(["num", new PyFloat(Number(groups.num))]);
    else if (groups.str !== undefined) out.push(["str", JSON.parse(groups.str)]);
    else if (groups.word !== undefined) out.push(["word", groups.word]);
    else if (groups.op !== undefined) out.push(["op", groups.op]);
    else out.push(["word", groups.bare]);
  }
  return out;
}

export type Clause = [field: string, op: string, rhs: ["list", unknown[]] | ["lit", unknown] | ["group", string]];
export type Node =
  | ["num", number]
  | ["bin", string, Node, Node]
  | ["rate", Node, Node]
  | ["agg", string, string | null, string, Clause[]];

class Parser {
  toks: Token[];
  i: number;
  text: string;
  constructor(text: string) {
    this.toks = tokens(text);
    this.i = 0;
    this.text = text;
  }
  peek(offset = 0): [string | null, any] {
    return this.toks[this.i + offset] ?? [null, null];
  }
  take(value?: string): [string | null, any] {
    const tok = this.peek();
    if (value !== undefined && tok[1] !== value) {
      throw new Error(`expected '${value}' in '${this.text}', found ${JSON.stringify(tok[1])}`);
    }
    this.i += 1;
    return tok;
  }
  expression(): Node {
    let node = this.term();
    while (this.peek()[1] === "+" || this.peek()[1] === "-") node = ["bin", this.take()[1], node, this.term()];
    return node;
  }
  term(): Node {
    let node = this.atom();
    while (this.peek()[1] === "*" || this.peek()[1] === "/") node = ["bin", this.take()[1], node, this.atom()];
    return node;
  }
  atom(): Node {
    const [kind, value] = this.peek();
    if (kind === "num") {
      this.take();
      return ["num", (value as PyFloat).value];
    }
    if (value === "(") {
      this.take();
      const node = this.expression();
      this.take(")");
      return node;
    }
    if (kind === "word" && FUNCS.has(value) && this.peek(1)[1] === "(") {
      this.take();
      this.take("(");
      if (value === "rate") {
        const a = this.expression();
        this.take(",");
        const b = this.expression();
        this.take(")");
        return ["rate", a, b];
      }
      let field: string | null = null;
      if (["sum", "min", "max", "mean"].includes(value)) {
        field = this.take()[1];
        if (this.peek()[1] === "of") this.take();
        else throw new Error(`${value}(<field> of <source> ...) in '${this.text}'`);
      }
      const source = this.take()[1];
      const where: Clause[] = [];
      if (this.peek()[1] === "where") {
        this.take();
        where.push(this.clause());
        while (this.peek()[1] === "and") {
          this.take();
          where.push(this.clause());
        }
      }
      this.take(")");
      return ["agg", value, field, source, where];
    }
    throw new Error(`unexpected ${JSON.stringify(value)} in '${this.text}'`);
  }
  clause(): Clause {
    const field = this.take()[1];
    const op = this.take()[1];
    if (!["=", "!=", "<", "<=", ">", ">=", "in", "contains"].includes(op)) {
      throw new Error(`unknown comparison ${JSON.stringify(op)} in '${this.text}'`);
    }
    const [kind, value] = this.peek();
    if (value === "[") {
      this.take();
      const items: unknown[] = [];
      while (this.peek()[1] !== "]") {
        if (this.peek()[0] === null) throw new Error(`unclosed list in '${this.text}'`);
        items.push(this.take()[1]);
        if (this.peek()[1] === ",") this.take();
      }
      this.take("]");
      return [field, op, ["list", items]];
    }
    this.take();
    if (kind === "word" && (value === "true" || value === "false" || value === "null")) {
      return [field, op, ["lit", JSON.parse(value)]];
    }
    if (kind === "word" && op === "in") return [field, op, ["group", value]];
    return [field, op, ["lit", value]];
  }
}

export function parse(text: string): Node {
  return new Parser(text).expression();
}

/** Parse only: throw on a metric that cannot be read. */
export function check(text: string): void {
  const parser = new Parser(text);
  parser.expression();
  if (parser.i !== parser.toks.length) throw new Error(`trailing text in metric '${text}'`);
}

function isObject(v: unknown): v is Record<string, unknown> {
  return v !== null && typeof v === "object" && !Array.isArray(v);
}

export function pointerGet(document: unknown, pointer: string): unknown {
  let node = document;
  const trimmed = pointer.replace(/^\/+|\/+$/g, "");
  const parts = trimmed ? pointer.replace(/^\/+/, "").split("/") : [];
  for (let part of parts) {
    part = part.replaceAll("~1", "/").replaceAll("~0", "~");
    if (isObject(node) && Object.prototype.hasOwnProperty.call(node, part)) node = node[part];
    else if (Array.isArray(node) && /^[0-9]+$/.test(part) && Number(part) < node.length) node = node[Number(part)];
    else return null;
  }
  return node;
}

export function resolve(state: unknown, source: string): unknown {
  if (source.startsWith("/")) return pointerGet(state, source);
  const [service, ...rest] = source.split(".");
  return pointerGet(state, ["", "services", service, "state", ...rest].join("/"));
}

function items(value: unknown): [string | null, unknown][] {
  if (isObject(value)) return Object.keys(value).map((k) => [k, value[k]]);
  if (Array.isArray(value)) return value.map((v) => [null, v]);
  return [];
}

function fieldOf(key: string | null, item: unknown, field: string): unknown {
  if (field === ".") return item;
  if (field === "@key") return key;
  let node: unknown = item;
  for (const part of field.split(".")) node = isObject(node) ? (node[part] ?? null) : null;
  return node;
}

/** What the plan says the groups are: people, everyone, populations.<id>,
 * people.<id> and accounts.<handle>, each a set of actors and handles. */
export class Context {
  groups: Map<string, Set<string>>;
  constructor(plan?: { people: any[]; groups: Record<string, string[]>; handles: Record<string, string> }) {
    this.groups = new Map();
    if (!plan) return;
    const people = new Map(plan.people.map((p) => [p.id, p]));
    const names = (ids: Iterable<string>) => {
      const out = new Set<string>();
      for (const pid of ids) {
        const person = people.get(pid);
        out.add(person.actor);
        for (const handle of Object.values(person.accounts ?? {})) out.add(handle as string);
      }
      return out;
    };
    this.groups.set("people", names(plan.groups.people ?? []));
    this.groups.set("everyone", names(people.keys()));
    for (const [group, ids] of Object.entries(plan.groups)) this.groups.set(`populations.${group}`, names(ids));
    for (const pid of people.keys()) this.groups.set(`people.${pid}`, names([pid]));
    for (const [k, handle] of Object.entries(plan.handles)) {
      if (k.split(":").slice(1).join(":").startsWith("@")) this.groups.set(`accounts.${handle}`, new Set([handle]));
    }
  }
  group(name: string): Set<string> {
    const group = this.groups.get(name);
    if (!group) throw new Error(`unknown group ${name}`);
    return group;
  }
}

function isNumber(v: unknown): v is number {
  return typeof v === "number";
}

function passes(key: string | null, item: unknown, where: Clause[], context: Context): boolean {
  for (const [field, op, [kind, raw]] of where) {
    const value = fieldOf(key, item, field);
    const rhs: any = kind === "group" ? context.group(raw as string) : raw;
    const rv = rhs instanceof PyFloat ? rhs.value : rhs;
    if (op === "=" && !pyEq(value, rhs)) return false;
    if (op === "!=" && pyEq(value, rhs)) return false;
    if (op === "<" || op === "<=" || op === ">" || op === ">=") {
      if (!isNumber(value)) return false;
      const ok = op === "<" ? value < rv : op === "<=" ? value <= rv : op === ">" ? value > rv : value >= rv;
      if (!ok) return false;
    }
    if (op === "in") {
      const member = rhs instanceof Set ? typeof value === "string" && rhs.has(value) : (rhs as unknown[]).some((x) => pyEq(value, x));
      if (!member) return false;
    }
    if (op === "contains") {
      const needle = rhs instanceof PyFloat ? floatRepr(rhs.value) : String(rhs);
      if (!(typeof value === "string" && value.toLowerCase().includes(needle.toLowerCase()))) return false;
    }
  }
  return true;
}

function evaluateNode(node: Node, state: unknown, context: Context): number {
  switch (node[0]) {
    case "num":
      return node[1];
    case "bin": {
      const a = evaluateNode(node[2], state, context);
      const b = evaluateNode(node[3], state, context);
      return node[1] === "+" ? a + b : node[1] === "-" ? a - b : node[1] === "*" ? a * b : b ? a / b : 0;
    }
    case "rate": {
      const a = evaluateNode(node[1], state, context);
      const b = evaluateNode(node[2], state, context);
      return b ? a / b : 0;
    }
  }
  const [, func, field, source, where] = node;
  const every = items(resolve(state, source));
  const chosen = every.filter(([k, v]) => passes(k, v, where, context));
  if (func === "count") return chosen.length;
  if (func === "size") {
    return chosen.reduce((n, [, v]) => n + (Array.isArray(v) ? v.length : isObject(v) ? Object.keys(v).length : 0), 0);
  }
  if (func === "share") return every.length ? chosen.length / every.length : 0;
  const values = chosen.map(([k, v]) => fieldOf(k, v, field!)).filter(isNumber);
  if (func === "sum") return values.reduce((a, b) => a + b, 0);
  if (!values.length) return 0;
  if (func === "min") return Math.min(...values);
  if (func === "max") return Math.max(...values);
  return values.reduce((a, b) => a + b, 0) / values.length;
}

/** The metric's value over `inspected` (world.inspect() or its `state`). */
export function evaluate(metric: string, inspected: any, context?: Context): number {
  const state = isObject(inspected) && "state" in inspected ? inspected.state : inspected;
  return evaluateNode(parse(metric), state, context ?? new Context());
}
