// Sequential handoffs, not isolated or parallel agents. All remote content is plain text.
const labels = {running:'执行中',review:'等待人工验收',done:'已验收',rejected:'已拒绝',failed:'失败',cancelled:'已停止',cancelling:'停止中'}
const stepLabels = {running:'执行中',pending:'待执行',queued:'待执行',done:'已完成',completed:'已完成',complete:'已完成',failed:'失败',error:'失败',skipped:'已跳过',cancelled:'已取消'}
const requestId = () => {
  const c = globalThis.crypto
  if (c?.randomUUID) return c.randomUUID()
  if (c?.getRandomValues) {
    const bytes = c.getRandomValues(new Uint8Array(16)); bytes[6] = (bytes[6] & 15) | 64; bytes[8] = (bytes[8] & 63) | 128
    const hex = [...bytes].map(v => v.toString(16).padStart(2,'0')).join('')
    return `${hex.slice(0,8)}-${hex.slice(8,12)}-${hex.slice(12,16)}-${hex.slice(16,20)}-${hex.slice(20)}`
  }
  // requestId is a uniqueness key, not a secret or capability token.
  return `${Date.now().toString(36)}-${(++fallbackRequests).toString(36)}-${Math.floor(performance.now() * 1000).toString(36)}`
}
let fallbackRequests = 0
const text = value => value == null ? '' : String(value)
const bytes = value => new TextEncoder().encode(text(value)).length
function bounded(value, max) {
  let result = '', size = 0
  for (const char of text(value)) { const n = bytes(char); if (size + n > max) break; result += char; size += n }
  return result
}
function node(tag, value, className) {
  const el = document.createElement(tag)
  if (value != null) el.textContent = text(value)
  if (className) el.className = className
  return el
}
function button(label, action) { const el = node('button', label, 'ghost'); el.type = 'button'; el.onclick = action; return el }
function time(value) { return Number.isInteger(value) ? new Date(value).toLocaleString() : '时间未记录' }

