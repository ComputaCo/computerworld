import test from 'node:test';
import assert from 'node:assert/strict';

import { normalizeAction, toEngineActions } from '../js/action.mjs';
import { Computer, CAPABILITIES, BrowserVMComputer, CloudComputer } from '../js/computer.mjs';
import {
  DEFAULT_HARNESS,
  Harness,
  ScriptedHarness,
  VlmHarness,
  CompiledHarness,
  NeurosymbolicHarness,
  EnergyHarness,
  PersonaHarness,
  CallableHarness,
  listHarnesses,
  parseHarnessId,
} from '../js/harnesses.mjs';
import { Client } from '../computerworld-cloud.mjs';

test('canonical Action dialect normalizes all 4 formats and compiles to engine actions', () => {
  const scene = {
    nodes: [{ interaction: 'btn:go', label: 'Go', bounds: { x: 20, y: 40, width: 60, height: 20 } }],
  };
  assert.deepEqual(normalizeAction({ family: 'pointer.v1', op: 'click', payload: { x: 10, y: 15 } }), { kind: 'click', x: 10, y: 15 });
  assert.deepEqual(normalizeAction({ verb: 'click', id: 'btn:go' }), { kind: 'click', target: { interaction: 'btn:go' } });
  assert.deepEqual(normalizeAction({ do: 'type_into', interaction: 'btn:go', text: 'hi' }), {
    kind: 'type',
    text: 'hi',
    target: { interaction: 'btn:go' },
  });
  assert.deepEqual(normalizeAction({ gesture: 'click', target: { interaction: 'btn:go' } }), {
    kind: 'click',
    target: { interaction: 'btn:go' },
  });

  assert.deepEqual(toEngineActions({ verb: 'click', id: 'btn:go' }, scene), [
    { family: 'pointer.v1', op: 'click', payload: { x: 50, y: 50 } },
  ]);
  assert.deepEqual(toEngineActions({ do: 'type_into', interaction: 'btn:go', text: 'hi' }, scene), [
    { family: 'pointer.v1', op: 'click', payload: { x: 50, y: 50 } },
    { family: 'keyboard.v1', op: 'type_text', payload: { text: 'hi' } },
  ]);
});

test('decoupled Harness base + subclasses + uniform clone/snapshot/restore', async () => {
  assert.throws(() => new Harness({ id: 'x', name: 'x', config: {} }), TypeError);

  const catalog = listHarnesses();
  assert.equal(catalog.length, 22);
  assert.equal(DEFAULT_HARNESS, 'computatrum-1.1-normal');
  for (const h of catalog) {
    assert.equal(h.owner, 'system');
    assert.equal(h.base_id, null);
    assert.ok(['vlm', 'compiled', 'neurosymbolic', 'energy', 'persona'].includes(h.kind));
    assert.equal(typeof h.config, 'object');
  }

  const uid = '3a77f8e1-5d3a-476f-9588-62494cbfd955';
  assert.deepEqual(parseHarnessId(`scripted-${uid}`), { family: 'scripted', kind: 'scripted', script: uid });
  assert.deepEqual(parseHarnessId(`vlm-${uid}`), { family: 'vlm', kind: 'vlm', uuid: uid });
  assert.deepEqual(parseHarnessId(`energy-${uid}`), { family: 'energy', kind: 'energy', uuid: uid });

  const vlm = Harness.fromId('computatrum-1.1-normal');
  assert.ok(vlm instanceof VlmHarness && vlm instanceof Harness);
  const edited = vlm.clone({ name: 'strict-vlm', config: { system_prompt: 'Verify all totals.' } });
  assert.ok(edited instanceof VlmHarness);
  assert.equal(edited.owner, 'local');
  assert.equal(edited.baseId, 'computatrum-1.1-normal');
  assert.equal(edited.config.system_prompt, 'Verify all totals.');

  assert.ok(Harness.fromId('compiled-operation-2026-11-19-normal') instanceof CompiledHarness);
  assert.ok(Harness.fromId('neurosymbolic-1.0-normal') instanceof NeurosymbolicHarness);
  assert.ok(Harness.fromId('psych-energy-2026-11-23-normal') instanceof EnergyHarness);
  assert.ok(new PersonaHarness({ id: `persona-${uid}`, name: 'cohort', config: {} }) instanceof Harness);

  const scripted = new ScriptedHarness({
    id: `scripted-${uid}`,
    name: 'two-step',
    config: { steps: [{ action: { kind: 'key', key: 'Return' } }, { action: { kind: 'type', text: 'ok' } }], done: 'finished' },
  });
  assert.ok(scripted instanceof Harness && scripted.kind === 'scripted');
  assert.deepEqual(await scripted.decide({}), { actions: [{ kind: 'key', key: 'Return' }] });
  const snap = scripted.snapshot();
  assert.deepEqual(snap, { cursor: 1 });
  assert.deepEqual(await scripted.decide({}), { actions: [{ kind: 'type', text: 'ok' }] });
  assert.deepEqual(await scripted.decide({}), { actions: [{ kind: 'done', summary: 'finished' }] });
  scripted.restore(snap);
  assert.deepEqual(await scripted.decide({}), { actions: [{ kind: 'type', text: 'ok' }] });

  const custom = new CallableHarness(() => ({ kind: 'key', key: 'Escape' }), 'esc');
  assert.deepEqual(await custom.decide({}), { actions: [{ kind: 'key', key: 'Escape' }] });
});

