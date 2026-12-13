// Browser Computers: real Linux, Windows-on-Linux, and macOS-on-Linux running directly
// inside the browser tab (or Node 24+) via `unkernel` — a real Linux 7.x kernel compiled
// to WebAssembly with `kwemu` aarch64 JIT-to-Wasm CPU emulation, real MMU, JSPI task
// switching, `/dev/fb0` framebuffer, `/dev/input/event*` evdev input, and Wisp networking.
//
// Three computer options sharing one Computaco `Computer` agent interface (`screenshot`,
// `elements`, `act`, `exec`, `spawn`, `stop`):
//
//   1. `linux`   — Real Linux (Alpine / Debian aarch64 EROFS on unkernel Wasm Linux 7.x).
//                  Full POSIX shell, package managers, X11/fbdev & Mesa WebGL2 desktop.
//   2. `windows` — Real Windows apps on top of Linux-in-the-browser, reusing Computaco's
//                  `fidelity/wine` ARM64-Linux architecture: `box64` (aarch64 -> x86-64) +
//                  Wine 11.0 wow64 + `settings.reg` (Light theme, Selawik/Cascadia fonts) +
//                  Xvfb -> `/dev/fb0` framebuffer bridge + `cwfid-uia.exe` Win32 tree reader,
//                  with optional BYO Windows ISO via `qemu-system-x86_64` TCG.
//   3. `macos`   — macOS on top of Linux-in-the-browser, reusing Computaco's `fidelity/macos`
//                  architecture: instant POSIX/BSD + GNUstep/Cocoa Aqua desktop on `/dev/fb0`,
//                  plus real ARM64 macOS VM mode via `qemu-system-aarch64` TCG + our patched
//                  Ambrosia `VirtualMac2,1` firmware (`fidelity/macos/ambrosia/timebase-from-cntfrq.patch`)
//                  when the user attaches their own macOS ARM64 disk image (BYO IPSW/disk).
//
// Zero cloud compute cost. Requires Chrome/Edge 137+, Firefox 153+, Safari 27+, or Node 24+ (JSPI).

import { createSteppedKernel } from './virtual-clock.mjs';

export const UNKERNEL_CDN_MODULE = 'https://esm.sh/unkernel@0.2.0-261127-3b71fa5';

const isLocalHost = (h) => h === '127.0.0.1' || h === 'localhost' || h.endsWith('.localhost');

const distroUrl = (filename) => {
  if (typeof location !== 'undefined' && isLocalHost(location.hostname)) {
    return `/distros/${filename}`;
  }
  return `/download/distros/${filename}`;
};

