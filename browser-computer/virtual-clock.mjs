// Virtualized step-based clock & JSPI execution gate for `unkernel` WebAssembly Linux.
//
// Works in both Node 24+ and JSPI-capable browsers without modifying `unkernel.wasm` or
// `node_modules/unkernel`. Couples guest monotonic & realtime clocks to `kwemu`'s live
// 64-bit guest instruction counter (`cpu->icount`) during active execution, fast-forwards
// idle `poll_oneoff` timers deterministically inside `step(dtMs)`, and parks the VM at
// clean JSPI suspension points (`poll_oneoff`, `sched_yield`, `wasm_switch_to`) between steps.

const CLOCK_REALTIME = 0;
const CLOCK_THREAD_CPUTIME = 3;
const EVENTTYPE_CLOCK = 0;
const ERRNO_SUCCESS = 0;
const ERRNO_INVAL = 28;
const KW_CPU_ICOUNT_OFFSET = 32;

// Cross-environment next-turn scheduler: `setImmediate` in Node, `MessageChannel` in browsers.
let turnChannel = null;
const turnQueue = [];

function scheduleTurn(fn) {
  if (typeof setImmediate === "function") {
    const id = setImmediate(fn);
    return () => clearImmediate(id);
  }
  const entry = { fn, cancelled: false };
  if (typeof MessageChannel === "function") {
    if (!turnChannel) {
      const ch = new MessageChannel();
      ch.port1.onmessage = () => {
        const next = turnQueue.shift();
        if (!turnQueue.length) ch.port1.unref?.();
        if (next && !next.cancelled) next.fn();
      };
      ch.port1.unref?.();
      ch.port2.unref?.();
      turnChannel = ch;
    }
    if (turnQueue.push(entry) === 1) turnChannel.port1.ref?.();
    turnChannel.port2.postMessage(0);
    return () => {
      entry.cancelled = true;
    };
  }
  const id = setTimeout(() => {
    if (!entry.cancelled) fn();
  }, 0);
  return () => {
    entry.cancelled = true;
    clearTimeout(id);
  };
}

function normalizeSeed(seed) {
  if (typeof seed === "bigint") return seed & 0xffffffffffffffffn;
  if (typeof seed === "number") return BigInt(Math.trunc(seed)) & 0xffffffffffffffffn;
  const s = String(seed);
  // FNV-1a 64-bit hash for string seeds
  let h = 0xcbf29ce484222325n;
  for (let i = 0; i < s.length; i++) {
    h ^= BigInt(s.charCodeAt(i));
    h = (h * 0x100000001b3n) & 0xffffffffffffffffn;
  }
  return h;
}

/** Deterministic SplitMix64 byte generator for optional seeded `random_get`. */
function createSeededRandom(seed) {
  let state = normalizeSeed(seed);
  const nextU64 = () => {
    state = (state + 0x9e3779b97f4a7c15n) & 0xffffffffffffffffn;
    let z = state;
    z = ((z ^ (z >> 30n)) * 0xbf58476d1ce4e5b9n) & 0xffffffffffffffffn;
    z = ((z ^ (z >> 27n)) * 0x94d049bb133111ebn) & 0xffffffffffffffffn;
    return (z ^ (z >> 31n)) & 0xffffffffffffffffn;
  };
  return function fillBytes(dst, offset, len) {
    let i = 0;
    while (i < len) {
      let w = nextU64();
      for (let b = 0; b < 8 && i < len; b++, i++) {
        dst[offset + i] = Number(w & 0xffn);
        w >>= 8n;
      }
    }
  };
}

function never() {
  return new Promise(() => {});
}

