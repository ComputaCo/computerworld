#!/usr/bin/env node
/**
 * cw — ComputaCo substrate CLI for real computers (Computatrum) and cloud ComputerWorld fleets.
 *
 * Strictly ComputaCo primitives (computatrums, environments, hosted agents, harnesses, screens).
 * JSON-first (--json) for coding agents and orchestrators; human-readable by default.
 *
 * Env:
 *   COMPUTERWORLD_API_KEY (or COMPUTACO_API_KEY)   Bearer API key (cw_live_...)
 *   COMPUTERWORLD_BASE_URL (or COMPUTACO_API_BASE) Default: https://computaco.ai
 */
import { writeFileSync } from 'node:fs';
import { VERSION } from '../computerworld-cloud.mjs';

const DEFAULT_BASE = 'https://computaco.ai';
const UA = `computerworld-cli/${VERSION}`;

export function helpText() {
  return `cw ${VERSION} — ComputaCo substrate CLI (Computatrum + ComputerWorld)

Usage:
  cw fleet [ls] [--kind computatrum|env] [--json]
  cw prompt <target> "<task>" [--wait] [--timeout 120] [--harness <id>] [--machine <id>] [--json]
  cw screen <target> [--out <file>] [--width 1280] [--height 800] [--json]
  cw reply <target> "<answer>" [--request <id>] [--approve|--deny] [--json]
  cw stop <target> [--json]
  cw env ls [--json]
  cw env boot <template> [--place lightning|container] [--seed 1] [--name <name>] [--idle-ttl 600] [--json]
  cw env fork <env_id> [--name <name>] [--place lightning|container] [--json]
  cw env rm <env_id> [--json]
  cw harnesses [--json]
  cw health [--json]

Target grammar:
  computatrum:<id>        A registered Computatrum desktop or phone (/v1/computatrums/:id)
  env:<id>[/<agent_id>]   A cloud ComputerWorld environment (auto-selects or creates hosted agent if /<agent_id> omitted)

Environment:
  COMPUTERWORLD_API_KEY   API key (or COMPUTACO_API_KEY)
  COMPUTERWORLD_BASE_URL  API origin (or COMPUTACO_API_BASE; default ${DEFAULT_BASE})
`;
}

export function parseTarget(raw) {
  const s = String(raw ?? '').trim();
  if (s.startsWith('computatrum:')) {
    const id = s.slice('computatrum:'.length).trim();
    if (!id) throw new Error('Target computatrum:<id> requires a non-empty id.');
    return { kind: 'computatrum', id };
  }
  if (s.startsWith('env:')) {
    const rest = s.slice('env:'.length).trim();
    const [envId, agentId] = rest.split('/');
    if (!envId) throw new Error('Target env:<id>[/<agent_id>] requires a non-empty environment id.');
    return { kind: 'env', envId, agentId: agentId || null };
  }
  throw new Error(`Invalid target ${JSON.stringify(s)}. Expected computatrum:<id> or env:<id>[/<agent_id>].`);
}

export function parseArgs(argv) {
  const positionals = [];
  const flags = {};
  for (let i = 0; i < argv.length; i++) {
    const a = argv[i];
    if (a === '--') {
      positionals.push(...argv.slice(i + 1));
      break;
    }
    if (a.startsWith('--')) {
      const eq = a.indexOf('=');
      if (eq !== -1) {
        flags[a.slice(2, eq)] = a.slice(eq + 1);
      } else {
        const key = a.slice(2);
        const next = argv[i + 1];
        if (['json', 'wait', 'help', 'version', 'approve', 'deny'].includes(key)) {
          flags[key] = true;
        } else if (next !== undefined && !next.startsWith('--')) {
          flags[key] = next;
          i++;
        } else {
          flags[key] = true;
        }
      }
    } else if (a === '-h') {
      flags.help = true;
    } else if (a === '-v') {
      flags.version = true;
    } else {
      positionals.push(a);
    }
  }
  return { positionals, flags };
}

