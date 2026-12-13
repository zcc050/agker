// Local workstation preference only. No project paths, credentials, or RPC traffic.
const KEY = 'agker.contextWidth';
export function initPanelResize({ root = document, storage } = {}) {
  const pane = root.getElementById('context-pane');
  const shell = pane?.closest('.app-shell');
  if (!pane || !shell) return () => {};
  if (pane.querySelector('.context-resize-handle')) return () => {};
  const view = root.defaultView || window;
  try { storage ??= view.localStorage; } catch { /* Storage may be denied. */ }
  const handle = root.createElement('div');
  handle.className = 'context-resize-handle';
  handle.tabIndex = 0;
  handle.setAttribute('role', 'separator');
  handle.setAttribute('aria-orientation', 'vertical');
  handle.setAttribute('aria-label', '调整侧栏宽度');
  handle.setAttribute('aria-controls', pane.id);
  handle.title = '拖动或用左右方向键调整；Home 恢复默认宽度';
  pane.append(handle);
  let active = null;
  let preferred = null;
  const bounds = () => {
    const rail = shell.querySelector('.work-rail')?.getBoundingClientRect().width || 112;
    return { min: 192, max: Math.max(192, Math.min(440, view.innerWidth - rail - 400)) };
  };
  const desktop = () => view.innerWidth > 820;
  const current = () => Math.round(pane.getBoundingClientRect().width);
  const announce = value => {
    const { min, max } = bounds();
    handle.setAttribute('aria-valuemin', String(min));
    handle.setAttribute('aria-valuemax', String(max));
    handle.setAttribute('aria-valuenow', String(value));
    handle.setAttribute('aria-valuetext', `侧栏宽度 ${value} 像素`);
  };
  const apply = (value, persist = false) => {
    const { min, max } = bounds();
    const width = Math.round(Math.max(min, Math.min(max, value)));
    shell.style.setProperty('--context-width', `${width}px`);
    announce(width);
    if (persist) {
      preferred = width;
      try { storage?.setItem(KEY, String(width)); } catch { /* Layout still works. */ }
    }
  };
  const finish = event => {
    if (!active || (event && event.pointerId !== active.id)) return;
    const id = active.id;
    active = null;
    shell.removeAttribute('data-resizing');
    try { if (handle.hasPointerCapture(id)) handle.releasePointerCapture(id); } catch { /* Capture can already be released. */ }
    if (desktop()) apply(current(), true);
  };
  const down = event => {
    if (!desktop() || event.button !== 0) return;
    active = { id: event.pointerId, x: event.clientX, width: current() };
    handle.focus();
    try { handle.setPointerCapture(event.pointerId); } catch { active = null; return; }
    shell.dataset.resizing = 'true';
    event.preventDefault();
  };
  const move = event => {
    if (!active || event.pointerId !== active.id) return;
    apply(active.width + event.clientX - active.x);
  };
  const reset = () => {
    preferred = null;
    shell.style.removeProperty('--context-width');
    try { storage?.removeItem(KEY); } catch { /* Storage may be denied. */ }
    announce(current());
  };
  const key = event => {
    if (!desktop()) return;
    const step = event.shiftKey ? 32 : 8;
    if (event.key === 'ArrowLeft') apply(current() - step, true);
    else if (event.key === 'ArrowRight') apply(current() + step, true);
    else if (event.key === 'Home') reset();
    else if (event.key === 'End') apply(bounds().max, true);
    else return;
    event.preventDefault();
  };
  const resize = () => {
    if (!desktop()) {
      if (active) finish();
      shell.style.removeProperty('--context-width');
    } else if (preferred !== null) apply(preferred);
    else announce(current());
  };
  try {
    const saved = storage?.getItem(KEY);
    if (saved && /^\d{3}$/.test(saved) && Number(saved) >= 192 && Number(saved) <= 440) preferred = Number(saved);
  } catch { /* Fall back to stylesheet defaults. */ }
  handle.addEventListener('pointerdown', down);
  handle.addEventListener('pointermove', move);
  handle.addEventListener('pointerup', finish);
  handle.addEventListener('pointercancel', finish);
  handle.addEventListener('lostpointercapture', finish);
  handle.addEventListener('keydown', key);
  handle.addEventListener('dblclick', reset);
  view.addEventListener('resize', resize);
  // View switching changes stylesheet defaults without a window resize. Keep
  // separator semantics aligned with the rendered width, including late fonts.
  const observer = typeof view.ResizeObserver === 'function'
    ? new view.ResizeObserver(() => { if (desktop()) announce(current()); })
    : null;
  observer?.observe(pane);
  resize();
  return () => {
    active = null;
    shell.removeAttribute('data-resizing');
    view.removeEventListener('resize', resize);
    observer?.disconnect();
    shell.style.removeProperty('--context-width');
    handle.remove();
  };
}
