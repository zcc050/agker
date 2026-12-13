// End-to-end model-routing acceptance against the REAL Rust gateway in real Chromium.
//
// What is real: the Rust HTTP/WS gateway, its SQLite store, the browser UI, the
// RPC token gate, route persistence across a gateway restart, and the actual
// CLI argv/env the gateway hands to an agent process.
// What is deliberately fake: the agent CLI (a deterministic local fixture that
// never calls a model or a tool) and the upstream provider (a local HTTP server
// that only serves /models and records auth headers). No real credentials,
// no network providers, no NAS, no real model inference. Statements below say
// "fixture"/"fake provider" rather than "model works".
//
// Run: node tests/model-routing-e2e.mjs
// Binary: AGKER_TEST_BINARY or AGKER_BIN, else <repo>/target/debug/agker
// Frontend: AGKER_TEST_PUBLIC, else <repo>/dist
// Artifacts: optional AGKER_TEST_ARTIFACT_DIR (absolute)
// Playwright: AGKER_PLAYWRIGHT_MODULE / AGKER_TEST_BROWSER_EXECUTABLE
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { mkdtemp, mkdir, writeFile, readFile, rm, chmod } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';
import net from 'node:net';
import http from 'node:http';
import { DatabaseSync } from 'node:sqlite';

const require = createRequire(import.meta.url);
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const binary = process.env.AGKER_TEST_BINARY || process.env.AGKER_BIN || path.join(root, 'target/debug/agker');
const publicDir = process.env.AGKER_TEST_PUBLIC || path.join(root, 'dist');
const artifactDir = process.env.AGKER_TEST_ARTIFACT_DIR;
const playwrightModule = process.env.AGKER_PLAYWRIGHT_MODULE || 'playwright';
const browserExecutable = process.env.AGKER_TEST_BROWSER_EXECUTABLE || undefined;
assert.ok(!process.env.AGKER_TEST_URL, 'this test starts its own gateway; unset AGKER_TEST_URL');
if (artifactDir) assert.ok(path.isAbsolute(artifactDir), 'AGKER_TEST_ARTIFACT_DIR must be absolute');

const SECRET_A = 'test-secret-A-9f3c1d';
const SECRET_B = 'test-secret-B-7a2e4c';
const SECRET_C = 'test-secret-C-1b8d5e';
const TOKEN = 'model-routing-e2e-token';

const { chromium } = require(playwrightModule);

function freePort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      server.close(() => resolve(port));
    });
  });
}

// ---------------------------------------------------------------- fake provider
// Serves only discovery. /good is anthropic (x-api-key), /other is openai
// responses (Bearer), /broken returns 500 with a body that echoes a secret to
// prove catalog errors never surface upstream text.
function startFakeProvider() {
  const requests = [];
  const modelsFor = {
    '/good/v1/models': [{ id: 'fake-model-a', display_name: 'Fake Model A' }, { id: 'fake-model-b', display_name: 'Fake Model B' }],
    '/other/v1/models': [{ id: 'fake-model-b', name: 'Fake Model B' }, { id: 'fake-model-c', name: 'Fake Model C' }],
  };
  const server = http.createServer((req, res) => {
    const url = new URL(req.url, 'http://127.0.0.1');
    let raw = '';
    req.on('data', (chunk) => { raw += chunk; });
    req.on('end', () => {
    let body = null;
    try { body = raw ? JSON.parse(raw) : null; } catch { body = null; }
    const record = {
      method: req.method,
      path: url.pathname,
      query: Object.fromEntries(url.searchParams),
      authorization: req.headers.authorization || '',
      apiKey: req.headers['x-api-key'] || '',
      anthropicVersion: req.headers['anthropic-version'] || '',
      body,
    };
    requests.push(record);
    const send = (status, body) => {
      const text = JSON.stringify(body);
      res.writeHead(status, { 'content-type': 'application/json', 'content-length': Buffer.byteLength(text) });
      res.end(text);
    };
    if (record.path === '/broken/v1/models') {
      return send(500, { error: { message: `upstream rejected key ${SECRET_C}` } });
    }
    if (record.path === '/good/v1/messages') {
      if (record.apiKey !== SECRET_A) return send(401, { error: { message: 'bad key' } });
      return send(200, { id: 'msg_fixture', type: 'message', role: 'assistant', model: body?.model || '', content: [{ type: 'text', text: 'fixture upstream ok' }], usage: { input_tokens: 1, output_tokens: 1 } });
    }
    if (record.path === '/other/responses') {
      if (record.authorization !== `Bearer ${SECRET_B}`) return send(401, { error: { message: 'bad bearer' } });
      return send(200, { id: 'resp_fixture', object: 'response', status: 'completed', model: body?.model || '', output: [{ type: 'message', role: 'assistant', content: [{ type: 'output_text', text: 'fixture upstream ok' }] }] });
    }
    if (record.path === '/good/v1/models') {
      if (record.apiKey !== SECRET_A) return send(401, { error: { message: `bad x-api-key ${record.apiKey}` } });
      return send(200, { data: modelsFor[record.path], has_more: false });
    }
    if (record.path === '/other/v1/models') {
      if (record.authorization !== `Bearer ${SECRET_B}`) return send(401, { error: { message: 'bad bearer' } });
      return send(200, { data: modelsFor[record.path] });
    }
    return send(404, { error: { message: 'not found' } });
    });
  });
  return new Promise((resolve, reject) => {
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => resolve({ server, requests, port: server.address().port }));
  });
}

