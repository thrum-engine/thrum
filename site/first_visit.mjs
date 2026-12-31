// How long a first visit to a game of the website takes, and what it waits for.
//
//   CHROME=".../Google Chrome for Testing" python3 scripts/device_lock.py quiet --wait 40m -- \
//     node site/first_visit.mjs target/site now evenfall coast --both --list 12
//
// The folder is a built site (site/build.py), `now` is a name for the results, and then come the games. Each line says when
// play began after the press of Play, when the last byte came, how many pipelines were made before and after the first
// picture, and the longest late picture. Everything is kept in tmp/visit/results.jsonl, and each run's pipelines beside it.
//
//   --cold      begin with an empty shader cache, --both do that and then a warm one. The system's own cache is deleted for
//               "Google Chrome for Testing" and for no other browser, so CHROME has to name that one. Playwright keeps it in
//               ~/Library/Caches/ms-playwright/chromium-*/, and `npx @puppeteer/browsers install chrome@stable` gets it.
//               Evenfall's 7 seconds were taken like that, without --rate, with the Mac at a load of 14. Its 26 and the coast's
//               22 before them came from the website itself, with a script like this one.
//   --after 20  seconds of play that are watched        --keys KeyW:3,Space:0.2   what is pressed meanwhile
//   --list 12   the pipelines that took longest         --serial   make them one after another, to time each by itself
//   --rate N    bytes a second over the line            --stills P  a picture at the end      --unused  made and not used
//   --weigh PATH  check WGSL entries requested up to the first picture. Build PATH with
//                ./dev cargo build -p thrum-test-support --no-default-features --example weigh_shader
//                Record cold timings on a separate visit without this flag.
import { FIRST_PICTURE_LIMIT, weighPage } from '../scripts/shader_weights.mjs';
import fs from 'node:fs/promises'; import os from 'node:os'; import path from 'node:path';
import { spawn, execFileSync } from 'node:child_process'; import { parseArgs } from 'node:util';
import { delay, openChrome, openTab } from '../scripts/release_page_browser.mjs';
const { values: f, positionals: [folder, label, ...slugs] } = parseArgs({ allowPositionals: true, options: {
  weigh: { type: 'string' }, cold: { type: 'boolean' }, both: { type: 'boolean' }, serial: { type: 'boolean' }, after: { type: 'string', default: '6' },
  rate: { type: 'string' }, keys: { type: 'string' }, limit: { type: 'string', default: '90' }, list: { type: 'string', default: '0' }, query: { type: 'string' }, stills: { type: 'string' }, trace: { type: 'string' }, unused: { type: 'boolean' } } });
if ((f.cold || f.both) && !/for Testing/.test(process.env.CHROME ?? '')) throw Error('--cold and --both need CHROME to name Google Chrome for Testing');
const HERE = 'tmp/visit';
await fs.mkdir(HERE, { recursive: true });
const C = `${execFileSync('getconf', ['DARWIN_USER_CACHE_DIR']).toString().trim()}com.google.chrome.for.testing.helper`;
const KINDS = ['com.apple.metal', 'com.apple.metalfe', 'com.apple.gpuarchiver'];
const HANDS = {
  evenfall: 'KeyW:1.5,KeyA:2,KeyW:4', 'long-corridor': 'Enter:0.2,:5,KeyW:2', rollaway: 'KeyW:3,KeyD:0.6', waterbearer: 'Enter:0.2,:3,KeyD:0.6,:1,Space:0.3',
  emberline: ':6,KeyD:1,:2,Space:0.2', 'gull-point': 'Enter:0.2,:4,KeyD:2,Space:0.3', island: 'KeyW:1.5,Space:0.3,KeyW:1' };