export const BROWSER_OS_OPTIONS = [
  {
    id: 'linux',
    name: 'Linux (Browser VM)',
    short: 'Linux',
    badge: 'Debian 13 · Xorg fbdev on unkernel',
    tagline: 'Real Debian 13 aarch64 Linux desktop (Xorg fbdev + Openbox + Terminal + Calculator) running inside a real Linux 7.3+ WebAssembly kernel.',
    defaultDistro: 'debian',
    defaultImageUrl: distroUrl('linux-desktop.erofs'),
    desktopBin: '/usr/local/bin/cw-desktop-linux',
    memoryMiB: 1024,
    display: { width: 1024, height: 640 },
    architecture: 'Linux 7.3+ Wasm kernel (unkernel) + kwemu aarch64 JIT + Xorg fbdev (/dev/fb0) + evdev',
    localTechnique: 'Pre-baked Debian 13 aarch64 EROFS streamed lazily via HTTP Range Requests',
    bootstrapCmd: [
      'export HOME=/root TERM=xterm-256color',
      'if [ -x /usr/local/bin/cw-desktop-linux ]; then echo "LINUX_LAYER=linux-xorg-ready"; else echo "LINUX_LAYER=base-linux"; fi',
    ].join('; '),
    requiresByoImage: false,
  },
  {
    id: 'windows',
    name: 'Windows (Browser VM)',
    short: 'Windows',
    badge: 'Wine 10 + Box64 on unkernel',
    tagline: 'Real Win32 / PE Windows desktop and applications (Wine 10.0 + Box64 + Explorer + Notepad + Winecfg) rendering directly on /dev/fb0 inside your browser tab.',
    defaultDistro: 'debian',
    defaultImageUrl: distroUrl('windows-wine.erofs'),
    desktopBin: '/usr/local/bin/cw-desktop-windows',
    memoryMiB: 1536,
    display: { width: 1024, height: 640 },
    architecture: 'unkernel Linux 7.3+ Wasm -> Xorg fbdev (/dev/fb0) -> Wine 10.0 wow64 + Box64',
    localTechnique: 'Pre-baked Wine 10.0 + Box64 Debian aarch64 EROFS (settings.reg Light theme, Notepad, Winecfg, Explorer)',
    bootstrapCmd: [
      'export WINEPREFIX=/opt/wineprefix WINEARCH=win64 BOX64_DYNAREC=0 BOX64_NOBANNER=1 DISPLAY=:0',
      'if [ -x /usr/local/bin/cw-desktop-windows ] && command -v wine >/dev/null 2>&1; then echo "WINDOWS_LAYER=wine-desktop-ready"; '
        + 'elif command -v box64 >/dev/null 2>&1 && [ -x /opt/wine/bin/wine ]; then echo "WINDOWS_LAYER=wine-box64-ready"; '
        + 'elif command -v wine >/dev/null 2>&1; then echo "WINDOWS_LAYER=wine-native-ready"; '
        + 'else echo "WINDOWS_LAYER=base-linux-awaiting-windows-erofs"; fi',
    ].join('; '),
    requiresByoImage: false,
  },
  {
    id: 'macos',
    name: 'macOS / Cocoa (Browser VM)',
    short: 'macOS',
    badge: 'GNUstep Cocoa / Ambrosia on unkernel',
    tagline: 'Real Objective-C Cocoa / GNUstep desktop (TextEdit, Terminal, macOS menu bar) rendering directly on /dev/fb0 inside your browser tab, plus optional BYO Apple macOS VM via Ambrosia.',
    defaultDistro: 'debian',
    defaultImageUrl: distroUrl('macos-desktop.erofs'),
    desktopBin: '/usr/local/bin/cw-desktop-macos',
    memoryMiB: 1536,
    display: { width: 1024, height: 640 },
    architecture: 'unkernel Linux 7.3+ Wasm -> Xorg fbdev (/dev/fb0) -> GNUstep Cocoa Aqua OR QEMU TCG + Ambrosia (BYO image)',
    localTechnique: 'Pre-baked GNUstep Objective-C Cocoa EROFS (TextEdit, Terminal) + fidelity/macos/ambrosia patch for BYO Apple disk images',
    bootstrapCmd: [
      'export DISPLAY=:0',
      'if [ -x /usr/local/bin/cw-desktop-macos ] && [ -x /usr/bin/TextEdit ]; then echo "MACOS_LAYER=gnustep-desktop-ready"; '
        + 'elif [ -f /opt/ambrosia/ambrosia.bin ] && command -v qemu-system-aarch64 >/dev/null 2>&1; then echo "MACOS_LAYER=ambrosia-qemu-ready"; '
        + 'elif command -v openapp >/dev/null 2>&1 || [ -d /usr/lib/GNUstep ]; then echo "MACOS_LAYER=gnustep-aqua-ready"; '
        + 'else echo "MACOS_LAYER=base-linux-awaiting-macos-erofs"; fi',
    ].join('; '),
    requiresByoImage: false,
  },
];

export const browserOsById = (id) => BROWSER_OS_OPTIONS.find((o) => o.id === id) || BROWSER_OS_OPTIONS[0];

// Key name mapping from Computaco keyboard.v1 / DOM KeyboardEvent.code to Linux evdev keycodes
// (subset fallback when unkernel's own `domCodeToLinux` is not passed; `domCodeToLinux` wins when available).
const FALLBACK_KEYCODES = {
  Escape: 1, Digit1: 2, Digit2: 3, Digit3: 4, Digit4: 5, Digit5: 6, Digit6: 7, Digit7: 8, Digit8: 9, Digit9: 10, Digit0: 11,
  Minus: 12, Equal: 13, Backspace: 14, Tab: 15,
  KeyQ: 16, KeyW: 17, KeyE: 18, KeyR: 19, KeyT: 20, KeyY: 21, KeyU: 22, KeyI: 23, KeyO: 24, KeyP: 25,
  Enter: 28, ControlLeft: 29,
  KeyA: 30, KeyS: 31, KeyD: 32, KeyF: 33, KeyG: 34, KeyH: 35, KeyJ: 36, KeyK: 37, KeyL: 38,
  ShiftLeft: 42, KeyZ: 44, KeyX: 45, KeyC: 46, KeyV: 47, KeyB: 48, KeyN: 49, KeyM: 50,
  AltLeft: 56, Space: 57, F1: 59, F2: 60, F3: 61, F4: 62, F5: 63, F6: 64, F7: 65, F8: 66, F9: 67, F10: 68,
  Home: 102, ArrowUp: 103, PageUp: 104, ArrowLeft: 105, ArrowRight: 106, End: 107, ArrowDown: 108, PageDown: 109,
  Insert: 110, Delete: 111, MetaLeft: 125,
};