export class VirtualClockController {
  /**
   * @param {object} [opts]
   * @param {number} [opts.initialEpochMs] - Initial UTC wall-clock epoch in ms (defaults to `Date.now()`).
   * @param {number|bigint} [opts.nsPerInsn=4] - Virtual nanoseconds per guest instruction (4 => 250 MIPS).
   * @param {number|bigint} [opts.spinTickNs=1000] - Synthetic ns advance on repeated kernel-only `clock_time_get` spins (e.g. `__delay`).
   * @param {number} [opts.freePollStepMs=10] - Max virtual jump per poll turn while running in `"free"` mode.
   * @param {number|bigint|string|null} [opts.seed=null] - Optional deterministic PRNG seed for WASI `random_get`.
   */
  constructor({
    initialEpochMs = Date.now(),
    nsPerInsn = 4n,
    spinTickNs = 1000n,
    freePollStepMs = 10,
    seed = null,
  } = {}) {
    const parsedNsPerInsn = BigInt(nsPerInsn);
    if (parsedNsPerInsn < 1n) {
      throw new RangeError(`nsPerInsn must be >= 1, got ${nsPerInsn}`);
    }
    this.initialEpochMs = Number(initialEpochMs);
    this.initialEpochNs = BigInt(Math.round(this.initialEpochMs)) * 1_000_000n;
    this.vMonoNs = 1_000_000n; // start at 1 ms monotonic
    this.nsPerInsn = parsedNsPerInsn;
    this.spinTickNs = BigInt(spinTickNs);
    this.freePollStepNs = BigInt(Math.max(1, Math.round(freePollStepMs))) * 1_000_000n;
    this.seed = seed;
    this.fillRandom = seed != null ? createSeededRandom(seed) : null;

    this.kernel = null;
    this.lastIcount = 0n;
    this.sameIcountReads = 0;

    // Modes: "free" (auto-pumps virtual time, used during boot/exec) | "stepped" (paused except during step())
    this.mode = "free";
    this.freeDepth = 0;
    this.restoreSteppedAfterFree = false;

    this.activeStep = null;
    this.pausedResume = null;
    this.pausedKind = null; // "poll" | "yield" | "switch" | null
    this.pausedPollDeadlineNs = null;
    this.pendingWake = false;
    this.pauseWaiters = [];

    this.stats = {
      clockReads: 0,
      polls: 0,
      yields: 0,
      switches: 0,
      idleJumps: 0,
      steps: 0,
    };
  }

  get virtualMonoMs() {
    return Number(this.vMonoNs) / 1e6;
  }

  get virtualRealtimeMs() {
    return Number(this.initialEpochNs + this.vMonoNs) / 1e6;
  }

  vRealNs() {
    return this.initialEpochNs + this.vMonoNs;
  }

  isPaused() {
    return this.pausedResume !== null;
  }

  readIcount() {
    const k = this.kernel;
    if (!k?.exports?.wasm_kw_cpu || !k.memory) return 0n;
    const kwCpuAddr = Number(k.exports.wasm_kw_cpu.value);
    const dv = new DataView(k.memory.buffer);
    const cpuPtr = Number(dv.getBigUint64(kwCpuAddr, true));
    if (!cpuPtr) return 0n;
    return dv.getBigUint64(cpuPtr + KW_CPU_ICOUNT_OFFSET, true);
  }

  syncClockFromIcount() {
    const cur = this.readIcount();
    if (cur > this.lastIcount) {
      const d = cur - this.lastIcount;
      this.lastIcount = cur;
      this.sameIcountReads = 0;
      this.vMonoNs += d * this.nsPerInsn;
    } else {
      // Handle kernel-only busy waits like `__delay()` or boot calibration loops
      // where guest icount does not change between consecutive clock_time_get calls.
      this.sameIcountReads++;
      if (this.sameIcountReads >= 2) {
        this.vMonoNs += this.spinTickNs;
      }
    }
  }

  clock() {
    return {
      mode: this.mode,
      paused: this.isPaused(),
      parked_at: this.pausedKind,
      virtual_mono_ms: this.virtualMonoMs,
      virtual_realtime_ms: this.virtualRealtimeMs,
      initial_epoch_ms: this.initialEpochMs,
      icount: Number(this.readIcount()),
      ns_per_insn: Number(this.nsPerInsn),
      seeded: this.seed != null,
      stats: { ...this.stats },
    };
  }

