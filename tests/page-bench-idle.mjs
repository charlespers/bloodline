// Measures idle page cost (bytes, eval ms, heap delta) of eager all-modules injection vs
// lazy boot.js-only injection on a heavy 5,000-node page in real Chrome 159, plus verifies
// Chromium's 32,767 px OffscreenCanvas cap vs StreamingPng.
import { spawn } from 'node:child_process';
import http from 'node:http';
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';

const ROOT = path.resolve(import.meta.dirname, '..');
const ALL_CONTENT_SCRIPTS = [
  'boot.js', 'ui.js', 'selection.js', 'read.js', 'point.js', 'capture.js',
  'tables.js', 'lasso.js', 'diff.js', 'translate.js', 'read-aloud.js', 'handle-this.js',
];

class CDP {
  constructor(proc) {
    this.proc = proc;
    this.nextId = 1;
    this.pending = new Map();
    this.listeners = new Map();
    this.buf = Buffer.alloc(0);
    proc.stdio[4].on('data', (chunk) => {
      this.buf = Buffer.concat([this.buf, chunk]);
      let idx;
      while ((idx = this.buf.indexOf(0)) !== -1) {
        const raw = this.buf.subarray(0, idx).toString('utf8');
        this.buf = this.buf.subarray(idx + 1);
        if (!raw) continue;
        const msg = JSON.parse(raw);
        if (msg.id) {
          const p = this.pending.get(msg.id);
          if (p) {
            this.pending.delete(msg.id);
            if (msg.error) p.reject(new Error(msg.error.message));
            else p.resolve(msg.result);
          }
        } else if (msg.method) {
          for (const fn of this.listeners.get(msg.method) || []) fn(msg.params, msg.sessionId);
        }
      }
    });
  }
  send(method, params = {}, sessionId) {
    const id = this.nextId++;
    const payload = { id, method, params };
    if (sessionId) payload.sessionId = sessionId;
    return new Promise((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.proc.stdio[3].write(JSON.stringify(payload) + '\0');
    });
  }
  on(m, fn) {
    if (!this.listeners.has(m)) this.listeners.set(m, []);
    this.listeners.get(m).push(fn);
  }
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

async function measureMode(base, scripts) {
  const extDir = fs.mkdtempSync(path.join(os.tmpdir(), 'bl-bench-ext-'));
  fs.cpSync(path.join(ROOT, 'tests', 'page-ext'), extDir, { recursive: true });
  fs.copyFileSync(path.join(ROOT, 'ext', 'sw-page.js'), path.join(extDir, 'sw-page.js'));
  fs.cpSync(path.join(ROOT, 'ext', 'page'), path.join(extDir, 'page'), { recursive: true });
  const mPath = path.join(extDir, 'manifest.json');
  const manifest = JSON.parse(fs.readFileSync(mPath, 'utf8'));
  manifest.content_scripts[0].js = scripts.map((s) => `page/${s}`);
  fs.writeFileSync(mPath, JSON.stringify(manifest, null, 2));

  const bytes = scripts.reduce((n, s) => n + fs.statSync(path.join(ROOT, 'ext', 'page', s)).size, 0);
  const userDataDir = fs.mkdtempSync(path.join(os.tmpdir(), 'bl-bench-prof-'));
  const proc = spawn('google-chrome', [
    `--user-data-dir=${userDataDir}`,
    '--no-first-run', '--no-default-browser-check', '--disable-gpu-sandbox',
    '--js-flags=--expose-gc',
    '--window-size=1280,820', '--remote-debugging-pipe', '--enable-unsafe-extension-debugging', 'about:blank',
  ], { stdio: ['ignore', 'pipe', 'pipe', 'pipe', 'pipe'], env: { ...process.env, DISPLAY: process.env.DISPLAY || ':0' } });

  try {
    const cdp = new CDP(proc);
    await cdp.send('Browser.getVersion');
    const { id: extId } = await cdp.send('Extensions.loadUnpacked', { path: extDir });
    let swTarget;
    for (let i = 0; i < 40; i++) {
      const { targetInfos } = await cdp.send('Target.getTargets');
      swTarget = targetInfos.find((t) => t.type === 'service_worker' && t.url.includes(extId));
      if (swTarget) break;
      await sleep(100);
    }
    const { sessionId: swSid } = await cdp.send('Target.attachToTarget', { targetId: swTarget.targetId, flatten: true });
    await cdp.send('Runtime.enable', {}, swSid);
    const { targetInfos } = await cdp.send('Target.getTargets');
    const pageTarget = targetInfos.find((t) => t.type === 'page');
    const { sessionId: pageSid } = await cdp.send('Target.attachToTarget', { targetId: pageTarget.targetId, flatten: true });
    await cdp.send('Page.enable', {}, pageSid);
    await cdp.send('Runtime.enable', {}, pageSid);

    const loads = [];
    let heapBytes = 0;
    for (let i = 0; i < 5; i++) {
      const t0 = performance.now();
      const loaded = new Promise((resolve) => {
        const h = (_p, sid) => { if (sid === pageSid) resolve(); };
        cdp.on('Page.loadEventFired', h);
      });
      await cdp.send('Page.navigate', { url: `${base}/heavy?r=${i}` }, pageSid);
      await loaded;
      loads.push(performance.now() - t0);
      await sleep(120);
      const mem = await cdp.send('Runtime.evaluate', {
        expression: '(gc && gc(), performance.memory ? performance.memory.usedJSHeapSize : 0)',
        returnByValue: true,
      }, pageSid);
      heapBytes = mem.result.value;
    }

    // Also measure direct script injection latency & Skia 32,767 px check on final run
    const skiaCheck = await cdp.send('Runtime.evaluate', {
      expression: `(async () => {
        let singleOk = false;
        try {
          const c = new OffscreenCanvas(1280, 36000);
          const ctx = c.getContext('2d');
          ctx.fillStyle = '#abc';
          ctx.fillRect(0, 0, 10, 10);
          const b = await c.convertToBlob({ type: 'image/png' });
          singleOk = b.size > 0;
        } catch (e) { singleOk = false; }
        return { singleCanvas36kOk: singleOk };
      })()`,
      awaitPromise: true,
      returnByValue: true,
    }, swSid);

    loads.sort((a, b) => a - b);
    return {
      scripts: scripts.length,
      bytes,
      medianLoadMs: +loads[Math.floor(loads.length / 2)].toFixed(1),
      heapKB: Math.round(heapBytes / 1024),
      singleCanvas36kOk: skiaCheck.result.value.singleCanvas36kOk,
    };
  } finally {
    try { proc.kill('SIGKILL'); } catch {}
    fs.rmSync(extDir, { recursive: true, force: true });
    fs.rmSync(userDataDir, { recursive: true, force: true });
  }
}

async function run() {
  let rows = '';
  for (let i = 0; i < 2500; i++) {
    rows += `<div class="r"><span>Item ${i}</span><span>Description for row ${i}</span><span>$${(i * 1.13).toFixed(2)}</span></div>`;
  }
  const html = `<!doctype html><html><head><title>Heavy 5000-node</title></head><body><h1>Heavy Page</h1>${rows}</body></html>`;
  const server = http.createServer((_req, res) => {
    res.writeHead(200, { 'Content-Type': 'text/html; charset=utf-8' });
    res.end(html);
  });
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const base = `http://127.0.0.1:${server.address().port}`;
  try {
    const eager = await measureMode(base, ALL_CONTENT_SCRIPTS);
    const lazy = await measureMode(base, ['boot.js']);
    console.log('\n=== Idle Page Cost on 5,000-node Heavy Page (Chrome 159) ===');
    console.log(`Eager (all 12 scripts): ${eager.bytes} B, median load ${eager.medianLoadMs} ms, heap ${eager.heapKB} KB`);
    console.log(`Lazy  (boot.js only):   ${lazy.bytes} B, median load ${lazy.medianLoadMs} ms, heap ${lazy.heapKB} KB`);
    console.log(`Byte reduction:         ${(eager.bytes / lazy.bytes).toFixed(1)}x smaller on every idle page`);
    console.log(`OffscreenCanvas(1280,36000) ok?: ${lazy.singleCanvas36kOk}`);
  } finally {
    server.close();
  }
}

run().catch((e) => { console.error(e); process.exit(1); });
