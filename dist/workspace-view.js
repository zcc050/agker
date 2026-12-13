import { renderMessage } from './message-view.js?v=20261212ui1'
// Explicit project roots and real backend operations; not a terminal emulator.
export function createWorkspace(root, rpc) {
  root.innerHTML = `
    <div class="page-heading"><div><span class="eyebrow">本机项目</span><h2>工作区</h2><p>文本编辑 · 只读 Git · 监听端口 · 后台命令（非交互终端）</p></div><button id="ws-refresh" type="button">刷新</button></div>
    <div class="ws-body"><p id="ws-feedback" role="status" aria-live="polite" tabindex="-1"></p>
      <div class="ws-project-bar"><label for="ws-project">当前项目</label><select id="ws-project"><option value="">选择项目</option></select><button id="ws-forget" class="ghost" type="button">移除登记</button></div>
      <details class="ws-register"><summary>登记已有项目目录</summary><p id="ws-roots">正在读取允许的目录根…</p><form id="ws-register-form"><label>项目名称<input id="ws-name" placeholder="可选" maxlength="200"></label><label>目录绝对路径<input id="ws-project-path" required aria-describedby="ws-roots ws-feedback" placeholder="必须位于允许的根目录内"></label><button type="submit">登记项目</button></form></details>
      <div class="ws-tabs" role="tablist" aria-label="工作区面板"><button type="button" role="tab" aria-selected="true" data-panel="files">文件</button><button type="button" role="tab" aria-selected="false" data-panel="git">Git（只读）</button><button type="button" role="tab" aria-selected="false" data-panel="ports">监听端口</button><button type="button" role="tab" aria-selected="false" data-panel="commands">后台命令</button></div>
      <section id="ws-panel-files" class="ws-panel"><div class="ws-file-toolbar"><button id="ws-parent" class="ghost" type="button">上级</button><code id="ws-dir">/</code><button id="ws-new-file" class="ghost" type="button">新建文件</button><button id="ws-new-dir" class="ghost" type="button">新建目录</button></div><div class="ws-file-layout"><div id="ws-files" class="ws-file-list" role="region" aria-label="当前目录文件" tabindex="0"></div><div class="ws-editor"><div class="ws-editor-heading"><code id="ws-file-label">选择文本文件</code><button id="ws-preview-toggle" type="button" aria-controls="ws-preview" aria-expanded="false" hidden>预览</button><button id="ws-save" disabled type="button">保存</button></div><textarea id="ws-editor" spellcheck="false" aria-label="文件内容编辑器" aria-describedby="ws-file-label ws-revision ws-feedback" disabled placeholder="选择文件后读取其真实内容；支持 UTF-8 文本，最大 2 MiB。"></textarea><div id="ws-preview" class="markdown-body" role="region" aria-label="Markdown 文件预览" tabindex="0" hidden></div><span id="ws-revision" class="field-caption">保存携带读取时的 revision，冲突不会覆盖。</span></div></div></section>
      <section id="ws-panel-git" class="ws-panel" hidden><div class="ws-actions"><button type="button" data-git="status">状态</button><button type="button" data-git="diff">未暂存差异</button><button type="button" data-git="log">最近 50 条提交</button></div><p class="field-caption">只读：不提供 stage、提交、推送、reset 或 worktree。</p><pre id="ws-git-output" role="region" aria-label="Git 输出" tabindex="0">选择项目后读取真实 Git 信息。</pre></section>
      <section id="ws-panel-ports" class="ws-panel" hidden><p class="field-caption">本网络命名空间的 TCP 监听端口；未知 PID 归属，不代表当前会话专属端口。不提供停止进程操作。</p><button id="ws-ports-refresh" type="button">刷新端口</button><pre id="ws-ports-output" role="region" aria-label="监听端口输出" tabindex="0">尚未读取</pre></section>
      <section id="ws-panel-commands" class="ws-panel" hidden><p id="ws-command-warning" class="ws-warning">正在读取命令权限…</p><form id="ws-command-form" aria-describedby="ws-command-warning"><label>程序<input id="ws-program" required placeholder="例如 /usr/bin/git"></label><label>argv 参数（JSON 字符串数组，不拼 shell）<textarea id="ws-args" rows="2" aria-describedby="ws-feedback">["status", "--short"]</textarea></label><label>项目内相对目录<input id="ws-command-dir" value="."></label><label>超时秒数（1–600）<input id="ws-timeout" type="number" min="1" max="600" value="60" required></label><button id="ws-start" type="submit" disabled>确认后启动</button></form><button id="ws-jobs-refresh" type="button">刷新执行记录</button><div id="ws-jobs" role="region" aria-label="后台命令记录" tabindex="0"></div><pre id="ws-command-output" role="region" aria-label="命令输出" tabindex="0">命令输出将显示在此处。记录只存在于服务内存，重启后不保留。</pre></section>
    </div>`
  const $ = id => root.querySelector(`#${id}`)
  let project = '', dir = '.', file = null, dirty = false, commandsEnabled = false, epoch = 0, readEpoch = 0, listEpoch = 0
  let saveBusy = false, commandBusy = false, mutationBusy = false, refreshPromise = null, capabilitiesReady = false
  const activeActions = new Set()
  function preview(show) {
    $('ws-preview').hidden = !show; $('ws-editor').hidden = show
    $('ws-preview-toggle').textContent = show ? '源码' : '预览'
    $('ws-preview-toggle').setAttribute('aria-expanded', String(show))
    if (show) renderMessage($('ws-preview'), $('ws-editor').value, true)
  }
  $('ws-preview-toggle').onclick = () => preview($('ws-preview').hidden)
  function status(text, bad = false) {
    const node = $('ws-feedback')
    node.setAttribute('role', bad ? 'alert' : 'status'); node.setAttribute('aria-live', bad ? 'assertive' : 'polite')
    node.textContent = text; node.dataset.error = String(bad)
  }
  function syncControls() {
    const locked = saveBusy || mutationBusy
    for (const id of ['ws-project','ws-forget','ws-parent','ws-new-file','ws-new-dir']) {
      $(id).disabled = locked || activeActions.has($(id)) || (id !== 'ws-project' && !project) || (id === 'ws-parent' && dir === '.')
    }
    $('ws-save').disabled = !file || !dirty || saveBusy || activeActions.has($('ws-save'))
    $('ws-start').disabled = !commandsEnabled || !project || commandBusy || activeActions.has($('ws-start'))
    for (const control of $('ws-register-form').elements) control.disabled = !capabilitiesReady || mutationBusy
    for (const button of $('ws-files').querySelectorAll('button')) button.disabled = locked || button.dataset.symlink === 'true' || activeActions.has(button)
  }
  function discard() { return !dirty || window.confirm('文件有未保存修改，放弃这些修改？') }
  function clearFile() {
    preview(false); $('ws-preview-toggle').hidden = true; file = null; dirty = false
    $('ws-editor').value = ''; $('ws-editor').disabled = true
    $('ws-file-label').textContent = '选择文本文件'; $('ws-revision').textContent = '保存携带读取时的 revision，冲突不会覆盖。'
    $('ws-editor').removeAttribute('aria-invalid'); syncControls()
  }
  async function action(fn, trigger) {
    if (trigger && activeActions.has(trigger)) return
    const wasDisabled = trigger?.disabled
    if (trigger) { activeActions.add(trigger); trigger.disabled = true; trigger.setAttribute('aria-busy', 'true') }
    try { await fn() }
    catch (error) { status(`操作失败：${error.message}`, true) }
    finally {
      if (trigger) { activeActions.delete(trigger); trigger.removeAttribute('aria-busy'); if (trigger.isConnected) trigger.disabled = wasDisabled }
      if (trigger && wasDisabled === false && trigger.isConnected && !document.activeElement?.isConnected) trigger.focus()
      syncControls()
    }
  }
  function requireProject() { if (!project) throw new Error('请先登记并选择项目') }
  function entryButton(text, fn, disabled = false) {
    const b = document.createElement('button'); b.type = 'button'; b.textContent = text; b.disabled = disabled
    b.onclick = () => action(fn, b); return b
  }
  async function listFiles(focusList = false) {
    const expected = epoch, currentDir = dir, request = ++listEpoch
    const list = $('ws-files'), focusedPath = list.contains(document.activeElement) ? document.activeElement.dataset.path : null
    if (!project) { list.textContent = '尚未选择项目'; $('ws-dir').textContent = '/'; syncControls(); return }
    list.setAttribute('aria-busy', 'true'); status('正在读取目录…')
    try {
      const rows = await rpc('files.list', {projectId: project, path: currentDir})
      if (expected !== epoch || currentDir !== dir || request !== listEpoch) return
      $('ws-dir').textContent = currentDir === '.' ? '/' : currentDir
      list.replaceChildren()
      if (!rows.length) list.textContent = '空目录'
      for (const row of rows) {
        const isDir = row.kind === 'directory'
        const button = entryButton(`${isDir ? '▸' : '·'} ${row.name}${row.kind === 'symlink' ? '（符号链接）' : ''}`, async () => {
          if (saveBusy || mutationBusy || !discard()) return
          if (isDir) {
            dir = row.path; readEpoch++; clearFile(); await listFiles(true); return
          }
          const version = ++readEpoch, projectId = project
          clearFile(); $('ws-editor').setAttribute('aria-busy', 'true'); status(`正在读取 ${row.path}…`)
          try {
            const contents = await rpc('files.read', {projectId, path: row.path})
            if (expected !== epoch || version !== readEpoch) return
            file = contents; dirty = false
            $('ws-editor').value = contents.text; $('ws-editor').disabled = false
            $('ws-file-label').textContent = contents.path; $('ws-revision').textContent = `revision ${contents.revision.slice(0, 16)}…`
            const markdown = /\.(md|markdown)$/i.test(contents.path)
            $('ws-preview-toggle').hidden = !markdown; preview(markdown); syncControls(); status(`已读取 ${contents.path}`)
          } finally { if (version === readEpoch) $('ws-editor').removeAttribute('aria-busy') }
        }, row.kind === 'symlink')
        button.dataset.path = row.path; button.dataset.symlink = String(row.kind === 'symlink')
        list.append(button)
      }
      syncControls(); status(`已读取目录 ${currentDir === '.' ? '/' : currentDir}`)
      if (focusList || focusedPath) {
        const target = [...list.querySelectorAll('button')].find(button => button.dataset.path === focusedPath && !button.disabled)
        ;(target || list).focus()
      }
    } finally { if (request === listEpoch) list.removeAttribute('aria-busy') }
  }
  async function refresh() {
    if (refreshPromise) return refreshPromise
    refreshPromise = action(async () => {
      status('正在读取工作区…')
      let caps, projects
      try { [caps, projects] = await Promise.all([rpc('workspace.capabilities', {}), rpc('projects.list', {})]) }
      catch (error) {
        commandsEnabled = false; capabilitiesReady = false
        $('ws-command-warning').textContent = '无法核实命令权限，启动已禁用。请重试刷新。'
        $('ws-roots').textContent = '无法读取允许的目录根，请重试刷新。'; throw error
      }
      capabilitiesReady = true; commandsEnabled = caps.commandsEnabled === true
      $('ws-roots').textContent = `允许的目录根：${caps.roots.map(root => root.path).join('、')}。登记不会扩大权限范围；移除登记不会删除文件。`
      $('ws-command-warning').textContent = commandsEnabled ? '命令以应用 OS 用户执行，不是沙箱，可读写项目外文件。stdin 关闭，不支持输入/resize。每个输出流最多 256 KiB。' : '命令已被服务端禁用。需要管理员设置 AGKER_ALLOW_COMMANDS=1；本页不能自行启用。此处不是 PTY 终端。'
      const selector = $('ws-project'); selector.replaceChildren(new Option('选择项目', ''))
      for (const p of projects) selector.add(new Option(`${p.name} · ${p.path}`, p.id))
      if (!projects.some(p => p.id === project)) { project = projects[0]?.id || ''; dir = '.'; epoch++; readEpoch++; clearFile() }
      selector.value = project; syncControls(); await listFiles(); status(`${projects.length} 个已登记项目`)
    }, $('ws-refresh')).finally(() => { refreshPromise = null })
    return refreshPromise
  }
  $('ws-refresh').onclick = refresh
  $('ws-project').onchange = () => action(async () => {
    if (saveBusy || mutationBusy || !discard()) { $('ws-project').value = project; return }
    project = $('ws-project').value; dir = '.'; epoch++; readEpoch++; clearFile()
    $('ws-git-output').textContent = '项目已切换，点击操作读取。'; await listFiles()
  })
  $('ws-register-form').onsubmit = event => { event.preventDefault(); void action(async () => {
    if (!capabilitiesReady || mutationBusy) return
    const path = $('ws-project-path').value.trim()
    if (!window.confirm(`登记项目目录 ${path}？这会允许本工作台在授权根内读取和编辑该目录。`)) return
    mutationBusy = true; syncControls()
    try {
      const p = await rpc('projects.add', {path, name: $('ws-name').value.trim() || undefined, confirm: true})
      if (discard()) { project = p.id; dir = '.'; epoch++; readEpoch++; clearFile() }
      await refresh()
    } catch (error) { $('ws-project-path').setAttribute('aria-invalid', 'true'); throw error }
    finally { mutationBusy = false; syncControls() }
  }, $('ws-register-form').querySelector('button')) }
  $('ws-project-path').oninput = () => $('ws-project-path').removeAttribute('aria-invalid')
  $('ws-forget').onclick = () => action(async () => {
    requireProject()
    if (mutationBusy || saveBusy || !discard() || !window.confirm('移除此项目的登记？磁盘文件不会删除。')) return
    mutationBusy = true; syncControls()
    try { await rpc('projects.forget', {id: project, confirm: true}); project = ''; epoch++; readEpoch++; clearFile(); await refresh(); $('ws-project').focus() }
    finally { mutationBusy = false; syncControls() }
  }, $('ws-forget'))
  $('ws-parent').onclick = () => action(async () => {
    requireProject(); if (saveBusy || mutationBusy || !discard()) return
    dir = dir.includes('/') ? dir.slice(0, dir.lastIndexOf('/')) : '.'; readEpoch++; clearFile(); await listFiles(true)
  }, $('ws-parent'))
  $('ws-editor').oninput = () => { dirty = !!file && $('ws-editor').value !== file.text; $('ws-editor').removeAttribute('aria-invalid'); syncControls() }
  $('ws-save').onclick = () => action(async () => {
    requireProject(); if (!file || saveBusy || !dirty) return
    const saved = file, projectId = project, expected = epoch, text = $('ws-editor').value
    if (!window.confirm(`保存 ${saved.path}？将替换磁盘上的文本内容，revision 不匹配会拒绝。`)) return
    saveBusy = true; syncControls(); status(`正在保存 ${saved.path}…`); $('ws-editor').setAttribute('aria-busy', 'true')
    try {
      const next = await rpc('files.write', {projectId, path: saved.path, text, revision: saved.revision, confirm: true})
      if (expected === epoch && file === saved) { file = next; dirty = $('ws-editor').value !== next.text; $('ws-revision').textContent = `revision ${next.revision.slice(0, 16)}…`; status(`已保存 ${next.path}`) }
    } catch (error) { $('ws-editor').setAttribute('aria-invalid', 'true'); $('ws-editor').focus(); throw error }
    finally { saveBusy = false; $('ws-editor').removeAttribute('aria-busy'); syncControls() }
  }, $('ws-save'))
  for (const [id, method] of [['ws-new-file','files.create'],['ws-new-dir','files.mkdir']]) $(id).onclick = () => action(async () => {
    requireProject(); if (saveBusy || mutationBusy) return
    const name = window.prompt(method === 'files.create' ? '新文件名（创建空文本，不覆盖已有文件）' : '新目录名（不递归，不覆盖已有目录）')
    if (!name) return
    if (name === '.' || name === '..' || /[\\/]/.test(name)) throw new Error('请输入当前目录下的单个名称')
    const path = dir === '.' ? name : `${dir}/${name}`
    if (!window.confirm(`创建 ${path}？`)) return
    mutationBusy = true; syncControls()
    try { await rpc(method, {projectId: project, path, text: '', confirm: true}); await listFiles(); status(`已创建 ${path}`) }
    finally { mutationBusy = false; syncControls() }
  }, $(id))
  const tabs = [...root.querySelectorAll('[data-panel]')]
  function activateTab(button) {
    for (const other of tabs) {
      const active = other === button; other.setAttribute('aria-selected', String(active)); other.tabIndex = active ? 0 : -1
      $(`ws-panel-${other.dataset.panel}`).hidden = !active
    }
    if (button.dataset.panel === 'ports') void ports()
    if (button.dataset.panel === 'commands') void jobs()
  }
  for (const [index, button] of tabs.entries()) {
    const panel = $(`ws-panel-${button.dataset.panel}`)
    button.id = `ws-tab-${button.dataset.panel}`; button.tabIndex = index === 0 ? 0 : -1
    button.setAttribute('aria-controls', panel.id); panel.setAttribute('role', 'tabpanel'); panel.setAttribute('aria-labelledby', button.id)
    button.onclick = () => activateTab(button)
    button.onkeydown = event => {
      const next = event.key === 'ArrowRight' ? (index + 1) % tabs.length : event.key === 'ArrowLeft' ? (index + tabs.length - 1) % tabs.length : event.key === 'Home' ? 0 : event.key === 'End' ? tabs.length - 1 : null
      if (next === null) return
      event.preventDefault(); tabs[next].focus(); activateTab(tabs[next])
    }
  }
  let gitRequest = 0
  for (const b of root.querySelectorAll('[data-git]')) b.onclick = () => action(async () => {
    requireProject(); const expected = epoch, request = ++gitRequest
    const result = await rpc(`git.${b.dataset.git}`, {projectId: project})
    if (expected === epoch && request === gitRequest) { $('ws-git-output').textContent = result.text || '无输出'; status('Git 只读信息已更新') }
  }, b)
  async function ports() { await action(async () => {
    status('正在读取监听端口…')
    const result = await rpc('ports.list', {})
    $('ws-ports-output').textContent = result.ports.length ? result.ports.map(p => `${p.protocol}\t${p.address}:${p.port}\tPID 未知`).join('\n') : '未发现 TCP 监听端口'
    status('监听端口已更新')
  }, $('ws-ports-refresh')) }
  $('ws-ports-refresh').onclick = ports
  async function jobs() { await action(async () => {
    const rows = await rpc('commands.list', {}), list = $('ws-jobs')
    const focused = list.contains(document.activeElement) ? {id: document.activeElement.dataset.job, action: document.activeElement.dataset.jobAction} : null
    list.replaceChildren()
    if (!rows.length) list.textContent = '当前服务进程暂无命令记录。'
    for (const row of rows) {
      const item = document.createElement('div'); item.className = 'ws-job'
      const view = entryButton(`${row.program} ${JSON.stringify(row.args)} · ${row.state}${row.exitCode === null ? '' : ` · exit ${row.exitCode}`}`, async () => {
        const snapshot = await rpc('commands.get', {id: row.id})
        $('ws-command-output').textContent = `${snapshot.state} · exit ${snapshot.exitCode ?? '—'}${snapshot.truncated ? ' · 输出已截断' : ''}\n\nstdout:\n${snapshot.stdout}\n\nstderr:\n${snapshot.stderr}`
        status('命令输出已更新')
      })
      view.dataset.job = row.id; view.dataset.jobAction = 'view'; item.append(view)
      if (row.state === 'running') {
        const cancel = entryButton('取消执行', async () => {
          if (!window.confirm('终止该命令及其进程组？')) return
          await rpc('commands.cancel', {id: row.id, confirm: true}); await jobs(); status('已请求取消，刷新执行记录获取最终状态。')
        })
        cancel.setAttribute('aria-label', `取消执行：${row.program}（${row.id}）`); cancel.dataset.job = row.id; cancel.dataset.jobAction = 'cancel'; item.append(cancel)
      }
      list.append(item)
    }
    if (focused) ([...list.querySelectorAll('button')].find(b => b.dataset.job === focused.id && b.dataset.jobAction === focused.action) || list).focus()
  }, $('ws-jobs-refresh')) }
  $('ws-jobs-refresh').onclick = jobs
  $('ws-args').oninput = () => $('ws-args').removeAttribute('aria-invalid')
  $('ws-command-form').onsubmit = event => { event.preventDefault(); void action(async () => {
    requireProject(); if (!commandsEnabled || commandBusy) return
    let args
    try { args = JSON.parse($('ws-args').value); if (!Array.isArray(args) || args.some(a => typeof a !== 'string')) throw new Error() }
    catch { $('ws-args').setAttribute('aria-invalid', 'true'); $('ws-args').focus(); throw new Error('argv 必须是有效的 JSON 字符串数组') }
    const program = $('ws-program').value.trim()
    if (!window.confirm(`以应用用户运行 ${program} ${JSON.stringify(args)}？不是沙箱，程序可以修改项目以外的文件。`)) return
    commandBusy = true; syncControls(); status('正在启动后台命令…')
    try { const job = await rpc('commands.start', {projectId: project, path: $('ws-command-dir').value || '.', program, args, timeoutSecs: Number($('ws-timeout').value), confirm: true}); await jobs(); status(`已启动 ${job.id}；点击刷新执行记录读取状态和输出。`) }
    finally { commandBusy = false; syncControls() }
  }, $('ws-start')) }
  syncControls()
  window.addEventListener('beforeunload', event => { if (dirty) { event.preventDefault(); event.returnValue = '' } })
  return {refresh}
}
