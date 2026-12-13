// Browser fixture for the model manager: deterministic local RPC, no real provider,
// NAS, credential or Agent. Verifies write-only secrets, CRUD, discovery fallback,
// per-Agent routing persistence, capability gating and stale-response guards.
import assert from 'node:assert/strict'
import http from 'node:http'
import net from 'node:net'
import path from 'node:path'
import {readFile} from 'node:fs/promises'
import {fileURLToPath} from 'node:url'
import {createRequire} from 'node:module'

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..')
const dist = path.resolve(process.env.AGKER_TEST_PUBLIC || path.join(root, 'dist'))
const require = createRequire(import.meta.url)
const {chromium} = require(process.env.AGKER_PLAYWRIGHT_MODULE || 'playwright')
const SECRET = 'sk-test-LEAK-9f8e7d6c5b4a'
const sleep = ms => new Promise(resolve => setTimeout(resolve, ms))

let sequence = 1
let providers = [
  {id: 'p1', name: 'Fixture One', baseUrl: 'https://one.invalid/v1', upstreamKind: 'openai_chat', enabled: true, key: 'seed-one-key'},
  {id: 'p2', name: 'Fixture Two', baseUrl: 'https://two.invalid/v1', upstreamKind: 'anthropic', enabled: false, key: 'seed-two-key'},
  {id: 'p3', name: 'No Catalog', baseUrl: 'https://no-catalog.invalid/v1', upstreamKind: 'openai_responses', enabled: true, key: ''},
]
let routes = []
let calls = []
let balance = 0
const pendingRPCs = new Map()
async function holdRPC(method) {
  if (control.holdNext !== method) return
  control.holdNext = ''
  await new Promise(resolve => pendingRPCs.set(method, resolve))
}
let control = {
  codexCapability: true,
  providerModelsDelay: 0,
  agentModelsSetDelay: 0,
  providerListDelay: 0,
  providerSaveDelay: 0,
  discoveryErrorFor: '',
  discoveryError: '',
  environmentPinned: true,
  legacyDefault: null,
}
const agents = () => [
  {id: 'claude', installed: true, capabilities: {thirdPartyProviderAdapter: true, conversationAdapter: true}},
  {id: 'codex', installed: true, capabilities: {thirdPartyProviderAdapter: control.codexCapability, conversationAdapter: true}},
  {id: 'gemini', installed: true, capabilities: {thirdPartyProviderAdapter: false, conversationAdapter: true}},
]
const dto = provider => ({
  id: provider.id, name: provider.name, baseUrl: provider.baseUrl, upstreamKind: provider.upstreamKind,
  enabled: provider.enabled, hasKey: Boolean(provider.key),
})
const catalog = [{id: 'fixture-model-a', name: 'Fixture Model A'}, {id: 'fixture-model-b', name: 'Fixture Model B'}]
const body = req => new Promise((resolve, reject) => {
  let data = ''
  req.on('data', chunk => { data += chunk; if (data.length > 1_000_000) req.destroy() })
  req.on('end', () => { try { resolve(data ? JSON.parse(data) : {}) } catch (error) { reject(error) } })
  req.on('error', reject)
})

function logCall(method, params) {
  const safe = {...params}
  let keyProvided = false
  if (Object.hasOwn(safe, 'apiKey')) {
    keyProvided = Boolean(safe.apiKey)
    safe.apiKey = keyProvided ? '[provided]' : ''
  }
  calls.push({method, params: safe, keyProvided})
}