function makeHttp({ baseUrl, apiKey, fetchImpl = fetch }) {
  const origin = (baseUrl || DEFAULT_BASE).replace(/\/+$/, '').replace(/\/v1$/, '');
  return async function req(method, path, { json, raw = false, auth = true } = {}) {
    const headers = { 'user-agent': UA };
    if (auth) {
      if (!apiKey) throw new Error('Missing API key. Set COMPUTERWORLD_API_KEY (or COMPUTACO_API_KEY).');
      headers.authorization = `Bearer ${apiKey}`;
    }
    if (json !== undefined) headers['content-type'] = 'application/json';
    const res = await fetchImpl(`${origin}/v1${path}`, {
      method,
      headers,
      ...(json !== undefined ? { body: JSON.stringify(json) } : {}),
    });
    if (raw) {
      if (!res.ok) {
        const text = await res.text().catch(() => '');
        throw new Error(`HTTP ${res.status} ${method} ${path}: ${text.slice(0, 300)}`);
      }
      return {
        status: res.status,
        contentType: res.headers.get('content-type') || 'application/octet-stream',
        bytes: new Uint8Array(await res.arrayBuffer()),
        headers: res.headers,
      };
    }
    if (res.status === 204) return null;
    const text = await res.text();
    let parsed = null;
    try { parsed = text ? JSON.parse(text) : null; } catch { parsed = text; }
    if (!res.ok) {
      const msg = parsed?.error?.message || (typeof parsed === 'string' ? parsed : JSON.stringify(parsed));
      throw new Error(`HTTP ${res.status} ${method} ${path}: ${msg}`);
    }
    return parsed;
  };
}

async function resolveEnvAgent(req, envId, agentId, { harness, machine, createIfMissing = false } = {}) {
  if (agentId) return agentId;
  const listed = await req('GET', `/environments/${encodeURIComponent(envId)}/agents`);
  const agents = listed?.agents ?? [];
  const hosted = agents.find((a) => a.kind === 'hosted' && (!machine || a.machine === machine));
  if (hosted && !harness) return hosted.id;
  if (!createIfMissing) {
    if (hosted) return hosted.id;
    if (agents[0]) return agents[0].id;
    throw new Error(`Environment ${envId} has no agents. Specify env:${envId}/<agent_id> or run cw prompt to spawn one.`);
  }
  const created = await req('POST', `/environments/${encodeURIComponent(envId)}/agents`, {
    json: {
      kind: 'hosted',
      ...(machine ? { machine } : {}),
      ...(harness ? { harness } : {}),
      name: harness ? `cw (${harness})` : 'cw',
    },
  });
  return created.id;
}

