// Governor, route, field-oracle, shipping-boundary and extent qualifiers for check_v1_browser.mjs.
import fs from 'node:fs/promises';
import { execFileSync } from 'node:child_process';
import path from 'node:path';
import { installWasmReceipt, readWasmReceipt } from './wasm_receipt.mjs';
import { CHANNEL } from './rust_compiler.mjs';
import {
  repo, sleep, sha, waitFor, assets, existingGame, destroyActualDevice,
  gameView, screenshot, decodePng, changedFraction, unloadGamePage,
} from './check_v1_browser_device.mjs';

export async function qualifyGovernor(cdp, origin, output, wasm) {
  const arms = [];
  let refresh;
  let rate;
  const deadlineMs = 24000;
  const readIntervalMs = 2000;
  for (const timestamps of [true, false]) {
    // Timestamp queries reveal GPU pressure before it produces consecutive
    // long animation-frame intervals. The fallback needs more GPU work.
    const rounds = timestamps ? 8192 : 12288;
    const { targetId } = await cdp.call('Target.createTarget', { url: 'about:blank' });
    const { sessionId } = await cdp.call('Target.attachToTarget', { targetId, flatten: true });
    try {
      await cdp.call('Page.navigate', { url: origin + '/governor.html' }, sessionId);
      await waitFor(async () => {
        const reply = await cdp.call('Runtime.evaluate', {
          expression: 'Boolean(document.querySelector("canvas"))', returnByValue: true,
        }, sessionId);
        return reply.result.value;
      }, 10000, 'governor canvas');
      const reply = await cdp.call('Runtime.evaluate', {
        expression: `(async () => {
          const wasm = await import('/v1_game.js');
          await wasm.default();
          const game = await wasm.create_governor_game(document.querySelector('canvas'), ${timestamps}, ${rounds});
          const frames = [];
          const rows = [];
          const trace = await new Promise((resolve, reject) => {
            let start;
            let nextRead = ${readIntervalMs};
            const tick = now => {
              try {
                start ??= now;
                const elapsed = now - start;
                frames.push(elapsed);
                game.frame(now);
                // Drain the bounded trace while waiting for a full, sustained recovery.
                if (elapsed >= nextRead) {
                  const trace = JSON.parse(game.take_trace());
                  rows.push(...trace.rows);
                  const baseline = rows.findLast(row => row.tick < trace.load_start);
                  const latest = rows.at(-1);
                  const reduced = baseline && rows.findLastIndex(row => row.scale < baseline.scale);
                  const restored = reduced >= 0 && rows[reduced + 1];
                  const settled = restored && restored.tick >= trace.load_end &&
                    latest.time_ms - restored.time_ms >= 1000;
                  if (settled || elapsed >= ${deadlineMs}) {
                    resolve({ ...trace, rows, settled: Boolean(settled) });
                    return;
                  }
                  nextRead += ${readIntervalMs};
                }
                requestAnimationFrame(tick);
              } catch (error) { reject(error); }
            };
            requestAnimationFrame(tick);
          });
          game.free();
          return { ...trace, frames };
        })()`,
        returnByValue: true, awaitPromise: true,
      }, sessionId, deadlineMs + 10000);
      if (reply.exceptionDetails) throw new Error(JSON.stringify(reply.exceptionDetails));
      const trace = reply.result.value;
      const source = timestamps ? 'Gpu' : 'AnimationFrame';
      await fs.writeFile(path.join(output, `governor-${source}.json`), JSON.stringify(trace));
      const prior = trace.rows.findLast(row => row.tick < trace.load_start);
      const loaded = trace.rows.filter(row => row.tick >= trace.load_start && row.tick < trace.load_end);
      const drop = prior && loaded.find(row => row.scale < prior.scale);
      const minimum = Math.min(...loaded.map(row => row.scale));
      const recovery = drop && trace.rows.find(row =>
        row.tick >= trace.load_end && row.reason === 'Recovery' && row.scale > minimum);
      if (prior?.source !== source || !drop || !recovery || !trace.settled ||
          trace.rows.at(-1)?.scale < prior.scale || drop.source !== source ||
          (timestamps && !loaded.some(row => row.debug_load_ns > 0)) ||
          (!timestamps && trace.rows.some(row => row.debug_load_ns !== null))) {
        throw new Error(`Governor did not lower and recover on ${source} (before: ${prior?.scale}, loaded: ${minimum}, final: ${trace.rows.at(-1)?.scale}), see ${output}`);
      }
      arms.push({ source, rounds, drop, recovery, settled: trace.rows.at(-1), presented: trace.presented });
      if (!timestamps) {
        refresh = await qualifyGovernorRefresh(cdp, sessionId, output);
        rate = await qualifyGovernorRate(cdp, sessionId, output);
      }
    } finally {
      await cdp.call('Target.closeTarget', { targetId });
    }
  }
  const record = {
    case: 'governor', target: 'chrome-webgpu', arms, refresh, rate, wasm: wasm.sha256,
    commit: execFileSync('git', ['rev-parse', 'HEAD'], { cwd: repo, encoding: 'utf8' }).trim(),
  };
  await fs.writeFile(path.join(output, 'governor.json'), JSON.stringify(record, null, 2));
  return record;
}

export async function qualifyGovernorRefresh(cdp, sessionId, output) {
  const rates = [120, 60, 120];
  const reply = await cdp.call('Runtime.evaluate', {
    expression: `(async () => {
      const wasm = await import('/v1_game.js');
      const canvas = document.createElement('canvas');
      canvas.width = 640;
      canvas.height = 360;
      document.querySelector('canvas').replaceWith(canvas);
      const game = await wasm.create_governor_game(canvas, false, 0);
      const phases = [];
      let time = 0;
      try {
        // Real WebGPU work with a controlled callback clock and no debug load.
        // Retire each submission before emitting the next synthetic opportunity.
        // Hardware delivery under load is checked with real callbacks above.
        const deadline = performance.now() + 45000;
        for (const hz of ${JSON.stringify(rates)}) {
          const rows = [];
          // The shell waits for one simulated second before enabling quality control.
          for (let frame = 0; frame < (phases.length === 0 ? 240 : 120); frame++) {
            time += 1000 / hz;
            game.frame(time);
            while (!game.drain_frames()) {
              if (performance.now() >= deadline) {
                throw new Error('WebGPU did not retire the controlled refresh frames before the deadline');
              }
              await new Promise(resolve => setTimeout(resolve, 0));
            }
            rows.push(...JSON.parse(game.take_trace()).rows);
          }
          phases.push({ hz, rows });
        }
        return phases;
      } finally {
        game.free();
      }
    })()`,
    awaitPromise: true, returnByValue: true,
  }, sessionId, 50000);
  if (reply.exceptionDetails) throw new Error(JSON.stringify(reply.exceptionDetails));
  const phases = reply.result.value;
  await fs.writeFile(path.join(output, 'governor-refresh.json'), JSON.stringify(phases));
  return phases.map(({ hz, rows }, phase) => {
    const last = rows.at(-1);
    if ((phase === 0 ? rows.length < 60 : rows.length !== 120) ||
        last?.source !== 'AnimationFrame' ||
        Math.abs(last.budget_ms - 850 / hz) > 0.05 ||
        rows.some(row => row.scale !== 100 || row.tier !== 0)) {
      throw new Error(`Governor changed unloaded quality or kept a stale budget at ${hz} Hz, see ${output}`);
    }
    return { hz, frames: rows.length, last };
  });
}

