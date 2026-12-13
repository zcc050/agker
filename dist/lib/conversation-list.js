import { ask } from './dialog.js?v=20261212ui1'
const node = (tag, text, cls) => { const n = document.createElement(tag); if (text !== undefined) n.textContent = text; if (cls) n.className = cls; return n }
const readAt = id => { try { return Number(localStorage.getItem(`agker.read.${id}`) || 0) } catch { return 0 } }
const dateValue = value => typeof value === 'number' && value < 1e12 ? value * 1000 : value
const TASK_STATES = {pending:'待规划',awaiting_approval:'待批准',ready:'可执行',running:'执行中',review:'待验收',done:'已验收',failed:'失败',rejected:'未批准',cancelled:'已取消'}
function relative(value) {
  if (!value) return ''
  const minutes = Math.max(0, Math.floor((Date.now() - new Date(dateValue(value))) / 60000))
  if (minutes < 1) return '刚刚'
  if (minutes < 60) return `${minutes} 分钟前`
  if (minutes < 1440) return `${Math.floor(minutes / 60)} 小时前`
  if (minutes < 10080) return `${Math.floor(minutes / 1440)} 天前`
  return new Date(dateValue(value)).toLocaleDateString()
}
export function createConversationList({root, search, rpc, currentId, open, openTask, changed, removed, notify}) {
  let items = [], allItems = [], tasks = [], links = [], relationError = '', archived = false, query = '', epoch = 0, timer, status = new Map(), projects = new Map(), grouping = 'task', menu = null
  const tabs = document.getElementById('conversation-filter')
  function closeMenu() { menu?.remove(); menu = null }
  document.addEventListener('click', event => { if (menu && !menu.contains(event.target)) closeMenu() })
  document.addEventListener('keydown', event => { if (event.key === 'Escape' && menu) { const trigger = menu.trigger; closeMenu(); trigger?.focus() } })
  window.addEventListener('resize', closeMenu)
  async function mutate(action, c) {
    closeMenu()
    try {
      if (action === 'rename') {
        const title = await ask({title: '重命名会话', message: '修改标题不会改变会话内容。', value: c.title})
        if (title === null) return
        const result = await rpc('conversations.rename', {id: c.id, title}); changed(result.conversation)
      } else if (action === 'archive') {
        const result = await rpc('conversations.archive', {id: c.id, archived: !c.archived}); changed(result.conversation)
      } else {
        if (!await ask({title: '删除这段会话？', message: `“${c.title}”的消息与运行记录将永久删除，无法恢复。运行中的会话不能删除。`, confirm: '永久删除', danger: true})) return
        await rpc('conversations.delete', {id: c.id, confirm: true}); removed(c.id)
      }
      await refresh()
      notify(action === 'delete' ? '会话已删除' : action === 'rename' ? '标题已保存' : c.archived ? '会话已恢复' : '会话已归档', false)
    } catch (error) { notify(error.message) }
  }
  function showMenu(trigger, c) {
    closeMenu(); menu = node('div', undefined, 'conversation-menu'); menu.trigger = trigger; menu.setAttribute('role', 'menu'); menu.setAttribute('aria-label', `${c.title}的操作`)
    for (const [action, text] of [['rename','重命名'], ['archive', c.archived ? '恢复会话' : '归档'], ['delete','删除…']]) {
      const button = node('button', text); button.type = 'button'; button.setAttribute('role', 'menuitem')
      if (action === 'delete') button.className = 'danger-text'
      button.addEventListener('click', () => { trigger.focus(); void mutate(action, c) }); menu.append(button)
    }
    menu.addEventListener('keydown', event => {
      const buttons = [...menu.querySelectorAll('button')], index = buttons.indexOf(document.activeElement)
      if (['ArrowDown','ArrowUp','Home','End'].includes(event.key)) { event.preventDefault(); const next = event.key === 'Home' ? 0 : event.key === 'End' ? buttons.length - 1 : (index + (event.key === 'ArrowDown' ? 1 : -1) + buttons.length) % buttons.length; buttons[next].focus() }
      if (event.key === 'Tab') closeMenu()
    })
    document.body.append(menu)
    const rect = trigger.getBoundingClientRect(); menu.style.left = `${Math.max(8, Math.min(rect.right - 160, innerWidth - 176))}px`; menu.style.top = `${Math.max(8,Math.min(rect.bottom + 4, innerHeight - 144))}px`
    menu.querySelector('button').focus()
  }
  function conversationRow(c, associations = []) {
    const li = node('li', undefined, 'conversation-row'); li.dataset.id = c.id
    const button = node('button', undefined, 'conversation-item'); button.type = 'button'; button.title = c.title
    button.setAttribute('aria-label', c.title); if (c.id === currentId()) button.setAttribute('aria-current', 'true')
    const heading = node('span', c.title, 'conversation-title'), detail = node('span', undefined, 'conversation-meta')
    const live = status.get(c.id) || c.status
    const unread = c.id !== currentId() && c.updated_at && readAt(c.id) < new Date(dateValue(c.updated_at)).getTime()
    const label = ({running:'运行中',awaiting_approval:'等待审批',failed:'失败',error:'失败',interrupted:'已中断'})[live] || (unread ? '未读' : c.agent || 'Agent')
    const state = node('span', label, 'conversation-status'); state.dataset.state = live || (unread ? 'unread' : '')
    detail.append(state, node('time', relative(c.updated_at || c.created_at)))
    button.append(heading, detail)
    if (associations.length) {
      const executions = associations.filter(link => link.kind === 'execution')
      const roles = [executions.length ? `${executions.length} 次执行` : '', associations.some(link => link.kind === 'discussion') ? '任务讨论' : ''].filter(Boolean)
      button.append(node('span', roles.join(' / '), 'conversation-meta'))
      li.dataset.runIds = executions.map(link => link.runId).filter(Boolean).join(' ')
    }
    if (c.snippet) button.append(node('span', c.snippet, 'conversation-snippet'))
    button.addEventListener('click', () => { try { localStorage.setItem(`agker.read.${c.id}`, String(Date.now())) } catch {} open(c.id,c.title,c.agent); draw() })
    const more = node('button', '⋯', 'conversation-more'); more.type = 'button'; more.setAttribute('aria-label', `${c.title}的操作`); more.setAttribute('aria-haspopup','menu')
    more.addEventListener('click', event => { event.stopPropagation(); showMenu(more,c) })
    li.addEventListener('contextmenu', event => { event.preventDefault(); showMenu(more,c) }); li.append(button,more)
    return li
  }
  function draw() {
    // Neither background metadata nor text deltas may detach an open action menu.
    if (menu) return
    const active = document.activeElement, scroll = root.scrollTop
    const oldRow = active?.closest('.conversation-row'), oldGroup = active?.closest('.conversation-group')
    const focusId = oldRow?.dataset.id, taskId = oldGroup?.dataset.taskId, control = active?.classList.contains('conversation-more') ? 'conversation-more' : 'conversation-item'
    const taskFocused = active?.dataset.action === 'open-task'
    root.replaceChildren(); root.removeAttribute('aria-busy')
    const matchingTasks = query ? tasks.filter(task => task.title.toLocaleLowerCase().includes(query.toLocaleLowerCase())) : []
    const matchingIds = new Set(matchingTasks.map(task => task.id))
    const taskMatches = new Set(links.filter(link => matchingIds.has(link.taskId)).map(link => link.conversationId))
    const resultItems = new Map(items.map(c => [c.id,c]))
    const list = (query ? allItems.filter(c => resultItems.has(c.id) || taskMatches.has(c.id)).map(c => resultItems.get(c.id) || c) : items).filter(c => Boolean(c.archived) === archived)
    if (query) { const summary=node('li', '搜索结果', 'conversation-empty');summary.title='匹配会话标题、消息及任务标题；会话正文搜索最多返回 50 条';root.append(summary) }
    if (relationError) { const row = node('li', `任务关联读取失败：${relationError}`, 'conversation-empty'); const retry = node('button','重试关联'); retry.type='button';retry.onclick=()=>void refresh(); row.append(retry);root.append(row) }
    const groups = new Map()
    const groupFor = (key, name, task) => { if (!groups.has(key)) groups.set(key,{name,task,rows:[]}); return groups.get(key) }
    if (grouping === 'task') {
      const byId = new Map(tasks.map(task => [task.id,task])), assigned = new Set(), byTask = new Map(), byConversation = new Map()
      for(const link of links){if(!byTask.has(link.taskId))byTask.set(link.taskId,[]);byTask.get(link.taskId).push(link);if(!byConversation.has(link.conversationId))byConversation.set(link.conversationId,[]);byConversation.get(link.conversationId).push(link)}
      // Task identity and audit links are authoritative; titles/projects never imply ownership.
      for (const task of tasks) {
        const taskLinks = byTask.get(task.id) || [], conversationIds = new Set(taskLinks.map(link=>link.conversationId))
        const conversations = list.filter(c => conversationIds.has(c.id))
        const missing = !archived && !query ? taskLinks.filter(link => !link.conversationExists) : []
        if (!conversations.length && !missing.length && (archived || query && !matchingIds.has(task.id))) continue
        const group = groupFor(`task:${task.id}`, `任务：${task.title}`, task)
        for (const c of conversations) { assigned.add(c.id); group.rows.push({c,links:taskLinks.filter(link=>link.conversationId===c.id)}) }
        for (const link of missing) group.rows.push({missing:link})
      }
      // Retain explicit links even when the task summary is temporarily unavailable.
      for (const c of list) {
        const orphanLinks = (byConversation.get(c.id) || []).filter(link => !byId.has(link.taskId))
        for (const link of orphanLinks) { const group=groupFor(`task:${link.taskId}`,`任务：${link.taskId}`,{id:link.taskId}); if(!group.rows.some(row=>row.c?.id===c.id))group.rows.push({c,links:orphanLinks.filter(item=>item.taskId===link.taskId)});assigned.add(c.id) }
      }
      for (const c of list) if (!assigned.has(c.id)) groupFor('unlinked',relationError?'未分类会话（关联待重试）':'未关联会话').rows.push({c})
    } else for (const c of list) {
      const day = new Date(dateValue(c.updated_at || c.created_at || Date.now())).toDateString()
      const name = grouping === 'project' ? projects.get(c.id) || '未绑定项目' : day === new Date().toDateString() ? '今天' : '更早'
      groupFor(name,name).rows.push({c})
    }
    for (const [key,group] of groups) {
      const section = node('li', undefined, 'conversation-group'); section.dataset.groupKey=key
      if (group.task) section.dataset.taskId=group.task.id
      const heading = node('div', undefined, 'list-group-heading')
      if (group.task && openTask) { const button=node('button',group.name);button.type='button';button.dataset.action='open-task';button.title=group.name;button.onclick=()=>openTask(group.task.id);heading.append(button) }
      else heading.append(node('span',group.name))
      heading.append(node('span',String(new Set(group.rows.filter(row=>row.c).map(row=>row.c.id)).size)))
      section.append(heading)
      if (group.task?.status) section.append(node('p',TASK_STATES[group.task.status]||group.task.status,'conversation-meta'))
      const ul = node('ul')
      for (const row of group.rows) {
        if (row.c) ul.append(conversationRow(row.c,row.links))
        else { const item=node('li',`执行 ${row.missing.runId || ''}：会话已不可用`,'conversation-empty');item.dataset.runId=row.missing.runId||'';ul.append(item) }
      }
      if (!group.rows.length) ul.append(node('li','暂无关联会话，从任务详情开始讨论。','conversation-empty'))
      section.append(ul);root.append(section)
    }
    if (!groups.size) root.append(node('li',query?'没有匹配结果，试试其他关键词。':archived?'没有已归档的会话。':'暂无会话。点击上方 + 开始。','conversation-empty'))
    root.scrollTop=scroll
    if (root.contains(active)) return
    if (focusId || taskFocused) {
      const section = [...root.querySelectorAll('.conversation-group')].find(group=>group.dataset.taskId===taskId)
      const target = taskFocused ? section?.querySelector('[data-action="open-task"]') : [...(section||root).querySelectorAll('.conversation-row')].find(row=>row.dataset.id===focusId)?.querySelector(`.${control}`)
      if(target)target.focus({preventScroll:true})
      else { search.focus({preventScroll:true}) }
    }
  }
  async function refresh() {
    const version = ++epoch, searched=query
    root.setAttribute('aria-busy','true')
    try {
      const [all, found, relation] = await Promise.all([
        rpc('conversations.list', {}),
        searched ? rpc('conversations.search', {query:searched, limit:50}) : null,
        Promise.all([rpc('tasks.list',{}),rpc('tasks.conversations',{})]).then(([tasks,page])=>({tasks,links:page.links})).catch(error=>({error:error.message})),
      ])
      if (version !== epoch) return
      allItems=all;items=found?found.results:all
      if(relation.error)relationError=relation.error
      else { tasks=relation.tasks;links=relation.links;relationError='' }
      draw()
      // Project lookup is only for the optional project view, never task ownership.
      if(grouping==='project') {
        const known=await rpc('projects.list',{})
        for(let start=0;start<all.length;start+=6){await Promise.all(all.slice(start,start+6).map(async c=>{const config=await rpc('conversations.configuration',{conversationId:c.id}).catch(()=>null);if(version===epoch)projects.set(c.id,known.find(p=>p.id===config?.projectId)?.name||'未绑定项目')}));if(version!==epoch)return}
      }
      for (let start=0;start<items.length;start+=6) {
        await Promise.all(items.slice(start,start+6).map(async c=>{const page=await rpc('conversations.run',{conversationId:c.id,limit:1}).catch(()=>null);if(version===epoch&&page?.run)status.set(c.id,page.run.status)}))
        if(version!==epoch)return
      }
      if(version===epoch)draw()
    } catch (error) {
      if (version !== epoch) return
      root.removeAttribute('aria-busy'); root.replaceChildren(node('li', `读取失败：${error.message}`, 'conversation-empty'))
      const retry = node('button','重试'); retry.addEventListener('click', refresh); const row = node('li'); row.append(retry); root.append(row)
    }
  }
  search.addEventListener('input', () => { clearTimeout(timer); query = search.value.trim(); ++epoch; timer = setTimeout(refresh,250) })
  tabs?.addEventListener('click', event => { const button = event.target.closest('[data-archive]'); if (!button) return; closeMenu();archived = button.dataset.archive === 'true'; for (const b of tabs.querySelectorAll('button')) b.setAttribute('aria-pressed',String(b===button)); void refresh() })
  document.getElementById('conversation-grouping')?.addEventListener('change', event => { closeMenu();grouping = event.target.value; void refresh() })
  return {refresh, set(list){allItems=list;if(!query)items=list;draw()}, update(note){
    const type = note.event?.type
    if(type==='started')status.set(note.conversationId,'running')
    else if(type==='completed')status.set(note.conversationId,note.event.failed||note.event.status==='failed'?'failed':'done')
    else if(type==='error')status.set(note.conversationId,'failed')
    else return
    const item=allItems.find(c=>c.id===note.conversationId)
    if(item)item.updated_at=Date.now()
    draw()
  }, clear(){++epoch;clearTimeout(timer);closeMenu()}}
}
