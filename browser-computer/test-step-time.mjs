#!/usr/bin/env node
// End-to-end regression suite for stepped virtual-clock mode on `unkernel` Linux
// (VirtualClockController, createBrowserComputer, and bridge.mjs JSON-RPC).
//
// Usage:
//   UNKERNEL_MODULE=/path/to/unkernel/dist/node.mjs node browser-computer/test-step-time.mjs
//   # or with `unkernel` installed in node_modules / sibling computaco-service repo:
//   node browser-computer/test-step-time.mjs

import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import readline from "node:readline";
import { spawn as spawnChild } from "node:child_process";
import { fileURLToPath, pathToFileURL } from "node:url";
import { createBrowserComputer } from "./browser-computer.mjs";
import { VirtualClockController } from "./virtual-clock.mjs";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const FIXED_EPOCH = Date.UTC(2026, 0, 1, 0, 0, 0); // 1767225600000

function resolveUnkernelPath() {
  if (process.env.UNKERNEL_MODULE) {
    return path.resolve(process.env.UNKERNEL_MODULE);
  }
  const candidates = [
    path.resolve(__dirname, "../node_modules/unkernel/dist/node.mjs"),
    path.resolve(__dirname, "../../computaco-service/cloud/node_modules/unkernel/dist/node.mjs"),
  ];
  for (const c of candidates) {
    if (fs.existsSync(c)) return c;
  }
  return null;
}

const unkernelPath = resolveUnkernelPath();
const unkernelModule = unkernelPath ? await import(pathToFileURL(unkernelPath).href) : null;

const t0 = performance.now();

// 1. Deterministic PRNG verification (VirtualClockController)
{
  const c1 = new VirtualClockController({ seed: 1337 });
  const c2 = new VirtualClockController({ seed: 1337 });
  const c3 = new VirtualClockController({ seed: 1338 });
  const b1 = new Uint8Array(64);
  const b2 = new Uint8Array(64);
  const b3 = new Uint8Array(64);
  c1.fillRandom(b1, 0, 64);
  c2.fillRandom(b2, 0, 64);
  c3.fillRandom(b3, 0, 64);
  assert.deepEqual(b1, b2, "Same seed must produce identical random_get bytes");
  assert.notDeepEqual(b1, b3, "Different seeds must produce different random_get bytes");
}

// 2. Direct createBrowserComputer stepped-mode verification
const comp = await createBrowserComputer({
  os: "linux",
  width: 160,
  height: 100,
  memoryMiB: 256,
  stepped: true,
  initialEpochMs: FIXED_EPOCH,
  nsPerInsn: 4,
  seed: 42,
  unkernelModule,
});