  #park(kind, resumeFn, pollDeadlineNs = null) {
    this.pausedKind = kind;
    this.pausedResume = resumeFn;
    this.pausedPollDeadlineNs = pollDeadlineNs;

    if (this.activeStep) {
      const s = this.activeStep;
      this.activeStep = null;
      this.stats.steps++;
      s.resolve({
        virtual_mono_ms: this.virtualMonoMs,
        virtual_realtime_ms: this.virtualRealtimeMs,
        elapsed_virtual_ms: Number(this.vMonoNs - s.startMonoNs) / 1e6,
        guest_instructions: Number(this.readIcount() - s.startIcount),
        parked_at: kind,
        polls: s.polls,
        yields: s.yields,
      });
    }

    if (this.pauseWaiters.length) {
      const waiters = this.pauseWaiters.splice(0);
      for (const r of waiters) r();
    }
  }

  #resumeParked() {
    const fn = this.pausedResume;
    this.pausedResume = null;
    this.pausedKind = null;
    this.pausedPollDeadlineNs = null;
    this.pendingWake = false;
    if (fn) fn();
  }

  /**
   * Enter stepped mode and wait until the VM parks cleanly at a JSPI suspension point.
   */
  async pause() {
    this.mode = "stepped";
    if (this.isPaused() || this.kernel?.result) return this.clock();
    await new Promise((resolve) => this.pauseWaiters.push(resolve));
    return this.clock();
  }

  /**
   * Leave stepped mode and resume free virtual-time execution.
   */
  async resume() {
    if (this.activeStep) {
      throw new Error("Cannot resume() while step() is in progress");
    }
    this.mode = "free";
    if (this.isPaused() && !this.kernel?.result) {
      this.#resumeParked();
    }
    return this.clock();
  }

  /**
   * Temporarily switch to free virtual-time pumping for an async host-guest RPC
   * (such as `exec()` or `spawn()`), restoring stepped/paused mode once all nested
   * `runFree()` calls complete.
   */
  async runFree(fn) {
    if (this.freeDepth === 0) {
      this.restoreSteppedAfterFree = this.mode === "stepped";
      this.mode = "free";
      if (this.isPaused() && !this.kernel?.result) {
        this.#resumeParked();
      }
    }
    this.freeDepth++;
    try {
      return await fn();
    } finally {
      this.freeDepth--;
      if (this.freeDepth === 0 && this.restoreSteppedAfterFree) {
        this.restoreSteppedAfterFree = false;
        if (!this.kernel?.result) {
          await this.pause();
        }
      }
    }
  }

  /**
   * Advance the VM by `dtMs` milliseconds of virtual time, pumping kernel timers,
   * queued host IRQs (e.g. evdev/console/vsock), and guest instructions, then pause cleanly.
   */
  async step(dtMs) {
    const ms = Number(dtMs);
    if (!Number.isFinite(ms) || ms < 0) {
      throw new RangeError(`step(dtMs) requires a finite non-negative number, got ${dtMs}`);
    }
    if (this.kernel?.result) {
      throw new Error(`Cannot step: kernel has exited (${this.kernel.result.reason})`);
    }
    if (this.activeStep) {
      throw new Error("step() already in progress");
    }
    if (this.mode !== "stepped") {
      await this.pause();
    }
    if (this.kernel?.result) {
      throw new Error(`Cannot step: kernel has exited (${this.kernel.result.reason})`);
    }

    const dtNs = BigInt(Math.round(ms * 1e6));
    const startMonoNs = this.vMonoNs;
    const targetNs = startMonoNs + dtNs;
    const startIcount = this.readIcount();

    // Fast path: parked idle in poll_oneoff with no pending host wake and next timer past targetNs.
    if (
      this.pausedKind === "poll" &&
      !this.pendingWake &&
      (dtNs === 0n || (this.pausedPollDeadlineNs !== null && this.pausedPollDeadlineNs > targetNs))
    ) {
      this.vMonoNs = targetNs;
      this.stats.steps++;
      return {
        virtual_mono_ms: this.virtualMonoMs,
        virtual_realtime_ms: this.virtualRealtimeMs,
        elapsed_virtual_ms: Number(this.vMonoNs - startMonoNs) / 1e6,
        guest_instructions: 0,
        parked_at: "poll-fast-skip",
        polls: 0,
        yields: 0,
      };
    }

    return await new Promise((resolve, reject) => {
      this.activeStep = {
        targetNs,
        startMonoNs,
        startIcount,
        resolve,
        reject,
        polls: 0,
        yields: 0,
      };
      if (this.pausedKind === "poll") {
        if (!this.pendingWake && this.pausedPollDeadlineNs !== null && this.pausedPollDeadlineNs <= targetNs) {
          if (this.pausedPollDeadlineNs > this.vMonoNs) {
            this.vMonoNs = this.pausedPollDeadlineNs;
            this.stats.idleJumps++;
          }
        }
      }
      this.#resumeParked();
    });
  }

  /**
   * Attach WASI & task-switch virtual clock hooks onto a `Kernel` instance's Wasm imports.
   */
  attach(kernel, imports) {
    this.kernel = kernel;
    const w = kernel.wasi;
    const ctrl = this;

    // Unblock any pending pause()/step() callers if the kernel exits unexpectedly.
    kernel.exited.then((res) => {
      if (ctrl.activeStep) {
        const s = ctrl.activeStep;
        ctrl.activeStep = null;
        s.reject(new Error(`kernel exited during step (${res?.reason ?? "unknown"})`));
      }
      if (ctrl.pauseWaiters.length) {
        const waiters = ctrl.pauseWaiters.splice(0);
        for (const r of waiters) r();
      }
    });

    // Override WasiHost time helpers so subscriptions() and ready() see virtual time.
    w.monotonicMs = () => Number(ctrl.vMonoNs) / 1e6;
    w.clockNs = (id) => (id === CLOCK_REALTIME ? ctrl.vRealNs() : ctrl.vMonoNs);

    const wasi = imports.wasi_snapshot_preview1;
    const uk = imports.unkernel;

    // Optional deterministic random_get when seeded.
    if (ctrl.fillRandom) {
      wasi.random_get = (buf, len) => {
        ctrl.fillRandom(w.u8(), Number(buf), Number(len));
        return ERRNO_SUCCESS;
      };
    }

    // 1. Virtual clock_time_get
    wasi.clock_time_get = (id, _precision, time) => {
      ctrl.stats.clockReads++;
      ctrl.syncClockFromIcount();
      const dv = w.dv();
      if (id === CLOCK_REALTIME) {
        dv.setBigUint64(time, ctrl.vRealNs(), true);
        return ERRNO_SUCCESS;
      }
      if (id > CLOCK_THREAD_CPUTIME) return ERRNO_INVAL;
      const p = kernel.poller;
      if (p !== null) p.poll();
      dv.setBigUint64(time, ctrl.vMonoNs, true);
      return ERRNO_SUCCESS;
    };

    // 2. Virtual poll_oneoff (JSPI Suspending)
    wasi.poll_oneoff = new WebAssembly.Suspending((inp, out, nsubs, nevents) => {
      if (kernel.result) return never();
      if (!nsubs) return ERRNO_INVAL;
      ctrl.stats.polls++;
      if (ctrl.activeStep) ctrl.activeStep.polls++;
      ctrl.syncClockFromIcount();

      const subs = w.subscriptions(inp, nsubs);
      const readyNow = w.ready(subs);
      if (readyNow.length) {
        if (ctrl.mode === "stepped" && (!ctrl.activeStep || ctrl.vMonoNs >= ctrl.activeStep.targetNs)) {
          return new Promise((resolve) => {
            ctrl.#park(
              "poll",
              () => {
                if (kernel.result) return;
                w.writeEvents(out, nevents, w.ready(subs));
                resolve(ERRNO_SUCCESS);
              },
              ctrl.vMonoNs
            );
          });
        }
        w.writeEvents(out, nevents, readyNow);
        return ERRNO_SUCCESS;
      }
      if (kernel.poller?.idle()) {
        w.writeEvents(out, nevents, w.ready(subs));
        return ERRNO_SUCCESS;
      }
      kernel.stats.idles++;

      let minDeadlineMonoNs = null;
      for (const s of subs) {
        if (s.tag === EVENTTYPE_CLOCK) {
          const dMono = s.clock === CLOCK_REALTIME ? s.deadline - ctrl.initialEpochNs : s.deadline;
          if (minDeadlineMonoNs === null || dMono < minDeadlineMonoNs) {
            minDeadlineMonoNs = dMono;
          }
        }
      }

      return new Promise((resolve) => {
        let settled = false;
        let cancelPending = null;

        const finish = () => {
          if (settled) return;
          settled = true;
          if (cancelPending) {
            cancelPending();
            cancelPending = null;
          }
          kernel.idleWake = null;
          kernel.poller?.awake();
          if (kernel.result) return;
          w.writeEvents(out, nevents, w.ready(subs));
          resolve(ERRNO_SUCCESS);
        };

        kernel.idleWake = () => {
          if (ctrl.mode === "stepped" && !ctrl.activeStep) {
            // Stay parked between steps; flag wake so the next step() delivers the IRQ immediately.
            ctrl.pendingWake = true;
            return;
          }
          finish();
        };

        if (ctrl.mode === "free") {
          // Auto-pump mode (boot / exec): cap real-time yield to <= 2ms so host async callbacks
          // (like vsock connectRetry) run without outrunning virtual time.
          const waitNs =
            minDeadlineMonoNs !== null && minDeadlineMonoNs > ctrl.vMonoNs
              ? minDeadlineMonoNs - ctrl.vMonoNs
              : 1_000_000n;
          const waitMs = Math.min(2, Math.max(0, Number(waitNs) / 1e6));
          const timerId = setTimeout(() => {
            cancelPending = null;
            if (settled) return;
            if (ctrl.mode === "stepped" && !ctrl.activeStep) {
              ctrl.#park("poll", finish, minDeadlineMonoNs);
              return;
            }
            const jumpNs = waitNs < ctrl.freePollStepNs ? waitNs : ctrl.freePollStepNs;
            if (jumpNs > 0n) {
              ctrl.vMonoNs += jumpNs;
              ctrl.stats.idleJumps++;
            }
            finish();
          }, waitMs);
          cancelPending = () => clearTimeout(timerId);
          return;
        }

        if (!ctrl.activeStep) {
          ctrl.#park("poll", finish, minDeadlineMonoNs);
          return;
        }

        const targetNs = ctrl.activeStep.targetNs;

        // Yield one event-loop turn so any in-flight host microtasks/vsock callbacks settle.
        cancelPending = scheduleTurn(() => {
          cancelPending = null;
          if (settled) return;
          if (!ctrl.activeStep) {
            ctrl.#park("poll", finish, minDeadlineMonoNs);
            return;
          }
          if (ctrl.pendingWake || w.ready(subs).length > 0) {
            ctrl.pendingWake = false;
            finish();
            return;
          }
          if (minDeadlineMonoNs !== null && minDeadlineMonoNs <= targetNs) {
            if (minDeadlineMonoNs > ctrl.vMonoNs) {
              ctrl.vMonoNs = minDeadlineMonoNs;
              ctrl.stats.idleJumps++;
            }
            finish();
            return;
          }
          if (targetNs > ctrl.vMonoNs) {
            ctrl.vMonoNs = targetNs;
            ctrl.stats.idleJumps++;
          }
          ctrl.#park("poll", finish, minDeadlineMonoNs);
        });
      });
    });

    // 3. Virtual sched_yield (JSPI Suspending)
    wasi.sched_yield = new WebAssembly.Suspending(() => {
      if (kernel.result) return never();
      kernel.stats.yields++;
      ctrl.stats.yields++;
      if (ctrl.activeStep) ctrl.activeStep.yields++;
      ctrl.syncClockFromIcount();

      if (ctrl.mode === "stepped" && (!ctrl.activeStep || ctrl.vMonoNs >= ctrl.activeStep.targetNs)) {
        return new Promise((resolve) => {
          ctrl.#park("yield", () => {
            if (kernel.result) return;
            resolve(ERRNO_SUCCESS);
          });
        });
      }
      return new Promise((resolve) => {
        scheduleTurn(() => resolve(kernel.result ? never() : ERRNO_SUCCESS));
      });
    });

    // 4. Hook wasm_switch_to so context switches can also pause cleanly when budget is reached.
    const MY_STACK_DROPPED = Symbol("virtual-clock stack dropped");
    const origOnTrap = kernel.onTrap;
    kernel.onTrap = function (e) {
      if (e === MY_STACK_DROPPED) return;
      return origOnTrap.call(this, e);
    };

    uk.wasm_switch_to = new WebAssembly.Suspending((prev, next, isNew, prevDead) => {
      if (kernel.result) return never();
      kernel.stats.switches++;
      ctrl.stats.switches++;
      ctrl.syncClockFromIcount();

      const doResumeNext = () => {
        if (kernel.result) return;
        if (isNew) {
          const old = kernel.resumers.get(next);
          if (old) {
            kernel.resumers.delete(next);
            old(Promise.reject(MY_STACK_DROPPED));
          }
          queueMicrotask(() => {
            kernel
              .retFromFork(prev, next)
              .then(() => kernel.fatal("task returned from ret_from_fork"), (e) => kernel.onTrap(e));
          });
        } else {
          const resume = kernel.resumers.get(next);
          if (!resume) kernel.fatal(`switch to unknown task 0x${next.toString(16)}`);
          else {
            kernel.resumers.delete(next);
            resume(prev);
          }
        }
      };

      const parked = prevDead
        ? Promise.reject(MY_STACK_DROPPED)
        : new Promise((r) => kernel.resumers.set(prev, r));

      if (ctrl.mode === "stepped" && (!ctrl.activeStep || ctrl.vMonoNs >= ctrl.activeStep.targetNs)) {
        ctrl.#park("switch", doResumeNext);
      } else {
        doResumeNext();
      }
      return parked;
    });
  }
}

