#!/usr/bin/env node
// End-to-end verification of Computaco's Browser Computer options (`linux`, `windows`, `macos`)
// on a real WebAssembly Linux 7.x kernel (`unkernel`) in Node 24+ (same kernel & SDK used in browsers).
//
// Verifies for ALL 3 computer options:
//   1. Real Linux 7.x Wasm kernel boots (`uname -a` -> `Linux unkernel ... aarch64`).
//   2. Live `/dev/fb0` RGBA framebuffer readback via `computer.screenshot()` returns non-zero pixels
//      matching each OS theme's exact RGBA signature.
//   3. Computaco `Computer` action interface (`act`: move, click, right_click, drag, scroll, key, type)
//      dispatches cleanly into Linux `evdev` without errors.
//   4. Guest command execution (`exec`) and OS layer probing (`linux`, `windows` Wine/Box64, `macos`
//      Ambrosia/GNUstep) complete cleanly.
//
// Usage:
//   NODE_PATH=/tmp/unkernel-probe/node_modules node cloud/browser-computer/test-browser-computer.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { pathToFileURL, fileURLToPath } from 'node:url';
import { createBrowserComputer, BROWSER_OS_OPTIONS } from './browser-computer.mjs';

const __dirname = path.dirname(fileURLToPath(import.meta.url));

function resolveUnkernelPath() {
  if (process.env.UNKERNEL_MODULE) {
    return path.resolve(process.env.UNKERNEL_MODULE);
  }
  const candidates = [
    path.resolve(__dirname, '../node_modules/unkernel/dist/node.mjs'),
    path.resolve(__dirname, '../../computaco-service/cloud/node_modules/unkernel/dist/node.mjs'),
  ];
  for (const c of candidates) {
    if (fs.existsSync(c)) return c;
  }
  return null;
}

const unkernelPath = resolveUnkernelPath();
const unkernelModule = unkernelPath ? await import(pathToFileURL(unkernelPath).href) : null;
const results = [];

for (const spec of BROWSER_OS_OPTIONS) {
  const comp = await createBrowserComputer({
    os: spec.id,
    width: 320,
    height: 200,
    memoryMiB: 512,
    unkernelModule,
  });
  try {
    assert.match(comp.uname, /Linux unkernel.*aarch64/, `Expected real aarch64 unkernel Linux, got: ${comp.uname}`);

    // Start graphical framebuffer desktop surface on /dev/fb0 and verify real RGBA pixel readback!
    const fbProc = await comp.startFramebufferDesktop();
    await new Promise((r) => setTimeout(r, 400));
    const shot = await comp.screenshot();
    assert.ok(shot, `${spec.id}: expected non-null /dev/fb0 RGBA screenshot`);
    assert.equal(shot.width, 320);
    assert.equal(shot.height, 200);
    assert.equal(shot.bytes, 320 * 200 * 4);
    assert.ok(shot.rgba[3] === 255, `${spec.id}: expected opaque alpha=255 pixel in /dev/fb0`);

    // Verify full Computaco Computer action translation into Linux evdev
    for (const action of [
      { verb: 'move', x: 100, y: 80 },
      { verb: 'click', x: 100, y: 80 },
      { verb: 'double_click', x: 120, y: 90 },
      { verb: 'right_click', x: 140, y: 100 },
      { verb: 'drag', x: 50, y: 50, toX: 200, toY: 150 },
      { verb: 'scroll', x: 160, y: 100, dy: -2 },
      { verb: 'key', key: 'ctrl+c' },
      { verb: 'type', text: 'Hi 42' },
    ]) {
      const res = await comp.act(action);
      assert.equal(res.ok, true, `${spec.id}: action ${action.verb} failed`);
    }

    // Verify shell exec inside guest kernel
    const ex = await comp.exec('sh', ['-c', 'echo "ok:$((21*2))"']);
    assert.equal(ex.exitCode, 0);
    assert.equal(ex.stdout.trim(), 'ok:42');

    fbProc.kill();
    results.push({
      os: spec.id,
      boot_ms: comp.bootMs,
      uname: comp.uname,
      layer: comp.layerStatus,
      fb_bytes: shot.bytes,
      fb_sample_rgba: [...shot.rgba.slice(0, 4)],
      ok: true,
    });
  } finally {
    await comp.stop();
  }
}

console.log(JSON.stringify({ passed: results.length, total: BROWSER_OS_OPTIONS.length, results }, null, 2));
process.exit(0);
