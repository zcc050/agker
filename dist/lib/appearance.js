const CACHE_KEY = 'agker.appearance'
const DEFAULTS = Object.freeze({
  palette: 'terracotta', mode: 'system', density: 'comfortable', fontScale: 1,
  contrast: 'standard', motion: 'system', messageWidth: 'comfortable', rounding: 'subtle',
})
const PALETTES = [
  ['terracotta', '赤陶'], ['indigo', '靛蓝'], ['nord', '极夜'],
  ['paper', '纸笺'], ['catppuccin', '柔紫'],
]
const FIELDS = {
  palette: ['配色', PALETTES],
  mode: ['明暗模式', [['system', '跟随系统'], ['light', '浅色'], ['dark', '深色']]],
  density: ['界面密度', [['comfortable', '舒适'], ['compact', '紧凑']]],
  fontScale: ['字号', [[.9, '小（90%）'], [1, '标准（100%）'], [1.1, '大（110%）'], [1.2, '较大（120%）'], [1.3, '最大（130%）']]],
  contrast: ['对比度', [['standard', '标准'], ['high', '高对比']]],
  motion: ['动态效果', [['system', '跟随系统'], ['reduced', '减少动态效果']]],
  messageWidth: ['消息宽度', [['comfortable', '舒适'], ['wide', '宽屏']], '同时调整对话阅读区和输入框'],
  rounding: ['界面圆角', [['subtle', '简洁'], ['rounded', '柔和']]],
}
const PRESETS = [
  ['均衡', DEFAULTS],
  ['专注', {...DEFAULTS, palette: 'indigo', density: 'compact', contrast: 'high', motion: 'reduced'}],
  ['阅读', {...DEFAULTS, palette: 'paper', fontScale: 1.1, motion: 'reduced', rounding: 'rounded'}],
]
function normalize(value) {
  const settings = {...DEFAULTS}
  if (!value || typeof value !== 'object' || Array.isArray(value)) return settings
  // Only the fixed options and a bounded numeric font scale can reach the DOM.
  for (const [key, [, options]] of Object.entries(FIELDS)) {
    if (options.some(([option]) => option === value[key])) settings[key] = value[key]
  }
  if (Number.isFinite(value.fontScale) && value.fontScale >= .85 && value.fontScale <= 1.3) settings.fontScale = value.fontScale
  return settings
}
function settingRow(key) {
  const [label, options, hint] = FIELDS[key]
  return `<label class="setting-row"><span>${label}${hint ? `<small>${hint}</small>` : ''}</span>
    <select id="setting-${key}">${options.map(([value, text]) => `<option value="${value}">${text}</option>`).join('')}</select></label>`
}
function readSettings(result) {
  if (!result?.settings || typeof result.settings !== 'object' || Array.isArray(result.settings)) throw new Error('服务未返回有效设置')
  return normalize(result.settings)
}
export function createAppearance(root, rpc, notify) {
  let settings, confirmed = {...DEFAULTS}, revision = 0, loadRevision = 0, queue = Promise.resolve()
  root.innerHTML = `<div class="page-heading"><h2>设置</h2></div>
    <div class="settings-body"><section aria-labelledby="appearance-heading">
      <div class="appearance-heading"><h3 id="appearance-heading">外观</h3><button id="settings-reset" type="button">恢复默认</button></div>
      <div class="appearance-presets" role="group" aria-label="外观预设"><span aria-hidden="true">预设</span>${PRESETS.map(([label]) => `<button type="button" aria-pressed="false">${label}</button>`).join('')}</div>
      <div class="appearance-status">
        <p id="settings-feedback" role="status" aria-live="polite" aria-atomic="true" tabindex="-1"></p>
        <button id="settings-retry" type="button" hidden>重新读取设置</button>
      </div>
      ${settingRow('palette')}
      <div class="palette-previews" role="group" aria-label="配色预览">${PALETTES.map(([value, label]) => `
        <button type="button" class="palette-preview" aria-label="选择${label}配色" aria-pressed="false">
          <span class="palette-sample" data-palette="${value}" aria-hidden="true"><i class="palette-sample-rail"></i><span class="palette-sample-page"><i></i><i></i><b></b></span></span>
          <span class="palette-preview-label">${label}<span class="palette-check" aria-hidden="true">✓</span></span>
        </button>`).join('')}</div>
      ${Object.keys(FIELDS).filter(key => key !== 'palette').map(settingRow).join('')}
    </section><section aria-labelledby="about-heading"><h3 id="about-heading">关于 Agker</h3>
      <dl class="about-list"><div><dt>产品</dt><dd>Agker · Agent 工作台</dd></div>
      <div><dt>前端修订</dt><dd>2026.12.12 / ui1</dd></div>
      <div><dt>网关版本</dt><dd id="about-version">当前服务未提供版本字段</dd></div>
      <div><dt>数据目录</dt><dd>由服务端 AGKER_HOME 决定；当前接口未公开绝对路径</dd></div></dl>
    </section></div>`
  const feedback = root.querySelector('#settings-feedback')
  const retry = root.querySelector('#settings-retry')
  const controls = Object.entries(FIELDS).map(([key]) => [key, root.querySelector(`#setting-${key}`)])
  const paletteButtons = [...root.querySelectorAll('.palette-preview')]
  const presetButtons = [...root.querySelectorAll('.appearance-presets button')]
  function status(message, state) {
    feedback.textContent = message
    feedback.dataset.state = state
    if (state === 'error') feedback.dataset.error = 'true'
    else delete feedback.dataset.error
    if (state !== 'error' && document.activeElement === retry) feedback.focus()
    retry.hidden = state !== 'error'
  }
  function apply(next) {
    settings = next
    const html = document.documentElement
    html.style.setProperty('--font-scale', String(next.fontScale))
    for (const [key, select] of controls) {
      const value = String(next[key])
      if (key === 'fontScale') select.querySelector('[data-custom]')?.remove()
      if (key !== 'fontScale') html.dataset[key] = value
      else if (![...select.options].some(option => option.value === value)) {
        const option = new Option(`自定义（${Math.round(next.fontScale * 100)}%）`, value)
        option.dataset.custom = 'true'
        select.add(option)
      }
      select.value = value
    }
    paletteButtons.forEach((button, index) => button.setAttribute('aria-pressed', String(PALETTES[index][0] === next.palette)))
    presetButtons.forEach((button, index) => button.setAttribute('aria-pressed', String(controls.every(([key]) => PRESETS[index][1][key] === next[key]))))
  }
  function confirm(next) {
    confirmed = next
    try { localStorage.setItem(CACHE_KEY, JSON.stringify(next)) } catch {}
  }
  try { confirmed = normalize(JSON.parse(localStorage.getItem(CACHE_KEY) || 'null')) } catch {}
  apply(confirmed)

  async function load() {
    const expected = revision
    const request = ++loadRevision
    const current = () => revision === expected && request === loadRevision
    await queue
    if (!current()) return
    status('正在读取设置…', 'pending')
    try {
      const next = readSettings(await rpc('settings.get', {}))
      if (!current()) return
      confirm(next)
      apply(next)
      status('外观设置已与服务同步', 'saved')
    } catch (error) {
      if (current()) status(`设置读取失败：${error.message}；当前仅显示本机缓存`, 'error')
    }
  }
  function save(patch) {
    const version = ++revision
    apply({...settings, ...patch})
    status('正在保存…', 'pending')
    // Serialize writes so a slow earlier request cannot replace a later server value.
    queue = queue.then(async () => {
      try {
        confirm(readSettings(await rpc('settings.set', {settings: patch})))
        if (version !== revision) return
        apply(confirmed)
        status('已保存到此设备', 'saved')
      } catch (error) {
        if (version === revision) {
          apply(confirmed)
          status(`保存失败：${error.message}；已恢复上次设置`, 'error')
        }
        notify?.(`外观保存失败：${error.message}`)
      }
    })
  }
  retry.addEventListener('click', load)
  for (const [key, select] of controls) select.addEventListener('change', () => {
    const value = key === 'fontScale' ? Number(select.value) : select.value
    save({[key]: normalize({[key]: value})[key]})
  })
  paletteButtons.forEach((button, index) => button.addEventListener('click', () => save({palette: PALETTES[index][0]})))
  presetButtons.forEach((button, index) => button.addEventListener('click', () => save({...PRESETS[index][1]})))
  root.querySelector('#settings-reset').addEventListener('click', () => save({...DEFAULTS}))
  return {load}
}
