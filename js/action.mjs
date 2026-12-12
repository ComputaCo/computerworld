// Canonical Action & Observation Dialect (JS/TS mirror of cloud/src/core/action.ts & python/computerworld/action.py).

export function resolveTargetPoint(target, scene) {
  if (!target || typeof target !== 'object') return null;
  if (typeof target.x === 'number' && typeof target.y === 'number') {
    return { x: target.x, y: target.y };
  }
  const nodes = Array.isArray(scene?.nodes) ? scene.nodes : [];
  for (const node of nodes) {
    if (!node || typeof node !== 'object') continue;
    if (target.interaction && node.interaction === target.interaction) {
      const b = node.bounds || node.rect || {};
      return {
        x: Number(b.x ?? 0) + Number(b.width ?? b.w ?? 0) / 2,
        y: Number(b.y ?? 0) + Number(b.height ?? b.h ?? 0) / 2,
      };
    }
    if (target.label && (node.label === target.label || node.name === target.label || node.text === target.label)) {
      const b = node.bounds || node.rect || {};
      return {
        x: Number(b.x ?? 0) + Number(b.width ?? b.w ?? 0) / 2,
        y: Number(b.y ?? 0) + Number(b.height ?? b.h ?? 0) / 2,
      };
    }
  }
  return null;
}

export function normalizeAction(raw) {
  if (!raw || typeof raw !== 'object') return { kind: 'done' };
  const a = raw;

  if (typeof a.kind === 'string') return { ...a };
  if (a.done === true) return { kind: 'done', ...(typeof a.summary === 'string' ? { summary: a.summary } : {}) };
  if (a.wait != null) return { kind: 'wait', ms: typeof a.wait === 'number' ? a.wait : 100 };

  // Dialect 1: Engine native `{ family, op, payload }`
  if (typeof a.family === 'string' && typeof a.op === 'string') {
    const p = a.payload && typeof a.payload === 'object' ? a.payload : {};
    if (a.family === 'pointer.v1' && (a.op === 'click' || a.op === 'double_click')) {
      return {
        kind: 'click',
        x: Number(p.x ?? 0),
        y: Number(p.y ?? 0),
        ...(a.op === 'double_click' ? { double: true } : {}),
      };
    }
    if (a.family === 'pointer.v1' && a.op === 'scroll') {
      return {
        kind: 'scroll',
        dx: Number(p.dx ?? 0),
        dy: Number(p.dy ?? 0),
        ...(p.x != null && p.y != null ? { x: Number(p.x), y: Number(p.y) } : {}),
      };
    }
    if (a.family === 'pointer.v1' && a.op === 'drag') {
      return {
        kind: 'drag',
        from: { x: Number(p.from_x ?? 0), y: Number(p.from_y ?? 0) },
        to: { x: Number(p.to_x ?? 0), y: Number(p.to_y ?? 0) },
      };
    }
    if (a.family === 'keyboard.v1' && (a.op === 'type' || a.op === 'type_text')) {
      return { kind: 'type', text: String(p.text ?? '') };
    }
    if (a.family === 'keyboard.v1' && (a.op === 'key' || a.op === 'press_key')) {
      return { kind: 'key', key: String(p.key ?? '') };
    }
    return { kind: 'raw', family: a.family, op: a.op, payload: { ...p } };
  }

  // Dialect 2: `@computaco/core/agent` `{ verb, ... }`
  if (typeof a.verb === 'string') {
    const v = a.verb.toLowerCase();
    if (v === 'click' || v === 'press') {
      const out = { kind: 'click' };
      if (typeof a.x === 'number' && typeof a.y === 'number') {
        out.x = a.x;
        out.y = a.y;
      }
      if (a.id || a.target || a.element) {
        const tgt = {};
        if (a.id) tgt.interaction = String(a.id);
        if (typeof a.target === 'string') tgt.label = a.target;
        else if (a.target && typeof a.target === 'object' && a.target.label) tgt.label = a.target.label;
        else if (a.element && typeof a.element === 'object' && a.element.name) tgt.label = String(a.element.name);
        out.target = tgt;
      }
      if (a.double) out.double = true;
      return out;
    }
    if (v === 'type' || v === 'set_text') {
      return {
        kind: 'type',
        text: String(a.text ?? a.value ?? ''),
        ...(a.id ? { target: { interaction: String(a.id) } } : {}),
        ...(v === 'set_text' ? { clear: true } : {}),
      };
    }
    if (v === 'key') return { kind: 'key', key: String(a.key ?? a.keys ?? '') };
    if (v === 'scroll') return { kind: 'scroll', dx: Number(a.dx ?? 0), dy: Number(a.dy ?? 0), ...(a.x != null ? { x: a.x, y: a.y } : {}) };
    if (v === 'wait') return { kind: 'wait', ms: Number(a.ms ?? (a.seconds ? a.seconds * 1000 : 100)), ...(a.reason ? { reason: a.reason } : {}) };
    if (v === 'done') return { kind: 'done', ...(a.summary ?? a.text ? { summary: String(a.summary ?? a.text) } : {}) };
    if (v === 'fail') return { kind: 'fail', reason: String(a.reason ?? a.why ?? a.text ?? '') };
    if (v === 'ask_user') return { kind: 'ask_user', question: String(a.question ?? ''), ...(a.options ? { options: a.options } : {}) };
    if (v === 'tell') return { kind: 'tell', to: String(a.to ?? ''), text: String(a.text ?? '') };
    if (v === 'switch_computer') return { kind: 'switch_computer', computer: String(a.computer ?? '') };
  }

  // Dialect 3: `cw_matcher` / `operator` `{ do, ... }`
  if (typeof a.do === 'string') {
    if (a.do === 'click') return { kind: 'click', target: { interaction: String(a.interaction ?? '') } };
    if (a.do === 'type_into') return { kind: 'type', text: String(a.text ?? ''), target: { interaction: String(a.interaction ?? '') } };
    if (a.do === 'type') return { kind: 'type', text: String(a.text ?? '') };
    if (a.do === 'key') return { kind: 'key', key: String(a.key ?? '') };
    if (a.do === 'swipe') {
      return {
        kind: 'drag',
        from: { x: Number(a.x ?? 0), y: Number(a.y ?? 0) },
        to: { x: Number(a.x ?? 0) + Number(a.dx ?? 0), y: Number(a.y ?? 0) + Number(a.dy ?? 0) },
      };
    }
  }

  // Dialect 4: Multi-agent gesture `{ gesture, target, text }`
  if (typeof a.gesture === 'string') {
    const t = a.target && typeof a.target === 'object' ? a.target : undefined;
    if (a.gesture === 'click') return { kind: 'click', ...(t ? { target: t } : {}) };
    if (a.gesture === 'type' || a.gesture === 'reply') return { kind: 'type', text: String(a.text ?? ''), ...(t ? { target: t } : {}) };
  }

  return { kind: 'done' };
}