/**
 * Boot an `unkernel` VM with a `VirtualClockController` attached to its Wasm imports.
 * Requires inline single-CPU mode (`worker: false`, `cpus: 1`).
 */
export async function createSteppedKernel(unkernel, kernelOpts = {}, clockOpts = {}) {
  if (kernelOpts.worker) {
    throw new Error("Stepped virtual-clock mode requires inline kernel execution (worker: false)");
  }
  if (kernelOpts.cpus && Number(kernelOpts.cpus) > 1) {
    throw new Error("Stepped virtual-clock mode currently supports single-CPU VMs only (cpus: 1)");
  }
  if (!unkernel?.Kernel?.prototype?.imports) {
    throw new Error("Loaded unkernel module does not export Kernel.prototype.imports");
  }

  const clock = new VirtualClockController(clockOpts);
  const origImports = unkernel.Kernel.prototype.imports;
  let hooked = false;

  unkernel.Kernel.prototype.imports = function () {
    const imps = origImports.call(this);
    if (!hooked) {
      hooked = true;
      unkernel.Kernel.prototype.imports = origImports;
      clock.attach(this, imps);
    }
    return imps;
  };

  try {
    const vm = await unkernel.createKernel(kernelOpts);
    return { vm, clock };
  } finally {
    if (!hooked) {
      unkernel.Kernel.prototype.imports = origImports;
    }
  }
}
