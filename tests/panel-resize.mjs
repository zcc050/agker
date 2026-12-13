// Real-browser component test; no RPC, external requests, or actual user storage.
import assert from 'node:assert/strict';
import { createServer } from 'node:http';
import { readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
const require = createRequire(import.meta.url);
const { chromium } = require(process.env.AGKER_PLAYWRIGHT_MODULE || 'playwright');
const dist = path.resolve(process.env.AGKER_TEST_PUBLIC || fileURLToPath(new URL('../dist/', import.meta.url)));
const source = await readFile(path.join(dist, 'lib/panel-resize.js'));
const html = `<!doctype html><html><head><meta charset="utf-8"><style>
body{margin:0}.app-shell{display:grid;grid-template-columns:128px var(--context-width,272px) minmax(0,1fr);height:100vh}.context-pane{position:relative}.context-resize-handle{position:absolute;right:-4px;top:0;bottom:0;width:8px;touch-action:none}.context-resize-handle:focus{outline:2px solid blue}
@media(max-width:820px){.app-shell{grid-template-columns:64px 1fr}.context-pane{display:none}.context-resize-handle{display:none}}</style></head><body><div class="app-shell"><nav class="work-rail">导航</nav><aside id="context-pane" class="context-pane">上下文</aside><main>工作内容</main></div><script type="module">import {initPanelResize} from '/panel-resize.js';window.cleanup=initPanelResize();window.initPanelResize=initPanelResize;window.ready=true;</script></body></html>`;
const server = createServer((req, res) => {
  if (req.url === '/panel-resize.js') { res.setHeader('Content-Type','text/javascript'); res.end(source); }
  else if (req.url === '/') { res.setHeader('Content-Type','text/html;charset=utf-8'); res.end(html); }
  else { res.statusCode=404;res.end(); }
});
await new Promise(resolve=>server.listen(0,'127.0.0.1',resolve));
let browser;
try {
  browser=await chromium.launch({headless:true,...(process.env.AGKER_TEST_BROWSER_EXECUTABLE?{executablePath:process.env.AGKER_TEST_BROWSER_EXECUTABLE}:{})});
  const page=await browser.newPage({viewport:{width:1440,height:900}});
  await page.goto(`http://127.0.0.1:${server.address().port}`);await page.waitForFunction(()=>window.ready);
  const handle=page.getByRole('separator',{name:'调整侧栏宽度'});
  assert.equal(await handle.count(),1);
  assert.equal(await handle.getAttribute('aria-valuenow'),'272');
  await handle.focus();await page.keyboard.press('ArrowRight');
  assert.equal(await handle.getAttribute('aria-valuenow'),'280');
  await page.keyboard.press('Shift+ArrowRight');assert.equal(await handle.getAttribute('aria-valuenow'),'312');
  await page.reload();await page.waitForFunction(()=>window.ready);assert.equal(await handle.getAttribute('aria-valuenow'),'312');
  await handle.focus();await page.keyboard.press('End');assert.equal(await handle.getAttribute('aria-valuenow'),'440');
  await page.keyboard.press('Home');assert.equal(await handle.getAttribute('aria-valuenow'),'272');
  const box=await handle.boundingBox();await page.mouse.move(box.x+4,box.y+30);await page.mouse.down();await page.mouse.move(box.x+60,box.y+30);await page.mouse.up();
  assert.equal(await handle.getAttribute('aria-valuenow'),'328');
  assert.equal(await page.locator('.app-shell').getAttribute('data-resizing'),null);
  await page.setViewportSize({width:900,height:900});await page.waitForFunction(()=>Number(document.querySelector('[role=separator]').getAttribute('aria-valuenow'))<=372);
  await page.setViewportSize({width:390,height:844});assert.equal(await handle.isVisible(),false);
  await page.waitForFunction(()=>document.querySelector('.app-shell').style.getPropertyValue('--context-width')==='');
  await page.setViewportSize({width:1440,height:900});await page.waitForFunction(()=>document.querySelector('[role=separator]').getAttribute('aria-valuenow')==='328');
  assert.equal(await page.evaluate(()=>{window.initPanelResize();return document.querySelectorAll('.context-resize-handle').length}),1);
  await page.evaluate(()=>{window.cleanup();window.cleanup=window.initPanelResize({storage:{getItem(){throw Error('denied')},setItem(){throw Error('denied')},removeItem(){throw Error('denied')}}})});
  await handle.focus();await page.keyboard.press('ArrowLeft');assert.equal(await handle.getAttribute('aria-valuenow'),'264');
  await page.evaluate(()=>window.cleanup());assert.equal(await handle.count(),0);
  console.log('PASS panel resize: pointer, keyboard, clamp, persistence, mobile, denied storage, duplicate init, cleanup (15 checks)');
}finally{
  await browser?.close();await new Promise(resolve=>server.close(resolve));
}
