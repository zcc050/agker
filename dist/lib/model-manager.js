// Multi-provider model management and per-agent routing.
// The mount point is supplied by index.html as <div id="model-manager"></div>.
// Secrets are write-only: they are read from the password field for one request,
// cleared immediately, and never copied into state, storage, logs or rendered DOM.

import {ask} from './dialog.js?v=20261212ui1'

const KINDS = [
  ['openai_chat', 'OpenAI Chat Completions'],
  ['openai_responses', 'OpenAI Responses'],
  ['anthropic', 'Anthropic Messages'],
]
const KIND_LABELS = new Map(KINDS)
const ROUTE_AGENTS = [['claude', 'Claude Code'], ['codex', 'Codex']]
const AGENT_LABELS = {claude: 'Claude Code', codex: 'Codex', gemini: 'Gemini'}
const MAX_RENDERED_MODELS = 300

const el = (tag, className, text) => {
  const node = document.createElement(tag)
  if (className) node.className = className
  if (text !== undefined) node.textContent = text
  return node
}

function safeError(error) {
  let text = String(error?.message || error || '未知错误').slice(0, 500)
  // A backend should already redact secrets; this is a last line of defence for
  // provider errors that quote request material.
  text = text.replace(/\b(?:sk-[a-z0-9_-]{6,}|bearer\s+[a-z0-9._~+/-]{8,}|api[_-]?key\s*[=:]\s*\S+)/gi, '[凭据已隐藏]')
  return text
}

function stringValue(value) {
  return typeof value === 'string' ? value : value == null ? '' : String(value)
}

function normalizeProvider(raw) {
  if (!raw || typeof raw !== 'object') return null
  const id = stringValue(raw.id)
  if (!id) return null
  return {
    id,
    name: stringValue(raw.name) || '未命名服务商',
    baseUrl: stringValue(raw.baseUrl),
    upstreamKind: KINDS.some(([kind]) => kind === raw.upstreamKind) ? raw.upstreamKind : 'openai_chat',
    enabled: raw.enabled === true,
    hasKey: raw.hasKey === true,
  }
}

function normalizeRoute(raw) {
  if (!raw || typeof raw !== 'object') return null
  const agent = stringValue(raw.agent)
  if (!agent) return null
  return {agent, providerId: stringValue(raw.providerId), modelId: stringValue(raw.modelId)}
}

function normalizeModels(raw) {
  if (!Array.isArray(raw)) return []
  const seen = new Set()
  const models = []
  for (const item of raw) {
    if (!item || typeof item !== 'object') continue
    const id = stringValue(item.id)
    if (!id || seen.has(id)) continue
    seen.add(id)
    models.push({id, name: stringValue(item.name) || id})
  }
  return models
}