// A page on a 120 Hz display that cannot time the graphics chip. A heavy place takes the fast rate
// from it, and a light one has to give it back.
export async function qualifyGovernorRate(cdp, sessionId, output) {
  const reply = await cdp.call('Runtime.evaluate', {
    expression: `(async () => {
      const wasm = await import('/v1_game.js');
      const canvas = document.createElement('canvas');
      canvas.width = 1280;
      canvas.height = 720;
      document.querySelector('canvas').replaceWith(canvas);
      const game = await wasm.create_governor_game(canvas, false, 12288);
      const rows = [];
      let time = 0;
      let trace = { tick: 0 };
      try {
        // The chip's work is real and the callback clock is not, as in the refresh check. While the
        // load runs at the fast rate, each picture misses one refresh.
        const deadline = performance.now() + 60000;
        while (trace.tick < 420) {
          const loaded = trace.tick >= trace.load_start && trace.tick < trace.load_end;
          const halved = rows.at(-1)?.refreshes === 2;
          time += loaded && !halved ? 2000 / 120 : 1000 / 120;
          game.frame(time);
          while (!game.drain_frames()) {
            if (performance.now() >= deadline) throw new Error('WebGPU did not retire the loaded frames before the deadline');
            await new Promise(resolve => setTimeout(resolve, 0));
          }
          trace = JSON.parse(game.take_trace());
          rows.push(...trace.rows);
        }
        return { load_start: trace.load_start, load_end: trace.load_end, rows };
      } finally {
        game.free();
      }
    })()`,
    awaitPromise: true, returnByValue: true,
  }, sessionId, 65000);
  if (reply.exceptionDetails) throw new Error(JSON.stringify(reply.exceptionDetails));
  const { load_end, rows } = reply.result.value;
  await fs.writeFile(path.join(output, 'governor-rate.json'), JSON.stringify(reply.result.value));
  const halved = rows.find(row => row.refreshes === 2);
  const returned = halved && rows.find(row => row.tick >= load_end && row.refreshes === 1);
  const last = rows.at(-1);
  if (!returned || last.refreshes !== 1 || last.source !== 'AnimationFrame') {
    throw new Error(`An untimed 120 Hz page ${halved ? 'did not get its fast rate back' : 'never gave up its fast rate'}, see ${output}`);
  }
  return { halved, returned, last };
}


export async function movingRouteFiles(files, directory, movingRouteFile = 'moving-v1.json') {
  const expected = await fs.readFile(path.join(repo, 'tests/v1-game/routes', movingRouteFile));
  const bytes = await fs.readFile(path.join(directory, movingRouteFile));
  if (sha(bytes) !== sha(expected)) throw new Error(`Web build ships a stale ${movingRouteFile}: ${sha(bytes)}, checked in ${sha(expected)}`);
  files.set(`/${movingRouteFile}`, { bytes, type: 'application/json', sha256: sha(bytes) });
  const page = await fs.readFile(path.join(directory, 'route.html'));
  files.set('/route.html', { bytes: page, type: 'text/html', sha256: sha(page) });
  files.movingRoute = expected;
  files.movingRouteFile = movingRouteFile;
  files.movingRouteExtent = JSON.parse(expected.toString('utf8')).render_extent;
}

// THRMHEAD: magic, version, epoch, then the published generation (u64 LE) and its 32-byte root.
export async function cookedHead(output) {
  const head = await fs.readFile(path.join(output, 'store', 'HEAD'));
  if (head.subarray(0, 8).toString('latin1') !== 'THRMHEAD' || head.length < 56) throw new Error('Cooked store HEAD unreadable');
  return { generation: Number(head.readBigUInt64LE(16)), root: head.subarray(24, 56).toString('hex') };
}

export async function qualifyMovingRoute(cdp, sessionId, poll, timeout, output, files, mode = 'moving-route') {
  const deadline = Date.now() + timeout;
  const route = JSON.parse(files.movingRoute.toString('utf8'));
  const cooked = await cookedHead(output);
  if (cooked.generation !== route.cooked_generation || cooked.root !== route.cooked_root) throw new Error(`moving-route: served cooked store ${JSON.stringify(cooked)} is not the route's generation ${route.cooked_generation} root ${route.cooked_root}`);
  const evaluate = async expression => {
    const result = await cdp.call('Runtime.evaluate', { expression, returnByValue: true }, sessionId);
    if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
    return result.result.value;
  };
  const folder = 'moving-route-checkpoints';
  await fs.mkdir(path.join(output, folder));
  const captures = [];
  for (;;) {
    if (Date.now() > deadline) throw new Error('Timed out: moving route');
    await poll();
    const state = await evaluate('(() => { const r = window.thrumRoute; return r ? { done: r.done, error: r.error, waiting: r.waiting } : null; })()');
    if (state?.error) throw new Error(`moving-route refused: ${state.error}`);
    if (state?.done) break;
    if (!state?.waiting) { await sleep(10); continue; }
    if (captures.some(capture => capture.name === state.waiting)) throw new Error(`moving-route held checkpoint ${state.waiting} twice`);
    const submittedPng = await evaluate('window.thrumCheckpointPng ?? null');
    if (submittedPng) {
      const checkpoint = JSON.parse(await evaluate('JSON.stringify(window.thrumRoute.checkpoints.at(-1))'));
      const png = Buffer.from(submittedPng.replace(/^data:image\/png;base64,/, ''), 'base64');
      if (sha(decodePng(png).rgba) !== checkpoint.sha256) throw new Error('Submitted checkpoint PNG changed a byte');
      await fs.mkdir(path.join(output, 'moving-route-submitted'), { recursive: true });
      await fs.writeFile(path.join(output, 'moving-route-submitted', `${state.waiting}.png`), png);
    }
    const clip = await evaluate(`(() => { const r = document.querySelector('canvas').getBoundingClientRect(); return { x: r.x + scrollX, y: r.y + scrollY, width: r.width, height: r.height, scale: 1 }; })()`);
    const image = await screenshot(cdp, sessionId, output, 'moving-route', { file: `${folder}/${state.waiting}.png`, clip });
    if (image.width !== route.render_extent[0] || image.height !== route.render_extent[1]) throw new Error(`moving-route: checkpoint ${state.waiting} captured ${image.width}x${image.height}, not the route extent`);
    captures.push({ name: state.waiting, label: 'Chrome presented canvas', ...image });
    await evaluate('window.thrumRoute.resume(), true');
  }
  const record = JSON.parse(await evaluate('JSON.stringify(window.thrumRoute)'));
  const names = route.checkpoints.map(checkpoint => checkpoint.name);
  if (JSON.stringify(captures.map(capture => capture.name)) !== JSON.stringify(names) || JSON.stringify(record.checkpoints.map(checkpoint => checkpoint.name)) !== JSON.stringify(names)) throw new Error(`moving-route checkpoints ${JSON.stringify(captures.map(capture => capture.name))} are not ${JSON.stringify(names)}`);
  const origin = route.origin_tick, last = origin + route.keys.at(-1).tick;
  for (let tick = origin; tick <= last; tick += 1) if (!record.samples[tick]) throw new Error(`moving-route: no sample for routed tick ${tick}`);
  await fs.writeFile(path.join(output, 'moving-route.record.json'), JSON.stringify(record, null, 2));
  if (mode === 'no-compile') {
    const [ready, finished] = record.compile_creations ?? [];
    if (record.header.reconstruction !== 'Taau' || !ready || !finished || ready.createShaderModule <= 0 ||
        ready.createComputePipeline + ready.createComputePipelineAsync <= 0 ||
        ready.createRenderPipeline + ready.createRenderPipelineAsync <= 0 ||
        JSON.stringify(ready) !== JSON.stringify(finished)) {
      throw new Error(`WebGPU creation across readiness: ${JSON.stringify(record.compile_creations)}`);
    }
  }
  if (mode === 'scale' || mode === 'g4-route') {
    if (record.header.reconstruction !== 'Taau' ||
        ['createTexture', 'createView', 'createBindGroup', 'createComputePipeline', 'createRenderPipeline']
          .some(method => record.creation_baseline[method] <= 0)) {
      throw new Error('Scale route needs TAAU and observed WebGPU creation hooks');
    }
    const changes = [];
    for (let tick = origin + 1; tick <= last; tick++) {
      const a = record.samples[tick - 1], b = record.samples[tick];
      if (String(a.render_extent) === String(b.render_extent)) continue;
      const [before, after] = record.creations[tick];
      if (!b.surface_presented || b.history_predecessor !== a.history_sample ||
          b.jitter_phase !== (a.jitter_phase + 1) % 32 || JSON.stringify(before) !== JSON.stringify(after)) {
        throw new Error(`Scale step ${tick} lost history, jitter continuity or creation invariance`);
      }
      changes.push({ tick, extent: b.render_extent, history: b.history_sample, predecessor: b.history_predecessor,
        jitter: b.jitter_phase, before, after });
    }
    const expected = [85, 75, 67, 50, 67, 75, 85, 100]
      .map(percent => route.render_extent.map(axis => Math.round(axis * percent / 100)));
    if (mode === 'scale' && JSON.stringify(changes.map(row => row.extent)) !== JSON.stringify(expected)) {
      throw new Error(`Unexpected sequence of scale steps ${JSON.stringify(changes)}`);
    }
    if (mode === 'g4-route') {
      if (JSON.stringify(record.creation_baseline) !== JSON.stringify(record.final_creations) ||
          !changes.length || Object.values(record.samples)
            .filter(sample => sample.tick >= origin && sample.tick <= last)
            .some(sample => sample.governor_scale == null ||
              !sample.render_extent.every((axis, index) => axis === Math.round(route.render_extent[index] * sample.governor_scale / 100)))) {
        throw new Error('G4 route created GPU resources after readiness or lost its governor');
      }
    }
    await fs.writeFile(path.join(output, 'scale-steps.json'), JSON.stringify(changes, null, 2));
  }
  return { file: files.movingRouteFile, sha256: sha(files.movingRoute), cooked, header: record.header, steps: record.steps.length, captures, compileCreations: record.compile_creations,
    slotWaitLimitMs: record.slot_wait_limit_ms, slotWaitMaxMs: record.slot_wait_max_ms,
    scope: 'Fresh route.html page with no requestAnimationFrame: the actual authored camera driven one fresh tick per step at the route phase from page clock origin 0, paced by one route-owned timer per step plus bounded slot-wait timers where no frame slot is free; checkpoint images are Chrome presented canvas compositor captures, not the submitted pre-display image; no timing or cadence claim' };
}