// ---------------------------------------------------------------- fixture CLIs
function fixtureSource(agent) {
  return `#!${process.execPath}
import { appendFileSync } from 'node:fs';
import { randomUUID } from 'node:crypto';
const agent = ${JSON.stringify(agent)};
const args = process.argv.slice(2);
const log = process.env.AGKER_FIXTURE_LOG;
const pick = (key) => (process.env[key] === undefined ? null : process.env[key]);
let current = {};
const record = (extra) => { if (log) appendFileSync(log, JSON.stringify({ ...current, ...extra }) + '\\n'); };
if (args.includes('--version')) { console.log(agent + ' fixture 1.0 (not a real Agent)'); process.exit(0); }
let resume = null;
let stdin = '';
const emit = (obj) => process.stdout.write(JSON.stringify(obj) + '\\n');
const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
// Speak the same HTTP shape a real CLI would, to the per-turn loopback proxy,
// using only the lease token. The fake upstream records who actually got called.
const callProxy = async (url, headers, body) => {
  try {
    const response = await fetch(url, { method: 'POST', headers: { 'content-type': 'application/json', ...headers }, body: JSON.stringify(body), signal: AbortSignal.timeout(5000) });
    const text = await response.text();
    return { status: response.status, body: text.slice(0, 240) };
  } catch (error) { return { error: String(error) }; }
};
if (agent === 'claude') {
  const at = args.indexOf('--resume');
  if (at >= 0) resume = args[at + 1];
  const session = resume || 'claude-' + randomUUID();
  const prompt = args.at(-1);
  const env = {
    ANTHROPIC_BASE_URL: pick('ANTHROPIC_BASE_URL'), ANTHROPIC_AUTH_TOKEN: pick('ANTHROPIC_AUTH_TOKEN'),
    ANTHROPIC_API_KEY: pick('ANTHROPIC_API_KEY'), ANTHROPIC_MODEL: pick('ANTHROPIC_MODEL'),
    CLAUDE_CONFIG_DIR: pick('CLAUDE_CONFIG_DIR') };
  current = { agent, argv: args, resume: Boolean(resume), session, prompt, env };
  const proxy = await callProxy(String(env.ANTHROPIC_BASE_URL) + '/v1/messages',
    { authorization: 'Bearer ' + String(env.ANTHROPIC_AUTH_TOKEN), 'anthropic-version': '2023-06-01' },
    { model: env.ANTHROPIC_MODEL, max_tokens: 8, messages: [{ role: 'user', content: String(prompt) }] });
  record({ proxy });
  emit({ type: 'system', subtype: 'init', session_id: session });
  await wait(20);
  emit({ type: 'assistant', message: { content: [{ type: 'text', text: '夹具回答：' + String(prompt).slice(0, 60) }] } });
  emit({ type: 'result', session_id: session, result: 'fixture complete', is_error: false });
} else {
  const at = args.indexOf('resume');
  if (at >= 0) resume = args[at + 2];
  process.stdin.setEncoding('utf8');
  for await (const chunk of process.stdin) stdin += chunk;
  const session = resume || 'codex-' + randomUUID();
  const env = { AGKER_PROVIDER_API_KEY: pick('AGKER_PROVIDER_API_KEY'), CODEX_HOME: pick('CODEX_HOME') };
  const providerArg = args.find((arg) => arg.startsWith('model_providers.agker=')) || '';
  const baseMatch = /base_url="([^"]+)"/.exec(providerArg);
  const modelIndex = args.indexOf('-m');
  const model = modelIndex >= 0 ? args[modelIndex + 1] : null;
  current = { agent, argv: args, resume: Boolean(resume), session, prompt: stdin, env };
  const proxy = baseMatch
    ? await callProxy(baseMatch[1] + '/responses', { authorization: 'Bearer ' + String(env.AGKER_PROVIDER_API_KEY) },
        { model, input: String(stdin) })
    : { error: 'no provider base_url in argv' };
  record({ proxy });
  emit({ type: 'thread.started', thread_id: session });
  await wait(20);
  emit({ type: 'item.completed', item: { type: 'agent_message', text: '夹具回答：' + stdin.slice(0, 60) } });
  emit({ type: 'turn.completed' });
}
`;
}

// ---------------------------------------------------------------- gateway
let child = null;
async function startGateway(env) {
  child = spawn(binary, [], { env, detached: true, stdio: ['ignore', 'pipe', 'pipe'] });
  let log = '';
  child.stdout.on('data', (b) => { log += b; });
  child.stderr.on('data', (b) => { log += b; });
  child.once('error', (e) => { log += e.message; });
  for (let i = 0; i < 300; i++) {
    try {
      const res = await fetch(env.AGKER_BASE + '/health');
      if (res.ok) return;
    } catch { /* not up yet */ }
    await new Promise((r) => setTimeout(r, 60));
  }
  throw new Error('gateway did not start: ' + log.slice(-3000));
}
async function stopGateway() {
  if (!child) return;
  const proc = child;
  child = null;
  await new Promise((resolve) => {
    proc.once('exit', resolve);
    try { process.kill(-proc.pid, 'SIGTERM'); } catch { proc.kill('SIGTERM'); }
    setTimeout(() => { try { process.kill(-proc.pid, 'SIGKILL'); } catch { try { proc.kill('SIGKILL'); } catch {} } resolve(); }, 4000);
  });
}

const home = await mkdtemp(path.join(tmpdir(), 'agker-model-routing-'));
const bindir = path.join(home, 'fixture-bin');
const fixtureLog = path.join(home, 'fixture-runs.jsonl');
let browser = null;
let provider = null;
let page = null;
let passed = 0;
const pageErrors = [];
const serverFrames = [];
const failures = [];
const ok = (condition, name) => { assert.ok(condition, name); console.log(`PASS ${++passed} ${name}`); };
const fail = (name, error) => { failures.push({ name, error: String(error && error.stack || error) }); console.log(`FAIL ${name}`); };
async function step(name, fn) { try { await fn(); } catch (error) { fail(name, error); } }
async function shot(name) {
  if (!artifactDir) return;
  await mkdir(artifactDir, { recursive: true });
  await page.screenshot({ path: path.join(artifactDir, `${name}.png`), fullPage: true }).catch(() => {});
}
async function readRuns() {
  let text = '';
  try { text = await readFile(fixtureLog, 'utf8'); } catch { return []; }
  return text.split('\n').filter(Boolean).map((line) => JSON.parse(line));
}
async function waitRuns(count, label) {
  const deadline = Date.now() + 25000;
  while (Date.now() < deadline) {
    const runs = await readRuns();
    if (runs.length >= count) return runs;
    await new Promise((r) => setTimeout(r, 100));
  }
  throw new Error(`fixture run ${count} not observed: ${label}`);
}