export function toEngineActions(action, scene = null) {
  const a = normalizeAction(action);
  switch (a.kind) {
    case 'raw':
      return [{ family: a.family, op: a.op, payload: { ...(a.payload || {}) } }];
    case 'click': {
      const pt = typeof a.x === 'number' && typeof a.y === 'number' ? { x: a.x, y: a.y } : resolveTargetPoint(a.target, scene);
      if (!pt) return [];
      return [{ family: 'pointer.v1', op: a.double ? 'double_click' : 'click', payload: { x: pt.x, y: pt.y } }];
    }
    case 'type': {
      const out = [];
      const pt = resolveTargetPoint(a.target, scene);
      if (pt) out.push({ family: 'pointer.v1', op: 'click', payload: { x: pt.x, y: pt.y } });
      out.push({ family: 'keyboard.v1', op: 'type_text', payload: { text: String(a.text ?? '') } });
      return out;
    }
    case 'key':
      return [{ family: 'keyboard.v1', op: 'press_key', payload: { key: String(a.key ?? '') } }];
    case 'scroll':
      return [{ family: 'pointer.v1', op: 'scroll', payload: { dx: a.dx ?? 0, dy: a.dy ?? 0, ...(a.x != null ? { x: a.x, y: a.y } : {}) } }];
    case 'drag':
      return [{ family: 'pointer.v1', op: 'drag', payload: { from_x: a.from.x, from_y: a.from.y, to_x: a.to.x, to_y: a.to.y } }];
    case 'app':
      return [{ family: 'application.v1', op: a.op || 'open', payload: a.app ? { app: a.app } : {} }];
    case 'browser':
      return [{ family: 'browser.v1', op: a.op || 'navigate', payload: a.url ? { url: a.url } : {} }];
    case 'shell':
      return [{ family: 'terminal.v1', op: 'exec', payload: { command: String(a.command ?? '') } }];
    case 'fs':
      return [{ family: 'filesystem.v1', op: a.op || 'read', payload: { path: String(a.path ?? ''), ...(a.content != null ? { content: a.content } : {}) } }];
    default:
      return [];
  }
}