try {
  assert.match(comp.uname, /Linux unkernel.*aarch64/, `Unexpected uname: ${comp.uname}`);
  assert.equal(comp.stepped, true);

  const cBoot = comp.clock();
  assert.equal(cBoot.mode, "stepped");
  assert.equal(cBoot.paused, true);
  assert.equal(cBoot.seeded, true);

  // Guest epoch matches fixed synthetic epoch
  const epochRes = await comp.exec("sh", ["-c", "date -u +%s; cat /proc/uptime"]);
  const [epochStr] = epochRes.stdout.trim().split("\n");
  const guestSec = Number(epochStr);
  assert.ok(guestSec >= 1767225600 && guestSec < 1767225660, `Unexpected guest epoch: ${guestSec}`);

  // Pause freeze: 300ms real wall wait -> 0 virtual drift and 0 guest instructions
  const beforePause = comp.clock();
  assert.equal(beforePause.paused, true);
  await new Promise((r) => setTimeout(r, 300));
  const afterPause = comp.clock();
  assert.equal(afterPause.virtual_mono_ms, beforePause.virtual_mono_ms, "Virtual clock drifted while paused");
  assert.equal(afterPause.icount, beforePause.icount, "Guest icount changed while paused");

  // Fast-forward `sleep 10` in << 500ms wall time
  let sleepOut = "";
  const sleepProc = await comp.spawn("sh", ["-c", "echo START:$(cat /proc/uptime); sleep 10; echo DONE:$(cat /proc/uptime)"], {
    pty: false,
  });
  (async () => {
    const reader = sleepProc.stdout.getReader();
    const dec = new TextDecoder();
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      sleepOut += dec.decode(value, { stream: true });
    }
  })();

  await comp.step(500);
  await new Promise((r) => setImmediate(r));
  assert.match(sleepOut, /START:/, "Expected START from sleep process");
  assert.doesNotMatch(sleepOut, /DONE:/, "sleep 10 should not finish after 500ms");

  const wStart = performance.now();
  const s5 = await comp.step(5_000);
  assert.equal(s5.elapsed_virtual_ms, 5000);
  assert.doesNotMatch(sleepOut, /DONE:/, "sleep 10 should still be sleeping after 5.5s");

  const s6 = await comp.step(6_000);
  const wElapsed = performance.now() - wStart;
  await new Promise((r) => setImmediate(r));
  assert.equal(s6.elapsed_virtual_ms, 6000);
  assert.match(sleepOut, /DONE:/, "sleep 10 should wake after 11.5s virtual time");
  assert.ok(wElapsed < 1000, `11s virtual fast-forward took too long: ${wElapsed.toFixed(1)}ms`);

  // `act({ verb: 'wait', seconds: 0.25 })` routes through virtual step(250)
  const wWait0 = performance.now();
  const beforeWait = comp.clock().virtual_mono_ms;
  const waitRes = await comp.act({ verb: "wait", seconds: 0.25 });
  const wWaitMs = performance.now() - wWait0;
  assert.equal(waitRes.ok, true);
  assert.equal(waitRes.verb, "wait");
  assert.ok(Math.abs(comp.clock().virtual_mono_ms - beforeWait - 250) < 1, "wait verb did not advance virtual clock by 250ms");
  assert.ok(wWaitMs < 200, `stepped wait verb should not real-sleep (${wWaitMs.toFixed(1)}ms)`);

  // CPU-bound infinite loop steps cleanly and freezes between steps
  const spinProc = await comp.spawn("sh", ["-c", "i=0; while true; do i=$((i+1)); done"], { pty: false });
  const ic0 = comp.clock().icount;
  const cpuStep1 = await comp.step(50);
  const ic1 = comp.clock().icount;
  assert.ok(ic1 > ic0 && cpuStep1.guest_instructions > 0, "Expected CPU-bound process to execute instructions");

  await new Promise((r) => setTimeout(r, 250));
  const ic2 = comp.clock().icount;
  assert.equal(ic2, ic1, "CPU-bound spinner leaked instructions while paused");

  const cpuStep2 = await comp.step(50);
  const ic3 = comp.clock().icount;
  assert.ok(ic3 > ic2 && cpuStep2.guest_instructions > 0, "Expected CPU-bound process to resume on next step");
  await comp.virtualClock.runFree(async () => {
    spinProc.kill();
    await new Promise((r) => setTimeout(r, 20));
  });

  // Queued evdev actions stay paused until step(), and /dev/fb0 paints cleanly
  const fbProc = await comp.startFramebufferDesktop();
  const icBeforeAct = comp.clock().icount;
  for (const action of [
    { verb: "move", x: 40, y: 30 },
    { verb: "click", x: 40, y: 30 },
    { verb: "key", key: "ctrl+c" },
    { verb: "type", text: "ok" },
  ]) {
    const r = await comp.act(action);
    assert.equal(r.ok, true);
  }
  await new Promise((r) => setTimeout(r, 100));
  assert.equal(comp.clock().icount, icBeforeAct, "evdev actions prematurely unpaused VM");

  await comp.step(200);
  const shot = await comp.screenshot();
  assert.ok(shot, "Expected non-null /dev/fb0 screenshot");
  assert.equal(shot.width, 160);
  assert.equal(shot.height, 100);
  assert.equal(shot.rgba[3], 255);
  await comp.virtualClock.runFree(() => {
    fbProc.kill();
  });

  // resume() -> pause() lifecycle
  const resumed = await comp.resume();
  assert.equal(resumed.mode, "free");
  await new Promise((r) => setTimeout(r, 20));
  const repaused = await comp.pause();
  assert.equal(repaused.mode, "stepped");
  assert.equal(repaused.paused, true);

  // Guest wall clock matches virtual clock
  const endRes = await comp.exec("sh", ["-c", "date -u +%s"]);
  const endGuestSec = Number(endRes.stdout.trim());
  const expectedSec = Math.floor(comp.clock().virtual_realtime_ms / 1000);
  assert.ok(Math.abs(endGuestSec - expectedSec) <= 2, `Clock mismatch: guest=${endGuestSec}, host=${expectedSec}`);
} finally {
  await comp.stop();
}

