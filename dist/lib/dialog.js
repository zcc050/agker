// Keep Tab within actual controls, including Chromium's end-of-document focus step.
export function trapFocus(dialog) {
  dialog.addEventListener('keydown', event => {
    if (event.key !== 'Tab') return
    const controls = [...dialog.querySelectorAll('button,input,select,textarea,a[href],[tabindex]')].filter(n => !n.disabled && n.tabIndex >= 0 && n.getClientRects().length)
    const first = controls[0], last = controls.at(-1)
    if (!first) { event.preventDefault(); return }
    if (event.shiftKey && (document.activeElement === first || !dialog.contains(document.activeElement))) { event.preventDefault(); last.focus() }
    else if (!event.shiftKey && (document.activeElement === last || !dialog.contains(document.activeElement))) { event.preventDefault(); first.focus() }
  })
}
export function ask({title, message, value, confirm = '保存', danger = false}) {
  const before = document.activeElement
  const dialog = document.createElement('dialog')
  dialog.className = 'decision-dialog'
  trapFocus(dialog)
  dialog.setAttribute('aria-labelledby', 'decision-title')
  const form = document.createElement('form')
  const heading = document.createElement('h2')
  heading.id = 'decision-title'; heading.textContent = title
  const description = document.createElement('p'); description.textContent = message
  form.append(heading, description)
  let input
  if (value !== undefined) {
    const label = document.createElement('label'); label.textContent = '会话标题'
    input = document.createElement('input'); input.value = value; input.required = true; input.maxLength = 200; input.autofocus = true
    label.append(input); form.append(label)
  }
  const error = document.createElement('p'); error.setAttribute('role', 'status'); error.className = 'run-error'
  const actions = document.createElement('div'); actions.className = 'dialog-actions'
  const cancel = document.createElement('button'); cancel.type = 'button'; cancel.textContent = '取消'
  const ok = document.createElement('button'); ok.type = 'submit'; ok.textContent = confirm; ok.className = danger ? 'danger-button' : 'primary'
  if (!input) cancel.autofocus = true
  actions.append(cancel, ok); form.append(error, actions); dialog.append(form); document.body.append(dialog)
  return new Promise(resolve => {
    let result = null
    cancel.addEventListener('click', () => dialog.close())
    form.addEventListener('submit', event => {
      event.preventDefault()
      if (input && !input.value.trim()) { error.textContent = '标题不能为空'; input.focus(); return }
      result = input ? input.value.trim() : true; dialog.close()
    })
    dialog.addEventListener('close', () => { dialog.remove(); before?.focus({preventScroll: true}); resolve(result) }, {once: true})
    dialog.showModal(); if (input) { input.focus(); input.select() }
  })
}