function gatewayEnv(port) {
  const env = { ...process.env };
  // Never inherit provider credentials or pinned upstream configuration.
  for (const key of Object.keys(env)) {
    if (/^(ANTHROPIC_|OPENAI_|CODEX_|AGKER_UPSTREAM_|AGKER_PROVIDER_)/.test(key)
      || /^(http|https|all|no)_proxy$/i.test(key)) delete env[key];
  }
  Object.assign(env, {
    PATH: bindir,
    HOME: path.join(home, 'runtime-home'),
    TMPDIR: path.join(home, 'tmp'),
    AGKER_HOME: path.join(home, 'data'),
    AGKER_HOST: '127.0.0.1',
    AGKER_PORT: String(port),
    AGKER_TOKEN: TOKEN,
    AGKER_PUBLIC: publicDir,
    AGKER_NODE: process.execPath,
    AGKER_NODE_DOWNLOAD: '0',
    AGKER_NPM: path.join(home, 'no-npm'),
    AGKER_NPM_GLOBAL: path.join(home, 'empty-prefix'),
    AGKER_FIXTURE_LOG: fixtureLog,
    LANG: 'C.UTF-8',
    AGKER_BASE: `http://127.0.0.1:${port}`,
  });
  return env;
}

// ---------------------------------------------------------------- UI helpers
async function waitModelsReady() {
  await page.locator('#tab-models').click();
  await page.waitForFunction(() => {
    const root = document.querySelector('#model-manager');
    const status = document.querySelector('#mm-global-status')?.textContent || '';
    return root && root.getAttribute('aria-busy') === 'false'
      && document.querySelectorAll('article.mm-route-row').length === 3
      && status.length > 0
      && !/(服务商读取失败|Agent 路由读取失败|智能体能力读取失败|授权未就绪)/.test(status);
  }, null, { timeout: 20000 });
}
function exactText(name) {
  return new RegExp('^' + name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&') + '$');
}
function card(name) {
  return page.locator('#mm-provider-list article.mm-provider-card')
    .filter({ has: page.locator('h4', { hasText: exactText(name) }) });
}
async function addProvider({ name, base, kind, key }) {
  await page.locator('#mm-add').click();
  await page.locator('#mm-provider-form').waitFor();
  await page.locator('#mm-provider-name').fill(name);
  await page.locator('#mm-provider-kind').selectOption(kind);
  await page.locator('#mm-provider-base').fill(base);
  await page.locator('#mm-provider-key').fill(key);
  await page.locator('#mm-provider-form button[type="submit"]').click();
  await card(name).waitFor({ timeout: 15000 });
  await page.waitForFunction(() => !document.querySelector('#mm-provider-form'));
  return card(name).getAttribute('data-provider-id');
}
async function discover(name) {
  await card(name).getByRole('button', { name: `发现 ${name} 的模型` }).click();
  await page.waitForFunction((providerName) => {
    const cards = [...document.querySelectorAll('#mm-provider-list article.mm-provider-card')];
    const target = cards.find((c) => c.querySelector('h4')?.textContent === providerName);
    return target && /(发现 \d+ 个模型|模型发现失败|服务商未返回模型)/.test(target.textContent);
  }, name, { timeout: 15000 });
}
function route(agent) { return page.locator(`article.mm-route-row[data-agent="${agent}"]`); }
async function setRoute(agent, providerId, model) {
  const row = page.locator(`article.mm-route-row[data-agent="${agent}"]`);
  const before = (await page.locator(`#mm-route-status-${agent}`).innerText().catch(() => '')) || '';
  await row.locator(`#mm-route-provider-${agent}`).selectOption(providerId);
  await row.locator(`#mm-route-model-${agent}`).fill(model);
  await row.locator('[data-action="save-route"]').click();
  await page.waitForFunction(({ a, before }) => {
    const status = document.querySelector(`#mm-route-status-${a}`);
    if (!status) return false;
    const text = status.textContent;
    return /保存失败/.test(text) || (/已保存/.test(text) && text !== before);
  }, { a: agent, before }, { timeout: 15000 });
  // saveRoute awaits load(); let the manager settle so the next step does not
  // race a rerender that resets drafts from persisted routes.
  await page.locator('#model-manager[aria-busy="false"]').waitFor({ timeout: 15000 });
  return page.locator(`#mm-route-status-${agent}`).innerText();
}
async function openModels() { await waitModelsReady(); }

async function newChat(agent, prompt) {
  await page.locator('#tab-chats').click();
  await page.waitForFunction(() => {
    const picker = document.querySelector('#conversation-agent');
    return picker && [...picker.options].some((o) => o.value === 'codex');
  }, null, { timeout: 15000 });
  await page.locator('#conversation-agent').selectOption(agent);
  await page.locator('#new').click();
  // A brand-new conversation starts empty; wait for the old feed to clear so the
  // "new message appeared" check measures this conversation, not the previous one.
  await page.waitForFunction(() => {
    const loading = document.querySelector('#conversation-loading');
    return document.querySelectorAll('#messages .msg').length === 0
      && (!loading || loading.hidden)
      && document.querySelector('#messages')?.getAttribute('aria-busy') !== 'true'
      && !document.querySelector('#prompt').disabled;
  }, null, { timeout: 20000 });
  await submitPrompt(prompt);
  return page.evaluate(() => localStorage.getItem('agker.activeConversation'));
}
async function submitPrompt(prompt) {
  const before = await page.locator('#messages .msg').count();
  await page.locator('#prompt').fill(prompt);
  await page.locator('#prompt').press('Enter');
  // A terminal state from the previous turn may still be on screen; wait for a
  // new message/run to appear before judging this turn.
  await page.waitForFunction((n) => document.querySelectorAll('#messages .msg').length > n, before, { timeout: 15000 });
  await waitRunEnd();
}
async function sendMessage(prompt) {
  await submitPrompt(prompt);
}
async function waitRunEnd() {
  await page.waitForFunction(() => ['running', 'done', 'error'].includes(document.querySelector('#conversation-run-state').dataset.state), null, { timeout: 20000 });
  await page.waitForFunction(() => ['done', 'error'].includes(document.querySelector('#conversation-run-state').dataset.state), null, { timeout: 40000 });
  return page.locator('#conversation-run-state').getAttribute('data-state');
}
async function openConversation(cid) {
  await page.locator('#tab-chats').click();
  const row = page.locator(`li.conversation-row[data-id="${cid}"] button.conversation-item`);
  await row.waitFor({ timeout: 15000 });
  await row.click();
  // Wait through the load cycle, not the pre-load enabled state of the composer.
  await page.waitForFunction(() => document.querySelector('#conversation-loading') && !document.querySelector('#conversation-loading').hidden, null, { timeout: 4000 }).catch(() => {});
  await page.waitForFunction(() => {
    const loading = document.querySelector('#conversation-loading');
    return (!loading || loading.hidden)
      && document.querySelector('#messages')?.getAttribute('aria-busy') !== 'true'
      && !document.querySelector('#prompt').disabled
      && document.querySelector('#conversation-run-state')?.dataset.state !== 'loading';
  }, null, { timeout: 20000 });
}
function rpcRaw(method, params, tokenOverride) {
  return page.evaluate(({ method, params, tokenOverride }) => new Promise((resolve, reject) => {
    const scheme = location.protocol === 'https:' ? 'wss' : 'ws';
    const ws = new WebSocket(`${scheme}://${location.host}/rpc`);
    const timer = setTimeout(() => { try { ws.close(); } catch {} reject(new Error('rpc timeout')); }, 8000);
    ws.onopen = () => {
      const payload = { jsonrpc: '2.0', id: 1, method, params: tokenOverride === undefined ? params : { ...params, token: tokenOverride } };
      ws.send(JSON.stringify(payload));
    };
    ws.onmessage = (event) => {
      const message = JSON.parse(event.data);
      if (message.id !== 1) return;
      clearTimeout(timer); ws.close(); resolve(message);
    };
    ws.onerror = () => { clearTimeout(timer); reject(new Error('ws error')); };
  }), { method, params, tokenOverride });
}

// ---------------------------------------------------------------- main
try {
  const fp = await startFakeProvider();
  provider = fp;
  await mkdir(bindir, { recursive: true });
  await mkdir(path.join(home, 'tmp'), { recursive: true });
  await mkdir(path.join(home, 'runtime-home'), { recursive: true });
  for (const agent of ['claude', 'codex']) {
    const file = path.join(bindir, agent);
    await writeFile(file, fixtureSource(agent));
    await chmod(file, 0o755);
  }
  const port = await freePort();
  const env = gatewayEnv(port);
  await startGateway(env);
  const base = env.AGKER_BASE;

  browser = await chromium.launch({ headless: true, executablePath: browserExecutable });
  page = await browser.newPage({ viewport: { width: 1440, height: 900 } });
  page.setDefaultTimeout(20000);
  page.on('pageerror', (e) => pageErrors.push(e.message));
  page.on('console', (m) => { if (m.type() === 'error') pageErrors.push(`console: ${m.text()}`); });
  page.on('websocket', (ws) => ws.on('framereceived', (frame) => serverFrames.push(String(frame.payload))));
  await page.goto(base);
  await page.waitForFunction(() => document.querySelector('#health')?.dataset.state === 'connected' && !document.querySelector('#new').disabled, null, { timeout: 20000 });

  const good = `http://127.0.0.1:${fp.port}/good/v1`;
  const other = `http://127.0.0.1:${fp.port}/other`;
  const broken = `http://127.0.0.1:${fp.port}/broken/v1`;

  await step('providers: list, add, redaction, per-provider discovery', async () => {
    await openModels();
    ok(await page.locator('#mm-provider-list article.mm-provider-card').count() === 0, 'fresh store lists no providers');
    ok(await page.locator('article.mm-route-row[data-agent="gemini"]').getAttribute('data-supported') === 'false', 'Gemini route is explicitly disabled');
    ok(await page.locator('article.mm-route-row[data-agent="claude"]').getAttribute('data-supported') === null, 'Claude route is enabled by capability');
    ok(await page.locator('article.mm-route-row[data-agent="codex"]').getAttribute('data-supported') === null, 'Codex route is enabled by capability');
    const idA = await addProvider({ name: 'Provider A', base: good, kind: 'anthropic', key: SECRET_A });
    ok(Boolean(idA), 'provider A saved and rendered with an id');
    ok(/已保存（不会回显）/.test(await card('Provider A').innerText()), 'UI shows key saved without echo');
    ok(!(await page.content()).includes(SECRET_A), 'secret A absent from DOM after save');
    const idB = await addProvider({ name: 'Provider B', base: other, kind: 'openai_responses', key: SECRET_B });
    ok(Boolean(idB) && idB !== idA, 'two providers have distinct ids');
    await discover('Provider A');
    ok((await card('Provider A').innerText()).includes('发现 2 个模型'), 'anthropic discovery lists 2 models');
    ok((await card('Provider A').innerText()).includes('fake-model-a'), 'discovered model id rendered');
    await discover('Provider B');
    ok((await card('Provider B').innerText()).includes('fake-model-c'), 'openai responses discovery lists its models');
    const goodReq = fp.requests.filter((r) => r.path === '/good/v1/models').at(-1);
    const otherReq = fp.requests.filter((r) => r.path === '/other/v1/models').at(-1);
    ok(goodReq && goodReq.apiKey === SECRET_A && goodReq.authorization === '', 'anthropic discovery used saved x-api-key, not bearer');
    ok(otherReq && otherReq.authorization === `Bearer ${SECRET_B}`, 'openai discovery used saved bearer key');
  });

  await step('key preservation on edit with empty apiKey', async () => {
    await card('Provider A').getByRole('button', { name: '编辑 Provider A' }).click();
    await page.locator('#mm-provider-form').waitFor();
    ok(await page.locator('#mm-provider-key').inputValue() === '', 'edit form starts with empty key field');
    await page.locator('#mm-provider-name').fill('Provider A2');
    await page.locator('#mm-provider-form button[type="submit"]').click();
    await card('Provider A2').waitFor();
    ok(/已保存（不会回显）/.test(await card('Provider A2').innerText()), 'blank key update kept hasKey');
    await discover('Provider A2');
    const req = fp.requests.filter((r) => r.path === '/good/v1/models').at(-1);
    ok(req && req.apiKey === SECRET_A, 'discovery after blank-key edit still authenticates with old secret');
  });

  await step('discovery failure surfaces safe error and allows manual model id', async () => {
    const idC = await addProvider({ name: 'Broken Fixture', base: broken, kind: 'anthropic', key: SECRET_C });
    await discover('Broken Fixture');
    const text = await card('Broken Fixture').innerText();
    ok(/模型发现失败/.test(text), 'discovery failure shown on provider card');
    ok(!text.includes(SECRET_C), 'upstream error body secret not surfaced');
    ok(/手动填写模型 ID/.test(text), 'manual model id fallback advertised');
    const row = page.locator('article.mm-route-row[data-agent="claude"]');
    await row.locator('#mm-route-provider-claude').selectOption(idC);
    ok(await row.locator('#mm-route-model-claude').isEnabled(), 'manual model input enabled after discovery failure');
    await row.locator('#mm-route-model-claude').fill('manual-model-x');
    await row.locator('[data-action="save-route"]').click();
    await page.waitForFunction(() => /已保存|保存失败/.test(document.querySelector('#mm-route-status-claude')?.textContent || ''));
    ok(/已保存/.test(await page.locator('#mm-route-status-claude').innerText()), 'route with manually typed model id saved');
    await row.getByRole('button', { name: '清除 Claude Code 路由' }).click();
    await page.locator('.decision-dialog').getByRole('button', { name: '清除路由', exact: true }).click();
    await page.waitForFunction(() => /路由已清除/.test(document.querySelector('#mm-route-status-claude')?.textContent || ''));
    await card('Broken Fixture').getByRole('button', { name: '删除 Broken Fixture' }).click();
    await page.locator('.decision-dialog').getByRole('button', { name: '删除', exact: true }).click();
    await page.waitForFunction(() => !document.querySelector('#mm-provider-list')?.textContent.includes('Broken Fixture'));
    ok(true, 'unreferenced broken provider deleted');
  });

  let idA;
  let idB;
  await step('distinct provider/model per agent', async () => {
    idA = await card('Provider A2').getAttribute('data-provider-id');
    idB = await card('Provider B').getAttribute('data-provider-id');
    const claudeStatus = await setRoute('claude', idA, 'fake-model-a');
    const codexStatus = await setRoute('codex', idB, 'fake-model-b');
    ok(/已保存/.test(claudeStatus), 'Claude route saved to provider A / fake-model-a');
    ok(/已保存/.test(codexStatus), 'Codex route saved to provider B / fake-model-b');
    ok(/Provider A2 \/ fake-model-a/.test(claudeStatus) && /Provider B \/ fake-model-b/.test(codexStatus), 'route notices name distinct provider/model');
    const routes = await rpcRaw('agentModels.get', {}, TOKEN);
    const list = routes.result || [];
    ok(list.some((r) => r.agent === 'claude' && r.providerId === idA && r.modelId === 'fake-model-a'), 'gateway persisted Claude route');
    ok(list.some((r) => r.agent === 'codex' && r.providerId === idB && r.modelId === 'fake-model-b'), 'gateway persisted Codex route');
  });

  await step('incompatible protocol rejected per agent capability', async () => {
    const row = page.locator('article.mm-route-row[data-agent="codex"]');
    const before = (await page.locator('#mm-route-status-codex').innerText().catch(() => '')) || '';
    await row.locator('#mm-route-provider-codex').selectOption(idA);
    await row.locator('#mm-route-model-codex').fill('fake-model-a');
    await row.locator('[data-action="save-route"]').click();
    await page.waitForFunction((beforeText) => {
      const text = document.querySelector('#mm-route-status-codex')?.textContent || '';
      return /保存失败/.test(text) || (/已保存/.test(text) && text !== beforeText);
    }, before, { timeout: 15000 });
    const status = await page.locator('#mm-route-status-codex').innerText();
    ok(/保存失败/.test(status), 'Codex rejects Anthropic upstream (no silent downgrade)');
    const routes = await rpcRaw('agentModels.get', {}, TOKEN);
    ok((routes.result || []).some((r) => r.agent === 'codex' && r.providerId === idB && r.modelId === 'fake-model-b'), 'rejected save left prior Codex route intact');
  });

  await step('refresh persistence keeps providers/routes without secrets', async () => {
    await page.reload();
    await page.waitForFunction(() => document.querySelector('#health')?.dataset.state === 'connected' && !document.querySelector('#new').disabled);
    await openModels();
    ok(await page.locator('article.mm-route-row[data-agent="claude"] #mm-route-provider-claude').inputValue() === idA, 'Claude route provider persisted after reload');
    ok(await page.locator('#mm-route-model-claude').inputValue() === 'fake-model-a', 'Claude route model persisted after reload');
    ok(await page.locator('#mm-route-provider-codex').inputValue() === idB, 'Codex route provider persisted after reload');
    ok(/已保存（不会回显）/.test(await card('Provider A2').innerText()), 'provider A key flag persisted');
    const html = await page.content();
    const storage = await page.evaluate(() => JSON.stringify(localStorage));
    ok(!html.includes(SECRET_A) && !html.includes(SECRET_B), 'no provider secret in DOM after reload');
    ok(!storage.includes(SECRET_A) && !storage.includes(SECRET_B), 'no provider secret in localStorage');
    ok(!serverFrames.some((frame) => frame.includes(SECRET_A) || frame.includes(SECRET_B)), 'no provider secret in any server→client WS frame');
  });

  await step('RPC token guard on mutations and discovery', async () => {
    const before = (await rpcRaw('provider.list', {}, undefined)).result || [];
    for (const [method, params] of [
      ['provider.save', { name: 'X', baseUrl: good, upstreamKind: 'anthropic', apiKey: 'x', enabled: true }],
      ['provider.delete', { id: idA }],
      ['provider.models', { id: idA }],
      ['agentModels.set', { agent: 'claude', providerId: idA, modelId: 'nope' }],
    ]) {
      const wrong = await rpcRaw(method, params, 'not-the-token');
      ok(wrong.error && wrong.error.code === -32010, `${method} rejects wrong token (-32010)`);
      const missing = await rpcRaw(method, params, undefined);
      ok(missing.error && missing.error.code === -32010, `${method} rejects missing token (-32010)`);
    }
    const after = (await rpcRaw('provider.list', {}, undefined)).result || [];
    ok(after.length === before.length, 'rejected token calls did not mutate providers');
  });

  let claudeConversation;
  await step('Claude run uses routed provider env and no native session on first turn', async () => {
    claudeConversation = await newChat('claude', 'routing proof one');
    ok(await page.locator('#conversation-run-state').getAttribute('data-state') === 'done', 'Claude fixture turn completed');
    const runs = await waitRuns(1, 'claude first turn');
    const run = runs.at(-1);
    ok(run.agent === 'claude' && run.resume === false, 'first Claude turn did not resume');
    const lease = new URL(run.env.ANTHROPIC_BASE_URL);
    ok(lease.hostname === '127.0.0.1' && Number(lease.port) > 0, 'Claude points at a per-turn loopback proxy');
    ok(!run.env.ANTHROPIC_BASE_URL.includes('/good'), 'provider URL is not handed to the CLI');
    ok(run.env.ANTHROPIC_AUTH_TOKEN && run.env.ANTHROPIC_AUTH_TOKEN !== SECRET_A, 'CLI gets a loopback lease token, not the provider secret');
    ok(run.env.ANTHROPIC_MODEL === 'fake-model-a', 'Claude got routed model id');
    ok(run.env.ANTHROPIC_API_KEY === '', 'Claude did not get a native API key');
    ok(run.proxy && run.proxy.status === 200, 'Claude CLI call through the isolated proxy succeeded');
    const upstream = fp.requests.filter((r) => r.path === '/good/v1/messages').at(-1);
    ok(upstream && upstream.apiKey === SECRET_A, 'proxy substituted the real provider secret for provider A');
    ok(upstream && upstream.body && upstream.body.model === 'fake-model-a', 'proxy forwarded the routed model id to provider A');
  });

  await step('second Claude turn resumes only its own native session', async () => {
    await sendMessage('routing proof two');
    const runs = await waitRuns(2, 'claude second turn');
    const first = runs[0];
    const second = runs[1];
    ok(second.resume === true && second.session === first.session, 'second turn resumed the first native session id');
    ok(second.argv.includes('--resume'), 'argv carries explicit --resume');
  });

  await step('Codex run uses Responses provider config; native fixture only', async () => {
    await newChat('codex', 'codex routing proof');
    const runs = await waitRuns(3, 'codex first turn');
    const run = runs.at(-1);
    ok(run.agent === 'codex', 'codex fixture executed');
    ok(run.argv.join(' ').includes('model_provider="agker"') && run.argv.join(' ').includes('wire_api="responses"'), 'Codex argv selects agker responses provider');
    ok(run.env.AGKER_PROVIDER_API_KEY && run.env.AGKER_PROVIDER_API_KEY !== SECRET_B, 'Codex CLI gets a loopback lease token, not the provider secret');
    ok(!run.argv.join(' ').includes(SECRET_B), 'Codex provider secret never placed in argv');
    ok(run.argv.join(' ').includes('fake-model-b'), 'Codex got routed model id');
    ok(run.resume === false, 'first Codex turn did not resume');
    ok(/base_url="http:\/\/127\.0\.0\.1:\d+/.test(run.argv.join(' ')), 'Codex config points at a loopback proxy');
    ok(run.proxy && run.proxy.status === 200, 'Codex CLI call through the isolated proxy succeeded');
    const codexUpstream = fp.requests.filter((r) => r.path === '/other/responses').at(-1);
    ok(codexUpstream && codexUpstream.authorization === `Bearer ${SECRET_B}`, 'proxy substituted the provider B secret for Codex');
    ok(codexUpstream && codexUpstream.body && codexUpstream.body.model === 'fake-model-b', 'proxy forwarded Codex routed model to provider B');
    await sendMessage('codex routing proof two');
    const runs2 = await waitRuns(4, 'codex second turn');
    ok(runs2.at(-1).resume === true && runs2.at(-1).argv.includes('resume'), 'second Codex turn resumed its native thread');
  });

  await step('switching Claude route does not reuse the old native session', async () => {
    await openModels();
    await setRoute('claude', idA, 'fake-model-b');
    await openConversation(claudeConversation);
    await sendMessage('routing proof after switch');
    const runs = await waitRuns(5, 'claude after route switch');
    const run = runs.at(-1);
    ok(run.resume === false && !run.argv.includes('--resume'), 'route switch started a fresh context (no wrong native resume)');
    ok(run.env.ANTHROPIC_MODEL === 'fake-model-b', 'route switch passed the new model id');
    const switched = fp.requests.filter((r) => r.path === '/good/v1/messages').at(-1);
    ok(switched && switched.body && switched.body.model === 'fake-model-b', 'switched route reached provider A with the new model');
  });

  await step('disabled route refuses execution instead of falling back to native', async () => {
    await openModels();
    await card('Provider A2').getByRole('button', { name: '编辑 Provider A2' }).click();
    await page.locator('#mm-provider-form').waitFor();
    await page.locator('#mm-provider-enabled').uncheck();
    await page.locator('#mm-provider-form button[type="submit"]').click();
    await page.waitForFunction(() => {
      const cards = [...document.querySelectorAll('#mm-provider-list article.mm-provider-card')];
      const target = cards.find((c) => c.textContent.includes('Provider A2'));
      return target && target.textContent.includes('已停用');
    });
    const before = (await readRuns()).length;
    await openConversation(claudeConversation);
    await sendMessage('disabled route should fail');
    const state = await page.locator('#conversation-run-state').getAttribute('data-state');
    if (state !== 'error') console.error('disabled-route debug', { state, runs: (await readRuns()).length, feed: (await page.locator('#messages').innerText()).slice(-300) });
    ok(state === 'error', 'disabled route produced a failed run');
    const issue = await page.locator('.run-error').last().innerText();
    ok(/disabled|refused/i.test(issue), 'error explains provider disabled / no native fallback');
    ok((await readRuns()).length === before, 'no agent process launched for disabled route');
    await shot('disabled-route-error');
  });

  await step('discovery on disabled provider is rejected safely', async () => {
    await openModels();
    await discover('Provider A2');
    const global = await page.locator('#mm-global-status').innerText();
    ok(/disabled/.test(global) && !global.includes(SECRET_A), 'disabled discovery rejected without leaking secret');
  });

  await step('referenced provider cannot be deleted until route is cleared', async () => {
    await card('Provider A2').getByRole('button', { name: '删除 Provider A2' }).click();
    await page.locator('.decision-dialog').getByRole('button', { name: '删除', exact: true }).click();
    await page.waitForFunction(() => /删除失败/.test(document.querySelector('#mm-global-status')?.textContent || ''));
    ok(await card('Provider A2').count() === 1, 'referenced provider remains after rejected delete');
    const row = page.locator('article.mm-route-row[data-agent="claude"]');
    await row.getByRole('button', { name: '清除 Claude Code 路由' }).click();
    await page.locator('.decision-dialog').getByRole('button', { name: '清除路由', exact: true }).click();
    await page.waitForFunction(() => /路由已清除/.test(document.querySelector('#mm-route-status-claude')?.textContent || ''));
    await card('Provider A2').getByRole('button', { name: '删除 Provider A2' }).click();
    await page.locator('.decision-dialog').getByRole('button', { name: '删除', exact: true }).click();
    await page.waitForFunction(() => !document.querySelector('#mm-provider-list')?.textContent.includes('Provider A2'));
    ok(await card('Provider A2').count() === 0, 'unreferenced provider deleted after route clear');
  });

  await step('gateway restart preserves routes/providers', async () => {
    await stopGateway();
    await startGateway(env);
    await page.reload();
    await page.waitForFunction(() => document.querySelector('#health')?.dataset.state === 'connected' && !document.querySelector('#new').disabled, null, { timeout: 20000 });
    await openModels();
    ok(await page.locator('#mm-route-provider-codex').inputValue() === idB, 'Codex route survived gateway restart');
    ok(await page.locator('#mm-route-model-codex').inputValue() === 'fake-model-b', 'Codex model survived gateway restart');
    ok(/已保存（不会回显）/.test(await card('Provider B').innerText()), 'Codex provider key flag survived restart');
  });

  await step('legacy migration disable/delete cannot resurrect obsolete credentials', async () => {
    // Seed only a new throwaway pre-profile database. Do not mutate a running DB
    // or any user's settings; the gateway itself performs the real migration.
    await stopGateway();
    env.AGKER_HOME = path.join(home, 'legacy-data');
    await mkdir(env.AGKER_HOME);
    const db = new DatabaseSync(path.join(env.AGKER_HOME, 'agker.db'));
    try {
      db.exec('CREATE TABLE settings(key TEXT PRIMARY KEY,value TEXT NOT NULL)');
      const insert = db.prepare('INSERT INTO settings(key,value) VALUES(?,?)');
      for (const [key, value] of Object.entries({
        'provider.base_url': good, 'provider.api_key': SECRET_A,
        'provider.kind': 'anthropic', 'provider.enabled': '1',
      })) insert.run(key, value);
    } finally { db.close(); }
    await startGateway(env);
    await page.reload();
    await page.waitForFunction(() => document.querySelector('#health')?.dataset.state === 'connected' && !document.querySelector('#new').disabled);
    await openModels();
    ok(await card('Legacy provider').count() === 1, 'old database imports exactly one visible legacy provider');
    const legacyId = await card('Legacy provider').getAttribute('data-provider-id');
    const legacyStatus = await rpcRaw('provider.routingStatus', {}, TOKEN);
    ok(legacyStatus.result?.legacyDefault?.state === 'enabled' && legacyStatus.result.legacyDefault.providerId === legacyId, 'routing provenance identifies exact migrated default profile');
    ok((await route('claude').innerText()).includes('迁移默认') && !(await route('claude').innerText()).includes('将使用原生账号'), 'actual gateway provenance renders inherited default without claiming native');
    await discover('Legacy provider');
    ok((await card('Legacy provider').innerText()).includes('fake-model-a'), 'migrated provider discovers models through its saved credentials');
    const beforeLegacyRun = (await readRuns()).length;
    await newChat('claude', 'enabled migrated default proof');
    const legacyRun = (await readRuns()).slice(beforeLegacyRun).at(-1);
    ok(legacyRun?.proxy?.status === 200 && fp.requests.at(-1)?.apiKey === SECRET_A, 'enabled migrated default still reaches exact saved provider via isolated proxy');
    await openModels();
    await card('Legacy provider').getByRole('button', {name: '编辑 Legacy provider'}).click();
    await page.locator('#mm-provider-enabled').uncheck();
    await page.locator('#mm-provider-form button[type="submit"]').click();
    await page.waitForFunction(() => !document.querySelector('#mm-provider-form') && document.querySelector('#model-manager')?.getAttribute('aria-busy') === 'false');
    ok((await card('Legacy provider').innerText()).includes('已停用'), 'legacy profile disabled through actual UI');
    ok((await route('claude').innerText()).includes('迁移默认已停用') && (await route('claude').innerText()).includes('请求将被拒绝'), 'actual disabled default explains refusal instead of native fallback');
    const checkNoObsoleteExecution = async (label) => {
      const beforeRuns = (await readRuns()).length;
      const beforeRequests = fp.requests.length;
      await newChat('claude', label);
      const runs = (await readRuns()).slice(beforeRuns);
      ok(runs.every((run) => !run.env.ANTHROPIC_BASE_URL && !run.env.ANTHROPIC_AUTH_TOKEN && !run.env.ANTHROPIC_API_KEY), `${label}: no obsolete provider injected into any launched fixture`);
      ok(fp.requests.length === beforeRequests, `${label}: no request reaches obsolete upstream`);
    };
    await checkNoObsoleteExecution('legacy disabled no-route');
    await openModels();
    await card('Legacy provider').getByRole('button', {name: '删除 Legacy provider'}).click();
    await page.locator('.decision-dialog').getByRole('button', {name: '删除', exact: true}).click();
    await page.waitForFunction(() => !document.querySelector('#mm-provider-list')?.textContent.includes('Legacy provider'));
    await checkNoObsoleteExecution('legacy deleted no-route');
    await stopGateway();
    await startGateway(env);
    await page.reload();
    await page.waitForFunction(() => document.querySelector('#health')?.dataset.state === 'connected' && !document.querySelector('#new').disabled);
    await openModels();
    ok(await card('Legacy provider').count() === 0, 'restart does not re-import deleted legacy profile');
    ok((await route('claude').innerText()).includes('迁移默认已缺失'), 'actual missing default remains visibly unavailable after restart');
    await checkNoObsoleteExecution('legacy deleted after restart');
    ok(!(await page.content()).includes(SECRET_A), 'legacy credential never rendered in browser');
    // An already-migrated v1 database has no trustworthy profile provenance.
    // Never guess an ID from display names or recreate a deleted connection.
    await stopGateway();
    env.AGKER_HOME = path.join(home, 'legacy-v1-data');
    await mkdir(env.AGKER_HOME);
    const oldDb = new DatabaseSync(path.join(env.AGKER_HOME, 'agker.db'));
    try {
      oldDb.exec('CREATE TABLE settings(key TEXT PRIMARY KEY,value TEXT NOT NULL); CREATE TABLE model_routing_migrations(name TEXT PRIMARY KEY NOT NULL)');
      oldDb.prepare('INSERT INTO model_routing_migrations(name) VALUES(?)').run('legacy_provider_v1');
      const insert = oldDb.prepare('INSERT INTO settings(key,value) VALUES(?,?)');
      for (const [key, value] of Object.entries({
        'provider.base_url': good, 'provider.api_key': SECRET_A,
        'provider.kind': 'anthropic', 'provider.enabled': '1',
      })) insert.run(key, value);
    } finally { oldDb.close(); }
    await startGateway(env);
    await page.reload();
    await page.waitForFunction(() => document.querySelector('#health')?.dataset.state === 'connected' && !document.querySelector('#new').disabled);
    await openModels();
    const oldStatus = await rpcRaw('provider.routingStatus', {}, TOKEN);
    ok(oldStatus.result?.legacyDefault?.state === 'unbound', 'v1 marker without recorded profile fails closed with unbound provenance');
    ok((await route('claude').innerText()).includes('请求将被拒绝') && !(await route('claude').innerText()).includes('将使用原生账号'), 'actual unbound migration UI requests explicit binding rather than promising native');
    ok(await card('Legacy provider').count() === 0, 'old migration marker prevents silent profile resurrection');
    await checkNoObsoleteExecution('unbound v1 legacy no-route');
    await openModels();
    const newId = await addProvider({name: 'Explicit migrated repair', base: good, kind: 'anthropic', key: SECRET_A});
    await setRoute('claude', newId, 'fake-model-a');
    const beforeRepair = (await readRuns()).length;
    await newChat('claude', 'explicit route repairs unbound legacy');
    const repaired = (await readRuns()).slice(beforeRepair).at(-1);
    ok(repaired?.proxy?.status === 200 && repaired.env.ANTHROPIC_MODEL === 'fake-model-a', 'explicit UI route restores usable execution without reviving obsolete global settings');
  });

  ok(pageErrors.length === 0, `no browser errors (${pageErrors.slice(0, 3).join(' | ')})`);
  await shot('model-routing-final');
} catch (error) {
  await shot('model-routing-failure').catch(() => {});
  failures.push({ name: 'harness', error: String(error && error.stack || error) });
  console.error('HARNESS FAILURE', error);
} finally {
  try { await browser?.close(); } catch {}
  await stopGateway();
  try { provider?.server.close(); } catch {}
  try { await rm(home, { recursive: true, force: true }); } catch {}
}

if (failures.length) {
  console.error(`\nMODEL-ROUTING-E2E FAILED: ${failures.length} failure(s)`);
  for (const failure of failures) console.error(`- ${failure.name}: ${failure.error}`);
  process.exitCode = 1;
} else {
  console.log(`\nPASS model-routing-e2e: ${passed} assertions (real gateway + real Chromium; fixture CLI and fake provider only)`);
  console.log('COVERAGE: gateway/model discovery/route persistence/token guard/real argv-env routing verified.');
  console.log('NOT COVERED: real Codex runtime proof (only the Codex launch adapter is exercised); no real provider inference, no real model credentials, no NAS.');
}
