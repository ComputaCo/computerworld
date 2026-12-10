// Named random streams for the owner side of a run (scripts/run/streams.py).
//
// Every draw is a pure function of (seed, stream name, counter): splitmix64 over the
// first eight bytes (little-endian) of SHA-256("<seed>/<name>"). Two arms see the
// same numbers wherever an intervention did not reach (common random numbers).

import { sha256Bytes } from "./sha256.ts";

const MASK = (1n << 64n) - 1n;
const GOLDEN = 0x9e3779b97f4a7c15n;

export type Seed = number | bigint | string;

export function key(seed: Seed, name: string): bigint {
  const digest = sha256Bytes(`${seed}/${name}`);
  let value = 0n;
  for (let i = 7; i >= 0; i--) value = (value << 8n) | BigInt(digest[i]);
  return value;
}

export function splitmix64(x: bigint): bigint {
  x = (x + GOLDEN) & MASK;
  let z = x;
  z = ((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n) & MASK;
  z = ((z ^ (z >> 27n)) * 0x94d049bb133111ebn) & MASK;
  return z ^ (z >> 31n);
}

export function u64(seed: Seed, name: string, counter = 0): bigint {
  return splitmix64((key(seed, name) + BigInt(counter) * GOLDEN) & MASK);
}

/** A float in [0, 1) for (seed, name, counter). */
export function uniform(seed: Seed, name: string, counter = 0): number {
  return Number(u64(seed, name, counter) >> 11n) / 2 ** 53;
}

/** A sequence of draws from one named stream, for generators that need many. */
export class Stream {
  seed: Seed;
  name: string;
  counter: number;
  constructor(seed: Seed, name: string) {
    this.seed = seed;
    this.name = name;
    this.counter = 0;
  }
  nextU64(): bigint {
    const value = u64(this.seed, this.name, this.counter);
    this.counter += 1;
    return value;
  }
  random(): number {
    return Number(this.nextU64() >> 11n) / 2 ** 53;
  }
  /** An integer in [0, n), without modulo bias. */
  below(n: number): number {
    if (n <= 0) throw new RangeError("below(n) needs n > 0");
    const big = BigInt(n);
    const limit = (1n << 64n) - ((1n << 64n) % big);
    for (;;) {
      const value = this.nextU64();
      if (value < limit) return Number(value % big);
    }
  }
  shuffle<T>(items: T[]): T[] {
    const out = [...items];
    for (let i = out.length - 1; i > 0; i--) {
      const j = this.below(i + 1);
      [out[i], out[j]] = [out[j], out[i]];
    }
    return out;
  }
  choice<T>(items: T[]): T {
    return items[this.below(items.length)];
  }
}