const HOOK = `(() => { if (!globalThis.GPUDevice || globalThis.__hooked) return; globalThis.__hooked = 1; const P = top.__pipes ??= []; const now = () => performance.timeOrigin + performance.now();
  let chain = Promise.resolve();
  for (const name of ['createRenderPipelineAsync', 'createComputePipelineAsync', 'createRenderPipeline', 'createComputePipeline']) {
    const old = GPUDevice.prototype[name];
    GPUDevice.prototype[name] = function (d) { const e = { name, label: d.label, vs: d.vertex?.entryPoint, fs: d.fragment?.entryPoint, cs: d.compute?.entryPoint, code: (d.fragment ?? d.compute ?? d.vertex)?.module?.__size, asked: now(), from: now(), to: null };
      ${f.weigh ? 'e.programs = [d.vertex, d.fragment, d.compute].filter(Boolean).map(s => [s.module.__module, s.entryPoint]);' : ''}
      P.push(e);
      if (${!!f.serial} && name.endsWith('Async')) return chain = chain.catch(() => 0).then(() => { e.from = now(); return old.call(this, d); }).then(x => { e.to = now(); return x; });
      const r = old.call(this, d); if (r?.then) return r.then(x => { e.to = now(); x.__of = e; return x; }); e.to = now(); r.__of = e; return r; };
  }
  for (const enc of [GPUComputePassEncoder, GPURenderPassEncoder, GPURenderBundleEncoder]) { const set = enc.prototype.setPipeline; enc.prototype.setPipeline = function (p) { if (p.__of && !p.__of.used) p.__of.used = now(); return set.call(this, p); }; }
  const m = GPUDevice.prototype.createShaderModule; GPUDevice.prototype.createShaderModule = function (d) { const r = m.call(this, d); try { r.__size = d.code.length; ${f.weigh ? 'r.__module = (top.__wgsl ??= []).push(d.code) - 1;' : ''} } catch {} return r; };
  const s = GPUQueue.prototype.submit; const D = top.__done ??= []; const S = top.__sent ??= [];
  GPUQueue.prototype.submit = function (...w) { const r = s.apply(this, w); S.push(now()); this.onSubmittedWorkDone().then(() => D.push(now()), () => 0); return r; };
})()`;
const server = spawn('python3', ['site/serve.py', '--port', '0', '--folder', folder, ...(f.rate ? ['--rate', f.rate] : [])], { stdio: ['ignore', 'pipe', 'inherit'] });
const site = await new Promise(resolve => server.stdout.once('data', line => resolve(String(line).trim())));
const CODES = { Enter: ['Enter', 13], Space: [' ', 32], ShiftLeft: ['Shift', 16] };
async function press(tab, code, down) {
  const [key, k] = CODES[code] ?? [code.slice(3).toLowerCase(), code.charCodeAt(3)];
  await tab.call('Input.dispatchKeyEvent', { type: down ? 'keyDown' : 'keyUp', code, key, windowsVirtualKeyCode: k, text: down && key.length === 1 ? key : undefined });
}
async function aside() { for (const k of KINDS) await fs.rm(path.join(C, k), { recursive: true, force: true, maxRetries: 3 }); }
async function run(slug, cold) {
  if (cold) await aside();
  const profile = await fs.mkdtemp(path.join(os.tmpdir(), 'thrum-visit-'));
  const chrome = await openChrome(profile, { width: 1440, height: 900 });
  try {
    const tab = await openTab({ cdp: chrome.cdp, viewport: { width: 1440, height: 900, scale: 1 } });
    let last = 0, bytes = 0; const names = new Map();
    await tab.call('Network.enable'); await tab.call('Page.addScriptToEvaluateOnNewDocument', { source: HOOK });
    tab.listen('Network.requestWillBeSent', ({ requestId, request }) => names.set(requestId, request.url));
    let playing = 0;
    tab.listen('Network.loadingFinished', ({ requestId, encodedDataLength }) => { if (playing) return; if (/games\//.test(names.get(requestId) ?? '')) { last = Date.now(); bytes += encodedDataLength; } });
    const page = slug === 'first' ? '' : `play/${slug}/`;
    await tab.call('Page.navigate', { url: site + page });
    await delay(1500);
    if (f.query) await tab.evaluate(`(() => { const s = document.querySelector('.stage'); s.dataset.game += ${JSON.stringify('?' + f.query)}; })()`);
    if (f.trace) await chrome.cdp.call('Tracing.start', { traceConfig: { recordMode: 'recordAsMuchAsPossible', includedCategories: ['gpu', 'gpu.dawn', 'disabled-by-default-gpu.dawn', 'toplevel', 'disabled-by-default-gpu.service', 'gpu.command_buffer', 'viz', 'blink', 'v8', 'devtools.timeline'] }, transferMode: 'ReturnAsStream' });
    const began = Date.now(); const load = os.loadavg()[0].toFixed(0);
    await tab.click('.stage .play');
    let shown = '';
    while (Date.now() - began < Number(f.limit) * 1000) {
      await delay(40);
      const now = await tab.evaluate(`(() => { const d = document.querySelector(".stage iframe")?.contentDocument; if (!d) return document.querySelector('.told')?.textContent; const l = d.querySelector('#loading'), s = d.querySelector('#stage'); if (l?.classList.contains('failed')) return l.textContent; if (s) return s.dataset.state === 'failed' ? 'failed ' + d.querySelector('#status').textContent : s.dataset.state === 'running'; return !l && !!d.querySelector('canvas') && d.readyState === 'complete'; })()`).catch(e => String(e));
      if (typeof now === 'string' && now && now !== shown) { console.log('SAYS', shown = now); }
      if (now === true) { playing = Date.now(); break; }
    }
    if (!playing) throw Error(`${slug} never played`);
    await tab.evaluate(`(() => { const w = document.querySelector(".stage iframe").contentWindow, t = window.__t = []; let last = 0; const f = now => { if (last) t.push([performance.timeOrigin + performance.now(), now - last]); last = now; w.requestAnimationFrame(f); }; w.requestAnimationFrame(f); document.querySelector(".stage iframe").focus(); })()`);
    const start = Date.now();
    for (const part of (f.keys ?? HANDS[slug] ?? '').split(',').filter(Boolean)) {
      const [code, long] = part.split(':');
      if (Date.now() - start > Number(f.after) * 1000) break;
      if (code) await press(tab, code, true);
      await delay(Number(long) * 1000);
      if (code) await press(tab, code, false);
    }
    await delay(Math.max(0, Number(f.after) * 1000 - (Date.now() - start)));
    if (f.trace) {
      const handle = await new Promise(resolve => { chrome.cdp.listeners.add(p => { if (p.method === 'Tracing.tracingComplete') resolve(p.params.stream); }); chrome.cdp.call('Tracing.end'); });
      const parts = []; for (;;) { const r = await chrome.cdp.call('IO.read', { handle, size: 1 << 20 }); parts.push(r.base64Encoded ? Buffer.from(r.data, 'base64') : Buffer.from(r.data)); if (r.eof) break; }
      await fs.writeFile(f.trace, Buffer.concat(parts));
    }
    if (f.stills) { const { data } = await tab.call('Page.captureScreenshot', { format: 'webp', quality: 90 }); await fs.writeFile(`${f.stills}-${slug}.webp`, Buffer.from(data, 'base64')); }
    const [pipes, done, gaps] = JSON.parse(await tab.evaluate('JSON.stringify([top.__pipes ?? [], top.__done ?? [], top.__t])'));
    if (f.weigh) {
      const weights = await weighPage(f.weigh, tab, pipes, playing);
      const above = weights.filter(({ operations }) => operations >= FIRST_PICTURE_LIMIT);
      await fs.writeFile(path.join(HERE, 'weights-' + label + '-' + slug + '.json'), JSON.stringify(weights, null, 2));
      console.log(slug, weights.length, 'first-picture entries. Heaviest', weights[0].entry, weights[0].operations, 'operations.');
      for (const { entry, operations, label } of above) console.error(slug, label, entry, 'needs', operations, 'operations, limit is below', FIRST_PICTURE_LIMIT);
      if (above.length) process.exitCode = 1;
    }
    const at = time => Number(((time - began) / 1000).toFixed(2));
    const worst = gaps.reduce((a, b) => b[1] > a[1] ? b : a, [0, 0]);
    let slow = [0, 0]; const seen = done.filter(t => t > playing - 100);
    for (let i = 1; i < seen.length; i++) if (seen[i] - seen[i - 1] > slow[1]) slow = [seen[i], seen[i] - seen[i - 1]];
    const early = pipes.filter(p => p.to && p.to <= playing); const late = pipes.filter(p => !p.to || p.to > playing);
    const lastPipe = Math.max(...pipes.filter(p => p.to && p.to < playing + 100).map(p => p.to));
    const row = { label, slug, cold, playing: at(playing), lastByte: at(last), mb: Number((bytes / 1e6).toFixed(1)), firstPipe: at(Math.min(...pipes.map(p => p.asked))), lastPipe: at(lastPipe), early: early.length, late: late.length, lateMs: Math.round(Math.max(0, ...late.map(p => (p.to ?? p.from) - p.from))), lateDone: at(Math.max(playing, ...late.map(p => p.to ?? 0))),
      gap: Math.round(worst[1]), gapAt: at(worst[0]), gpuGap: Math.round(slow[1]), gpuGapAt: at(slow[0]), over50: gaps.filter(g => g[1] > 50).length, pictures: gaps.length, load, wrong: tab.problems.slice(0, 3) };
    await fs.appendFile(`${HERE}/results.jsonl`, JSON.stringify(row) + '\n');
    await fs.writeFile(`${HERE}/pipes-${label}-${slug}-${cold ? 'cold' : 'warm'}${f.serial ? '-serial' : ''}.json`, JSON.stringify(pipes.map(p => ({ ...p, asked: at(p.asked), from: at(p.from), to: p.to && at(p.to), used: p.used && at(p.used), ms: Math.round((p.to ?? Date.now()) - p.from) }))));
    console.log(`${label} ${slug} ${cold ? 'COLD' : 'warm'}: playing ${row.playing}, last byte ${row.lastByte} (${row.mb} MB), pipelines ${row.firstPipe}..${row.lastPipe} (${row.early}+${row.late} late, done ${row.lateDone}), gap ${row.gap}@${row.gapAt} gpu ${row.gpuGap}@${row.gpuGapAt} >50ms ${row.over50}/${row.pictures} load ${load} ${row.wrong.join(' | ').slice(0, 300)}`);
    const long = pipes.map(p => ({ ...p, ms: (p.to ?? Date.now()) - p.from })).sort((a, b) => b.ms - a.ms);
    for (const [t, what] of JSON.parse(await tab.evaluate('JSON.stringify(top.__holds ?? [])'))) console.log('   ', at(t), Array.isArray(what) ? `waits for ${what.length}: ${[...new Set(what)].join(', ').slice(0, 400)}` : `last came ${what}`);
    if (f.unused) for (const p of pipes) if (!p.used || p.used > playing + 100) console.log('UNUSED', p.used ? at(p.used) : 'never', p.label, p.vs ?? '', p.fs ?? '', p.cs ?? '');
    if (f.serial) console.log('sum', (long.reduce((a, b) => a + b.ms, 0) / 1000).toFixed(1));
    for (const p of long.slice(0, Number(f.list))) console.log(`${p.ms.toFixed(0).padStart(6)} ms from ${at(p.from)}  ${p.name.replace('create', '')} | ${p.label ?? ''} | ${p.vs ?? ''} ${p.fs ?? ''} ${p.cs ?? ''} ${p.code ?? ''}`);
  } finally { await chrome.close(); await fs.rm(profile, { recursive: true, force: true, maxRetries: 5 }); }
}
try {
  for (const slug of slugs) {
    // The server packs a file the first time it is asked for.
    const dir = path.join(folder, 'games', slug === 'first' ? 'coast' : slug);
    for (const file of await fs.readdir(dir, { recursive: true, withFileTypes: true })) if (file.isFile()) {
      const where = path.relative(folder, path.join(file.parentPath, file.name)); await fetch(site + where).then(r => r.arrayBuffer());
    }
    for (const cold of f.both ? [true, false] : [!!f.cold]) await run(slug, cold);
  }
} finally { server.kill(); }
