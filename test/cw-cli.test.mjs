import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync, unlinkSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { parseTarget, runCli } from '../bin/cw.mjs';

function capture() {
  let out = '';
  let err = '';
  return {
    stdout: { write(s) { out += s; } },
    stderr: { write(s) { err += s; } },
    get out() { return out; },
    get err() { return err; },
  };
}

function mockFetch(routes) {
  const seen = [];
  const fn = async (url, init = {}) => {
    const u = new URL(url);
    const key = `${init.method || 'GET'} ${u.pathname}${u.search}`;
    seen.push({ method: init.method || 'GET', path: u.pathname, query: u.search, headers: init.headers, body: init.body ? JSON.parse(init.body) : null });
    const handler = routes[key] ?? routes[`${init.method || 'GET'} ${u.pathname}`];
    if (!handler) {
      return new Response(JSON.stringify({ error: { code: 'not_found', message: `unmocked ${key}` } }), { status: 404, headers: { 'content-type': 'application/json' } });
    }
    const r = await handler(u, init);
    if (r instanceof Response) return r;
    if (r === null) return new Response(null, { status: 204 });
    return new Response(JSON.stringify(r), { status: 200, headers: { 'content-type': 'application/json' } });
  };
  fn.seen = seen;
  return fn;
}

test('parseTarget validates computatrum and env targets', () => {
  assert.deepEqual(parseTarget('computatrum:mac-studio'), { kind: 'computatrum', id: 'mac-studio' });
  assert.deepEqual(parseTarget('env:w_123'), { kind: 'env', envId: 'w_123', agentId: null });
  assert.deepEqual(parseTarget('env:w_123/agent_1'), { kind: 'env', envId: 'w_123', agentId: 'agent_1' });
  assert.throws(() => parseTarget('bad:123'), /Invalid target/);
  assert.throws(() => parseTarget('computatrum:'), /non-empty/);
});

test('cw fleet --json merges computatrums and environments', async () => {
  const fetchImpl = mockFetch({
    'GET /v1/computatrums': () => ({ instances: [{ id: 'ct-1', name: 'Office Mac', os: 'macos', online: true, status: 'idle', harness: 'noca-1.1-normal' }] }),
    'GET /v1/environments': () => ({ environments: [{ id: 'w_1', name: 'desk', template: 'agent-desktop', place: { kind: 'lightning' } }] }),
  });
  const io = capture();
  const code = await runCli(['fleet', '--json'], { env: { COMPUTERWORLD_API_KEY: 'cw_live_test' }, fetchImpl, ...io });
  assert.equal(code, 0);
  const parsed = JSON.parse(io.out);
  assert.equal(parsed.computatrums[0].target, 'computatrum:ct-1');
  assert.equal(parsed.environments[0].target, 'env:w_1');
});

test('cw prompt on computatrum switches harness and posts to /messages', async () => {
  const fetchImpl = mockFetch({
    'POST /v1/computatrums/ct-1/harness': () => ({ instance: { id: 'ct-1' }, command: { id: 'cmd_h' } }),
    'POST /v1/computatrums/ct-1/messages': () => ({ instance: { id: 'ct-1', status: 'working' }, command: { id: 'cmd_m' } }),
  });
  const io = capture();
  const code = await runCli(['prompt', 'computatrum:ct-1', 'Check inbox', '--harness', 'noca-1.1-normal', '--json'], {
    env: { COMPUTERWORLD_API_KEY: 'cw_live_test' }, fetchImpl, ...io,
  });
  assert.equal(code, 0);
  assert.deepEqual(fetchImpl.seen.map((s) => `${s.method} ${s.path}`), [
    'POST /v1/computatrums/ct-1/harness',
    'POST /v1/computatrums/ct-1/messages',
  ]);
  assert.equal(fetchImpl.seen[0].body.harness, 'noca-1.1-normal');
  assert.equal(fetchImpl.seen[1].body.text, 'Check inbox');
});

test('cw prompt --wait on env auto-spawns hosted agent and streams to finished', async () => {
  const fetchImpl = mockFetch({
    'GET /v1/environments/w_1/agents': () => ({ agents: [] }),
    'POST /v1/environments/w_1/agents': () => ({ id: 'agent_1', kind: 'hosted', harness: 'noca-1.1-normal' }),
    'POST /v1/environments/w_1/agents/agent_1/messages': () => ({ state: 'working' }),
    'GET /v1/environments/w_1/agents/agent_1/messages': () => ({
      state: 'idle',
      messages: [
        { seq: 1, role: 'action', text: 'Open Editor', action: { verb: 'press' }, ok: true },
        { seq: 2, role: 'status', status: 'finished', text: 'Done.' },
      ],
    }),
  });
  const io = capture();
  const code = await runCli(['prompt', 'env:w_1', 'Open editor', '--harness', 'noca-1.1-normal', '--wait', '--json'], {
    env: { COMPUTERWORLD_API_KEY: 'cw_live_test' }, fetchImpl, ...io,
  });
  assert.equal(code, 0);
  const res = JSON.parse(io.out);
  assert.equal(res.target, 'env:w_1/agent_1');
  assert.equal(res.status, 'finished');
  assert.equal(res.actions.length, 1);
});

test('cw reply resolves waitingRequest on computatrum and stop halts env agent', async () => {
  const fetchImpl = mockFetch({
    'GET /v1/computatrums/ct-1': () => ({ instance: { id: 'ct-1', waitingRequest: { id: 'req_42', kind: 'confirm', text: 'Send?' } } }),
    'POST /v1/computatrums/ct-1/requests/req_42/resolve': () => ({ instance: { id: 'ct-1' }, command: { id: 'cmd_r' } }),
    'POST /v1/environments/w_1/agents/agent_1/stop': () => ({ state: 'stopped' }),
  });
  const io1 = capture();
  assert.equal(await runCli(['reply', 'computatrum:ct-1', 'Yes', '--approve', '--json'], { env: { COMPUTERWORLD_API_KEY: 'cw_live_test' }, fetchImpl, ...io1 }), 0);
  assert.deepEqual(fetchImpl.seen[1].body, { approved: true, value: 'Yes' });

  const io2 = capture();
  assert.equal(await runCli(['stop', 'env:w_1/agent_1', '--json'], { env: { COMPUTERWORLD_API_KEY: 'cw_live_test' }, fetchImpl, ...io2 }), 0);
  assert.equal(JSON.parse(io2.out).state, 'stopped');
});

test('cw screen writes image bytes to --out', async () => {
  const png = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);
  const fetchImpl = mockFetch({
    'GET /v1/computatrums/ct-1/screen': () => new Response(png, { status: 200, headers: { 'content-type': 'image/png' } }),
  });
  const outPath = path.join(tmpdir(), `cw-test-${Date.now()}.png`);
  const io = capture();
  try {
    assert.equal(await runCli(['screen', 'computatrum:ct-1', '--out', outPath, '--json'], { env: { COMPUTERWORLD_API_KEY: 'cw_live_test' }, fetchImpl, ...io }), 0);
    assert.deepEqual(new Uint8Array(readFileSync(outPath)), png);
  } finally {
    try { unlinkSync(outPath); } catch {}
  }
});