// Publish generation 2 of the watched valley copy, so the route page meets a store the route did not declare.
export async function publishSecondGeneration(source, output, timeout) {
  await stretchRock(source);
  await waitFor(async () => (await cookedHead(output)).generation === 2, timeout, 'cooked generation 2 published');
}

// Negative controls for the moving route. Each must end in the page's own refusal with the named reason; phi runs
// to completion with the wrong phase in its header, for the comparator to reject.
const movingControls = {
  'hidden-start': { refusal: /the page started hidden/ },
  hidden: { refusal: /the page was hidden during the route/ },
  clamp: { refusal: /clamped, overloaded or dropped/ },
  // A performance-stamped frame either moves authority off the route or leaves the next step behind the clock.
  edit: { refusal: /the committed tick moved from \d+ to \d+ outside the route's steps|clamped, overloaded or dropped/ },
  skip: { refusal: /clamped, overloaded or dropped|not the route extent/ },
  phi: { refusal: null },
  // Last: the checker's one cooked server stays at generation 2 afterwards.
  generation: { refusal: /generation/ },
};

export async function qualifyMovingControl(cdp, sessionId, targetId, poll, timeout, output, files, control, otherTarget) {
  const deadline = Date.now() + timeout;
  const expected = movingControls[control];
  const evaluate = async expression => {
    const result = await cdp.call('Runtime.evaluate', { expression, returnByValue: true }, sessionId);
    if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
    return result.result.value;
  };
  const evidence = { control };
  let injected = false;
  for (;;) {
    if (Date.now() > deadline) throw new Error(`Timed out: moving-route ${control} control`);
    await poll();
    const state = await evaluate('(() => { const r = window.thrumRoute; return r ? { done: r.done, error: r.error, waiting: r.waiting } : null; })()');
    if (state?.done) { evidence.error = state.error; break; }
    if (!state?.waiting) { await sleep(10); continue; }
    if (control === 'phi') {
      // Checkpoint images at the wrong phase, for the image side of the comparator.
      const folder = 'moving-route-phi-checkpoints';
      await fs.mkdir(path.join(output, folder), { recursive: true });
      const clip = await evaluate(`(() => { const r = document.querySelector('canvas').getBoundingClientRect(); return { x: r.x + scrollX, y: r.y + scrollY, width: r.width, height: r.height, scale: 1 }; })()`);
      (evidence.captures ??= []).push({ name: state.waiting, label: 'Chrome presented canvas', ...await screenshot(cdp, sessionId, output, 'moving-route-phi', { file: `${folder}/${state.waiting}.png`, clip }) });
    }
    if (!injected && ['hidden', 'clamp', 'edit', 'skip'].includes(control)) {
      injected = true;
      evidence.at = state.waiting;
      if (control === 'hidden') {
        ({ targetId: evidence.otherTarget } = await cdp.call('Target.createTarget', { url: 'about:blank' }));
        await cdp.call('Target.activateTarget', { targetId: evidence.otherTarget });
        evidence.hidden = await waitFor(async () => await evaluate('document.hidden') || undefined, 10000, 'route page hidden by another active tab');
      } else if (control === 'skip') {
        evidence.resized = await evaluate(`(() => { const c = document.querySelector('canvas'); c.width = ${files.movingRouteExtent[0] - 64}; return c.width; })()`);
      } else {
        const game = await existingGame(cdp, sessionId);
        if (control === 'clamp') evidence.frame = await game.invoke('game.frame(0); return true;');
        else {
          // Every route-owned edit must be refused, then a performance-stamped frame moves authority off the route.
          evidence.edits = {};
          for (const [name, call] of [['yaw', 'game.set_camera_yaw(0.3)'], ['pitch', 'game.set_camera_pitch(-0.1)'], ['time', 'game.set_time_of_day(0.5)'], ['controls', 'game.set_controls(1, 0)']]) {
            evidence.edits[name] = await game.invoke(`try { ${call}; return 'accepted'; } catch (error) { return String(error); }`);
            if (!/a moving route is installed/.test(evidence.edits[name])) throw new Error(`moving-route edit control: ${name} was not refused: ${evidence.edits[name]}`);
          }
          evidence.frame = await game.invoke('const now = performance.now(), next = game.route_step_ms(0.5); game.frame(now); return { now, next };');
        }
      }
    }
    await evaluate('window.thrumRoute.resume(), true');
  }
  if (otherTarget || evidence.otherTarget) {
    // Bring the route page back to the front, so the case ends on a visible page.
    await cdp.call('Target.closeTarget', { targetId: evidence.otherTarget ?? otherTarget });
    await cdp.call('Target.activateTarget', { targetId });
    await waitFor(async () => !(await evaluate('document.hidden')) || undefined, 10000, 'route page visible again');
    await poll();
  }
  delete evidence.otherTarget;
  if (expected.refusal) {
    if (!expected.refusal.test(evidence.error ?? '')) throw new Error(`moving-route ${control} control ended with ${JSON.stringify(evidence.error)}, not ${expected.refusal}: ${JSON.stringify(evidence)}`);
  } else {
    if (evidence.error) throw new Error(`moving-route ${control} control refused: ${evidence.error}`);
    const record = JSON.parse(await evaluate('JSON.stringify(window.thrumRoute)'));
    await fs.writeFile(path.join(output, `moving-route-${control}.record.json`), JSON.stringify(record, null, 2));
    evidence.header = record.header;
  }
  evidence.scope = `Negative control: ${control === 'phi' ? 'the route at phase 0.1 on Chrome only, for the comparator to reject' : `the route page must refuse (${expected.refusal})`}`;
  return evidence;
}

// One fresh page per checked-in showcase preset, as a person launches each stop. The checked-in
// files are the expectation: the web build must ship each one byte for byte and nothing else, so a
// missing or stale built preset fails before any page loads.
const routeSource = path.join(repo, 'tests/v1-game/params');
const routePreset = /^showcase-([a-z-]+)\.params\.json$/;
export async function routeStops(files, directory) {
  const presets = async folder => (await fs.readdir(folder)).filter(name => routePreset.test(name)).sort();
  const source = await presets(routeSource);
  if (!source.length) throw new Error(`No showcase-*.params.json presets in ${routeSource}`);
  const built = await presets(directory);
  const missing = source.filter(name => !built.includes(name));
  const extra = built.filter(name => !source.includes(name));
  if (missing.length || extra.length) throw new Error(`Web build route presets differ from the checked-in ones: missing ${JSON.stringify(missing)}, extra ${JSON.stringify(extra)}`);
  files.routeExpected = new Map();
  for (const name of source) {
    const expected = await fs.readFile(path.join(routeSource, name));
    const bytes = await fs.readFile(path.join(directory, name));
    if (sha(bytes) !== sha(expected)) throw new Error(`Web build ships a stale ${name}: ${sha(bytes)}, checked in ${sha(expected)}`);
    files.set(`/${name}`, { bytes, type: 'application/json', sha256: sha(bytes) });
    files.routeExpected.set(name, { bytes: expected, sha256: sha(expected) });
  }
  return source.map(name => `route-${routePreset.exec(name)[1]}`);
}

// Launch the cooked valley with a showcase preset in the URL. The page must report the file
// applied with nothing refused, show its values in the controls, hold the world paused and
// draw the cooked valley; three presents later the canvas is captured at a fixed tick.
export async function qualifyRoute(cdp, sessionId, poll, timeout, output, mode, file, files) {
  const deadline = Date.now() + timeout;
  const until = (check, description) => waitFor(check, Math.max(0, deadline - Date.now()), description);
  const source = files.routeExpected.get(file);
  if (!source || files.get(`/${file}`)?.sha256 !== source.sha256) throw new Error(`${mode}: served ${file} is not the checked-in preset`);
  const preset = JSON.parse(source.bytes.toString('utf8'));
  const expected = { hours: preset['sky.solar_time'] ?? 12, yaw: preset['camera.yaw'] ?? 0, pitch: preset['camera.pitch'] ?? 0 };
  if (preset['world.paused'] !== true) throw new Error(`${file} must pause the world`);
  const page = `({status:document.querySelector('#params-status').textContent,hidden:document.querySelector('#params').hidden,hours:document.querySelector('#solar-time').valueAsNumber,yaw:document.querySelector('#camera-yaw').valueAsNumber,pitch:document.querySelector('#camera-pitch').valueAsNumber,paused:document.querySelector('#pause-world').checked})`;
  const { startup, game } = await observeRouteStartup(cdp, sessionId, poll, deadline, mode, file);
  const applied = await until(async () => { await poll(); const value = await game.invoke(`return ${page};`); return value.status ? value : undefined; }, `${mode} parameter report`);
  if (applied.hidden || !new RegExp(`^${file.replaceAll('.', '\\.')}: \\d+ changed, \\d+ unchanged, 0 refused$`).test(applied.status)) throw new Error(`${mode}: parameter report wrong: ${applied.status}`);
  if (!applied.paused || Math.abs(applied.hours - expected.hours) > 0.0051 || Math.abs(applied.yaw - expected.yaw) > 0.5001 || Math.abs(applied.pitch - expected.pitch) > 0.5001) throw new Error(`${mode}: controls do not show the preset: ${JSON.stringify({ applied, expected })}`);
  const cookedStatus = async () => {
    const value = JSON.parse(await game.invoke('return game.cooked_status();') ?? 'null');
    if (value?.errors.length) throw new Error(`${mode}: cooked valley failed: ${JSON.stringify(value)}`);
    return value;
  };
  const drawn = await until(async () => { await poll(); const value = await game.read(); const cooked = await cookedStatus(); return value.paused && cooked?.drawn >= 1 ? { value, cooked } : undefined; }, `${mode} paused with the cooked valley drawn`);
  const read = async () => {
    const value = await game.read();
    if (!value.paused || field(value.report, 'ticks') !== field(drawn.value.report, 'ticks') || value.time !== drawn.value.time) throw new Error(`${mode}: world moved while paused`);
    if (value.fault || value.recovering || value.recoveryError) throw new Error(`${mode}: graphics fault during the route stop`);
    return value;
  };
  // The page may drain already accepted ticks as it pauses; record how far the clock moved.
  if (!(drawn.value.time >= expected.hours / 24 - 1e-6 && drawn.value.time < expected.hours / 24 + 30 / 18000)) throw new Error(`${mode}: game clock ignored the preset: ${drawn.value.time}`);
  const occlusion = await game.invoke('return JSON.parse(game.route_report(game.committed_tick())).ambient_occlusion;');
  const settleFrames = Math.max(3, occlusion?.settle_frames ?? 0);
  const settled = await until(async () => {
    await poll();
    const value = await read();
    return field(value.report, 'presented') >= field(drawn.value.report, 'presented') + settleFrames ? value : undefined;
  }, `${mode} ${settleFrames} presents after the cooked valley drew`);
  const exit = mode.startsWith('exit-stop-') ? await game.invoke('return JSON.parse(game.exit_status());') : undefined;
  if (exit && (exit.row_generation !== 1 || exit.active !== 10000 || exit.culling !== 'Frustum' || exit.in_view < 1)) {
    throw new Error(`${mode}: exit scene did not draw the cooked rows: ${JSON.stringify(exit)}`);
  }
  const backing = await game.invoke("const canvas = document.querySelector('#scene'); return [canvas.width, canvas.height];");
  if (backing[0] !== 1280 || backing[1] !== 720 || !settled.report.includes('extent=1280x720;')) {
    throw new Error(`${mode}: expected a 1280x720 route check backing and render extent, got ${backing.join('x')} and ${settled.report}`);
  }
  const clip = await game.invoke(`const r=document.querySelector('canvas').getBoundingClientRect();return {x:r.x+scrollX,y:r.y+scrollY,width:r.width,height:r.height,scale:1};`);
  if (![clip.x, clip.y, clip.width, clip.height].every(Number.isFinite) || clip.width <= 0 || clip.height <= 0) throw new Error(`${mode}: canvas screenshot clip unavailable`);
  const image = await screenshot(cdp, sessionId, output, mode, { file: `${mode}.png`, clip });
  const after = await read();
  const cooked = await cookedStatus();
  if (!(cooked?.drawn >= drawn.cooked.drawn)) throw new Error(`${mode}: cooked valley stopped drawing: ${JSON.stringify(cooked)}`);
  let submitted;
  if (exit) {
    await game.invoke('game.begin_submitted_capture(1);');
    const frame = await until(() => game.invoke(`
      const frame = game.next_submitted_image();
      if (frame) {
        game.end_submitted_capture();
        window.exitFixedPixels = frame.pixels;
        return { metadata: JSON.parse(frame.metadata), byteLength: frame.pixels.length,
          width: document.querySelector('canvas').width, height: document.querySelector('canvas').height };
      }
    `), `${mode} fixed submitted image`);
    if (!frame.metadata.surface_presented || frame.metadata.source_tick !== exit.tick || frame.byteLength !== frame.width * frame.height * 4) {
      throw new Error(`${mode}: wrong submitted frame identity ${JSON.stringify(frame.metadata)}`);
    }
    // Keep each DevTools reply below its message limit. Retain those exact
    // bytes from one render submission across all chunks.
    const pixels = Buffer.alloc(frame.byteLength);
    for (let offset = 0; offset < pixels.length; offset += 256 * 1024) {
      const end = Math.min(pixels.length, offset + 256 * 1024);
      const value = await game.invoke('return window.exitFixedPixels.subarray(args[0],args[1]).toBase64();', [offset, end]);
      const bytes = Buffer.from(value, 'base64');
      if (bytes.length !== end - offset) throw new Error(`${mode}: truncated submitted image chunk`);
      bytes.copy(pixels, offset);
    }
    await game.invoke('delete window.exitFixedPixels;');
    const name = `${mode}.rgba8`;
    await fs.writeFile(path.join(output, name), pixels);
    submitted = { file: name, sha256: sha(pixels), mode: 'fixed', width: frame.width, height: frame.height, ...frame.metadata };
  }
  return { file, preset, sha256: source.sha256, expected, applied, settled, after, cooked, startup, exit, submitted, backing, occlusion, settleFrames, image: { ...image, clip },
    scope: 'Fresh page launched with ?assets and ?params; preset applied with nothing refused, world paused at one tick and the cooked valley drawn before a canvas capture; startup records a polled bracket for navigation to the first cooked draw, not first-paint latency; no frame-time claim' };
}

export async function qualifyExitClauses(cdp, sessionId, poll, timeout, output, source, game) {
  const store = () => game.invoke('return JSON.parse(game.cooked_status());');
  const identity = () => game.invoke('return { origin: performance.timeOrigin, presents: Number(game.presented()), tick: Number(game.committed_tick()), paused: game.paused() };');
  const generation = expected => waitFor(async () => {
    await poll();
    const report = await store();
    if (report.errors.length) throw new Error(report.errors.join('\n'));
    const status = await game.invoke('return JSON.parse(game.exit_status());');
    return report.drawn === expected && status?.active === 10000 ? { ...report, status } : undefined;
  }, timeout, `cooked exit generation ${expected} drawn`);
  await generation(1);
  const { origin: pageOrigin } = await identity();
  const preset = await game.invoke('return document.querySelector("#params-status").textContent;');
  if (!/^showcase-noon\.params\.json: \d+ changed, \d+ unchanged, 0 refused$/.test(preset)) {
    throw new Error(`exit noon preset was not applied: ${preset}`);
  }
  await game.invoke(`
    const checkbox = document.querySelector('[data-control="profiler.enabled"] input');
    if (!checkbox.checked) checkbox.click();
  `);
  const scrub = [];
  for (const hours of [6.32, 12, 17.4, 18.48, 0, 12]) {
    await game.invoke(`
      const input = document.querySelector("#solar-time");
      input.value = args[0];
      input.dispatchEvent(new Event("input", { bubbles: true }));
    `, [hours]);
    const applied = await waitFor(async () => {
      await poll();
      const actual = await game.invoke('return game.time_of_day() * 24;');
      return Math.abs(actual - hours) <= 0.0051 ? { hours, observed: actual } : undefined;
    }, timeout, `exit time control at ${hours} h`);
    scrub.push(applied);
  }
  const profiler = await waitFor(async () => {
    await poll();
    const rows = await game.invoke(`
      return [...document.querySelectorAll('[data-control="profiler.rows"] tr')].map(
        row => [...row.cells].map(cell => cell.textContent.trim()));
    `);
    const fields = new Map(rows);
    return /median of latest [1-9]/.test(fields.get('Window') ?? '') &&
      fields.has('Callback interval') && rows.some(([name]) => name.startsWith('GPU ')) &&
      rows.every(row => row.length === 2 && row[1] && !/^(off|profiler off|waiting)/i.test(row[1]))
      ? rows : undefined;
  }, timeout, 'current profiler readings in the exit page');
  const take = async name => {
    const clip = await game.invoke(`const r=document.querySelector('canvas').getBoundingClientRect();
      return {x:r.x+scrollX,y:r.y+scrollY,width:r.width,height:r.height,scale:1};`);
    return screenshot(cdp, sessionId, output, 'exit-content', { file: `${name}.png`, clip });
  };
  await game.invoke(`
    const checkbox = document.querySelector('#pause-world');
    if (!checkbox.checked) checkbox.click();
  `);
  const pause = await identity();
  const held = await waitFor(async () => {
    await poll();
    const observed = await identity();
    return observed.paused && observed.presents >= pause.presents + 5 ? observed : undefined;
  }, timeout, 'paused exit after accepted steps have drained');
  const before = await take('before-edits');
  const edits = [];
  let previous = before;
  for (const [index, product] of ['mesh', 'texture'].entries()) {
    execFileSync('python3', ['scripts/edit_valley_content.py', source, product], { cwd: repo });
    const applied = await generation(index + 2);
    const admitted = await identity();
    await waitFor(async () => (await identity()).presents >= admitted.presents + 5, timeout, 'presents after the edit');
    const observed = await identity();
    if (observed.origin !== pageOrigin || !observed.paused || observed.tick !== held.tick) {
      throw new Error(`${product}: the exit page or its held world changed during the save`);
    }
    const image = await take(`after-${product}`);
    if (image.sha256 === previous.sha256) throw new Error(`${product}: the visible exit image did not change`);
    edits.push({ product, applied, observed, image });
    previous = image;
  }
  return { selections: await game.invoke('return JSON.parse(game.exit_selections());'),
    pageOrigin, preset, tickBeforeEdits: held.tick, scrub, profiler, before, edits };
}

// Startup proxy for one route page, observed on the page's own clock (performance.now(), milliseconds since its
// navigation started). The page fetches and attaches the cooked valley before it reports Running and starts its frame
// loop, so its two pre-loop labels ('Starting WebGPU…', 'Fetching the cooked valley…') prove nothing cooked is drawn.
// From the moment the page starts fetching the valley, the clock, status and cooked_status() are read in one call. The
// first draw lies between the last observation that establishes no draw (a pre-loop label, or a present
// cooked_status() with no generation drawn) and the first with one: the latter is an upper bound, and the gap is the
// observation granularity. A status-only read with any other label establishes nothing. If no observation establishes
// the lower bound, it is recorded as absent and navigation start (0) is the conservative bound, with no granularity.
// THRUM_ROUTE_OBSERVE_DELAY_MS, for testing that case only, delays the first observation of the route page and is
// recorded. This is a CDP polling proxy, not physical first-paint latency.
export async function observeRouteStartup(cdp, sessionId, poll, deadline, mode, file) {
  // Only the page's two exact pre-loop labels prove the frame loop has not started; any other status proves nothing.
  const classify = status => status === 'Starting WebGPU…' ? 'loading' : status === 'Fetching the cooked valley…' ? 'fetching'
    : /^Running/.test(status ?? '') ? 'running' : 'other';
  const observe = `JSON.stringify({now:performance.now(),origin:performance.timeOrigin,href:location.href,status:document.querySelector('#status')?.textContent ?? null})`;
  const delayMs = Number(process.env.THRUM_ROUTE_OBSERVE_DELAY_MS ?? 0);
  if (!Number.isSafeInteger(delayMs) || delayMs < 0 || delayMs > 10000) throw new Error('THRUM_ROUTE_OBSERVE_DELAY_MS must be 0..10000');
  const rows = [];
  let game, origin, lastWithout, firstWith, final, delayed = delayMs === 0, phases = {};
  while (!firstWith) {
    if (Date.now() > deadline) throw new Error(`Timed out: ${mode} first cooked draw`);
    await poll();
    if (!game) {
      const evaluated = await cdp.call('Runtime.evaluate', { expression: observe, returnByValue: true }, sessionId);
      if (evaluated.exceptionDetails) throw new Error(JSON.stringify(evaluated.exceptionDetails));
      const value = JSON.parse(evaluated.result.value);
      // Until the route page commits, the old document answers; its clock is not this page's.
      if (!value.href.includes(`params=${file}`)) { await sleep(5); continue; }
      if (!delayed) { delayed = true; await sleep(delayMs); continue; }
      if (origin === undefined) origin = value.origin;
      if (value.origin !== origin) throw new Error(`${mode}: page clock origin changed during startup`);
      const phase = classify(value.status);
      const preLoop = phase === 'loading' || phase === 'fetching';
      phases[phase] ??= value.now;
      // Only a pre-loop label establishes that nothing is drawn; a Running or other status may follow a draw.
      if (preLoop) lastWithout = value.now;
      rows.push({ now: value.now, phase, drawn: preLoop ? 0 : null });
      // The game exists once the page starts fetching the valley; find it then, well before the first draw.
      if (phase === 'loading') { await sleep(5); continue; }
      game = await existingGame(cdp, sessionId);
    }
    const value = await game.invoke(`return {now:performance.now(),origin:performance.timeOrigin,status:document.querySelector('#status')?.textContent ?? null,cooked:game.cooked_status()};`);
    if (origin === undefined) origin = value.origin;
    if (value.origin !== origin) throw new Error(`${mode}: page clock origin changed during startup`);
    const cooked = JSON.parse(value.cooked ?? 'null');
    if (cooked?.errors.length) throw new Error(`${mode}: cooked valley failed during startup: ${JSON.stringify(cooked)}`);
    const phase = classify(value.status);
    phases[phase] ??= value.now;
    // cooked_status().drawn is the generation drawn, null in a present report until the first is drawn: that report
    // establishes no draw. A pre-loop label proves it too; otherwise an absent report is unknown.
    // Rows use 0 for an established no-draw, the generation once drawn, and null for unknown.
    const drawn = cooked ? cooked.drawn ?? 0 : phase === 'loading' || phase === 'fetching' ? 0 : null;
    rows.push({ now: value.now, phase, drawn });
    if (drawn >= 1) { firstWith = value.now; final = cooked; } else { if (drawn === 0) lastWithout = value.now; await sleep(5); }
  }
  // Where the time went: the navigation, the Wasm and the cooked products, from the page's own timing entries.
  const timing = await game.invoke(`const nav=performance.getEntriesByType('navigation')[0];
    const pick=e=>({name:e.name,start:e.startTime,end:e.responseEnd,transfer:e.transferSize,decoded:e.decodedBodySize});
    const resources=performance.getEntriesByType('resource');
    const cooked=resources.filter(e=>!e.name.startsWith(location.origin));
    return {navigation:nav&&{responseEnd:nav.responseEnd,domContentLoaded:nav.domContentLoadedEventEnd,load:nav.loadEventEnd,transfer:nav.transferSize},
      wasm:resources.filter(e=>e.name.endsWith('/v1_game_bg.wasm')).map(pick),
      cooked:{count:cooked.length,start:Math.min(...cooked.map(e=>e.startTime)),end:Math.max(...cooked.map(e=>e.responseEnd)),
        sizes:'not exposed: the cooked server is cross-origin and sends no Timing-Allow-Origin; see uploadedBytes'}};`);
  const gaps = rows.slice(1).map((row, index) => row.now - rows[index].now);
  return {
    game,
    startup: {
      clock: 'page performance.now(), ms since navigation start; timeOrigin recorded', timeOrigin: origin,
      lowerObserved: lastWithout !== undefined, lowerMs: lastWithout ?? 0, upperMs: firstWith,
      granularityMs: lastWithout === undefined ? null : firstWith - lastWithout, observeDelayMs: delayMs,
      medianPollMs: gaps.sort((a, b) => a - b)[Math.floor(gaps.length / 2)] ?? null, polls: rows.length,
      phases, timing, uploadedBytes: final.uploadedBytes, rows,
      cache: 'HTTP cache disabled for the page (Network.setCacheDisabled); one fresh Chrome profile per checker run',
      scope: 'Headless CDP polling proxy for navigation to the first observed cooked draw, which lies between lowerMs and upperMs: the gap is the granularity when a lower observation exists; otherwise only the navigation-start bound holds. Not physical first-paint latency.',
    },
  };
}

// Field oracle views: headings all round, level and tilted down, at the paused tick.
const oracleViews = [-180, -135, -90, -45, 0, 45, 90, 135].flatMap(yaw => [[yaw, 0], [yaw, -25]]);

export async function captureFieldOracle(cdp, sessionId, poll, timeout, output, mode, onDestroy) {
  await waitFor(async () => /^Running/.test((await poll()).status ?? '') || undefined, timeout, `${mode} startup`);
  const game = await existingGame(cdp, sessionId);
  const first = await game.read();
  if (!first.paused) throw new Error(`${mode}: world not paused before the first frame`);
  const captures = [];
  for (const [yaw, pitch] of oracleViews) {
    const identity = await game.invoke('game.set_camera_yaw(args[0]);game.set_camera_pitch(args[1]);return game.begin_capture();',
      [yaw * Math.PI / 180, pitch * Math.PI / 180]);
    // Keep the finished pixels in the page and move them in bounded chunks;
    // one multi-megabyte DevTools message closes the connection.
    const length = await waitFor(async () => {
      await poll();
      return await game.invoke('const pixels=game.try_finish_capture();if(!pixels)return undefined;globalThis.__fieldOracle=pixels;return pixels.length;') ?? undefined;
    }, timeout, `${mode} capture yaw ${yaw} pitch ${pitch}`);
    const chunks = [];
    for (let offset = 0; offset < length; offset += 1 << 18) {
      chunks.push(Buffer.from(await game.invoke(`const part=globalThis.__fieldOracle.subarray(args[0],args[0]+${1 << 18});
        let text='';for(let i=0;i<part.length;i+=0x8000)text+=String.fromCharCode.apply(null,part.subarray(i,i+0x8000));return btoa(text);`, [offset]), 'base64'));
    }
    await game.invoke('delete globalThis.__fieldOracle;return true;');
    const pixels = Buffer.concat(chunks);
    if (pixels.length !== length) throw new Error(`${mode}: capture transfer lost bytes`);
    const name = `${mode}-yaw${yaw}-pitch${pitch}.rgba`;
    await fs.writeFile(path.join(output, name), pixels);
    captures.push({ yaw, pitch, identity, bytes: pixels.length, sha256: sha(pixels), file: name });
  }
  const last = await game.read();
  if (!last.paused || field(last.report, 'ticks') !== field(first.report, 'ticks')) throw new Error(`${mode}: world advanced during capture`);
  const ticks = new Set(captures.map(capture => /tick=(\d+)/.exec(capture.identity)?.[1]));
  if (ticks.size !== 1) throw new Error(`${mode}: captures span ticks ${[...ticks]}`);
  // The prepared renderer's mode and its read-back draw counts, so the oracle cannot compare Direct with Direct.
  const culling = /culling=(\w+)/.exec(last.report)?.[1];
  const drawn = /culling_drawn_p50=(\d+)/.exec(last.report)?.[1];
  const active = /culling_active=(\d+)/.exec(last.report)?.[1];
  const loss = mode === 'field-oracle-frustum' ? await fieldOracleLoss(cdp, sessionId, poll, timeout, game, onDestroy) : undefined;
  return { captures, culling, drawn: drawn && Number(drawn), active: active && Number(active), loss, scope: 'Paused field captured through the page at fixed views; equality is judged against the other culling mode' };
}

// A capture outstanding across an actual GPUDevice.destroy: frames run first so its readback can
// complete, then the loss signal refuses both finish and begin before replacement, and the
// replacement device captures afresh under a new generation.
export async function fieldOracleLoss(cdp, sessionId, poll, timeout, game, onDestroy) {
  const thrown = async source => game.invoke(`try{${source};return null;}catch(error){return String(error?.message??error);}`);
  const before = await game.invoke('return game.begin_capture();');
  // Animation frames keep polling the healthy device meanwhile, so the readback can complete.
  const presented = field((await game.read()).report, 'presented');
  await waitFor(async () => field((await game.read()).report, 'presented') >= presented + 4 || undefined, timeout, 'frames before oracle loss');
  const devices = await destroyActualDevice(cdp, sessionId, undefined, onDestroy);
  await waitFor(async () => (await game.read()).fault?.startsWith('Destroyed:') || undefined, timeout, 'oracle device destroyed');
  const finish = await thrown('game.try_finish_capture()');
  if (!/lost before the capture finished/.test(finish ?? '')) throw new Error(`Capture finished after loss: ${finish}`);
  const begin = await thrown('game.begin_capture()');
  if (!/device is lost/.test(begin ?? '')) throw new Error(`Capture began after loss: ${begin}`);
  const empty = await game.invoke('return game.try_finish_capture()===undefined;');
  if (!empty) throw new Error('A refused capture stayed outstanding');
  await game.invoke('document.querySelector("#restore-graphics").click();return true;');
  await waitFor(async () => { const value = await game.read(); return (!value.fault && !value.recovering && /^Running/.test((await poll()).status ?? '')) || undefined; }, timeout, 'oracle replacement device');
  const after = await game.invoke('return game.begin_capture();');
  const length = await waitFor(async () => { await poll(); return await game.invoke('const pixels=game.try_finish_capture();return pixels?pixels.length:undefined;') ?? undefined; }, timeout, 'replacement capture');
  const generation = identity => /generation=(\d+)/.exec(identity)?.[1];
  const tick = identity => /tick=(\d+)/.exec(identity)?.[1];
  if (generation(after) === generation(before) || tick(after) !== tick(before)) throw new Error(`Replacement capture identity: ${before} -> ${after}`);
  for (const objectId of [devices.device, devices.allDevices]) await cdp.call('Runtime.releaseObject', { objectId }, sessionId);
  return { before, finish, begin, after, bytes: length };
}

export async function compareFieldOracle(output, results) {
  const direct = results.find(result => result.case === 'field-oracle-direct')?.oracle;
  const culled = { Frustum: results.find(result => result.case === 'field-oracle-frustum')?.oracle, Occlusion: results.find(result => result.case === 'field-oracle-occlusion')?.oracle };
  if (!direct || !culled.Frustum || !culled.Occlusion) throw new Error('Field oracle needs all three culling modes');
  if (direct.culling !== 'Direct' || direct.drawn !== undefined) throw new Error(`Direct page reports ${direct.culling} with drawn ${direct.drawn}`);
  for (const [mode, page] of Object.entries(culled)) if (page.culling !== mode || !(page.drawn > 0 && page.drawn < page.active)) throw new Error(`${mode} page reports ${page.culling}, drawn ${page.drawn} of ${page.active}`);
  if (!(culled.Occlusion.drawn < culled.Frustum.drawn)) throw new Error(`Occlusion drew ${culled.Occlusion.drawn}, not fewer than Frustum's ${culled.Frustum.drawn}`);
  const views = [];
  for (const [index, reference] of direct.captures.entries()) {
    const view = { yaw: reference.yaw, pitch: reference.pitch, identity: reference.identity };
    for (const [mode, page] of Object.entries(culled)) {
      const capture = page.captures[index];
      const strip = identity => identity.replace(/;generation=\d+/, '');
      if (strip(reference.identity) !== strip(capture.identity) || reference.yaw !== capture.yaw || reference.pitch !== capture.pitch) throw new Error(`Field oracle views differ: ${JSON.stringify({ reference, capture })}`);
      let differing = 0;
      if (reference.sha256 !== capture.sha256) {
        const [a, b] = await Promise.all([reference.file, capture.file].map(file => fs.readFile(path.join(output, file))));
        for (let offset = 0; offset < Math.max(a.length, b.length); offset += 4) if (a.readUInt32LE(offset) !== b.readUInt32LE(offset)) differing++;
      }
      view[mode] = { equal: differing === 0, differing };
    }
    views.push(view);
  }
  const counts = mode => ({ drawn: culled[mode].drawn, active: culled[mode].active });
  const result = { case: 'field-oracle', views, culling: { direct: direct.culling, frustum: counts('Frustum'), occlusion: counts('Occlusion') }, scope: 'Chrome Frustum and Occlusion each against Chrome Direct, byte-equal RGBA8 captures at the same committed tick, view and extent; each view change leaves Occlusion one frame of stale history' };
  await fs.writeFile(path.join(output, 'field-oracle.json'), JSON.stringify(result, null, 2));
  const failing = views.filter(view => !view.Frustum.equal || !view.Occlusion.equal);
  if (failing.length) throw new Error(`Field oracle: a culled mode differs from Direct at ${JSON.stringify(failing)}`);
  console.log(`field-oracle: PASS ${views.length} views byte-equal for Frustum and Occlusion at ${views[0].identity}`);
  return result;
}


export async function checkShippingBoundary(cdp, origin, timeout, wasm) {
  const { targetId } = await cdp.call('Target.createTarget', { url: 'about:blank' });
  const { sessionId } = await cdp.call('Target.attachToTarget', { targetId, flatten: true });
  try {
    await cdp.call('Page.enable', {}, sessionId);
    await installWasmReceipt(cdp, sessionId);
    await cdp.call('Page.navigate', { url: origin + '/?extent-probe&qualify&pause-probe&resize-probe&overload-probe&diagnostic-clouds&field' }, sessionId);
    const evaluate = async (expression) => {
      const response = await cdp.call('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true }, sessionId);
      if (response.exceptionDetails) throw new Error(JSON.stringify(response.exceptionDetails));
      return response.result.value;
    };
    const status = await waitFor(async () => {
      const value = await evaluate("document.querySelector('#status')?.textContent");
      if (/fault/i.test(value)) throw new Error(value);
      if (/^Running the 10,000-entity/.test(value)) return value;
    }, timeout, 'normal scene with qualification query parameters present');
    const game = await existingGame(cdp, sessionId);
    const presented = await waitFor(
      () => game.invoke('const count = Number(game.presented()); return count >= 3 ? count : null;'),
      timeout, 'normal scene presented frames',
    );
    const exports = await evaluate(`(async () => {
      const bindings = await import('/v1_game.js');
      return {
        module: Object.keys(bindings).sort(),
        browserGame: Object.getOwnPropertyNames(bindings.BrowserGame.prototype).sort(),
        browserScene: Object.getOwnPropertyNames(bindings.BrowserScene.prototype).sort(),
        cookedValley: Object.getOwnPropertyNames(bindings.CookedValley.prototype).sort(),
        page: Object.getOwnPropertyNames(bindings.Page.prototype).sort(),
        globals: ['thrumExtentReport', 'thrumCloudCheck'].filter(name => name in window),
      };
    })()`);
    const wasmHash = await readWasmReceipt(cdp, sessionId, `${origin}/v1_game_bg.wasm`, wasm.sha256, wasm.bytes.length);
    const shippingModule = [
      'BrowserGame', 'BrowserScene', 'CookedValley', 'Page', 'create_browser_game',
      'create_route_game', 'create_scene', 'default', 'fetch_cooked_valley', 'initSync',
    ];
    const shippingGame = [
      '__destroy_into_raw', 'apply_parameters', 'apply_params', 'attach_cooked_valley',
      'committed_tick', 'constructor', 'control_changes', 'controlled_position', 'controls_json',
      'cooked_status', 'discard_route_samples_before', 'edit_control', 'exit_status', 'focus_lost',
      'frame', 'free', 'graphics_fault', 'graphics_recovery_error', 'install_route', 'key',
      'paused', 'presented', 'recover_graphics', 'recovering', 'report', 'request_graphics_recovery',
      'route_report', 'route_slot_ready', 'route_step_ms', 'set_camera_pitch', 'set_camera_yaw',
      'set_controls', 'set_paused', 'set_time_of_day', 'set_visible', 'time_of_day',
    ];
    const shippingPage = [
      '__destroy_into_raw', 'apply_parameters', 'apply_params', 'constructor', 'control_changes',
      'controls_json', 'edit_control', 'focus_lost', 'frame', 'free', 'graphics_fault',
      'graphics_recovery_error', 'key', 'paused', 'recover_graphics', 'recovering',
      'request_graphics_recovery', 'set_paused', 'set_visible',
    ];
    const shippingScene = [...shippingPage, 'report', 'title'].sort();
    const shippingValley = ['__destroy_into_raw', 'constructor', 'free', 'next_publication'];
    const facades = {
      browserGame: shippingGame, browserScene: shippingScene, cookedValley: shippingValley, page: shippingPage,
    };
    if (exports.globals.length || JSON.stringify(exports.module) !== JSON.stringify(shippingModule) ||
        Object.entries(facades).some(([name, methods]) => JSON.stringify(exports[name]) !== JSON.stringify(methods))) {
      throw new Error(`The normal build's JavaScript exports differ from the shipping API: ${JSON.stringify(exports)}`);
    }
    const compiled = await WebAssembly.compile(wasm.bytes);
    exports.wasm = WebAssembly.Module.exports(compiled).map(({ name }) => name).sort();
    for (const [facade, methods] of Object.entries(facades)) {
      const prefix = facade.toLowerCase() + '_';
      const actual = exports.wasm.filter(name => name.startsWith(prefix)).map(name => name.slice(prefix.length));
      const expected = methods.filter(name => !['__destroy_into_raw', 'constructor', 'free'].includes(name));
      if (JSON.stringify(actual) !== JSON.stringify(expected)) {
        throw new Error(`The normal build's Wasm exports differ from the ${facade} shipping API: ${JSON.stringify(actual)}`);
      }
    }
    const route = await evaluate("fetch('/route.html').then(response => response.text())");
    if (!route.includes('install_route') || /thrumRoute|thrumCheckpointPng|scale-proof|culling-proof|route_render_scale/.test(route)) {
      throw new Error('The normal route page is missing route support or contains qualification hooks');
    }
    const proofFiles = await evaluate(`Promise.all(['/capture.html', '/capture.mjs', '/temporal.html', '/moving-v1.json'].map(
      async path => [path, (await fetch(path)).status]))`);
    if (proofFiles.some(([, code]) => code !== 404)) throw new Error(`The normal bundle serves qualification files: ${JSON.stringify(proofFiles)}`);
    await game.setVisible(false);
    await cdp.call('Runtime.releaseObject', { objectId: game.objectId }, sessionId);
    await unloadGamePage(cdp, sessionId, timeout);
    return { case: 'shipping-boundary', status, presented, wasm_sha256: wasmHash, exports, proofFiles };
  } finally {
    await cdp.call('Target.closeTarget', { targetId });
  }
}

export async function qualifyExtent(cdp, origin, output, timeout, wasm) {
  const arms = [];
  for (const dpr of [1, 2]) {
    const { targetId } = await cdp.call('Target.createTarget', { url: 'about:blank' });
    const { sessionId } = await cdp.call('Target.attachToTarget', { targetId, flatten: true });
    const evaluate = async expression => {
      const response = await cdp.call('Runtime.evaluate', { expression, returnByValue: true }, sessionId);
      if (response.exceptionDetails) throw new Error(JSON.stringify(response.exceptionDetails));
      return response.result.value;
    };
    const read = () => evaluate(`(() => {
      const canvas = document.querySelector('#scene');
      if (!window.thrumExtentReport || !canvas) return null;
      const bounds = canvas.getBoundingClientRect();
      return {
        dpr: devicePixelRatio, css: [bounds.width, bounds.height],
        backing: [canvas.width, canvas.height], frame: window.thrumExtentReport(),
      };
    })()`);
    const setViewport = width => cdp.call('Emulation.setDeviceMetricsOverride', {
      width, height: 900, deviceScaleFactor: dpr, mobile: false,
    }, sessionId);
    const same = (a, b) => a[0] === b[0] && a[1] === b[1];
    const steady = async (before, label) => waitFor(async () => {
      const row = await read();
      if (!row || (before && same(row.backing, before))) return;
      const frames = row.frame.samples.filter(sample => sample.surface_presented && same(sample.render_extent, row.backing));
      if (frames.length < 2) return;
      if (row.dpr !== dpr || !same(row.backing, row.css.map(n => Math.round(n * dpr))) ||
          !same(row.backing, row.frame.extent) || row.frame.reconstruction !== 'Taau') {
        throw new Error(`DPR ${dpr} ${label}: canvas, surface and GPU frame grids disagree`);
      }
      return { css: row.css, backing: row.backing, surface: row.frame.extent, frames: frames.slice(0, 2),
        prepare_ms: row.frame.resize_prepare_ms, generation: row.frame.generation };
    }, timeout, `DPR ${dpr} ${label} submissions`);
    try {
      await cdp.call('Page.enable', {}, sessionId);
      await installWasmReceipt(cdp, sessionId);
      await setViewport(720);
      await cdp.call('Page.navigate', { url: `${origin}/?extent-probe&reconstruction=taau` }, sessionId);
      const initial = await steady(null, 'initial');
      const wasmHash = await readWasmReceipt(cdp, sessionId, `${origin}/v1_game_bg.wasm`, wasm.sha256, wasm.bytes.length);
      await setViewport(869);
      const resized = await steady(initial.backing, 'resized');
      const [first, second] = resized.frames;
      if (initial.frames[1].history_predecessor === 0 || first.history_predecessor !== 0 ||
          second.history_predecessor !== first.history_sample || first.submission + 1 !== second.submission ||
          resized.generation !== initial.generation || !Number.isFinite(resized.prepare_ms)) {
        throw new Error(`DPR ${dpr}: resize did not reset exactly the first new-grid frame: ${JSON.stringify(resized)}`);
      }
      arms.push({ dpr, wasm_sha256: wasmHash, initial, resized });
    } finally {
      await cdp.call('Target.closeTarget', { targetId });
    }
  }
  const record = {
    case: 'extent', target: 'chrome-webgpu', arms,
    commit: execFileSync('git', ['rev-parse', 'HEAD'], { cwd: repo, encoding: 'utf8' }).trim(),
  };
  await fs.writeFile(path.join(output, 'extent.json'), JSON.stringify(record, null, 2) + '\n');
  return record;
}

