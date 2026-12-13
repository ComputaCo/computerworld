#!/usr/bin/env node
// Local JSON-RPC stdio bridge for ComputaCo Browser Computers (Linux, Windows/Wine, macOS/GNUstep)
// running on a real WebAssembly Linux 7.x kernel (`unkernel`) in Node 24+.
// Allows Python (`computerworld.BrowserComputer`) or any local process to drive real Wasm VMs
// at $0 cloud cost over newline-delimited JSON.
import readline from "node:readline";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { createBrowserComputer, BROWSER_OS_OPTIONS } from "./browser-computer.mjs";

let computer = null;
let fbProc = null;

async function handle(req) {
  const { method, params = {} } = req;
  if (method === "options") {
    return { options: BROWSER_OS_OPTIONS };
  }
  if (method === "boot") {
    if (computer) {
      await computer.stop();
      computer = null;
    }
    const unkernelModule = process.env.UNKERNEL_MODULE
      ? await import(pathToFileURL(path.resolve(process.env.UNKERNEL_MODULE)).href)
      : null;
    computer = await createBrowserComputer({
      os: params.os || "linux",
      width: params.width || 1024,
      height: params.height || 640,
      memoryMiB: params.memoryMiB || 1024,
      imageUrl: params.imageUrl,
      stepped: Boolean(params.stepped),
      initialEpochMs: params.initialEpochMs ?? params.initial_epoch_ms,
      nsPerInsn: params.nsPerInsn ?? params.ns_per_insn,
      seed: params.seed,
      unkernelModule,
    });
    if (params.startDesktop !== false) {
      fbProc = await computer.startFramebufferDesktop();
    }
    return {
      os: params.os || "linux",
      uname: computer.uname,
      boot_ms: computer.bootMs,
      layer: computer.layerStatus,
      stepped: computer.stepped,
      clock: computer.clock(),
    };
  }
  if (!computer) throw new Error("BrowserComputer not booted; call boot first");
  if (method === "step") {
    return await computer.step(Number(params.dt_ms ?? params.dtMs ?? 0));
  }
  if (method === "pause") {
    return await computer.pause();
  }
  if (method === "resume") {
    return await computer.resume();
  }
  if (method === "clock") {
    return computer.clock();
  }
  if (method === "screenshot") {
    const shot = await computer.screenshot();
    if (!shot) return { shot: null };
    return {
      width: shot.width,
      height: shot.height,
      bytes: shot.bytes,
      rgba_b64: Buffer.from(shot.rgba).toString("base64"),
    };
  }
  if (method === "act") {
    return await computer.act(params.action || params);
  }
  if (method === "exec") {
    return await computer.exec(params.cmd, params.args || []);
  }
  if (method === "stop") {
    if (fbProc) {
      try { fbProc.kill(); } catch {}
      fbProc = null;
    }
    await computer.stop();
    computer = null;
    return { ok: true };
  }
  throw new Error(`Unknown method: ${method}`);
}

const rl = readline.createInterface({ input: process.stdin, crlfDelay: Infinity });
rl.on("line", async (line) => {
  if (!line.trim()) return;
  let req;
  try {
    req = JSON.parse(line);
  } catch (e) {
    process.stdout.write(JSON.stringify({ id: null, error: String(e) }) + "\n");
    return;
  }
  try {
    const result = await handle(req);
    process.stdout.write(JSON.stringify({ id: req.id ?? null, result }) + "\n");
  } catch (e) {
    process.stdout.write(
      JSON.stringify({ id: req.id ?? null, error: e instanceof Error ? e.message : String(e) }) + "\n"
    );
  }
});
rl.on("close", async () => {
  if (computer) {
    try { await computer.stop(); } catch {}
  }
  process.exit(0);
});