export function createModelManager({root, rpc, notify = () => {}, loadAgents = null} = {}) {
  if (!root || typeof root.replaceChildren !== 'function') {
    return {load: async () => {}, refresh: async () => {}}
  }

  let providers = []
  let routes = new Map()
  let agents = []
  let routingStatus = null
  let models = new Map()
  let drafts = new Map()
  let dirtyDrafts = new Set()
  let draftRevisions = new Map()
  let routeNotices = new Map()
  let busyProviders = new Map()
  let discoveryGenerations = new Map()
  let busyRoutes = new Map()
  let form = null
  let formOrigin = null
  let formGeneration = 0
  let loadSeq = 0
  let loadError = ''
  let routesError = ''
  let agentsError = ''
  let loading = false
  let destroyed = false

  const globalStatus = el('p', 'mm-feedback')
  globalStatus.id = 'mm-global-status'
  globalStatus.setAttribute('role', 'status')
  globalStatus.setAttribute('aria-live', 'polite')
  const formHost = el('div', 'mm-form-host')
  formHost.id = 'mm-form-host'
  formHost.hidden = true
  const providerList = el('div', 'mm-provider-list')
  providerList.id = 'mm-provider-list'
  const routesList = el('div', 'mm-route-list')
  routesList.id = 'mm-route-list'
  const routeWarning = el('div', 'mm-route-warning')
  routeWarning.id = 'mm-route-warning'
  routeWarning.hidden = true
  const routesSection = el('section', 'mm-routes-section')
  routesSection.id = 'mm-routes'
  routesSection.setAttribute('aria-labelledby', 'mm-routes-heading')
  const routesHeading = el('h3', '', 'Agent 路由')
  routesHeading.id = 'mm-routes-heading'
  const routesIntro = el('p', 'mm-caption', '仅 Claude/Codex 支持第三方模型路由；是否可选由后端返回的第三方模型适配能力决定。适配存在不代表已登录或真机可用。')
  routesSection.append(routesHeading, routesIntro, routeWarning, routesList)

  const providerSection = el('section', 'mm-providers-section')
  providerSection.setAttribute('aria-labelledby', 'mm-providers-heading')
  const providerHeading = el('h3', '', '服务商')
  providerHeading.id = 'mm-providers-heading'
  providerSection.append(providerHeading, providerList)

  const toolbar = el('div', 'mm-toolbar')
  const toolbarCopy = el('div', 'mm-toolbar-copy')
  toolbarCopy.append(el('h3', 'mm-toolbar-title', '模型连接'), el('p', 'mm-caption', '保存多个服务商；密钥只写入服务端，页面只显示是否已保存。'))
  const toolbarActions = el('div', 'mm-actions')
  const refreshButton = el('button', 'ghost', '刷新')
  refreshButton.id = 'mm-refresh'
  refreshButton.type = 'button'
  const addButton = el('button', 'primary', '新增服务商')
  addButton.id = 'mm-add'
  addButton.type = 'button'
  toolbarActions.append(refreshButton, addButton)
  toolbar.append(toolbarCopy, toolbarActions)

  root.replaceChildren(toolbar, globalStatus, formHost, providerSection, routesSection)
  root.setAttribute('aria-busy', 'false')

  function setGlobal(message, kind = '') {
    globalStatus.textContent = message
    if (kind) globalStatus.dataset.state = kind
    else delete globalStatus.dataset.state
  }

  function providerName(id) {
    return providers.find(provider => provider.id === id)?.name || id
  }

  function unboundRouteStatus() {
    if (routingStatus?.environmentPinned) {
      return {
        badge: '环境变量优先', option: '未绑定 / 环境变量优先',
        detail: '实际请求仍以环境变量固定的上游为准。',
      }
    }
    const legacy = routingStatus?.legacyDefault
    if (!legacy) {
      return {
        badge: '原生账号', option: '使用原生账号 / 未绑定',
        detail: '将使用原生账号/原生会话。',
      }
    }
    const name = legacy.providerId ? `“${providerName(legacy.providerId)}”` : ''
    switch (legacy.state) {
      case 'enabled':
        return {
          badge: '迁移默认', option: `未绑定 / 迁移默认 ${name}`,
          detail: `未指定其他路由时，将使用迁移默认服务商${name}。`,
        }
      case 'disabled':
        return {
          badge: '迁移默认已停用', option: `未绑定 / 迁移默认 ${name}（已停用）`,
          detail: `迁移默认服务商${name}已停用。未指定其他路由时，请求将被拒绝。请启用该服务商或保存一条可用的路由。`,
        }
      case 'missing':
        return {
          badge: '迁移默认已缺失', option: `未绑定 / 迁移默认 ${name}（已缺失）`,
          detail: `找不到迁移默认服务商${name}。未指定其他路由时，请求将被拒绝。请为此 Agent 保存一条可用的路由。`,
        }
      case 'unbound':
        return {
          badge: '需要绑定路由', option: '未绑定 / 旧配置需要显式路由',
          detail: '旧版迁移记录未绑定服务商。未指定其他路由时，请求将被拒绝。请为此 Agent 保存一条可用的路由。',
        }
    }
  }

  function routeFor(agent) {
    return routes.get(agent) || {agent, providerId: '', modelId: ''}
  }

  function draftFor(agent) {
    if (!drafts.has(agent)) {
      const route = routeFor(agent)
      drafts.set(agent, {providerId: route.providerId, modelId: route.modelId})
    }
    return drafts.get(agent)
  }

  function bumpDraftRevision(agent) {
    const revision = (draftRevisions.get(agent) || 0) + 1
    draftRevisions.set(agent, revision)
    return revision
  }

  function draftModified(agent) {
    const draft = draftFor(agent)
    const route = routeFor(agent)
    return draft.providerId !== route.providerId || draft.modelId !== route.modelId
  }

  function modelState(providerId) {
    return models.get(providerId) || {status: 'idle', items: [], error: ''}
  }

  function supportsRoute(agentId) {
    const agent = agents.find(item => item.id === agentId)
    return Boolean(agent && agent.capabilities?.thirdPartyProviderAdapter === true)
  }

  function routeUnavailableReason(agentId) {
    if (agentsError) return `智能体能力读取失败：${agentsError}`
    if (agentId === 'gemini') return 'Gemini 的第三方模型路由尚未支持，本轮明确禁用。'
    if (!ROUTE_AGENTS.some(([id]) => id === agentId)) return '该智能体不在本轮支持的第三方路由范围内。'
    if (!agents.some(item => item.id === agentId)) return '智能体中未返回该 Agent，无法确认第三方模型适配能力。'
    return '后端未声明该 Agent 的第三方模型适配能力，不能在前端假装可用。'
  }

  function renderProviders() {
    providerList.replaceChildren()
    if (loading && !providers.length) {
      providerList.append(el('p', 'mm-empty', '正在读取服务商…'))
      return
    }
    if (loadError) {
      const error = el('p', 'mm-error', `服务商读取失败：${loadError}`)
      error.dataset.state = 'error'
      providerList.append(error)
    }
    if (!providers.length) {
      if (!loadError) providerList.append(el('p', 'mm-empty', '尚未保存服务商。新增后可发现模型并绑定给 Claude/Codex。'))
      return
    }
    for (const provider of providers) {
      providerList.append(providerCard(provider))
    }
  }

  function providerCard(provider) {
    const card = el('article', 'mm-provider-card')
    card.dataset.providerId = provider.id
    const busy = busyProviders.get(provider.id) || ''

    const head = el('div', 'mm-provider-head')
    const titleWrap = el('div', 'mm-provider-title')
    titleWrap.append(el('h4', '', provider.name))
    const badge = el('span', 'mm-badge', provider.enabled ? '已启用' : '已停用')
    badge.dataset.state = provider.enabled ? 'on' : 'off'
    head.append(titleWrap, badge)

    const meta = el('dl', 'mm-provider-meta')
    for (const [label, value] of [
      ['地址', provider.baseUrl || '未填写'],
      ['协议', KIND_LABELS.get(provider.upstreamKind) || provider.upstreamKind],
      ['密钥', provider.hasKey ? '已保存（不会回显）' : '未保存'],
    ]) {
      const row = el('div', 'mm-meta-row')
      row.append(el('dt', '', label), el('dd', '', value))
      meta.append(row)
    }

    const actions = el('div', 'mm-provider-actions')
    const edit = el('button', 'ghost', '编辑')
    edit.type = 'button'
    edit.dataset.action = 'edit'
    edit.setAttribute('aria-label', `编辑 ${provider.name}`)
    edit.disabled = Boolean(busy)
    edit.addEventListener('click', () => openForm(provider))
    const discover = el('button', 'ghost', busy === 'discovering' ? '发现中…' : '发现模型')
    discover.type = 'button'
    discover.setAttribute('aria-label', `发现 ${provider.name} 的模型`)
    discover.disabled = Boolean(busy)
    discover.dataset.action = 'discover'
    discover.addEventListener('click', () => void discoverModels(provider.id))
    const remove = el('button', 'ghost danger-button', busy === 'deleting' ? '删除中…' : '删除')
    remove.type = 'button'
    remove.setAttribute('aria-label', `删除 ${provider.name}`)
    remove.disabled = Boolean(busy)
    remove.addEventListener('click', () => void deleteProvider(provider))
    actions.append(edit, discover, remove)
    card.append(head, meta, actions)

    const state = modelState(provider.id)
    if (state.status !== 'idle') {
      const box = el('div', 'mm-models')
      box.setAttribute('aria-live', 'polite')
      if (state.status === 'loading') {
        box.append(el('p', 'mm-caption', '正在从服务商发现模型…'))
      } else if (state.status === 'error') {
        const error = el('p', 'mm-error', `模型发现失败：${state.error}`)
        error.dataset.state = 'error'
        box.append(error, el('p', 'mm-caption', '仍可在下方 Agent 路由中手动填写模型 ID。'))
      } else if (!state.items.length) {
        box.append(el('p', 'mm-empty', '服务商未返回模型；可手动填写模型 ID。'))
      } else {
        box.append(el('p', 'mm-caption', `发现 ${state.items.length} 个模型${state.items.length > MAX_RENDERED_MODELS ? `，显示前 ${MAX_RENDERED_MODELS} 个` : ''}。`))
        const list = el('ul', 'mm-model-list')
        for (const model of state.items.slice(0, MAX_RENDERED_MODELS)) {
          const item = el('li', 'mm-model-item')
          item.append(el('code', 'mm-model-id', model.id))
          if (model.name && model.name !== model.id) item.append(el('span', 'mm-model-name', model.name))
          list.append(item)
        }
        box.append(list)
      }
      card.append(box)
    }
    return card
  }

  function openForm(provider = null) {
    formGeneration++
    formOrigin = {providerId: provider?.id || ''}
    form = {
      id: provider?.id || '',
      name: provider?.name || '',
      baseUrl: provider?.baseUrl || '',
      upstreamKind: provider?.upstreamKind || 'openai_chat',
      enabled: provider ? provider.enabled : true,
      hasKey: provider?.hasKey === true,
      saving: false,
    }
    renderForm()
    formHost.hidden = false
    formHost.querySelector('input')?.focus()
  }

  function openerElement(origin) {
    if (!origin?.providerId) return addButton
    // Loading re-renders the provider list, so the original click target may be
    // detached. Resolve by provider id and fall back to Add instead of leaving
    // focus on the document body.
    const edit = providerList.querySelector(`[data-provider-id="${CSS.escape(origin.providerId)}"] [data-action="edit"]`)
    return edit?.isConnected ? edit : addButton
  }

  function focusOpener(origin) {
    if (destroyed || !origin) return
    const active = document.activeElement
    if (active && active !== document.body && !formHost.contains(active)) return
    const target = openerElement(origin)
    if (target?.isConnected) target.focus()
  }

  function closeForm({restoreFocus = true} = {}) {
    const origin = formOrigin
    form = null
    formOrigin = null
    renderForm()
    formHost.hidden = true
    if (restoreFocus) focusOpener(origin)
  }

  function renderForm() {
    formHost.replaceChildren()
    if (!form) {
      formHost.hidden = true
      return
    }
    const section = document.createElement('form')
    section.className = 'mm-form'
    section.id = 'mm-provider-form'
    section.setAttribute('aria-labelledby', 'mm-form-heading')
    const heading = el('div', 'mm-form-heading')
    const headingText = el('div')
    headingText.append(el('span', 'eyebrow', form.id ? '编辑连接' : '新增连接'), el('h3', '', form.id ? `编辑 ${form.name}` : '新增服务商'))
    headingText.querySelector('h3').id = 'mm-form-heading'
    heading.append(headingText)
    section.append(heading)

    const name = document.createElement('input')
    name.id = 'mm-provider-name'
    name.type = 'text'
    name.required = true
    name.maxLength = 200
    name.value = form.name
    name.autocomplete = 'off'
    const kind = document.createElement('select')
    kind.id = 'mm-provider-kind'
    for (const [value, label] of KINDS) kind.add(new Option(label, value))
    kind.value = form.upstreamKind
    const base = document.createElement('input')
    base.id = 'mm-provider-base'
    base.type = 'url'
    base.required = true
    base.maxLength = 2048
    base.placeholder = 'https://api.example.com/v1'
    base.autocomplete = 'url'
    base.value = form.baseUrl
    const key = document.createElement('input')
    key.id = 'mm-provider-key'
    key.type = 'password'
    key.autocomplete = 'new-password'
    key.spellcheck = false
    key.placeholder = form.hasKey ? '已保存密钥；留空保留' : '粘贴服务商密钥（可留空）'
    const enabled = document.createElement('input')
    enabled.id = 'mm-provider-enabled'
    enabled.type = 'checkbox'
    enabled.checked = form.enabled

    const fields = [
      mmField('名称', name, '用于区分多个服务商，不会发送给上游。'),
      mmField('上游协议', kind, '必须与 Agent 实际使用的请求协议一致。'),
      mmField('服务商地址', base, '填写包含版本路径的 API 根地址，必须以 http:// 或 https:// 开头。'),
      mmField('API 密钥', key, form.hasKey ? '已保存密钥；留空会保留当前密钥。保存后输入框立即清空。' : '密钥只写入服务端，保存后页面只显示是否已保存。'),
    ]
    section.append(...fields)
    const toggle = el('label', 'toggle-row mm-toggle')
    toggle.htmlFor = enabled.id
    const toggleText = el('span')
    toggleText.append(el('strong', '', '启用此连接'), el('small', '', '停用后保留配置，但新的路由不应选择它。'))
    toggle.append(enabled, toggleText)
    section.append(toggle)

    const feedback = el('p', 'mm-feedback')
    feedback.id = 'mm-form-status'
    feedback.setAttribute('role', 'status')
    feedback.setAttribute('aria-live', 'polite')
    const actions = el('div', 'mm-form-actions')
    const cancel = el('button', 'ghost', '取消')
    cancel.type = 'button'
    const save = el('button', 'primary', form.saving ? '保存中…' : '保存服务商')
    save.type = 'submit'
    actions.append(feedback, cancel, save)
    section.append(actions)

    cancel.addEventListener('click', () => {
      if (form?.saving) return
      closeForm()
    })

    section.addEventListener('submit', async event => {
      event.preventDefault()
      if (!form || form.saving) return
      const nameValue = name.value.trim()
      const baseValue = base.value.trim()
      const keyValue = key.value.trim()
      let url
      try { url = new URL(baseValue) }
      catch { feedback.textContent = '请输入完整的服务商地址，例如 https://api.example.com/v1'; feedback.dataset.state = 'error'; base.focus(); return }
      if (!['http:', 'https:'].includes(url.protocol)) {
        feedback.textContent = '服务商地址只支持 http:// 或 https://。'
        feedback.dataset.state = 'error'
        base.focus()
        return
      }
      if (url.username || url.password) {
        feedback.textContent = '服务商地址不能包含账号或密码；请把凭据单独填入 API 密钥。'
        feedback.dataset.state = 'error'
        base.focus()
        return
      }
      if (!nameValue) {
        feedback.textContent = '请填写服务商名称。'
        feedback.dataset.state = 'error'
        name.focus()
        return
      }

      form.saving = true
      feedback.textContent = '正在保存连接…'
      delete feedback.dataset.state
      for (const control of section.querySelectorAll('input,select,button')) control.disabled = true
      save.textContent = '保存中…'
      const submitted = form
      const submittedOrigin = formOrigin
      const submittedGeneration = formGeneration
      const params = {
        name: nameValue,
        baseUrl: baseValue,
        upstreamKind: kind.value,
        apiKey: keyValue,
        enabled: enabled.checked,
      }
      if (form.id) params.id = form.id
      try {
        const saved = await rpc('provider.save', params)
        // A changed base URL, protocol or credential can invalidate the old
        // catalog. Drop the cache and make any in-flight discovery stale.
        if (saved?.id) {
          discoveryGenerations.set(saved.id, (discoveryGenerations.get(saved.id) || 0) + 1)
          models.delete(saved.id)
          if (busyProviders.get(saved.id) === 'discovering') busyProviders.delete(saved.id)
        }
        if (form === submitted) {
          form = null
          formOrigin = null
          renderForm()
          formHost.hidden = true
        }
        await load({message: `已保存服务商“${nameValue}”。`})
        if (form === null && formGeneration === submittedGeneration) focusOpener(submittedOrigin)
      } catch (error) {
        const message = safeError(error)
        feedback.textContent = `保存失败：${message}；如已清空密钥，请重新输入后重试。`
        feedback.dataset.state = 'error'
        form.saving = false
        for (const control of section.querySelectorAll('input,select,button')) control.disabled = false
        save.textContent = '保存服务商'
        key.value = ''
        notify(`服务商保存失败：${message}`)
      } finally {
        key.value = ''
        params.apiKey = ''
      }
    })
    formHost.append(section)
  }

  function mmField(labelText, control, hintText) {
    const label = el('label', 'mm-field')
    label.append(el('span', 'mm-field-label', labelText), control)
    if (hintText) label.append(el('span', 'mm-caption', hintText))
    return label
  }

  async function discoverModels(providerId) {
    const provider = providers.find(item => item.id === providerId)
    if (!provider || busyProviders.has(providerId)) return
    const generation = (discoveryGenerations.get(providerId) || 0) + 1
    discoveryGenerations.set(providerId, generation)
    busyProviders.set(providerId, 'discovering')
    models.set(providerId, {status: 'loading', items: modelState(providerId).items, error: ''})
    renderProviders()
    try {
      const result = await rpc('provider.models', {id: providerId})
      if (destroyed || discoveryGenerations.get(providerId) !== generation || busyProviders.get(providerId) !== 'discovering' || !providers.some(item => item.id === providerId)) return
      const items = normalizeModels(result)
      models.set(providerId, {status: 'ready', items, error: ''})
      busyProviders.delete(providerId)
      renderProviders()
      for (const [agent] of ROUTE_AGENTS) if (draftFor(agent).providerId === providerId) syncModelOptions(agent)
      if (!items.length) setGlobal(`${provider.name} 未返回模型，可手动填写模型 ID。`, 'warning')
      else setGlobal(`已发现 ${items.length} 个模型：${provider.name}。`, 'success')
    } catch (error) {
      if (destroyed || discoveryGenerations.get(providerId) !== generation || busyProviders.get(providerId) !== 'discovering') return
      const message = safeError(error)
      models.set(providerId, {status: 'error', items: [], error: message})
      busyProviders.delete(providerId)
      renderProviders()
      for (const [agent] of ROUTE_AGENTS) if (draftFor(agent).providerId === providerId) syncModelOptions(agent)
      setGlobal(`模型发现失败：${message}；可手动填写模型 ID。`, 'error')
      notify(`模型发现失败：${message}`)
    }
  }

  async function deleteProvider(provider) {
    if (busyProviders.has(provider.id)) return
    const confirmed = await ask({
      title: '删除服务商',
      message: `确定删除“${provider.name}”？配置与保存的密钥会一并删除，无法恢复。若仍被 Agent 路由引用，服务端会拒绝；请先清除对应路由。`,
      confirm: '删除',
      danger: true,
    })
    if (!confirmed) return
    busyProviders.set(provider.id, 'deleting')
    renderProviders()
    try {
      await rpc('provider.delete', {id: provider.id})
      models.delete(provider.id)
      busyProviders.delete(provider.id)
      await load({message: `已删除服务商“${provider.name}”。`})
    } catch (error) {
      const message = safeError(error)
      busyProviders.delete(provider.id)
      renderProviders()
      setGlobal(`删除失败：${message}`, 'error')
      notify(`服务商删除失败：${message}`)
    }
  }

  function syncModelOptions(agent, rowArg = null) {
    const row = rowArg || routesList.querySelector(`[data-agent="${CSS.escape(agent)}"]`)
    if (!row) return
    const draft = draftFor(agent)
    const providerId = draft.providerId
    const datalist = row.querySelector(`#mm-models-${CSS.escape(agent)}`)
    const hint = row.querySelector('[data-role="model-hint"]')
    if (!datalist || !hint) return
    datalist.replaceChildren()
    const state = modelState(providerId)
    if (!providerId) {
      hint.textContent = '选择服务商后可发现或手动填写模型 ID。'
      delete hint.dataset.state
      return
    }
    if (state.status === 'loading') {
      hint.textContent = '正在发现模型…'
      delete hint.dataset.state
      return
    }
    if (state.status === 'error') {
      hint.textContent = `模型发现失败：${state.error}；可手动填写模型 ID。`
      hint.dataset.state = 'error'
      return
    }
    if (state.status === 'ready' && state.items.length) {
      for (const model of state.items.slice(0, MAX_RENDERED_MODELS)) {
        const option = document.createElement('option')
        option.value = model.id
        option.textContent = model.name
        datalist.append(option)
      }
      hint.textContent = `发现 ${state.items.length} 个模型，可下拉选择或手动输入。`
      delete hint.dataset.state
      return
    }
    if (state.status === 'ready') {
      hint.textContent = '服务商未返回模型；可手动填写模型 ID。'
      return
    }
    hint.textContent = '可先在上方服务商卡片发现模型，也可直接手动填写。'
    delete hint.dataset.state
  }

  function renderRoutes() {
    routesList.replaceChildren()
    routeWarning.hidden = !routingStatus?.environmentPinned
    routeWarning.replaceChildren()
    if (routingStatus?.environmentPinned) {
      routeWarning.append(el('strong', '', '环境变量已固定上游。'), el('p', 'mm-caption', '下面保存的路由仍会保留，但当前实际请求由环境配置优先，保存路由不会覆盖环境变量。'))
    }
    routesSection.setAttribute('aria-busy', loading ? 'true' : 'false')
    if (loading && !routes.size) {
      routesList.append(el('p', 'mm-empty', '正在读取 Agent 路由…'))
      return
    }
    if (routesError) {
      const error = el('p', 'mm-error', `Agent 路由读取失败：${routesError}`)
      error.dataset.state = 'error'
      routesList.append(error)
    }
    if (agentsError) {
      const error = el('p', 'mm-error', `智能体能力读取失败：${agentsError}；为避免误配，路由控件已禁用。`)
      error.dataset.state = 'error'
      routesList.append(error)
    }
    for (const [agentId, label] of ROUTE_AGENTS) routesList.append(routeRow(agentId, label))
    routesList.append(routeRow('gemini', AGENT_LABELS.gemini))
  }

  function routeRow(agentId, label) {
    const supported = supportsRoute(agentId) && agentId !== 'gemini'
    const route = routeFor(agentId)
    const draft = draftFor(agentId)
    const dirty = dirtyDrafts.has(agentId) && draftModified(agentId)
    const draftProvider = providers.find(provider => provider.id === draft.providerId)
    const conflict = Boolean(dirty && draft.providerId && !draftProvider?.enabled)
    const busy = busyRoutes.get(agentId) || false
    const row = el('article', 'mm-route-row')
    row.dataset.agent = agentId
    if (!supported) row.dataset.supported = 'false'

    const head = el('div', 'mm-route-head')
    const title = el('div', 'mm-route-title')
    title.append(el('h4', '', label))
    const bound = Boolean(route.providerId)
    const pinned = routingStatus?.environmentPinned
    const unbound = unboundRouteStatus()
    const badge = el('span', 'mm-badge', !supported ? '前端禁用' : bound && !pinned ? '已绑定' : unbound.badge)
    badge.dataset.state = !supported ? 'off' : bound && !pinned ? 'on' : ''
    head.append(title, badge)

    const controls = el('div', 'mm-route-controls')
    const providerLabel = el('label', 'mm-field')
    providerLabel.append(el('span', 'mm-field-label', '服务商'))
    const providerSelect = document.createElement('select')
    providerSelect.id = `mm-route-provider-${agentId}`
    providerSelect.setAttribute('aria-label', `${label} 的服务商`)
    providerSelect.disabled = !supported || busy
    providerSelect.add(new Option(unbound.option, ''))
    const known = providers.some(provider => provider.id === draft.providerId)
    for (const provider of providers) {
      const suffix = provider.enabled ? '' : '（已停用）'
      const option = new Option(provider.name + suffix, provider.id)
      option.disabled = !provider.enabled && provider.id !== route.providerId
      providerSelect.add(option)
    }
    if (draft.providerId && !known) providerSelect.add(new Option(`未知服务商（${draft.providerId}）`, draft.providerId))
    providerSelect.value = draft.providerId
    if (dirty && !conflict) row.dataset.draft = 'modified'
    if (conflict) row.dataset.draft = 'conflict'
    providerLabel.append(providerSelect)

    const modelLabel = el('label', 'mm-field')
    modelLabel.append(el('span', 'mm-field-label', '模型 ID'))
    const modelInput = document.createElement('input')
    modelInput.id = `mm-route-model-${agentId}`
    modelInput.type = 'text'
    modelInput.value = draft.modelId
    modelInput.placeholder = '发现后选择，或手动填写模型 ID'
    modelInput.autocomplete = 'off'
    modelInput.spellcheck = false
    modelInput.maxLength = 300
    modelInput.disabled = !supported || busy || !draft.providerId
    modelInput.setAttribute('list', `mm-models-${agentId}`)
    modelInput.setAttribute('aria-label', `${label} 的模型 ID`)
    const datalist = document.createElement('datalist')
    datalist.id = `mm-models-${agentId}`
    modelLabel.append(modelInput, datalist)
    const modelHint = el('span', 'mm-caption')
    modelHint.dataset.role = 'model-hint'
    modelLabel.append(modelHint)
    controls.append(providerLabel, modelLabel)

    const status = el('p', 'mm-route-status')
    status.id = `mm-route-status-${agentId}`
    status.setAttribute('role', 'status')
    status.setAttribute('aria-live', 'polite')
    const notice = routeNotices.get(agentId)
    if (notice) {
      status.textContent = notice.cleared ? `路由已清除。${unbound.detail}` : notice.text
      if (notice.kind) status.dataset.state = notice.kind
    }

    const actions = el('div', 'mm-route-actions')
    const save = el('button', 'primary', busy ? '保存中…' : '保存路由')
    save.type = 'button'
    save.setAttribute('aria-label', `保存 ${label} 路由`)
    save.dataset.action = 'save-route'
    const clear = el('button', 'ghost', '清除路由')
    clear.type = 'button'
    clear.setAttribute('aria-label', `清除 ${label} 路由`)
    clear.disabled = busy || !route.providerId
    actions.append(save, clear)

    function changed() {
      return draft.providerId !== route.providerId || draft.modelId !== route.modelId
    }
    function syncSave() {
      save.disabled = !supported || busy || !draft.providerId || !providers.some(provider => provider.id === draft.providerId && provider.enabled) || !changed()
    }

    providerSelect.addEventListener('change', () => {
      if (draft.providerId !== providerSelect.value) {
        draft.providerId = providerSelect.value
        draft.modelId = ''
        modelInput.value = ''
      }
      dirtyDrafts.add(agentId)
      bumpDraftRevision(agentId)
      modelInput.disabled = !supported || busy || !draft.providerId
      syncModelOptions(agentId)
      syncSave()
    })
    modelInput.addEventListener('input', () => {
      draft.modelId = modelInput.value
      dirtyDrafts.add(agentId)
      bumpDraftRevision(agentId)
      syncSave()
    })
    save.addEventListener('click', () => void saveRoute(agentId, label))
    clear.addEventListener('click', () => void clearRoute(agentId, label))
    syncModelOptions(agentId, row)
    syncSave()

    row.append(head, controls, status, actions)
    syncModelOptions(agentId, row)

    if (conflict) row.append(el('p', 'mm-warning', '未保存的路由草稿已保留，但所选服务商已停用或缺失；请重新选择可用的服务商后保存。'))
    if (!supported) row.append(el('p', 'mm-caption', routeUnavailableReason(agentId)))
    if (route.providerId && !providers.some(provider => provider.id === route.providerId)) {
      row.append(el('p', 'mm-warning', '当前路由引用的服务商已不在列表中；请重新选择或清除路由。'))
    } else if (route.providerId && !providers.find(provider => provider.id === route.providerId)?.enabled) {
      row.append(el('p', 'mm-warning', '当前服务商已停用；保存的路由仍在，但实际执行不会使用它。'))
    }
    if (pinned && bound) {
      row.append(el('p', 'mm-caption', '当前环境变量优先于这条保存的路由。'))
    } else if (!bound && !pinned && routingStatus?.legacyDefault && !notice?.cleared) {
      row.append(el('p', 'mm-caption', unbound.detail))
    }
    return row
  }

  async function saveRoute(agentId, label) {
    if (busyRoutes.has(agentId)) return
    const draft = draftFor(agentId)
    if (!draft.providerId) return
    const modelId = draft.modelId.trim()
    if (!modelId) {
      routeNotices.set(agentId, {text: '请先发现并选择模型，或手动填写模型 ID。', kind: 'error'})
      renderRoutes()
      routesList.querySelector(`[data-agent="${CSS.escape(agentId)}"] input[type="text"]`)?.focus()
      return
    }
    busyRoutes.set(agentId, true)
    routeNotices.delete(agentId)
    renderRoutes()
    const submittedRevision = draftRevisions.get(agentId) || 0
    const providerId = draft.providerId
    try {
      await rpc('agentModels.set', {agent: agentId, providerId, modelId})
      if (destroyed || busyRoutes.get(agentId) !== true) return
      busyRoutes.delete(agentId)
      // Only the submitted revision becomes clean; keep any newer input.
      if ((draftRevisions.get(agentId) || 0) === submittedRevision) {
        drafts.set(agentId, {providerId, modelId})
        dirtyDrafts.delete(agentId)
      }
      const providerName = providers.find(provider => provider.id === providerId)?.name || providerId
      const model = modelId || '服务商默认模型'
      routeNotices.set(agentId, {text: `已保存：${providerName} / ${model}`, kind: 'success'})
      await load({message: `已保存 ${label} 的路由：${providerName} / ${model}。`})
    } catch (error) {
      if (busyRoutes.get(agentId) !== true) return
      const message = safeError(error)
      busyRoutes.delete(agentId)
      routeNotices.set(agentId, {text: `保存失败：${message}`, kind: 'error'})
      renderRoutes()
      notify(`${label} 路由保存失败：${message}`)
    }
  }

  async function clearRoute(agentId, label) {
    if (busyRoutes.has(agentId)) return
    const route = routeFor(agentId)
    if (!route.providerId) return
    const confirmed = await ask({
      title: `清除 ${label} 路由`,
      message: `将移除此 Agent 保存的路由。${unboundRouteStatus().detail}`,
      confirm: '清除路由',
      danger: true,
    })
    if (!confirmed) return
    busyRoutes.set(agentId, true)
    routeNotices.delete(agentId)
    renderRoutes()
    const submittedRevision = draftRevisions.get(agentId) || 0
    try {
      await rpc('agentModels.set', {agent: agentId, providerId: '', modelId: ''})
      if (destroyed || busyRoutes.get(agentId) !== true) return
      busyRoutes.delete(agentId)
      if ((draftRevisions.get(agentId) || 0) === submittedRevision) {
        drafts.set(agentId, {providerId: '', modelId: ''})
        dirtyDrafts.delete(agentId)
      }
      routeNotices.set(agentId, {cleared: true, kind: 'success'})
      await load({message: `已清除 ${label} 的路由。`})
    } catch (error) {
      if (busyRoutes.get(agentId) !== true) return
      const message = safeError(error)
      busyRoutes.delete(agentId)
      routeNotices.set(agentId, {text: `清除失败：${message}`, kind: 'error'})
      renderRoutes()
      notify(`${label} 路由清除失败：${message}`)
    }
  }

  async function readRoutingStatus() {
    try {
      const result = await rpc('provider.routingStatus', {})
      if (!result || typeof result !== 'object') return null
      const legacy = result.legacyDefault
      const legacyDefault = ['enabled', 'disabled', 'missing', 'unbound'].includes(legacy?.state)
        ? {state: legacy.state, providerId: typeof legacy.providerId === 'string' ? legacy.providerId : null}
        : null
      return {environmentPinned: result.environmentPinned === true, legacyDefault}
    } catch {
      // The optional endpoint is absent until the backend integration lands;
      // absence must not make the whole page look broken.
      return null
    }
  }

  async function load({message = ''} = {}) {
    if (destroyed) return
    const seq = ++loadSeq
    loading = true
    loadError = ''
    routesError = ''
    agentsError = ''
    root.setAttribute('aria-busy', 'true')
    renderProviders()
    renderRoutes()
    const agentPromise = loadAgents
      ? Promise.resolve().then(loadAgents)
      : rpc('agents.list', {})
    const [providerResult, routeResult, agentResult, statusResult] = await Promise.allSettled([
      rpc('provider.list', {}),
      rpc('agentModels.get', {}),
      agentPromise,
      readRoutingStatus(),
    ])
    if (destroyed || seq !== loadSeq) return
    if (providerResult.status === 'fulfilled') {
      providers = Array.isArray(providerResult.value) ? providerResult.value.map(normalizeProvider).filter(Boolean) : []
      for (const id of [...models.keys()]) if (!providers.some(provider => provider.id === id)) models.delete(id)
      for (const id of [...busyProviders.keys()]) if (!providers.some(provider => provider.id === id)) busyProviders.delete(id)
    } else {
      loadError = safeError(providerResult.reason)
    }
    if (routeResult.status === 'fulfilled') {
      routes = new Map()
      for (const item of Array.isArray(routeResult.value) ? routeResult.value : []) {
        const route = normalizeRoute(item)
        if (route) routes.set(route.agent, route)
      }
      const previousDrafts = drafts
      drafts = new Map()
      for (const [agentId] of ROUTE_AGENTS) {
        const route = routeFor(agentId)
        const kept = dirtyDrafts.has(agentId) && previousDrafts.has(agentId) ? previousDrafts.get(agentId) : null
        drafts.set(agentId, kept || {providerId: route.providerId, modelId: route.modelId})
        if (!kept || !draftModified(agentId)) dirtyDrafts.delete(agentId)
      }
    } else {
      routesError = safeError(routeResult.reason)
    }
    if (agentResult.status === 'fulfilled') {
      agents = Array.isArray(agentResult.value) ? agentResult.value : []
    } else {
      agents = []
      agentsError = safeError(agentResult.reason)
    }
    routingStatus = statusResult.status === 'fulfilled' ? statusResult.value : null
    loading = false
    root.setAttribute('aria-busy', 'false')
    renderProviders()
    renderRoutes()
    if (loadError) setGlobal(`服务商读取失败：${loadError}`, 'error')
    else if (routesError) setGlobal(`Agent 路由读取失败：${routesError}`, 'error')
    else if (agentsError) setGlobal(`智能体能力读取失败：${agentsError}`, 'error')
    else if (message) setGlobal(message, 'success')
    else setGlobal(`已读取 ${providers.length} 个服务商。`)
  }

  refreshButton.addEventListener('click', () => {
    if (loading) return
    setGlobal('正在刷新…')
    void load()
  })
  addButton.addEventListener('click', () => openForm())

  return {
    load,
    refresh: load,
    destroy() {
      destroyed = true
      loadSeq++
      root.replaceChildren()
    },
  }
}