export function createCollaborationView({root, rpc, notify = () => {}, onOpenConversation = () => {}}) {
  const $ = id => root.querySelector(`#${id}`)
  let squads = [], agents = [], squadId = '', runId = '', run = null, runs = []
  let visible = false, connected = false, timer = null, loading = null, epoch = 0, detailEpoch = 0, revision = 0
  let sending = false, creating = false, acting = false, pending = null, restored = false
  const drafts = new Map()
  const storageKey = 'agker.collaboration.selectedRun'
  let remembered = ''
  try { remembered = localStorage.getItem(storageKey) || '' } catch {}
  const ready = () => visible && connected && !document.hidden
  const currentSquad = () => squads.find(item => item.id === squadId)
  const eligible = () => agents.filter(a => a.installed && a.capabilities?.conversationAdapter)
  const members = () => (currentSquad()?.members || []).filter(id => eligible().some(a => a.id === id))
  const feedback = (message, error = false) => { $('collab-feedback').textContent = message; $('collab-feedback').dataset.error = String(error); if (error) notify(message) }
  const fail = () => feedback('操作未完成。连接恢复后刷新状态；启动请求可按原样重试，不会重复创建。', true)
  function remember(id) { try { if (id) localStorage.setItem(storageKey, id); else localStorage.removeItem(storageKey) } catch {} }
  function controls() {
    const usable = connected && Boolean(squadId) && members().length > 0
    $('squad-send').disabled = !usable || sending
    $('squad-send').textContent = sending ? '正在确认启动…' : pending ? '重试原启动请求' : '启动顺序任务'
    $('squad-create').disabled = !connected || creating
    $('collab-stop').disabled = !connected || acting || Boolean(run?.cancelRequested)
    $('collab-accept').disabled = $('collab-reject').disabled = !connected || acting
    $('collab-refresh').disabled = !connected
    $('collab-launch-hint').textContent = pending ? '上次启动结果不确定：重试保持原 requestId；修改输入会开始新的尝试。' : '完成步骤后，最终结果仍需你验收。'
  }
  function draft() {
    if (!drafts.has(squadId)) drafts.set(squadId, {prompt:'', steps:[]})
    return drafts.get(squadId)
  }
  function changed() { revision++; pending = null; controls() }
  function presets() {
    const ids = members()
    return [['规划','分析原始目标和范围，给出可实施的计划与验收标准。'],['实施','参考前序规划，完成目标范围内的工作并记录验证结果和剩余问题。'],['复核','依据原始目标检查前序产出，指出缺陷、验证证据与限制；将最终结论交给人工验收。']].map(([role,instruction],i) => ({agent:ids[i % ids.length] || '',role,instruction}))
  }
  function renderSteps(focusIndex) {
    const list = $('collab-steps'), steps = draft().steps
    list.replaceChildren(...steps.map((step, index) => {
      const li = node('li', null, 'collab-step-editor')
      const top = node('div', null, 'collab-step-heading')
      top.append(node('strong', `第 ${index + 1} 步`))
      const actions = node('div', null, 'collab-actions')
      const move = delta => { const target = index + delta; [steps[index],steps[target]] = [steps[target],steps[index]]; changed(); renderSteps(target) }
      const up = button('上移', () => move(-1)); up.disabled = index === 0; up.setAttribute('aria-label', `上移第 ${index+1} 步`)
      const down = button('下移', () => move(1)); down.disabled = index === steps.length - 1; down.setAttribute('aria-label', `下移第 ${index+1} 步`)
      const remove = button('移除', () => { steps.splice(index,1); changed(); renderSteps(Math.max(0,index-1)) }); remove.setAttribute('aria-label', `移除第 ${index+1} 步`)
      actions.append(up,down,remove); top.append(actions); li.append(top)
      const fields = node('div', null, 'collab-step-fields')
      const select = node('select'); select.id = `collab-step-agent-${index}`; select.setAttribute('aria-label', `第 ${index+1} 步 Agent`)
      for (const id of members()) { const option = node('option', id); option.value = id; select.append(option) }
      if (!members().includes(step.agent)) { const option = node('option', step.agent ? `${step.agent}（不可用）` : '请选择 Agent'); option.value = step.agent; select.prepend(option) }
      select.value = step.agent; select.onchange = () => { step.agent = select.value; changed() }
      const role = node('input'); role.id = `collab-step-role-${index}`; role.value = step.role; role.maxLength = 128; role.required = true; role.setAttribute('aria-label', `第 ${index+1} 步职责`)
      role.oninput = () => { step.role = role.value; changed() }
      for (const [caption, field] of [['Agent',select],['职责',role]]) { const label = node('label',caption); label.htmlFor = field.id; label.append(field); fields.append(label) }
      const instruction = node('textarea'); instruction.id = `collab-step-instruction-${index}`; instruction.rows = 2; instruction.maxLength = 8192; instruction.value = step.instruction
      instruction.setAttribute('aria-label', `第 ${index+1} 步指令`); instruction.oninput = () => { step.instruction = instruction.value; changed() }
      const label = node('label','本步指令'); label.htmlFor = instruction.id; label.append(instruction)
      li.append(fields,label,node('p',index === 0 ? '输入来源：原始目标 → 本步职责' : `输入来源：原始目标 + 前 ${index} 步有界输出（参考） → 本步职责`, 'field-caption'))
      return li
    }))
    $('collab-add-step').disabled = steps.length >= 10 || !members().length
    if (focusIndex != null) $(`collab-step-role-${focusIndex}`)?.focus()
  }
  function renderSquads() {
    $('squad-list').replaceChildren(...squads.map(squad => {
      const el = button(squad.name, () => selectSquad(squad.id)); el.dataset.squadId = squad.id; el.setAttribute('aria-pressed', String(squad.id === squadId)); return el
    }))
    if (!squads.length) $('squad-list').append(node('p','先选择 Agent，创建一个团队。','field-caption'))
    $('squad-title').textContent = currentSquad()?.name || '尚未选择团队'
  }
  function renderAgents() {
    const picked = new Set([...$('agent-picks').querySelectorAll('input:checked')].map(el => el.value))
    $('agent-picks').replaceChildren(...eligible().map(agent => {
      const label = node('label',null,'pick'); const input = node('input'); input.type = 'checkbox'; input.value = agent.id; input.checked = picked.has(agent.id)
      label.append(input,document.createTextNode(text(agent.id))); return label
    }))
    if (!eligible().length) $('agent-picks').append(node('p','没有可用 Agent。请先安装支持对话的 Agent；安装不代表已登录。','field-caption'))
  }
  function renderRunList() {
    const select = $('collab-run-select'); select.replaceChildren()
    if (!runs.length) { const option = node('option','暂无运行'); option.value = ''; select.append(option) }
    for (const item of runs) { const option = node('option',`${labels[item.status] || text(item.status)} · ${time(item.createdAt)} · ${text(item.id)}`); option.value = item.id; select.append(option) }
    select.value = runId
  }
  function details(label, value) { const el = node('details'); el.append(node('summary',label),node('pre',value,'collab-plain')); return el }
  function renderRun() {
    const log = $('squad-log'); log.replaceChildren()
    $('collab-review').hidden = run?.status !== 'review'
    $('collab-stop').hidden = run?.status !== 'running'
    $('collab-run-status').textContent = run ? `${labels[run.status] || text(run.status)}${run.cancelRequested ? ' · 已请求在当前步骤完成后停止，未强制结束当前进程' : ''}` : '暂无运行。配置步骤后启动任务。'
    $('collab-event-list').replaceChildren()
    if (!run) { controls(); return }
    log.append(details('原始目标（本次运行快照）', text(run.prompt)))
    log.append(node('p','以下展示已记录的输入来源，不是完整组装提示词（未存储）。前序输出仅作参考，不授予额外权限。','field-caption'))
    const ordered = [...(run.steps || [])].sort((a,b) => a.position-b.position)
    for (const [index, step] of ordered.entries()) {
      const article = node('article',null,'collab-step-result'); article.dataset.stepId = text(step.id); article.dataset.status = text(step.status)
      const head = node('div',null,'collab-step-heading')
      head.append(node('h5',`第 ${Number.isInteger(step.position) ? step.position + 1 : index + 1} 步 · ${text(step.role)} · ${text(step.agent)}`),node('span',stepLabels[step.status] || labels[step.status] || text(step.status),'collab-step-status'))
      article.append(head,details('冻结的角色指令',text(step.instruction)))
      const previous = ordered.slice(0,index).map(s => `${text(s.role)} [${text(s.id)}]`).join('、')
      article.append(node('p',previous ? `输入来源：原始目标 + 前序输出参考：${previous}` : '输入来源：原始目标；无前序步骤。','field-caption'))
      const output = text(step.output), error = text(step.error)
      if (output) article.append(node('pre',bounded(output,16384),'collab-plain collab-output'))
      else article.append(node('p','尚无已记录输出。','field-caption'))
      if (error) article.append(node('pre',bounded(error,16384),'collab-plain collab-error'))
      if (step.conversationId) article.append(button('打开本步会话', () => onOpenConversation(step.conversationId,`${text(step.role)} · ${currentSquad()?.name || '团队协作'}`,step.agent)))
      log.append(article)
    }
    for (const event of run.events || []) {
      const li = node('li',`#${text(event.id)} · ${time(event.createdAt)} · ${text(event.kind)}${event.stepId ? ` · 步骤 ${text(event.stepId)}` : ''} · ${text(event.note)}`)
      $('collab-event-list').append(li)
    }
    controls()
  }
  async function selectRun(id) {
    const version = ++detailEpoch, selectedSquad = squadId
    runId = id; run = null; remember(id); $('collab-review-note').value = ''; renderRunList(); renderRun()
    if (!id || !connected) return
    try { const result = await rpc('squads.getRun',{runId:id}); if (version !== detailEpoch || selectedSquad !== squadId || runId !== id || !connected) return; run = result; renderRun() } catch { if (version === detailEpoch) fail() }
  }
  async function listRuns() {
    const selected = squadId, version = epoch
    if (!selected || !connected) return
    const list = await rpc('squads.listRuns',{squadId:selected,limit:30})
    if (selected !== squadId || version !== epoch || !connected) return
    runs = list
    // A refresh must never select the newest run over a deliberate historical selection.
    if (runId && !runs.some(item => item.id === runId) && run) runs.push(run)
    renderRunList()
    if (!runId && runs.length) await selectRun(runs[0].id)
    else if (runId) {
      const id = runId, detailVersion = detailEpoch
      const result = await rpc('squads.getRun',{runId:id})
      if (version !== epoch || detailVersion !== detailEpoch || selected !== squadId || id !== runId || !connected) return
      run = result; renderRun()
    }
  }
  async function selectSquad(id) {
    epoch++; detailEpoch++; squadId = id; runId = ''; run = null; runs = []; pending = null; revision++
    if (!draft().steps.length) draft().steps = presets()
    $('squad-prompt').value = draft().prompt
    $('collab-review-note').value = ''; renderSquads(); renderSteps(); renderRunList(); renderRun(); controls()
    try { await listRuns() } catch { fail() }
  }
  function schedule() { clearTimeout(timer); timer = null; if (ready()) timer = setTimeout(() => { timer = null; void refresh() }, 2000) }
  async function load() {
    if (!connected) return
    if (loading) return loading
    const version = epoch
    loading = (async () => {
      try {
        const [squadList,agentList] = await Promise.all([rpc('squads.list',{}),rpc('agents.list',{})])
        if (!connected || version !== epoch) return
        squads = squadList; agents = agentList; renderAgents()
        if (!restored) {
          restored = true
          if (remembered) {
            try { const saved = await rpc('squads.getRun',{runId:remembered}); if (version !== epoch || !connected) return; if (squads.some(s => s.id === saved.squadId)) { squadId = saved.squadId; runId = saved.id; run = saved } } catch { /* stale local ID is not authoritative */ }
          }
        }
        if (!squadId || !squads.some(s => s.id === squadId)) { await selectSquad(squads[0]?.id || '') }
        else { renderSquads(); if (!$('collab-steps').children.length) { if (!draft().steps.length) draft().steps = presets(); renderSteps() }; await listRuns() }
        controls()
      } catch { fail() }
      finally { loading = null; schedule() }
    })()
    return loading
  }
  async function refresh() {
    if (!ready()) return
    if (loading) { schedule(); return }
    loading = (async () => { try { await listRuns() } catch { fail() } finally { loading = null; schedule() } })()
    return loading
  }
  $('new-squad').onsubmit = async event => {
    event.preventDefault(); if (!connected || creating) return
    const name = $('squad-name').value.trim(), selected = [...$('agent-picks').querySelectorAll('input:checked')].map(el => el.value)
    if (!name || bytes(name) > 128 || !selected.length) { feedback('填写团队名称（最多 128 字节），并至少选择一个 Agent。',true); return }
    creating = true; controls()
    try { const squad = await rpc('squads.create',{name,agents:selected}); squads = [...squads.filter(s => s.id !== squad.id),squad]; $('squad-name').value = ''; await selectSquad(squad.id); feedback('团队已创建。编辑每一步职责后启动。') } catch { fail() } finally { creating = false; controls() }
  }
  $('squad-prompt').maxLength = 32768
  $('squad-prompt').oninput = () => { draft().prompt = $('squad-prompt').value; changed() }
  $('collab-preset').onclick = () => { draft().steps = presets(); changed(); renderSteps(0) }
  $('collab-add-step').onclick = () => { if (draft().steps.length >= 10) return; draft().steps.push({agent:members()[0] || '',role:'',instruction:''}); changed(); renderSteps(draft().steps.length-1) }
  $('collab-run-select').onchange = () => { void selectRun($('collab-run-select').value) }
  $('collab-refresh').onclick = () => { void load() }
  $('squad-compose').onsubmit = async event => {
    event.preventDefault(); if (!connected || !squadId || sending) return
    const input = {squadId,prompt:$('squad-prompt').value,steps:draft().steps.map(({agent,role,instruction}) => ({agent,role,instruction}))}
    if (!input.prompt.trim() || bytes(input.prompt) > 32768 || !input.steps.length || input.steps.length > 10 || input.steps.some(s => !members().includes(s.agent) || !s.role.trim() || bytes(s.role) > 128 || bytes(s.instruction) > 8192)) { feedback('检查输入：任务最多 32768 字节、1–10 步、职责 128 字节、指令 8192 字节；每步选择可用团队 Agent。',true); return }
    const fingerprint = JSON.stringify(input)
    if (!pending || pending.fingerprint !== fingerprint) pending = {fingerprint,params:{...input,requestId:requestId()}}
    const attempt = pending, version = epoch, draftRevision = revision, selection = detailEpoch
    sending = true; controls()
    try {
      const response = await rpc('squads.run',attempt.params)
      if (!response?.accepted || !response.run?.id) throw new Error('invalid start response')
      if (pending === attempt) pending = null
      if (version !== epoch || input.squadId !== squadId) return
      if (draftRevision === revision) feedback(response.duplicate ? '已找回相同启动请求的运行，不会重复执行。' : '已接受任务。后续步骤依次执行，最终等待人工验收。')
      runs = [response.run,...runs.filter(r => r.id !== response.run.id)]
      if (selection === detailEpoch) { runId = response.run.id; run = response.run; detailEpoch++; remember(runId); $('collab-review-note').value = ''; renderRun() }
      renderRunList()
    } catch { if (version === epoch) fail() }
    finally { sending = false; controls(); schedule() }
  }
  async function act(method, params) {
    if (!connected || acting || !run) return
    const id = runId, version = detailEpoch, selected = squadId
    acting = true; controls()
    try { const result = await rpc(method,{runId:id,...params}); if (version !== detailEpoch || id !== runId || selected !== squadId || !connected) return; run = result; runs = runs.map(r => r.id === id ? result : r); renderRunList(); renderRun(); feedback(method === 'squads.cancel' ? '已请求在当前步骤完成后停止；当前 CLI 可能继续运行。' : '人工验收决议已记录。') } catch { fail() } finally { acting = false; controls() }
  }
  $('collab-stop').onclick = () => { if (run?.status === 'running') void act('squads.cancel',{}) }
  const review = decision => {
    if (run?.status !== 'review') return
    const note = $('collab-review-note').value
    if ((decision === 'reject' && !note.trim()) || bytes(note) > 4096) { feedback('拒绝时填写原因；验收备注最多 4096 字节。',true); $('collab-review-note').focus(); return }
    void act('squads.review',{decision,note})
  }
  $('collab-review-note').maxLength = 4096
  $('collab-review').onsubmit = event => { event.preventDefault(); review('accept') }
  $('collab-reject').onclick = () => review('reject')
  document.addEventListener('visibilitychange', () => { if (ready()) void refresh(); else { clearTimeout(timer); timer = null } })
  controls()
  return {
    load, refresh,
    setVisible(value) { visible = Boolean(value); if (ready()) void load(); else { clearTimeout(timer); timer = null } },
    connectionChanged(value) { connected = Boolean(value); if (!connected) { epoch++; detailEpoch++; clearTimeout(timer); timer = null; feedback('连接已断开。草稿保留在当前页面；恢复连接后刷新运行状态。') }; controls(); if (ready()) void load() },
  }
}