async function rpc(method, params = {}) {
  logCall(method, params)
  switch (method) {
    case 'agents.list': return agents()
    case 'provider.list': {
      const snapshot = providers.map(dto)
      await holdRPC(method)
      if (control.providerListDelay) {
        const delay = control.providerListDelay
        control.providerListDelay = 0
        await sleep(delay)
      }
      return snapshot
    }
    case 'provider.routingStatus': return {environmentPinned: control.environmentPinned, legacyDefault: control.legacyDefault, precedence: ['environment', 'explicit', 'agent', 'legacy', 'native']}
    case 'provider.save': {
      await holdRPC(method)
      if (control.providerSaveDelay) {
        const delay = control.providerSaveDelay
        control.providerSaveDelay = 0
        await sleep(delay)
      }
      if (!params.name?.trim() || !params.baseUrl?.trim()) throw new Error('name and baseUrl required')
      if (!['openai_chat', 'openai_responses', 'anthropic'].includes(params.upstreamKind)) throw new Error('unsupported upstream kind')
      const index = providers.findIndex(item => item.id === params.id)
      if (params.id && index < 0) throw new Error('provider not found')
      const previous = providers[index]
      const provider = {
        id: previous?.id || `p-${sequence++}`,
        name: params.name.trim(),
        baseUrl: params.baseUrl.trim(),
        upstreamKind: params.upstreamKind,
        enabled: params.enabled === true,
        key: params.apiKey ? params.apiKey : previous?.key || '',
      }
      if (previous) providers[index] = provider
      else providers.push(provider)
      return dto(provider)
    }
    case 'provider.delete': {
      if (routes.some(route => route.providerId === params.id)) throw new Error('provider is assigned to an agent; clear route first')
      const index = providers.findIndex(item => item.id === params.id)
      if (index < 0) throw new Error('provider not found')
      providers.splice(index, 1)
      return {ok: true}
    }
    case 'provider.models': {
      const provider = providers.find(item => item.id === params.id)
      if (!provider) throw new Error('provider not found')
      if (!provider.enabled) throw new Error('provider is disabled')
      if (control.providerModelsDelay) {
        const delay = control.providerModelsDelay
        control.providerModelsDelay = 0
        await sleep(delay)
      }
      if (control.discoveryErrorFor === provider.id) throw new Error(control.discoveryError || `model discovery unavailable for ${provider.name}`)
      await holdRPC(method)
      if (provider.id === 'p3') throw new Error('model discovery unavailable; enter model ID manually')
      return catalog
    }
    case 'agentModels.get': {
      const snapshot = routes.map(route => ({...route}))
      await holdRPC(method)
      return snapshot
    }
    case 'agentModels.set': {
      await holdRPC(method)
      if (!['claude', 'codex'].includes(params.agent)) throw new Error('third-party provider adapter unavailable')
      if (control.agentModelsSetDelay) {
        const delay = control.agentModelsSetDelay
        control.agentModelsSetDelay = 0
        await sleep(delay)
      }
      const index = routes.findIndex(route => route.agent === params.agent)
      if (params.providerId === '') {
        if (index >= 0) routes.splice(index, 1)
        return {agent: params.agent, providerId: '', modelId: ''}
      }
      const provider = providers.find(item => item.id === params.providerId)
      if (!provider?.enabled) throw new Error('provider unavailable')
      if (!params.modelId?.trim()) throw new Error('model ID required')
      const route = {agent: params.agent, providerId: params.providerId, modelId: params.modelId.trim()}
      if (index >= 0) routes[index] = route
      else routes.push(route)
      return route
    }
    default: throw new Error('fixture method not supported: ' + method)
  }
}

