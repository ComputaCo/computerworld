// Uniform `Computer` base class + concrete runtime adapters (JS/TS mirror of cloud/src/core/computer.ts).
import { normalizeAction, toEngineActions } from './action.mjs';

export const CAPABILITIES = Object.freeze({
  'wasm-sim': Object.freeze({ canRewind: true, canFork: true, canSnapshot: true, canStreamPixels: true, canReadUxGraph: true, label: 'ComputerWorld Sim' }),
  'browser-vm': Object.freeze({ canRewind: true, canFork: true, canSnapshot: true, canStreamPixels: true, canReadUxGraph: false, label: 'Browser Wasm VM' }),
  container: Object.freeze({ canRewind: true, canFork: true, canSnapshot: true, canStreamPixels: true, canReadUxGraph: true, label: 'Cloud Linux Container' }),
  computatrum: Object.freeze({ canRewind: false, canFork: false, canSnapshot: false, canStreamPixels: true, canReadUxGraph: true, label: 'Computatrum Desktop' }),
  'live-web': Object.freeze({ canRewind: false, canFork: false, canSnapshot: false, canStreamPixels: true, canReadUxGraph: true, label: 'Live Web Browser' }),
  device: Object.freeze({ canRewind: false, canFork: false, canSnapshot: false, canStreamPixels: true, canReadUxGraph: false, label: 'Real Device' }),
});

export class Computer {
  constructor(id, runtime) {
    if (new.target === Computer) throw new TypeError('Computer is abstract; use a concrete subclass.');
    this.id = id;
    this.runtime = runtime;
    this.capabilities = CAPABILITIES[runtime] ?? {
      canRewind: false,
      canFork: false,
      canSnapshot: false,
      canStreamPixels: true,
      canReadUxGraph: false,
      label: runtime,
    };
  }

  async observe(_opts = {}) {
    throw new Error('observe() not implemented');
  }

  async render(_width = 1280, _height = 800) {
    throw new Error('render() not implemented');
  }

  async act(_action) {
    throw new Error('act() not implemented');
  }

  async snapshot() {
    if (!this.capabilities.canSnapshot) throw new Error(`Computer ${this.id} (${this.runtime}) does not support snapshotting.`);
    throw new Error('snapshot() not implemented');
  }

  async restore(_snapshot) {
    if (!this.capabilities.canRewind) throw new Error(`Computer ${this.id} (${this.runtime}) does not support rewind/restore.`);
    throw new Error('restore() not implemented');
  }

  async close() {}
}

export class BrowserVMComputer extends Computer {
  constructor(vm, id) {
    super(id || `browser-vm-${vm?.os || 'linux'}`, 'browser-vm');
    this.vm = vm;
  }

  async observe({ pixels = true, width = 1024, height = 640 } = {}) {
    const obs = { computer_id: this.id };
    if (pixels) obs.frame = await this.render(width, height);
    return obs;
  }

  async render(width = 1024, height = 640) {
    const shot = await this.vm.screenshot();
    return {
      width: shot?.width ?? width,
      height: shot?.height ?? height,
      format: 'rgba',
      bytes: shot?.rgba ?? new Uint8Array(0),
    };
  }

  async act(action) {
    const items = Array.isArray(action) ? action : [action];
    const outcomes = [];
    for (const item of items) {
      const a = normalizeAction(item);
      if (a.kind === 'shell' && typeof this.vm.exec === 'function') {
        outcomes.push(await this.vm.exec('sh', ['-c', a.command]));
      } else if (typeof this.vm.act === 'function') {
        outcomes.push(await this.vm.act(a));
      }
    }
    return { ok: true, outcomes };
  }

  async close() {
    if (typeof this.vm.stop === 'function') await this.vm.stop();
    else if (typeof this.vm.close === 'function') await this.vm.close();
  }
}

export class CloudComputer extends Computer {
  constructor(agent, id = 'cloud') {
    super(id, 'wasm-sim');
    this.agent = agent;
  }

  async observe({ pixels = true, scene = false, semantic = false, width = 1280, height = 800 } = {}) {
    const obs = { computer_id: this.id };
    if (pixels) obs.frame = await this.render(width, height);
    if (scene) obs.scene = await this.agent.scene({ width, height, elements: true });
    if (semantic) obs.semantic = await this.agent.observe();
    return obs;
  }

  async render(width = 1280, height = 800) {
    const frame = await this.agent.render({ width, height, format: 'png' });
    return {
      width: frame?.width ?? width,
      height: frame?.height ?? height,
      format: frame?.format ?? 'png',
      bytes: frame?.bytes ?? new Uint8Array(0),
      stateHash: frame?.stateHash ?? null,
      tick: frame?.tick ?? null,
    };
  }

  async act(action) {
    const items = Array.isArray(action) ? action : [action];
    const engineActions = [];
    for (const item of items) {
      if (item && typeof item === 'object' && typeof item.family === 'string') engineActions.push(item);
      else engineActions.push(...toEngineActions(normalizeAction(item)));
    }
    if (!engineActions.length) return { ok: true, outcomes: [] };
    const res = await this.agent.step(engineActions);
    return { ok: true, outcomes: res?.outcomes ?? [], stateHash: res?.state_hash ?? null };
  }
}