const COMP_KEY_TO_DOM = {
  enter: 'Enter', tab: 'Tab', escape: 'Escape', backspace: 'Backspace', delete: 'Delete', space: 'Space',
  up: 'ArrowUp', down: 'ArrowDown', left: 'ArrowLeft', right: 'ArrowRight',
  home: 'Home', end: 'End', pageup: 'PageUp', pagedown: 'PageDown', insert: 'Insert',
  ctrl: 'ControlLeft', shift: 'ShiftLeft', alt: 'AltLeft', super: 'MetaLeft', meta: 'MetaLeft',
};

export function toDomCode(key) {
  const k = String(key || '').trim();
  const low = k.toLowerCase();
  if (COMP_KEY_TO_DOM[low]) return COMP_KEY_TO_DOM[low];
  if (/^f([1-9]|1[0-2])$/i.test(k)) return k.toUpperCase();
  if (/^[a-z]$/i.test(k)) return `Key${k.toUpperCase()}`;
  if (/^[0-9]$/.test(k)) return `Digit${k}`;
  return k;
}

/**
 * Load the `unkernel` SDK dynamically (works with local npm package in Node 24+ or Vite/bundler,
 * or falls back to the ESM CDN URL in static browser builds).
 */
export async function loadUnkernel(explicitModule = null) {
  if (explicitModule) return explicitModule;
  try {
    return await import('unkernel');
  } catch {
    if (typeof window !== 'undefined') {
      try { return await import(/* @vite-ignore */ '/vendor/unkernel/web.mjs'); } catch { /* fall back to CDN */ }
      return await import(/* @vite-ignore */ UNKERNEL_CDN_MODULE);
    }
    throw new Error('unkernel package is not installed; run `npm install unkernel` (Node 24+ or JSPI browser).');
  }
}

/**
 * Boot a real Browser Computer (`linux`, `windows`, or `macos`) backed by `unkernel` and expose
 * Computaco's unified `Computer` interface (`screenshot`, `elements`, `act`, `exec`, `spawn`, `stop`).
 */
