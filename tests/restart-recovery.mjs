// Full-process restart regression. Uses ONLY an isolated temporary home + harmless fixture CLI.
// AGKER_TEST_BINARY must name the gateway binary to verify (including an extracted FPK binary).
// No user home, services, provider configuration or network outside loopback is accessed.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, mkdir, symlink, rm } from 'node:fs/promises';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { setTimeout as delay } from 'node:timers/promises';

assert.equal(process.env.AGKER_TEST_FIXTURE_CLI, '1', 'requires explicit harmless fixture CLI opt-in');
const binary = process.env.AGKER_TEST_BINARY;
assert.ok(binary && path.isAbsolute(binary), 'AGKER_TEST_BINARY must be absolute');
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const home = await mkdtemp(path.join(os.tmpdir(), 'agker-restart-fixture-'));
const listener = net.createServer();
listener.listen(0, '127.0.0.1');
await once(listener, 'listening');
const port = listener.address().port;
await new Promise((resolve, reject) => listener.close(error => error ? reject(error) : resolve()));
const base = `http://127.0.0.1:${port}`;
let processHandle, socket, token, nextId = 0;
const pending = new Map();
const env = {
  PATH: process.env.PATH, HOME: home, LANG: 'C.UTF-8',
  AGKER_HOME: home, AGKER_PUBLIC: process.env.AGKER_TEST_PUBLIC || path.join(root, 'dist'),
  AGKER_HOST: '127.0.0.1', AGKER_PORT: String(port), AGKER_NODE_DOWNLOAD: '0',
};
async function start() {
  processHandle = spawn(binary, [], { env, detached: true, stdio: 'ignore' });
  let exited = false;
  processHandle.once('exit', () => { exited = true; });
  for (let i = 0; i < 100; i++) {
    assert.ok(!exited, 'isolated gateway exited before ready');
    try {
      const response = await fetch(`${base}/session`, { signal: AbortSignal.timeout(300) });
      if (response.ok) { token = (await response.json()).token; break; }
    } catch { /* readiness */ }
    await delay(50);
  }
  assert.ok(token, 'isolated gateway did not become ready');
  socket = new WebSocket(`${base.replace('http:', 'ws:')}/rpc`);
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('WebSocket open timed out')), 5000);
    socket.addEventListener('open', () => { clearTimeout(timer); resolve(); }, { once: true });
    socket.addEventListener('error', () => { clearTimeout(timer); reject(new Error('WebSocket failed')); }, { once: true });
  });
  socket.addEventListener('message', event => {
    const message = JSON.parse(String(event.data));
    const waiter = pending.get(message.id);
    if (!waiter) return;
    pending.delete(message.id); clearTimeout(waiter.timer);
    message.error ? waiter.reject(new Error(`${waiter.method}: ${message.error.message}`)) : waiter.resolve(message.result);
  });
}
async function rpc(method, params = {}) {
  const id = ++nextId;
  const result = new Promise((resolve, reject) => {
    const timer = setTimeout(() => { pending.delete(id); reject(new Error(`${method} timed out`)); }, 5000);
    pending.set(id, { resolve, reject, timer, method });
  });
  socket.send(JSON.stringify({ jsonrpc: '2.0', id, method, params: { ...params, token } }));
  return result;
}
async function stop() {
  socket?.close(); socket = undefined; token = undefined;
  if (!processHandle) return;
  const stopped = once(processHandle, 'exit');
  // This isolated process group contains only the gateway and harmless fixture.
  // Kill both to model an abrupt host/service interruption without orphaning test children.
  try { process.kill(-processHandle.pid, 'SIGKILL'); } catch (error) { if (error.code !== 'ESRCH') throw error; }
  await stopped; processHandle = undefined;
}
async function approve(id) {
  await rpc('tasks.submitPlan', { id, plan: 'Only the deterministic local fixture; no tools or model access.' });
  await rpc('tasks.approve', { id, note: 'isolated fixture approval' });
}
try {
  await mkdir(path.join(home, 'npm-global', 'bin'), { recursive: true });
  await symlink(path.join(root, 'tests', 'fixture-claude.mjs'), path.join(home, 'npm-global', 'bin', 'claude'));
  await start();
  const task = await rpc('tasks.create', { title: 'Interrupted fixture task', agent: 'claude', description: 'No real tools or external services.' });
  const untouched = await rpc('tasks.create', { title: 'Unrelated pending fixture task', agent: 'claude' });
  await approve(task.id);
  const run = await rpc('tasks.run', { id: task.id });
  assert.equal(run.accepted, true);
  const running = await rpc('tasks.get', { id: task.id });
  assert.equal(running.status, 'running');
  assert.ok(running.current_run_id);
  await stop(); await start();
  const failed = await rpc('tasks.get', { id: task.id });
  assert.equal(failed.status, 'failed', 'interrupted task must become failed, not remain running');
  assert.equal(failed.current_run_id, null, 'interrupted attempt must release its current run');
  assert.equal(failed.conversation_id, run.conversationId, 'execution evidence must remain linked');
  assert.equal(failed.events.length, running.events.length + 1, 'recovery must add one audit event');
  assert.equal(failed.events.at(-1).from_status, 'running');
  assert.equal(failed.events.at(-1).to_status, 'failed');
  assert.equal((await rpc('tasks.get', { id: untouched.id })).status, 'pending');
  console.log('PASS abrupt gateway restart fails exact running attempt and preserves evidence/unrelated task');
  await stop(); await start();
  assert.deepEqual(await rpc('tasks.get', { id: task.id }), failed, 'second restart must not duplicate recovery history');
  console.log('PASS repeated startup recovery is idempotent');
  await rpc('tasks.rework', { id: task.id, reason: 'Retry after isolated interruption' });
  await approve(task.id); await rpc('tasks.run', { id: task.id });
  let finished;
  for (let i = 0; i < 200; i++) {
    finished = await rpc('tasks.get', { id: task.id });
    if (finished.status !== 'running') break;
    await delay(50);
  }
  assert.equal(finished.status, 'review', 'retried fixture must reach human review');
  assert.equal((await rpc('tasks.accept', { id: task.id, note: 'Deterministic fixture inspected' })).status, 'done');
  console.log('PASS recovered task can be reworked, reapproved, rerun and accepted (not real provider validation)');
} finally {
  await stop();
  for (const waiter of pending.values()) { clearTimeout(waiter.timer); waiter.reject(new Error('test ended')); }
  pending.clear();
  // Only remove the fresh temporary fixture tree this process created.
  await rm(home, { recursive: true, force: true });
}
