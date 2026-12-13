// Browser-only layout/accessibility companion. No network, storage or app state.
// Construction is inert; call init() after the shell and app handlers exist.
export function createMobileShell({root = document, notify = () => {}} = {}) {
  const doc = root.nodeType === 9 ? root : root.ownerDocument
  const win = doc.defaultView
  const find = selector => root.querySelector(selector)
  const body = doc.body
  const pane = find('#context-pane')
  const toggle = find('#toggle-context')
  const main = find('#main-content')
  const rail = find('.work-rail')
  const skipLink = doc.querySelector('.skip-link')
  const shell = root.matches?.('.app-shell') ? root : find('.app-shell')
  const background = [main, rail, skipLink].filter(Boolean)
  const media = win.matchMedia('(max-width: 820px)')
  const saved = new Map()
  let started = false, opened = false, observer, backdrop, closeButton, closeBar, frame = 0
  const focusables = 'button,a[href],input,select,textarea,summary,[tabindex]'
  const visible = node => node?.isConnected && !node.closest('[hidden],[inert]') && node.getClientRects().length > 0
  function remember(node, name) {
    if (!node) return
    if (!saved.has(node)) saved.set(node, new Map())
    if (!saved.get(node).has(name)) saved.get(node).set(name, node.getAttribute(name))
  }
  function restore(node, name) {
    const value = saved.get(node)?.get(name)
    if (value == null) node?.removeAttribute(name)
    else node?.setAttribute(name, value)
  }
  function focusFallback() {
    const target = media.matches && visible(toggle) ? toggle : find('.rail-item[aria-current="page"]') || main
    if (visible(target)) target.focus({preventScroll: true})
  }
  function close() {
    if (!started) return
    body.dataset.contextOpen = 'false'
    refresh()
  }
  function viewport() {
    frame = 0
    if (!started) return
    if (media.matches) {
      const viewport = win.visualViewport
      // Pinch zoom changes visual height/offset without resizing the layout.
      // Do not mistake that for a keyboard: keep the last unzoomed geometry
      // (or the CSS 100dvh default when first loaded zoomed). At scale 1,
      // normal keyboard measurements resume on the next viewport event.
      if (viewport && Number.isFinite(viewport.scale) && viewport.scale !== 1) {
        refresh()
        return
      }
      const height = Math.round(viewport?.height || win.innerHeight)
      shell.style.setProperty('--mobile-viewport-height', `${height}px`)
      shell.style.setProperty('--mobile-viewport-top', `${Math.round(viewport?.offsetTop || 0)}px`)
      shell.toggleAttribute('data-mobile-compact', height <= 540)
    } else {
      shell.style.removeProperty('--mobile-viewport-height')
      shell.style.removeProperty('--mobile-viewport-top')
      shell.removeAttribute('data-mobile-compact')
    }
    refresh()
  }
  function scheduleViewport() {
    if (!frame) frame = win.requestAnimationFrame(viewport)
  }
  function refresh() {
    if (!started) return
    const mobile = media.matches
    // A desktop transition must not leave an old drawer ready to reopen on rotation.
    if (!mobile && body.dataset.contextOpen === 'true') body.dataset.contextOpen = 'false'
    const next = mobile && body.dataset.contextOpen === 'true'
    const wasOpen = opened
    const active = doc.activeElement
    const wasFocused = pane.contains(active) || active === backdrop
    const focusIsTransient = Boolean(active?.closest?.('.conversation-menu,dialog[open]'))
    opened = next
    backdrop.hidden = !next
    closeBar.hidden = !next
    toggle.setAttribute('aria-expanded', String(next))
    if (next) {
      pane.inert = false
      pane.setAttribute('role', 'dialog')
      pane.setAttribute('aria-modal', 'true')
      pane.removeAttribute('aria-hidden')
      for (const node of background) node.inert = true
      if (!focusIsTransient && (!wasOpen || !pane.contains(active) || !visible(active))) closeButton.focus({preventScroll: true})
    } else {
      for (const node of background) restore(node, 'inert')
      restore(pane, 'role')
      restore(pane, 'aria-modal')
      // Some clicks replace their focused row before MutationObserver runs.
      if (wasOpen && (wasFocused || doc.activeElement === body || !visible(doc.activeElement))) focusFallback()
      if (mobile) {
        pane.inert = true
        pane.setAttribute('aria-hidden', 'true')
      } else {
        restore(pane, 'inert')
        restore(pane, 'aria-hidden')
      }
    }
  }
  function keydown(event) {
    // app.js already owns Escape and context toggle. Only modal Tab containment here.
    if (!opened || event.key !== 'Tab' || doc.querySelector('dialog[open]')) return
    const controls = [...pane.querySelectorAll(focusables)].filter(node => node.tabIndex >= 0 && !node.matches(':disabled') && visible(node))
    const first = controls[0] || closeButton, last = controls.at(-1) || closeButton
    if (event.shiftKey && (doc.activeElement === first || !pane.contains(doc.activeElement))) {
      event.preventDefault(); last.focus()
    } else if (!event.shiftKey && (doc.activeElement === last || !pane.contains(doc.activeElement))) {
      event.preventDefault(); first.focus()
    }
  }
  function focusin(event) {
    if (!opened || pane.contains(event.target) || event.target === backdrop) return
    // Menus/dialogs are body-level transient surfaces. They must remain usable
    // while the context drawer is open, and their own focus traps own Escape.
    if (event.target.closest?.('.conversation-menu,dialog[open]')) return
    closeButton.focus({preventScroll: true})
  }
  function init() {
    if (started || !pane || !toggle || !shell || !main || !rail) return controller
    started = true
    for (const name of ['inert', 'aria-hidden', 'role', 'aria-modal']) remember(pane, name)
    for (const node of background) remember(node, 'inert')
    backdrop = doc.createElement('button')
    backdrop.type = 'button'; backdrop.className = 'mobile-context-backdrop'; backdrop.hidden = true
    backdrop.setAttribute('aria-label', '关闭工作区导航'); backdrop.tabIndex = -1
    backdrop.addEventListener('click', () => close())
    shell.append(backdrop)
    closeBar = doc.createElement('div'); closeBar.className = 'mobile-context-bar'; closeBar.hidden = true
    closeButton = doc.createElement('button'); closeButton.type = 'button'; closeButton.className = 'ghost mobile-context-close'
    closeButton.textContent = '关闭导航'; closeButton.addEventListener('click', () => close())
    closeBar.append(closeButton); pane.prepend(closeBar)
    // Observe the app-owned flag instead of registering a second toggle handler.
    observer = new win.MutationObserver(refresh)
    observer.observe(body, {attributes: true, attributeFilter: ['data-context-open','data-view']})
    for (const view of root.querySelectorAll('.view,.context-view')) observer.observe(view, {attributes: true, attributeFilter: ['hidden']})
    doc.addEventListener('keydown', keydown)
    doc.addEventListener('focusin', focusin)
    win.addEventListener('resize', scheduleViewport)
    win.addEventListener('orientationchange', scheduleViewport)
    win.visualViewport?.addEventListener('resize', scheduleViewport)
    win.visualViewport?.addEventListener('scroll', scheduleViewport)
    media.addEventListener('change', scheduleViewport)
    viewport()
    return controller
  }
  function destroy() {
    if (!started) return
    observer.disconnect()
    close()
    started = false
    win.cancelAnimationFrame(frame); frame = 0
    doc.removeEventListener('keydown', keydown)
    doc.removeEventListener('focusin', focusin)
    win.removeEventListener('resize', scheduleViewport)
    win.removeEventListener('orientationchange', scheduleViewport)
    win.visualViewport?.removeEventListener('resize', scheduleViewport)
    win.visualViewport?.removeEventListener('scroll', scheduleViewport)
    media.removeEventListener('change', scheduleViewport)
    for (const [node, attrs] of saved) for (const name of attrs.keys()) restore(node, name)
    saved.clear(); backdrop.remove(); closeBar.remove()
    shell.style.removeProperty('--mobile-viewport-height'); shell.style.removeProperty('--mobile-viewport-top')
    shell.removeAttribute('data-mobile-compact')
    opened = false
  }
  // notify is accepted for consistency with other controllers; layout changes are silent.
  const controller = {init, refresh, close, destroy}
  return controller
}