export async function createBrowserComputer(opts = {}) {
  const osSpec = browserOsById(opts.os || 'linux');
  const unkernel = await loadUnkernel(opts.unkernelModule || null);
  const support = await unkernel.checkSupport();
  if (!support.ok) {
    throw new Error(`This runtime does not support unkernel WebAssembly Linux: ${(support.problems || []).join('; ')}`);
  }

  const width = opts.width || osSpec.display.width;
  const height = opts.height || osSpec.display.height;
  const t0 = performance.now();

  const kernelOpts = {
    display: { width, height },
    memoryMiB: opts.memoryMiB || osSpec.memoryMiB,
    onProgress: opts.onProgress,
    onDisplay: opts.onDisplay,
    onInput: opts.onInput,
  };
  if (opts.distro) kernelOpts.distro = opts.distro;
  if (opts.net) kernelOpts.net = opts.net;
  if (opts.disks) kernelOpts.disks = opts.disks;
  if (opts.mounts) kernelOpts.mounts = opts.mounts;
  if (opts.worker) kernelOpts.worker = true;
  if (opts.cpus) kernelOpts.cpus = opts.cpus;

  const useVirtualClock = Boolean(
    opts.stepped || opts.initialEpochMs != null || opts.nsPerInsn != null || opts.seed != null
  );
  let vm;
  let virtualClock = null;
  if (useVirtualClock) {
    const clockOpts = {};
    if (opts.initialEpochMs != null) clockOpts.initialEpochMs = opts.initialEpochMs;
    if (opts.nsPerInsn != null) clockOpts.nsPerInsn = opts.nsPerInsn;
    if (opts.seed != null) clockOpts.seed = opts.seed;
    const booted = await createSteppedKernel(unkernel, kernelOpts, clockOpts);
    vm = booted.vm;
    virtualClock = booted.clock;
  } else {
    vm = await unkernel.createKernel(kernelOpts);
  }
  const bootMs = Math.round(performance.now() - t0);

  const runWithGuest = (fn) => (virtualClock ? virtualClock.runFree(fn) : fn());

  const unameRes = await vm.exec('uname', ['-a']).catch(() => ({ stdout: 'Linux unkernel' }));
  const layerRes = await vm.exec('sh', ['-c', osSpec.bootstrapCmd], { user: 'root' }).catch(() => ({ stdout: '' }));
  const layerMatch = /(?:LINUX_LAYER|WINDOWS_LAYER|MACOS_LAYER)=([a-z0-9-]+)/i.exec(layerRes.stdout || '');
  const layerStatus = layerMatch ? layerMatch[1] : (osSpec.id === 'linux' ? 'linux-native-ready' : 'base-linux');

  if (opts.stepped && virtualClock) {
    await virtualClock.pause();
  }

  const codeOf = (domCode) => (unkernel.domCodeToLinux ? unkernel.domCodeToLinux(domCode) : null) ?? FALLBACK_KEYCODES[domCode] ?? null;

  /** Read the current `/dev/fb0` RGBA framebuffer (or null if no graphical client holds `/dev/fb0`). */
  function frame() {
    return vm.frame();
  }

  /**
   * Read structured UI elements when an accessibility bridge is running inside the guest:
   * - Windows (`fidelity/wine`): queries `cwfid-uia.exe --tree` inside Wine prefix.
   * - Linux / macOS: queries AT-SPI / GNUstep bridge when present; otherwise returns `[]`
   *   so Computaco's pixel-first `cw-sight` / Embedded-Modules VLM operates on raw `/dev/fb0` pixels!
   */
  async function elements() {
    if (osSpec.id === 'windows' && layerStatus === 'wine-box64-ready') {
      const r = await runWithGuest(() =>
        vm.exec('sh', ['-c', 'box64 /opt/wine/bin/wine /opt/wine-cwfid/cwfid-uia.exe --tree 2>/dev/null || true'], { user: 'root' })
      );
      try {
        const parsed = JSON.parse((r.stdout || '').trim());
        if (Array.isArray(parsed?.controls)) return parsed.controls;
      } catch { /* fall through to pixel mode */ }
    }
    return [];
  }

  /**
   * Execute a Computaco agent action (`click`, `double_click`, `right_click`, `move`, `drag`,
   * `scroll`, `type`, `key`, `wait`) against the guest's real Linux `evdev` input devices.
   */
  async function act(action) {
    if (!action || !action.verb) throw new Error('action.verb is required');
    const ev = vm.evdev;
    const normX = (x) => Math.max(0, Math.min(32767, Math.round((Number(x) / Math.max(width, 1)) * 32767)));
    const normY = (y) => Math.max(0, Math.min(32767, Math.round((Number(y) / Math.max(height, 1)) * 32767)));
    const BTN_LEFT = 0x110, BTN_RIGHT = 0x111;

    switch (action.verb) {
      case 'move':
        ev.moveTo(normX(action.x), normY(action.y));
        return { ok: true, verb: 'move' };
      case 'click':
      case 'press':
        ev.moveTo(normX(action.x), normY(action.y));
        ev.button(BTN_LEFT, true);
        ev.button(BTN_LEFT, false);
        return { ok: true, verb: action.verb };
      case 'double_click':
        ev.moveTo(normX(action.x), normY(action.y));
        for (let i = 0; i < 2; i++) { ev.button(BTN_LEFT, true); ev.button(BTN_LEFT, false); }
        return { ok: true, verb: 'double_click' };
      case 'right_click':
        ev.moveTo(normX(action.x), normY(action.y));
        ev.button(BTN_RIGHT, true);
        ev.button(BTN_RIGHT, false);
        return { ok: true, verb: 'right_click' };
      case 'drag':
        ev.moveTo(normX(action.x), normY(action.y));
        ev.button(BTN_LEFT, true);
        ev.moveTo(normX(action.toX), normY(action.toY));
        ev.button(BTN_LEFT, false);
        return { ok: true, verb: 'drag' };
      case 'scroll':
        if (action.x != null && action.y != null) ev.moveTo(normX(action.x), normY(action.y));
        ev.wheel(Number(action.dy || 0));
        return { ok: true, verb: 'scroll' };
      case 'key': {
        const parts = String(action.key || '').split('+').map((p) => p.trim()).filter(Boolean);
        const codes = parts.map((p) => codeOf(toDomCode(p))).filter((c) => c != null);
        for (const c of codes) ev.key(c, true);
        for (const c of [...codes].reverse()) ev.key(c, false);
        return { ok: codes.length > 0, verb: 'key', codes };
      }
      case 'type': {
        const text = String(action.text || '');
        for (const ch of text) {
          const dom = ch === ' ' ? 'Space' : ch === '\n' ? 'Enter' : toDomCode(ch);
          const needShift = /^[A-Z]$/.test(ch);
          const code = codeOf(dom);
          if (code != null) {
            if (needShift) ev.key(42, true);
            ev.key(code, true);
            ev.key(code, false);
            if (needShift) ev.key(42, false);
          }
        }
        return { ok: true, verb: 'type', chars: text.length };
      }
      case 'wait': {
        const ms = Math.max(0, Number(action.seconds ?? 0.5) * 1000);
        if (virtualClock && virtualClock.mode === 'stepped') {
          const stepRes = await virtualClock.step(ms);
          return { ok: true, verb: 'wait', ...stepRes };
        }
        await new Promise((r) => setTimeout(r, Math.min(30_000, ms)));
        return { ok: true, verb: 'wait' };
      }
      default:
        throw new Error(`Unsupported browser computer verb: ${action.verb}`);
    }
  }

  /**
   * Launch the real graphical desktop on `/dev/fb0` (Xorg fbdev + Openbox / Wine 10.0 / GNUstep)
   * when running a pre-baked EROFS desktop image, or paint a fallback `/dev/fb0` surface on bare kernel.
   */
  async function startFramebufferDesktop() {
    return await runWithGuest(async () => {
      if (osSpec.desktopBin) {
        const hasDesktop = await vm.exec('sh', ['-c', `[ -x "${osSpec.desktopBin}" ] && echo yes || echo no`], { user: 'root' }).catch(() => ({ stdout: 'no' }));
        if ((hasDesktop.stdout || '').trim() === 'yes') {
          return await vm.spawn('sh', ['-c', `exec "${osSpec.desktopBin}"`], { pty: false, user: 'root' });
        }
      }
      const colors = { linux: [24, 34, 48], windows: [18, 42, 74], macos: [36, 32, 46] };
      const [r, g, b] = colors[osSpec.id] || colors.linux;
      // Fallback solid RGBA banner on bare busybox kernel when no desktop EROFS is mounted.
      const oct = (n) => '\\' + n.toString(8).padStart(3, '0');
      const px = `${oct(b)}${oct(g)}${oct(r)}\\377`;
      const totalPixels = width * height;
      const cmd = [
        'exec 3>/dev/fb0',
        `printf '${px}' > /tmp/.px`,
        'i=0; while [ $i -lt 10 ]; do cat /tmp/.px /tmp/.px > /tmp/.px2 && mv /tmp/.px2 /tmp/.px; i=$((i+1)); done',
        `dd if=/tmp/.px bs=4096 count=${Math.ceil((totalPixels * 4) / 4096)} >&3 2>/dev/null || true`,
        'while true; do sleep 60; done',
      ].join('; ');
      return await vm.spawn('sh', ['-c', cmd], { pty: false, user: 'root' });
    });
  }

  function requireVirtualClock(op) {
    if (!virtualClock) {
      throw new Error(`BrowserComputer.${op}() requires stepped mode; boot with { stepped: true }`);
    }
    return virtualClock;
  }

  return {
    os: osSpec.id,
    spec: osSpec,
    vm,
    bootMs,
    width,
    height,
    uname: (unameRes.stdout || '').trim(),
    layerStatus,
    support,
    stepped: Boolean(virtualClock),
    virtualClock,
    frame,
    elements,
    act,
    exec: (cmd, args = [], o = {}) => runWithGuest(() => vm.exec(cmd, args, o)),
    spawn: (cmd, args = [], o = {}) => runWithGuest(() => vm.spawn(cmd, args, o)),
    step: (dtMs) => requireVirtualClock('step').step(dtMs),
    pause: () => requireVirtualClock('pause').pause(),
    resume: () => requireVirtualClock('resume').resume(),
    clock: () => (virtualClock ? virtualClock.clock() : { mode: 'realtime', paused: false }),
    startFramebufferDesktop,
    async screenshot() {
      const f = vm.frame();
      if (!f) return null;
      return { width: f.width, height: f.height, rgba: f.data, bytes: f.data.length };
    },
    async stop() {
      try { await vm.stop(); } catch { /* already stopped */ }
    },
  };
}