// 3. JSON-RPC bridge.mjs stepped-mode verification
{
  const bridgePath = path.resolve(__dirname, "./bridge.mjs");
  const env = { ...process.env };
  if (unkernelPath) env.UNKERNEL_MODULE = unkernelPath;
  const child = spawnChild(process.execPath, [bridgePath], {
    stdio: ["pipe", "pipe", "pipe"],
    env,
  });
  let stderr = "";
  child.stderr.on("data", (d) => (stderr += d.toString()));
  const rl = readline.createInterface({ input: child.stdout, crlfDelay: Infinity });
  const pending = new Map();
  let nextId = 1;
  rl.on("line", (line) => {
    if (!line.trim()) return;
    const msg = JSON.parse(line);
    const entry = pending.get(msg.id);
    if (!entry) return;
    pending.delete(msg.id);
    if (msg.error) entry.reject(new Error(msg.error));
    else entry.resolve(msg.result);
  });
  const rpc = (method, params = {}) =>
    new Promise((resolve, reject) => {
      const id = nextId++;
      pending.set(id, { resolve, reject });
      child.stdin.write(JSON.stringify({ id, method, params }) + "\n");
    });

  try {
    const booted = await rpc("boot", {
      os: "linux",
      width: 160,
      height: 100,
      memoryMiB: 256,
      startDesktop: true,
      stepped: true,
      initialEpochMs: FIXED_EPOCH,
      nsPerInsn: 4,
      seed: 99,
    });
    assert.equal(booted.stepped, true);
    assert.equal(booted.clock.mode, "stepped");
    assert.equal(booted.clock.paused, true);

    const s1 = await rpc("step", { dt_ms: 500 });
    assert.equal(s1.elapsed_virtual_ms, 500);

    const wRes = await rpc("act", { action: { verb: "wait", seconds: 2 } });
    assert.equal(wRes.ok, true);
    assert.equal(wRes.elapsed_virtual_ms, 2000);

    const shot = await rpc("screenshot");
    assert.equal(shot.width, 160);
    assert.equal(shot.height, 100);
    assert.ok(shot.rgba_b64 && shot.bytes === 160 * 100 * 4);

    const clk = await rpc("clock");
    assert.ok(clk.virtual_mono_ms >= 2500);

    const res = await rpc("resume");
    assert.equal(res.mode, "free");
    const pau = await rpc("pause");
    assert.equal(pau.mode, "stepped");
    assert.equal(pau.paused, true);

    const ex = await rpc("exec", { cmd: "date", args: ["-u", "+%s"] });
    const gSec = Number(ex.stdout.trim());
    assert.ok(gSec >= 1767225602 && gSec < 1767225660, `Bridge guest epoch mismatch: ${gSec}`);

    const stopped = await rpc("stop");
    assert.equal(stopped.ok, true);
  } finally {
    child.stdin.end();
    await new Promise((r) => child.once("exit", r));
    if (stderr.includes("Error")) {
      console.error("bridge stderr:", stderr);
    }
  }
}

console.log(
  JSON.stringify(
    {
      ok: true,
      suite: "test-step-time",
      wall_ms: Math.round(performance.now() - t0),
    },
    null,
    2
  )
);
process.exit(0);
