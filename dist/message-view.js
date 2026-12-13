import { marked } from './vendor/marked.js'
import DOMPurify from './vendor/purify.js'

export async function copyText(text) {
  if (globalThis.isSecureContext && navigator.clipboard?.writeText) {
    try { await navigator.clipboard.writeText(text); return } catch {}
  }
  const selection = document.getSelection()
  const ranges = selection ? Array.from({length: selection.rangeCount}, (_, i) => selection.getRangeAt(i).cloneRange()) : []
  const active = document.activeElement
  const input = document.createElement('textarea')
  const caret = active && typeof active.selectionStart === 'number'
    ? {start: active.selectionStart, end: active.selectionEnd, direction: active.selectionDirection} : null
  input.value = text
  input.tabIndex = -1
  input.setAttribute('aria-hidden', 'true')
  input.style.cssText = 'position:fixed;left:-9999px;top:0;opacity:0'
  document.body.append(input)
  try {
    input.select()
    if (!document.execCommand('copy')) throw new Error('浏览器不允许复制，请选择文本后复制')
  } finally {
    // A denied/throwing legacy clipboard API must not strand focus in a hidden field.
    input.remove()
    if (active?.isConnected) active.focus({preventScroll: true})
    if (selection) { selection.removeAllRanges(); ranges.forEach(range => selection.addRange(range)) }
    if (caret && active?.isConnected) active.setSelectionRange(caret.start, caret.end, caret.direction)
  }
}

function copyButton(text, label = '复制') {
  const button = document.createElement('button')
  button.type = 'button'
  button.className = 'message-copy'
  button.textContent = label
  button.setAttribute('aria-live', 'polite')
  let resetTimer, copying = false
  button.onclick = async () => {
    if (copying) return
    copying = true
    clearTimeout(resetTimer)
    button.setAttribute('aria-busy', 'true')
    try { await copyText(typeof text === 'function' ? text() : text); button.textContent = '已复制' }
    catch { button.textContent = '复制失败，请手动选择' }
    finally { copying = false; button.removeAttribute('aria-busy') }
    resetTimer = setTimeout(() => { if (button.isConnected) button.textContent = label }, 2200)
  }
  return button
}

export function renderMessage(body, text, markdown = true) {
  body.dataset.raw = text
  body.classList.toggle('markdown-body', markdown)
  if (!markdown) { body.textContent = text; return }
  // Raw HTML, SVG, frames and active content never pass through from model output.
  body.innerHTML = DOMPurify.sanitize(marked.parse(text, {breaks: true, gfm: true}), {
    USE_PROFILES: {html: true},
    FORBID_TAGS: ['style', 'iframe', 'form', 'input', 'button', 'video', 'audio', 'img'],
    FORBID_ATTR: ['style', 'id', 'name'],
  })
  for (const anchor of body.querySelectorAll('a')) {
    const url = anchor.getAttribute('href') || ''
    if (!/^(https?:\/\/|mailto:|#)/i.test(url)) anchor.removeAttribute('href')
    else if (!url.startsWith('#')) { anchor.target = '_blank'; anchor.rel = 'noopener noreferrer' }
  }
  for (const block of body.querySelectorAll('pre')) {
    const code = block.querySelector('code')
    if (code) {
      const tools = document.createElement('div')
      tools.className = 'code-toolbar'
      const language = document.createElement('span')
      language.textContent = [...code.classList].find(name => name.startsWith('language-'))?.slice(9) || '纯文本'
      tools.append(language, copyButton(code.textContent, '复制代码'))
      block.prepend(tools)
    }
  }
}

export function messageActions(body, text) {
  const actions = document.createElement('div')
  actions.className = 'message-actions'
  actions.append(copyButton(() => body.dataset.raw ?? text, '复制消息'))
  return actions
}

export function conversationMarkdown(conversation, messages) {
  const title = String(conversation.title || 'Agker 会话').replace(/[\r\n]/g, ' ')
  const agent = conversation.agent || 'Agent'
  return `# ${title}\n\n智能体：${agent}\n\n` + messages.map(message => {
    const role = message.role === 'user' ? '你' : message.agent || agent
    const date = message.created_at ? new Date(message.created_at).toISOString() : ''
    return `## ${role}${date ? ` · ${date}` : ''}\n\n${message.text}\n`
  }).join('\n---\n\n')
}