test('Computer base + capabilities + uniform Client harness CRUD routes', async () => {
  assert.throws(() => new Computer('c1', 'wasm-sim'), TypeError);
  assert.equal(CAPABILITIES['wasm-sim'].canRewind, true);
  assert.equal(CAPABILITIES['live-web'].canRewind, false);
  assert.ok(new BrowserVMComputer({ os: 'linux' }) instanceof Computer);
  assert.ok(new CloudComputer({}) instanceof Computer);

  const seen = [];
  const client = new Client('cw_test_key', {
    baseUrl: 'https://api.example.test',
    fetch: async (url, init) => {
      seen.push({ method: init.method, url: String(url), body: init.body ? JSON.parse(init.body) : null });
      return new Response(JSON.stringify({ id: 'vlm-3a77f8e1-5d3a-476f-9588-62494cbfd955', ok: true }), {
        status: 200,
        headers: { 'content-type': 'application/json' },
      });
    },
  });

  await client.createHarness({ kind: 'vlm', name: 'my-vlm', base_id: 'computatrum-1.1-normal', config: { system_prompt: 'Hi' } });
  await client.updateHarness('vlm-3a77f8e1-5d3a-476f-9588-62494cbfd955', { name: 'my-vlm-2', config: { system_prompt: 'Hi 2' } });
  await client.patchHarness('vlm-3a77f8e1-5d3a-476f-9588-62494cbfd955', { config: { max_steps: 10 } });
  await client.decideHarness('scripted-3a77f8e1-5d3a-476f-9588-62494cbfd955', { step: 0 }, { state: { cursor: 1 } });
  await client.deleteHarness('vlm-3a77f8e1-5d3a-476f-9588-62494cbfd955');

  assert.deepEqual(
    seen.map((s) => `${s.method} ${new URL(s.url).pathname}`),
    [
      'POST /v1/harnesses',
      'PUT /v1/harnesses/vlm-3a77f8e1-5d3a-476f-9588-62494cbfd955',
      'PATCH /v1/harnesses/vlm-3a77f8e1-5d3a-476f-9588-62494cbfd955',
      'POST /v1/harnesses/scripted-3a77f8e1-5d3a-476f-9588-62494cbfd955/decide',
      'DELETE /v1/harnesses/vlm-3a77f8e1-5d3a-476f-9588-62494cbfd955',
    ],
  );
  assert.deepEqual(seen[3].body, { input: { step: 0 }, state: { cursor: 1 } });
});