const server = http.createServer(async (req, res) => {
  const url = new URL(req.url, 'http://127.0.0.1')
  res.setHeader('Cache-Control', 'no-store')
  if (url.pathname === '/rpc' && req.method === 'POST') {
    res.setHeader('Content-Type', 'application/json; charset=utf-8')
    try {
      const message = await body(req)
      const result = await rpc(message.method, message.params || {})
      res.end(JSON.stringify({ok: true, result}))
    } catch (error) {
      res.end(JSON.stringify({ok: false, error: error.message}))
    }
    return
  }
  if (url.pathname === '/control' && req.method === 'POST') {
    Object.assign(control, await body(req))
    res.setHeader('Content-Type', 'application/json; charset=utf-8')
    res.end(JSON.stringify({ok: true}))
    return
  }
  if (url.pathname === '/release' && req.method === 'POST') {
    const method = String(await body(req))
    const release = pendingRPCs.get(method)
    pendingRPCs.delete(method)
    release?.()
    res.setHeader('Content-Type', 'application/json; charset=utf-8')
    res.end(JSON.stringify({ok: true, released: Boolean(release)}))
    return
  }
  if (url.pathname === '/state') {
    res.setHeader('Content-Type', 'application/json; charset=utf-8')
    res.end(JSON.stringify({
      providers: providers.map(provider => ({...dto(provider), keyLength: provider.key.length, keyValue: provider.key === SECRET})),
      routes,
      calls,
      balance,
      pending: [...pendingRPCs.keys()],
    }))
    return
  }
  if (url.pathname === '/') {
    res.setHeader('Content-Type', 'text/html; charset=utf-8')
    res.end(`<!doctype html><html lang="zh-CN"><head><meta charset="utf-8"><title>model manager fixture</title><link rel="stylesheet" href="/dist/style.css"></head><body>
<div id="notice"></div><section id="view-models"><div id="model-manager"></div></section>
<script type="module">
import {createModelManager} from '/dist/lib/model-manager.js'
window.calls=[]
window.notices=[]
const rpc=async(method,params={})=>{
  const logged={...params}
  if(Object.hasOwn(logged,'apiKey'))logged.apiKey=logged.apiKey?'[provided]':''
  window.calls.push({method,params:logged})
  const response=await fetch('/rpc',{method:'POST',headers:{'content-type':'application/json'},body:JSON.stringify({method,params})})
  const payload=await response.json()
  if(!payload.ok)throw new Error(payload.error)
  return payload.result
}
window.manager=createModelManager({root:document.getElementById('model-manager'),rpc,notify:message=>{window.notices.push(message);document.getElementById('notice').textContent=message},loadAgents:async()=>rpc('agents.list',{})})
window.manager.load().catch(error=>{document.getElementById('notice').textContent='load failed: '+error.message}).finally(()=>{document.body.dataset.ready='1'})
</script></body></html>`)
    return
  }
  const file = path.resolve(dist, '.' + url.pathname.replace(/^\/dist\//, '/'))
  if (!url.pathname.startsWith('/dist/') || !file.startsWith(dist + path.sep)) { res.writeHead(403).end(); return }
  try {
    const data = await readFile(file)
    res.setHeader('Content-Type', ({'.js': 'text/javascript; charset=utf-8', '.css': 'text/css; charset=utf-8'})[path.extname(file)] || 'application/octet-stream')
    res.end(data)
  } catch { res.writeHead(404).end('not found') }
})

const listener = net.createServer()
await new Promise(resolve => listener.listen(0, '127.0.0.1', resolve))
const port = listener.address().port
await new Promise(resolve => listener.close(resolve))
await new Promise(resolve => server.listen(port, '127.0.0.1', resolve))
const base = `http://127.0.0.1:${port}`

const browser = await chromium.launch({headless: true, executablePath: process.env.AGKER_TEST_BROWSER_EXECUTABLE || undefined})
const page = await browser.newPage({viewport: {width: 1280, height: 900}, reducedMotion: 'reduce'})
page.setDefaultTimeout(10000)
const errors = [], consoleText = []
page.on('pageerror', error => errors.push(error.message))
page.on('console', message => consoleText.push(message.text()))
let passed = 0
const ok = (condition, message) => { assert.ok(condition, message); console.log(`PASS ${++passed} ${message}`) }
const wait = (fn, arg) => page.waitForFunction(fn, arg)
const state = () => page.evaluate(() => fetch('/state').then(response => response.json()))
const setControl = patch => page.evaluate(patch => fetch('/control', {method: 'POST', headers: {'content-type': 'application/json'}, body: JSON.stringify(patch)}).then(response => response.json()), patch)
const release = target => page.evaluate(target => fetch('/release', {method: 'POST', headers: {'content-type': 'application/json'}, body: JSON.stringify(target)}).then(response => response.json()), target)
const waitPending = method => wait(async method => (await fetch('/state').then(response => response.json())).pending.includes(method), method)
const waitManagerIdle = () => page.locator('#model-manager[aria-busy="false"]').waitFor()
const routeSave = agent => page.locator(`[data-agent="${agent}"] [data-action="save-route"]`)
const providerCard = id => page.locator(`[data-provider-id="${id}"]`)
const routeRow = agent => page.locator(`[data-agent="${agent}"]`)

try {
  await page.goto(base + '/')
  await wait(() => document.body.dataset.ready === '1')
  await page.locator('#model-manager[aria-busy="false"]').waitFor()
  ok(await page.locator('.mm-provider-card').count() === 3, 'initial provider list renders each service independently')
  ok(await page.evaluate(() => document.activeElement === document.body), 'initial load does not move focus into the model manager')
  ok((await page.locator('#mm-global-status').innerText()).includes('已读取 3 个服务商'), 'load reports count without exposing secrets')
  ok((await page.locator('#mm-route-warning').innerText()).includes('环境变量已固定上游'), 'environment pin is surfaced as a warning')
  ok(await providerCard('p1').innerText().then(text => text.includes('已保存（不会回显）')), 'hasKey is shown as a boolean, never a fragment')
  ok(await providerCard('p3').innerText().then(text => text.includes('未保存')), 'missing key is reported separately')

  await page.locator('#mm-add').click()
  ok(await page.locator('#mm-provider-name').evaluate(node => node === document.activeElement), 'Add Provider focuses the name field')
  await page.getByRole('button', {name: '取消', exact: true}).click()
  ok(await page.locator('#mm-add').evaluate(node => node === document.activeElement), 'Add cancel returns focus to Add Provider')

  const editOne = providerCard('p1').getByRole('button', {name: '编辑 Fixture One', exact: true})
  await editOne.click()
  await page.getByRole('button', {name: '取消', exact: true}).click()
  ok(await editOne.evaluate(node => node === document.activeElement), 'edit cancel returns focus to its provider edit button')

  await editOne.click()
  await page.evaluate(() => { window.previousEdit = document.querySelector('[data-provider-id="p1"] button'); return window.manager.load() })
  ok(await page.evaluate(() => !window.previousEdit.isConnected), 'reload replaces the original edit opener')
  ok(await page.locator('#mm-provider-name').evaluate(node => node === document.activeElement), 'unrelated reload leaves focus in the open form')
  await page.getByRole('button', {name: '取消', exact: true}).click()
  ok(await editOne.evaluate(node => node === document.activeElement), 'edit cancel resolves the replacement opener after a rerender')

  await editOne.click()
  await editOne.evaluate(node => node.remove())
  await page.getByRole('button', {name: '取消', exact: true}).click()
  ok(await page.locator('#mm-add').evaluate(node => node === document.activeElement), 'edit cancel safely falls back to Add Provider when its opener is missing')
  await page.locator('#mm-refresh').click()
  await page.locator('#model-manager[aria-busy="false"]').waitFor()
  ok(await page.locator('#mm-refresh').evaluate(node => node === document.activeElement), 'refresh does not restore a stale form opener or steal focus')

  await page.locator('#mm-add').click()
  await page.locator('#mm-provider-name').fill('Focus Provider')
  await page.locator('#mm-provider-base').fill('https://focus.invalid/v1')
  await page.getByRole('button', {name: '保存服务商', exact: true}).click()
  await wait(() => !document.querySelector('#mm-provider-form') && document.activeElement?.id === 'mm-add')
  ok(await page.locator('#mm-add').evaluate(node => node === document.activeElement), 'successful Add save returns focus to Add Provider')

  await editOne.click()
  await page.locator('#mm-provider-base').fill('https://one.saved.invalid/v1')
  await page.getByRole('button', {name: '保存服务商', exact: true}).click()
  await wait(() => !document.querySelector('#mm-provider-form') && document.activeElement?.dataset?.action === 'edit' && document.activeElement.closest('[data-provider-id]')?.dataset.providerId === 'p1')
  ok(await editOne.evaluate(node => node === document.activeElement), 'successful edit save returns focus to the re-rendered opener')

  await setControl({providerSaveDelay: 450})
  await editOne.click()
  await page.locator('#mm-provider-base').fill('https://one.race.invalid/v1')
  await page.getByRole('button', {name: '保存服务商', exact: true}).click()
  await page.locator('#mm-add').click()
  await page.getByRole('button', {name: '取消', exact: true}).click()
  await wait(() => !document.querySelector('#mm-provider-form') && document.activeElement?.id === 'mm-add' && document.querySelector('#mm-global-status')?.textContent.includes('已保存服务商“Fixture One”') && document.querySelector('#model-manager')?.getAttribute('aria-busy') === 'false')
  ok(await page.locator('#mm-add').evaluate(node => node === document.activeElement), 'a save completing after another form closes does not steal focus')

  await page.getByRole('button', {name: '发现 Fixture One 的模型', exact: true}).click()
  await providerCard('p1').getByText('Fixture Model A', {exact: true}).waitFor()
  ok(await providerCard('p1').locator('.mm-model-item').count() === 2, 'discovery fills the provider catalog')

  await page.locator('#mm-add').click()
  await page.locator('#mm-provider-name').fill('Secret Provider')
  await page.locator('#mm-provider-base').fill('https://secret.invalid/v1')
  await page.locator('#mm-provider-kind').selectOption('anthropic')
  await page.locator('#mm-provider-key').fill(SECRET)
  await page.getByRole('button', {name: '保存服务商', exact: true}).click()
  await wait(() => !document.querySelector('#mm-provider-form') && !document.querySelector('#model-manager[aria-busy="true"]'))
  let snapshot = await state()
  const secretProvider = snapshot.providers.find(provider => provider.name === 'Secret Provider')
  ok(Boolean(secretProvider?.hasKey) && secretProvider.keyLength === SECRET.length, 'write-only key reaches the server and is reported only as hasKey')
  ok(await page.locator('#mm-provider-key').count() === 0, 'form and key input close immediately after save')
  ok(await page.evaluate(secret => !document.documentElement.outerHTML.includes(secret) && !JSON.stringify(Object.entries(localStorage)).includes(secret), SECRET), 'secret is absent from DOM and localStorage after save')
  ok(!consoleText.some(text => text.includes(SECRET)) && !errors.some(text => text.includes(SECRET)), 'secret is absent from browser console and page errors')
  ok(await page.evaluate(secret => !window.calls.some(call => JSON.stringify(call).includes(secret)), SECRET), 'browser RPC trace keeps only a key-provided marker')

  await page.getByRole('button', {name: '编辑 Secret Provider', exact: true}).click()
  ok(await page.locator('#mm-provider-key').inputValue() === '', 'edit form starts blank and never loads the saved key')
  ok(await page.locator('#mm-provider-kind option').count() === 3, 'edit form keeps all three upstream protocols')
  await page.locator('#mm-provider-name').fill('Secret Renamed')
  await page.getByRole('button', {name: '保存服务商', exact: true}).click()
  await wait(() => !document.querySelector('#mm-provider-form') && !document.querySelector('#model-manager[aria-busy="true"]'))
  snapshot = await state()
  ok(snapshot.providers.some(provider => provider.name === 'Secret Renamed' && provider.keyLength === SECRET.length), 'blank key preserves the stored secret while other fields update')

  await page.locator('#mm-add').click()
  await page.locator('#mm-provider-name').fill('Invalid URL')
  await page.locator('#mm-provider-base').fill('javascript:alert(1)')
  const beforeInvalid = (await state()).calls.length
  await page.getByRole('button', {name: '保存服务商', exact: true}).click()
  await wait(() => document.querySelector('#mm-form-status')?.textContent.includes('只支持 http'))
  ok((await state()).calls.length === beforeInvalid, 'unsafe URL protocol is rejected before any RPC')
  await page.getByRole('button', {name: '取消', exact: true}).click()

  await page.locator('#mm-route-provider-claude').selectOption('p1')
  await page.locator('#mm-route-model-claude').fill('fixture-model-a')
  await page.getByRole('button', {name: '保存 Claude Code 路由', exact: true}).click()
  await wait(() => document.querySelector('#mm-route-status-claude')?.textContent.includes('已保存') && document.querySelector('#model-manager')?.getAttribute('aria-busy') === 'false')
  ok((await state()).routes.some(route => route.agent === 'claude' && route.providerId === 'p1' && route.modelId === 'fixture-model-a'), 'Claude route saves the selected provider and model')
  await page.reload()
  await wait(() => document.body.dataset.ready === '1')
  await page.locator('#model-manager[aria-busy="false"]').waitFor()
  ok(await page.locator('#mm-route-provider-claude').inputValue() === 'p1' && await page.locator('#mm-route-model-claude').inputValue() === 'fixture-model-a', 'route selection survives a full page reload')

  await setControl({agentModelsSetDelay: 550})
  await page.locator('#mm-route-model-claude').fill('fixture-model-b')
  await page.getByRole('button', {name: '保存 Claude Code 路由', exact: true}).click()
  ok(await page.locator('[data-agent="claude"] [data-action="save-route"]').isDisabled(), 'route save exposes a disabled loading state')
  await page.evaluate(() => window.manager.load())
  await wait(() => document.querySelector('#mm-route-status-claude')?.textContent.includes('fixture-model-b') && document.querySelector('#model-manager')?.getAttribute('aria-busy') === 'false')
  ok((await state()).routes.find(route => route.agent === 'claude')?.modelId === 'fixture-model-b', 'late route response is applied once without a stale overwrite')

  await page.getByRole('button', {name: '保存 Claude Code 路由', exact: true}).count().then(async count => {
    if (count) {
      await page.locator('#mm-route-model-claude').fill('')
      await page.getByRole('button', {name: '保存 Claude Code 路由', exact: true}).click()
      await wait(() => document.querySelector('#mm-route-status-claude')?.textContent.includes('请先发现并选择模型'))
    }
  })
  ok((await state()).routes.find(route => route.agent === 'claude')?.modelId === 'fixture-model-b', 'missing model ID is rejected before RPC and does not erase the saved route')

  await setControl({codexCapability: false})
  await page.locator('#mm-refresh').click()
  await wait(() => document.querySelector('[data-agent="codex"]')?.dataset.supported === 'false')
  ok(await page.locator('#mm-route-provider-codex').isDisabled(), 'backend capability false disables Codex instead of pretending support')
  ok(await page.locator('[data-agent="gemini"]').getAttribute('data-supported') === 'false', 'Gemini third-party routing is explicitly disabled')
  await setControl({codexCapability: true})
  await page.locator('#mm-refresh').click()
  await wait(() => !document.querySelector('[data-agent="codex"]')?.dataset.supported)

  await page.locator('#mm-route-provider-codex').selectOption('p1')
  await page.locator('#mm-route-model-codex').fill('codex-manual-model')
  await page.getByRole('button', {name: '保存 Codex 路由', exact: true}).click()
  await wait(() => document.querySelector('#mm-route-status-codex')?.textContent.includes('已保存') && document.querySelector('#model-manager')?.getAttribute('aria-busy') === 'false')
  ok((await state()).routes.some(route => route.agent === 'codex' && route.modelId === 'codex-manual-model'), 'Codex route is saved independently of Claude')

  await page.getByRole('button', {name: '清除 Claude Code 路由', exact: true}).click()
  await page.locator('.decision-dialog').getByRole('button', {name: '取消', exact: true}).click()
  ok((await state()).routes.some(route => route.agent === 'claude'), 'cancelled clear sends no destructive RPC')
  await page.getByRole('button', {name: '清除 Claude Code 路由', exact: true}).click()
  await page.locator('.decision-dialog').getByRole('button', {name: '清除路由', exact: true}).click()
  await wait(() => !document.querySelector('#mm-route-provider-claude')?.value && document.querySelector('#model-manager')?.getAttribute('aria-busy') === 'false')
  ok(!(await state()).routes.some(route => route.agent === 'claude'), 'confirmed clear removes only that Agent route')

  await page.getByRole('button', {name: '删除 Fixture One', exact: true}).click()
  await page.locator('.decision-dialog').getByRole('button', {name: '删除', exact: true}).click()
  await wait(() => document.querySelector('#mm-global-status')?.textContent.includes('删除失败'))
  ok(await providerCard('p1').count() === 1 && (await page.locator('#mm-global-status').innerText()).includes('clear route first'), 'provider referenced by a saved route is preserved with the backend reason')

  await page.getByRole('button', {name: '发现 Fixture One 的模型', exact: true}).click()
  await providerCard('p1').getByText('Fixture Model A', {exact: true}).waitFor()
  await page.getByRole('button', {name: '编辑 Fixture One', exact: true}).click()
  await page.locator('#mm-provider-base').fill('https://one.changed.invalid/v1')
  await page.getByRole('button', {name: '保存服务商', exact: true}).click()
  await wait(() => !document.querySelector('#mm-provider-form') && !document.querySelector('#model-manager[aria-busy="true"]'))
  ok(await providerCard('p1').locator('.mm-model-item').count() === 0, 'editing a provider invalidates its old model catalog')
  await page.getByRole('button', {name: '发现 Fixture One 的模型', exact: true}).click()
  await providerCard('p1').getByText('Fixture Model A', {exact: true}).waitFor()
  ok(await providerCard('p1').locator('.mm-model-item').count() === 2, 'discovery can repopulate after an edit')

  await setControl({discoveryErrorFor: 'p1', discoveryError: `upstream rejected key ${SECRET}`})
  await page.getByRole('button', {name: '发现 Fixture One 的模型', exact: true}).click()
  await wait(() => document.querySelector('[data-provider-id="p1"] .mm-error'))
  const discoveryError = await providerCard('p1').locator('.mm-error').innerText()
  ok(discoveryError.includes('[凭据已隐藏]') && !discoveryError.includes(SECRET), 'discovery errors redact credential-like material and keep a manual fallback')
  ok(await page.locator('#mm-route-model-codex').isEnabled(), 'manual model ID remains editable after discovery failure')

  await page.locator('#mm-route-provider-codex').selectOption('p3')
  await page.locator('#mm-route-model-codex').fill('manual-after-failure')
  await page.getByRole('button', {name: '保存 Codex 路由', exact: true}).click()
  await wait(() => document.querySelector('#mm-route-status-codex')?.textContent.includes('已保存') && document.querySelector('#model-manager')?.getAttribute('aria-busy') === 'false')
  ok((await state()).routes.some(route => route.agent === 'codex' && route.providerId === 'p3' && route.modelId === 'manual-after-failure'), 'manual model ID saves when catalog discovery is unavailable')

  await page.getByRole('button', {name: '删除 No Catalog', exact: true}).click()
  await page.locator('.decision-dialog').getByRole('button', {name: '取消', exact: true}).click()
  ok(await providerCard('p3').count() === 1, 'cancelled provider delete keeps the service')
  await page.getByRole('button', {name: '删除 Fixture Two', exact: true}).click()
  await page.locator('.decision-dialog').getByRole('button', {name: '删除', exact: true}).click()
  await wait(() => !document.querySelector('[data-provider-id="p2"]'))
  ok(!(await state()).providers.some(provider => provider.id === 'p2'), 'confirmed delete removes an unbound provider')

  await setControl({providerListDelay: 500})
  const stale = page.evaluate(() => window.manager.load())
  await sleep(60)
  providers.find(provider => provider.id === 'p1').name = 'Fixture One Updated'
  await page.evaluate(() => window.manager.load())
  await stale
  await wait(() => document.querySelector('[data-provider-id="p1"] h4')?.textContent === 'Fixture One Updated')
  ok(await providerCard('p1').locator('h4').innerText() === 'Fixture One Updated', 'a late stale list response cannot overwrite a newer provider list')

  const legacyCases = [
    {legacyDefault: null, badge: '原生账号', option: '使用原生账号 / 未绑定', detail: '将使用原生账号/原生会话。'},
    {legacyDefault: {providerId: 'p1', state: 'enabled'}, badge: '迁移默认', option: '迁移默认 “Fixture One Updated”', detail: '将使用迁移默认服务商“Fixture One Updated”'},
    {legacyDefault: {providerId: 'p3', state: 'disabled'}, badge: '迁移默认已停用', option: '迁移默认 “No Catalog”（已停用）', detail: '迁移默认服务商“No Catalog”已停用。'},
    {legacyDefault: {providerId: 'gone-provider', state: 'missing'}, badge: '迁移默认已缺失', option: '迁移默认 “gone-provider”（已缺失）', detail: '找不到迁移默认服务商“gone-provider”。'},
    {legacyDefault: {providerId: null, state: 'unbound'}, badge: '需要绑定路由', option: '旧配置需要显式路由', detail: '旧版迁移记录未绑定服务商。'},
    {legacyDefault: {providerId: null, state: 'unbound'}, environmentPinned: true, badge: '环境变量优先', option: '未绑定 / 环境变量优先', detail: '实际请求仍以环境变量固定的上游为准。'},
  ]
  for (const testCase of legacyCases) {
    const {legacyDefault, badge, option, detail, environmentPinned = false} = testCase
    const label = environmentPinned ? 'environment pin over unbound legacy' : legacyDefault?.state || 'clean native'
    await setControl({environmentPinned, legacyDefault})
    await page.evaluate(() => window.manager.load())
    const row = routeRow('claude')
    ok(await row.locator('.mm-badge').innerText() === badge && (await row.locator('option[value=""]').innerText()).includes(option), `${label}: unbound badge and empty option describe actual fallback`)
    if (legacyDefault && !environmentPinned) {
      ok((await row.innerText()).includes(detail) && !(await row.innerText()).includes('原生账号'), `${label}: default identity and guidance do not promise native fallback`)
      if (legacyDefault.state !== 'enabled') {
        ok((await row.innerText()).includes('请求将被拒绝') && (await row.innerText()).includes('保存一条可用的路由'), `${label}: refusal explains how to restore a usable route`)
      }
    }
    await page.locator('#mm-route-provider-claude').selectOption('p1')
    await page.locator('#mm-route-model-claude').fill('focus-provenance-model')
    await row.getByRole('button', {name: '保存 Claude Code 路由', exact: true}).click()
    // A saved notice is rendered while load() is still refreshing route snapshots.
    // Assert provenance only after the model manager has committed that refresh.
    await wait(() => document.querySelector('#mm-route-status-claude')?.textContent.includes('已保存') && document.querySelector('#model-manager')?.getAttribute('aria-busy') === 'false')
    ok(await row.locator('.mm-badge').innerText() === (environmentPinned ? '环境变量优先' : '已绑定'), `${label}: saved Agent route overrides legacy but not environment pin`)
    await row.getByRole('button', {name: '清除 Claude Code 路由', exact: true}).click()
    const dialog = page.locator('.decision-dialog')
    const confirmation = await dialog.innerText()
    ok(confirmation.includes(detail) && (!legacyDefault && !environmentPinned || !confirmation.includes('原生账号')), `${label}: clear confirmation describes fallback without a false native promise`)
    await dialog.getByRole('button', {name: '清除路由', exact: true}).click()
    await wait(() => !document.querySelector('#mm-route-provider-claude')?.value && document.querySelector('#model-manager')?.getAttribute('aria-busy') === 'false')
    const success = await page.locator('#mm-route-status-claude').innerText()
    ok(success.includes('路由已清除') && success.includes(detail) && (!legacyDefault && !environmentPinned || !success.includes('原生账号')), `${label}: clear success describes fallback accurately`)
  }
  await setControl({environmentPinned: false, legacyDefault: null})
  await page.evaluate(() => window.manager.load())
  ok((await page.locator('#mm-route-status-claude').innerText()).includes('原生账号'), 'clear notice follows refreshed routing status instead of retaining stale provenance')

  // Hold the actual RPC response, not a timer: a provider write can finish after
  // another editor has opened/closed, and its refresh must not erase route input.
  await page.locator('#mm-route-model-codex').fill('codex-unsaved-independent')
  await setControl({holdNext: 'provider.save'})
  await providerCard('p1').getByRole('button', {name: '编辑', exact: false}).click()
  await page.locator('#mm-provider-base').fill('https://draft-preservation.invalid/v1')
  await page.getByRole('button', {name: '保存服务商', exact: true}).click()
  await waitPending('provider.save')
  await page.locator('#mm-add').click()
  await page.getByRole('button', {name: '取消', exact: true}).click()
  await page.locator('#mm-route-provider-claude').selectOption('p1')
  await page.locator('#mm-route-model-claude').fill('draft-after-editor-close')
  assert.equal((await state()).routes.some(route => route.agent === 'claude'), false)
  await setControl({holdNext: 'agentModels.get'})
  assert.equal((await release('provider.save')).released, true)
  await waitPending('agentModels.get')
  assert.equal((await state()).routes.find(route => route.agent === 'codex').modelId, 'manual-after-failure')
  await release('agentModels.get')
  await waitManagerIdle()
  ok(await page.locator('#mm-route-model-claude').inputValue() === 'draft-after-editor-close' && await page.locator('#mm-route-provider-claude').inputValue() === 'p1', 'provider save finishing after editor close preserves the newer Claude draft instead of its empty server snapshot')
  ok(await page.locator('#mm-route-model-codex').inputValue() === 'codex-unsaved-independent' && await routeSave('codex').isEnabled(), 'unrelated provider refresh preserves a dirty draft for the other Agent')

  // Own save accepts the submitted version, but edits made while its refresh is
  // pending remain unsaved and must win in the editor, not in the server state.
  await setControl({holdNext: 'agentModels.get'})
  await routeSave('claude').click()
  await waitPending('agentModels.get')
  assert.equal((await state()).routes.find(route => route.agent === 'claude').modelId, 'draft-after-editor-close')
  await page.locator('#mm-route-model-claude').fill('newer-during-own-save-refresh')
  await release('agentModels.get')
  await waitManagerIdle()
  ok(await page.locator('#mm-route-model-claude').inputValue() === 'newer-during-own-save-refresh' && await routeSave('claude').isEnabled(), 'own save refresh preserves a newer revision without marking it saved')
  await routeSave('claude').click()
  await wait(() => document.querySelector('#mm-route-status-claude')?.textContent.includes('newer-during-own-save-refresh') && document.querySelector('#model-manager')?.getAttribute('aria-busy') === 'false')
  ok(await routeSave('claude').isDisabled() && (await state()).routes.find(route => route.agent === 'claude').modelId === 'newer-during-own-save-refresh', 'saving the current draft reconciles it with the server and disables duplicate save')

  await setControl({holdNext: 'agentModels.get'})
  await routeRow('claude').getByRole('button', {name: '清除 Claude Code 路由', exact: true}).click()
  await page.locator('.decision-dialog').getByRole('button', {name: '清除路由', exact: true}).click()
  await waitPending('agentModels.get')
  assert.equal((await state()).routes.some(route => route.agent === 'claude'), false)
  await page.locator('#mm-route-provider-claude').selectOption('p1')
  await page.locator('#mm-route-model-claude').fill('newer-during-own-clear-refresh')
  await release('agentModels.get')
  await waitManagerIdle()
  ok(await page.locator('#mm-route-model-claude').inputValue() === 'newer-during-own-clear-refresh' && await routeSave('claude').isEnabled() && !(await state()).routes.some(route => route.agent === 'claude'), 'own clear refresh preserves a new draft while the committed server route stays cleared')
  await routeSave('claude').click()
  await wait(() => document.querySelector('#mm-route-status-claude')?.textContent.includes('newer-during-own-clear-refresh') && document.querySelector('#model-manager')?.getAttribute('aria-busy') === 'false')
  await routeRow('claude').getByRole('button', {name: '清除 Claude Code 路由', exact: true}).click()
  await page.locator('.decision-dialog').getByRole('button', {name: '清除路由', exact: true}).click()
  await wait(() => document.querySelector('#mm-route-status-claude')?.textContent.includes('路由已清除') && document.querySelector('#model-manager')?.getAttribute('aria-busy') === 'false')
  ok(await page.locator('#mm-route-provider-claude').inputValue() === '' && await page.locator('#mm-route-model-claude').inputValue() === '', 'own clear without a newer revision resets even a previously dirty draft to the empty server snapshot')

  await page.locator('#mm-route-provider-claude').selectOption('p1')
  await page.locator('#mm-route-model-claude').fill('preserved-unavailable-provider')
  providers.find(provider => provider.id === 'p1').enabled = false
  await page.evaluate(() => window.manager.load())
  ok(await page.locator('#mm-route-provider-claude').inputValue() === 'p1' && await page.locator('#mm-route-model-claude').inputValue() === 'preserved-unavailable-provider' && await routeSave('claude').isDisabled() && (await routeRow('claude').innerText()).includes('草稿已保留'), 'disabled draft provider is explicit and blocks save without erasing the draft')
  const removedProvider = providers.find(provider => provider.id === 'p1')
  providers = providers.filter(provider => provider.id !== 'p1')
  await page.evaluate(() => window.manager.load())
  ok(await page.locator('#mm-route-provider-claude').inputValue() === 'p1' && await page.locator('#mm-route-model-claude').inputValue() === 'preserved-unavailable-provider' && await routeSave('claude').isDisabled() && (await routeRow('claude').innerText()).includes('草稿已保留'), 'removed draft provider remains visible as a conflict rather than silently becoming unbound')
  providers.push({...removedProvider, enabled: true})
  await page.evaluate(() => window.manager.load())
  ok(await routeSave('claude').isEnabled() && !(await routeRow('claude').innerText()).includes('草稿已保留'), 'provider recovery resolves the conflict while retaining the original unsaved model')

  const source = await readFile(path.join(dist, 'lib/model-manager.js'), 'utf8')
  ok(!/\.innerHTML\s*=/.test(source), 'model manager never assigns innerHTML')
  ok(!/localStorage|sessionStorage|console\.(log|info|debug|error|warn)/.test(source), 'model manager stores nothing in web storage and logs nothing')
  ok(errors.length === 0, `no page errors (${errors.join('; ')})`)
  console.log(`PASS ${passed} assertions; deterministic model-manager fixture; no real provider or NAS`)
} catch (error) {
  await page.screenshot({path: '/tmp/model-manager-fixture-failure.png'}).catch(() => {})
  console.error(await page.locator('body').innerText().catch(() => ''))
  throw error
} finally {
  for (const resolve of pendingRPCs.values()) resolve()
  pendingRPCs.clear()
  await browser.close()
  await new Promise(resolve => server.close(resolve))
}