export async function runCli(argv, { env = process.env, fetchImpl = fetch, stdout = process.stdout, stderr = process.stderr } = {}) {
  const { positionals, flags } = parseArgs(argv);
  const asJson = Boolean(flags.json);
  const emit = (obj, human) => {
    if (asJson) stdout.write(JSON.stringify(obj, null, 2) + '\n');
    else stdout.write((typeof human === 'function' ? human(obj) : human) + '\n');
  };

  if (flags.version) {
    emit({ version: VERSION }, `cw ${VERSION}`);
    return 0;
  }
  if (flags.help || !positionals.length) {
    stdout.write(helpText());
    return 0;
  }

  const baseUrl = flags.base || env.COMPUTERWORLD_BASE_URL || env.COMPUTACO_API_BASE || DEFAULT_BASE;
  const apiKey = flags.key || env.COMPUTERWORLD_API_KEY || env.COMPUTACO_API_KEY || '';
  const req = makeHttp({ baseUrl, apiKey, fetchImpl });

  const [cmd, ...rest] = positionals;

  if (cmd === 'health') {
    const h = await req('GET', '/health', { auth: false });
    emit(h, () => `ok=${h.ok} engine=${h.engine?.version} hosts=${(h.hosts ?? []).join(',')} ssh=${h.ingress?.ssh}`);
    return 0;
  }

  if (cmd === 'harnesses') {
    const data = await req('GET', '/harnesses');
    emit(data, () => {
      const rows = (data.harnesses ?? []).map((h) => `  ${h.id.padEnd(42)} ${h.runs.padEnd(9)} ${h.available ? 'available' : 'locked   '}  ${h.title}`);
      return `Default: ${data.default}\nHarnesses (${rows.length}):\n${rows.join('\n')}`;
    });
    return 0;
  }

  if (cmd === 'fleet') {
    const sub = rest[0] && rest[0] !== 'ls' ? rest[0] : null;
    if (sub) throw new Error(`Unknown fleet subcommand ${JSON.stringify(sub)}. Use: cw fleet [ls] [--kind computatrum|env] [--json]`);
    const kind = flags.kind ? String(flags.kind) : null;
    const wantCt = !kind || kind === 'computatrum';
    const wantEnv = !kind || kind === 'env';
    const [ctRes, envRes] = await Promise.all([
      wantCt ? req('GET', '/computatrums') : Promise.resolve({ instances: [] }),
      wantEnv ? req('GET', '/environments') : Promise.resolve({ environments: [] }),
    ]);
    const computatrums = (ctRes?.instances ?? []).map((c) => ({
      target: `computatrum:${c.id}`,
      id: c.id,
      name: c.name,
      os: c.os,
      online: Boolean(c.online),
      status: c.status,
      harness: c.harness,
      waitingRequest: c.waitingRequest ?? null,
    }));
    const environments = (envRes?.environments ?? []).map((e) => ({
      target: `env:${e.id}`,
      id: e.id,
      name: e.name ?? e.template ?? e.id,
      template: e.template ?? null,
      place: e.place?.kind ?? e.place ?? null,
      status: e.status ?? 'running',
    }));
    const out = { computatrums, environments };
    emit(out, () => {
      const lines = [];
      lines.push(`Computatrums (${computatrums.length}):`);
      for (const c of computatrums) lines.push(`  ${c.target.padEnd(32)} ${c.online ? 'online ' : 'offline'}  ${String(c.status).padEnd(8)}  ${c.harness || '-'}  ${c.name}`);
      lines.push(`Environments (${environments.length}):`);
      for (const e of environments) lines.push(`  ${e.target.padEnd(32)} ${String(e.place ?? '-').padEnd(10)} ${String(e.status).padEnd(8)}  ${e.name}`);
      return lines.join('\n');
    });
    return 0;
  }

  if (cmd === 'env') {
    const [sub, ...erest] = rest;
    if (!sub || sub === 'ls') {
      const data = await req('GET', '/environments');
      emit(data, () => (data.environments ?? []).map((e) => `  env:${e.id}  ${e.name ?? e.template ?? ''}  (${e.place?.kind ?? e.place ?? '-'})`).join('\n') || '(no environments)');
      return 0;
    }
    if (sub === 'boot') {
      const template = erest[0];
      if (!template) throw new Error('Usage: cw env boot <template> [--place lightning|container] [--seed 1] [--name <name>]');
      const body = {
        template,
        ...(flags.place ? { place: String(flags.place) } : {}),
        ...(flags.seed !== undefined ? { seed: Number(flags.seed) } : {}),
        ...(flags.name ? { name: String(flags.name) } : {}),
        ...(flags['idle-ttl'] !== undefined ? { idle_ttl: Number(flags['idle-ttl']) } : {}),
      };
      const created = await req('POST', '/environments', { json: body });
      emit({ target: `env:${created.id}`, ...created }, () => `Booted env:${created.id} (${created.place?.kind ?? 'lightning'})`);
      return 0;
    }
    if (sub === 'fork') {
      const rawId = erest[0];
      if (!rawId) throw new Error('Usage: cw env fork <env_id> [--name <name>]');
      const envId = rawId.startsWith('env:') ? rawId.slice(4).split('/')[0] : rawId;
      const body = {
        ...(flags.name ? { name: String(flags.name) } : {}),
        ...(flags.place ? { place: String(flags.place) } : {}),
      };
      const forked = await req('POST', `/environments/${encodeURIComponent(envId)}/fork`, { json: body });
      emit({ target: `env:${forked.id}`, ...forked }, () => `Forked env:${envId} -> env:${forked.id}`);
      return 0;
    }
    if (sub === 'rm') {
      const rawId = erest[0];
      if (!rawId) throw new Error('Usage: cw env rm <env_id>');
      const envId = rawId.startsWith('env:') ? rawId.slice(4).split('/')[0] : rawId;
      await req('DELETE', `/environments/${encodeURIComponent(envId)}`);
      emit({ deleted: true, target: `env:${envId}` }, () => `Deleted env:${envId}`);
      return 0;
    }
    throw new Error(`Unknown env subcommand ${JSON.stringify(sub)}. Expected ls, boot, fork, or rm.`);
  }

  if (cmd === 'prompt') {
    const [targetRaw, ...taskParts] = rest;
    const task = taskParts.join(' ').trim();
    if (!targetRaw || !task) throw new Error('Usage: cw prompt <target> "<task>" [--wait] [--timeout 120] [--harness <id>]');
    const target = parseTarget(targetRaw);
    const timeoutMs = (Number(flags.timeout ?? 120) || 120) * 1000;

    if (target.kind === 'computatrum') {
      if (flags.harness) {
        await req('POST', `/computatrums/${encodeURIComponent(target.id)}/harness`, { json: { harness: String(flags.harness) } });
      }
      const sent = await req('POST', `/computatrums/${encodeURIComponent(target.id)}/messages`, { json: { text: task } });
      if (!flags.wait) {
        emit({ target: targetRaw, command: sent.command, instance: sent.instance }, () => `Prompted ${targetRaw} (cmd ${sent.command?.id ?? '-'})`);
        return 0;
      }
      const t0 = Date.now();
      let inst = sent.instance;
      while (Date.now() - t0 < timeoutMs) {
        await new Promise((r) => setTimeout(r, 2000));
        const cur = await req('GET', `/computatrums/${encodeURIComponent(target.id)}`);
        inst = cur.instance;
        if (inst.status === 'idle' || inst.status === 'waiting' || inst.status === 'offline') break;
      }
      emit({ target: targetRaw, status: inst.status, waitingRequest: inst.waitingRequest ?? null, messages: inst.messages ?? [] },
        () => `${targetRaw} status=${inst.status}${inst.waitingRequest ? ` waiting="${inst.waitingRequest.text}"` : ''}`);
      return 0;
    }

    const aid = await resolveEnvAgent(req, target.envId, target.agentId, {
      harness: flags.harness ? String(flags.harness) : undefined,
      machine: flags.machine ? String(flags.machine) : undefined,
      createIfMissing: true,
    });
    const fullTarget = `env:${target.envId}/${aid}`;
    const sent = await req('POST', `/environments/${encodeURIComponent(target.envId)}/agents/${encodeURIComponent(aid)}/messages`, { json: { text: task } });
    if (!flags.wait) {
      emit({ target: fullTarget, ...sent }, () => `Prompted ${fullTarget} (state=${sent.state ?? 'working'})`);
      return 0;
    }
    const seen = [];
    const t0 = Date.now();
    let finalMsg = null;
    while (Date.now() - t0 < timeoutMs) {
      const waitS = Math.max(1, Math.min(20, Math.ceil((timeoutMs - (Date.now() - t0)) / 1000)));
      const r = await req('GET', `/environments/${encodeURIComponent(target.envId)}/agents/${encodeURIComponent(aid)}/messages?after=${seen.at(-1)?.seq ?? 0}&wait=${waitS}`);
      seen.push(...(r.messages ?? []));
      finalMsg = seen.find((m) => m.role === 'status' && ['finished', 'failed', 'stopped', 'waiting'].includes(m.status));
      if (finalMsg) break;
    }
    const actions = seen.filter((m) => m.role === 'action').map((m) => ({ verb: m.action?.verb, text: m.text, ok: m.ok }));
    const out = { target: fullTarget, status: finalMsg?.status ?? 'timeout', text: finalMsg?.text ?? null, actions, messages: seen };
    emit(out, () => `${fullTarget} status=${out.status} (${actions.length} actions)${out.text ? `\n${out.text}` : ''}`);
    return finalMsg?.status === 'failed' ? 1 : 0;
  }

  if (cmd === 'screen') {
    const [targetRaw] = rest;
    if (!targetRaw) throw new Error('Usage: cw screen <target> [--out <file>] [--width 1280] [--height 800]');
    const target = parseTarget(targetRaw);
    let img;
    if (target.kind === 'computatrum') {
      img = await req('GET', `/computatrums/${encodeURIComponent(target.id)}/screen`, { raw: true });
    } else {
      const aid = await resolveEnvAgent(req, target.envId, target.agentId, { createIfMissing: false });
      const w = Number(flags.width ?? 1280) || 1280;
      const h = Number(flags.height ?? 800) || 800;
      img = await req('GET', `/environments/${encodeURIComponent(target.envId)}/agents/${encodeURIComponent(aid)}/render?width=${w}&height=${h}`, { raw: true });
    }
    if (flags.out) {
      writeFileSync(String(flags.out), img.bytes);
      emit({ target: targetRaw, out: String(flags.out), bytes: img.bytes.length, contentType: img.contentType },
        () => `Saved ${img.bytes.length} bytes (${img.contentType}) to ${flags.out}`);
    } else {
      emit({ target: targetRaw, bytes: img.bytes.length, contentType: img.contentType, base64: Buffer.from(img.bytes).toString('base64') },
        () => `Captured ${img.bytes.length} bytes (${img.contentType}) from ${targetRaw} (pass --out <file> or --json)`);
    }
    return 0;
  }

  if (cmd === 'reply') {
    const [targetRaw, ...answerParts] = rest;
    const answer = answerParts.join(' ').trim();
    if (!targetRaw || (!answer && !flags.approve && !flags.deny)) {
      throw new Error('Usage: cw reply <target> "<answer>" [--request <id>] [--approve|--deny]');
    }
    const target = parseTarget(targetRaw);
    if (target.kind === 'computatrum') {
      let reqId = flags.request ? String(flags.request) : null;
      if (!reqId) {
        const cur = await req('GET', `/computatrums/${encodeURIComponent(target.id)}`);
        reqId = cur?.instance?.waitingRequest?.id ?? null;
      }
      if (!reqId) throw new Error(`${targetRaw} has no pending waitingRequest (pass --request <id> if known).`);
      const body = {
        ...(flags.approve ? { approved: true } : flags.deny ? { approved: false } : {}),
        ...(answer ? { value: answer } : {}),
      };
      const res = await req('POST', `/computatrums/${encodeURIComponent(target.id)}/requests/${encodeURIComponent(reqId)}/resolve`, { json: body });
      emit({ target: targetRaw, requestId: reqId, ...res }, () => `Resolved ${reqId} on ${targetRaw}`);
      return 0;
    }
    const aid = await resolveEnvAgent(req, target.envId, target.agentId, { createIfMissing: false });
    const res = await req('POST', `/environments/${encodeURIComponent(target.envId)}/agents/${encodeURIComponent(aid)}/messages`, { json: { text: answer || (flags.approve ? 'approve' : 'deny') } });
    emit({ target: `env:${target.envId}/${aid}`, ...res }, () => `Replied to env:${target.envId}/${aid}`);
    return 0;
  }

  if (cmd === 'stop') {
    const [targetRaw] = rest;
    if (!targetRaw) throw new Error('Usage: cw stop <target>');
    const target = parseTarget(targetRaw);
    if (target.kind === 'computatrum') {
      const res = await req('POST', `/computatrums/${encodeURIComponent(target.id)}/stop`, { json: {} });
      emit({ target: targetRaw, ...res }, () => `Stopped ${targetRaw}`);
      return 0;
    }
    const aid = await resolveEnvAgent(req, target.envId, target.agentId, { createIfMissing: false });
    const res = await req('POST', `/environments/${encodeURIComponent(target.envId)}/agents/${encodeURIComponent(aid)}/stop`, { json: {} });
    emit({ target: `env:${target.envId}/${aid}`, ...res }, () => `Stopped env:${target.envId}/${aid}`);
    return 0;
  }

  stderr.write(`Unknown command: ${cmd}\nRun "cw --help" for usage.\n`);
  return 2;
}

if (import.meta.url === `file://${process.argv[1]}`) {
  runCli(process.argv.slice(2)).then(
    (code) => { process.exitCode = code; },
    (err) => {
      process.stderr.write(`Error: ${err?.message ?? err}\n`);
      process.exitCode = 1;
    },
  );
}
