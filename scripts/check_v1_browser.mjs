#!/usr/bin/env node
// Actual built-game qualification, not display cadence or a performance measurement.
import fs from 'node:fs/promises';
import { qualifyRainValley } from './check_rain_valley_browser.mjs';
import { prepareLent } from './check_lent_browser.mjs';
import { prepareMeshRows } from './check_mesh_rows_browser.mjs';
import { checkContentEdits, loadContentEdits } from './check_content_edits_browser.mjs';
import { qualifyTaau, taauCases } from './check_taau_browser.mjs';
import { qualifyTemporal } from './check_temporal_browser.mjs';
import { qualifySpriteCrisp, qualifySpriteField, qualifySprites } from './check_sprites_browser.mjs';
import { qualifyInterfaceModal } from './check_interface_modal_browser.mjs';
import { qualifyInterfaceStatus } from './check_interface_status_browser.mjs';
import { qualifyInterfaceText } from './check_interface_text_browser.mjs';
import { qualifyInterface } from './check_interface_browser.mjs';
import { installWasmReceipt, readWasmReceipt } from './wasm_receipt.mjs';
import { qualifyEnvironment, qualifyEnvironmentParity, qualifyEnvironmentCost } from './check_environment_browser.mjs';
import { cloudCases, cloudObserver, qualifyClouds } from './check_clouds_browser.mjs';
import { createServer } from 'node:http';
import { spawn, execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import zlib from 'node:zlib';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { CHANNEL } from './rust_compiler.mjs';

import {
  Cdp, repo, sleep, sha, setInterrupted, getInterrupted, waitFor, assets, addSnippets, serve, hardware,
  solidPng, encodePng, serveCooked, stretchRock, existingGame, queryActualDevices,
  destroyActualDevice, destroyRetainedDevice, watchDeviceCalls, armDeviceCalls, lostDeviceCalls,
  gameView, injectCanvasFailure, readCanvasInjection, decodePng, changedFraction, screenshot,
  unloadGamePage, releaseGameGraphics,
} from './check_v1_browser_device.mjs';
import {
  qualifyGovernor, qualifyGovernorRefresh, qualifyGovernorRate, movingRouteFiles, cookedHead,
  qualifyMovingRoute, publishSecondGeneration, qualifyMovingControl, routeStops, qualifyRoute,
  qualifyExitClauses, observeRouteStartup, captureFieldOracle, fieldOracleLoss, compareFieldOracle,
  checkShippingBoundary, qualifyExtent,
} from './check_v1_browser_routes.mjs';
const cases = ['temporal', 'effect-state', 'environment-off-parity', 'environment-cost', 'environment', 'normal', 'pause', 'resize', 'overload', 'input', 'controls', 'tabs', 'params', 'device-loss', 'late-device-loss', 'device-recovery', 'device-recovery-retry', 'device-recovery-acquire', 'sky-reflections', 'valley', 'valley-recovery', 'valley-late-attach', 'material', 'material-disabled', 'field', 'field-direct', 'field-occlusion', 'field-oracle', 'route', 'moving-route', 'moving-route-controls', 'g4-route'];
const configureFailureSentinel = 'THRUM_CONFIGURE_FAILURE';
const acquireFailureSentinel = 'THRUM_ACQUIRE_ONCE';
cases.push('lent-products');
cases.push('mesh-rows');
cases.push('effect-after-opaque', 'effect-tick', 'effect-simulate-draw');
cases.push('exit-scene', 'exit-sweep', 'exit-stops', 'exit-clauses', 'extent');
cases.push('route-diagnostic', 'scale', 'governor', 'no-compile');
cases.push('shipping-boundary', 'rain');
cases.push('interface-stage', 'interface-stage-cost', 'interface-text', 'interface-text-visual', 'interface-status', 'interface-status-cost', 'interface-modal');
cases.push('sprites-2d', 'sprites-2d-cost', 'sprites-field', 'sprites-field-cost', 'sprites-crisp', 'sprite-sheets');
cases.push(...taauCases);
let mixedOracle = false;
for (const signal of ['SIGINT', 'SIGTERM']) process.on(signal, () => { setInterrupted(new Error(signal)); });

function options(args) {
  const result = { case: 'all', 'web-root': 'target/v1-game-web', cook: 'target/debug/thrum-cook', 'assets-source': 'tests/v1-game/assets/showcase', chrome: '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', 'timeout-ms': 90000 };
  for (let i = 0; i < args.length; i++) {
    if (args[i] === '--help') return null;
    if (args[i] === '--verify-owned-shutdown') {
      result.verifyOwnedShutdown = true;
      continue;
    }
    const key = args[i].slice(2);
    if (!args[i].startsWith('--') || !['case', 'web-root', 'chrome', 'output', 'timeout-ms', 'cook', 'assets-source'].includes(key) || !args[i + 1]) throw new Error(`Unknown or incomplete argument: ${args[i]}`);
    result[key] = args[++i];
  }
  if (result.case === 'field-mixed-oracle') result.mixedOracle = true, result.case = 'field-oracle';
  if (result.case !== 'all' && result.case !== 'content-edits' && !cases.includes(result.case) && !cloudCases.includes(result.case) && !Object.hasOwn(movingControls, result.case.replace(/^moving-route-/, ''))) throw new Error(`Unknown case: ${result.case}`);
  result['timeout-ms'] = Number(result['timeout-ms']);
  if (!Number.isSafeInteger(result['timeout-ms']) || result['timeout-ms'] < 10000 || result['timeout-ms'] > 600000) throw new Error('--timeout-ms must be 10000..600000 per case');
  return result;
}

async function qualifyControls(cdp, sessionId, poll, timeout) {
  const deadline = Date.now() + timeout;
  const until = (check, description) => waitFor(check, Math.max(0, deadline - Date.now()), description);
  const evaluate = async expression => {
    const result = await cdp.call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true }, sessionId);
    if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
    return result.result.value;
  };
  await until(async () => /^Running/.test((await poll()).status ?? ''), 'continuous demo startup');
  const game = await existingGame(cdp, sessionId);
  const snapshots = {};
  const read = async name => {
    const state = await poll();
    if (!/^Running/.test(state.status ?? '')) throw new Error(`Continuous demo stopped: ${state.status}`);
    const value = await game.read();
    if (!Number.isFinite(field(value.report, 'ticks'))) throw new Error('Public world tick unavailable');
    snapshots[name] = value;
    return value;
  };
  const hold = async (name, base, paused, presents, milliseconds) => {
    const start = Date.now();
    return until(async () => {
      const value = await read(name);
      if (value.paused !== paused || field(value.report, 'ticks') !== field(base.report, 'ticks')) throw new Error(`World tick or pause preference changed during ${name}: baseline=${JSON.stringify(base)} observed=${JSON.stringify(value)}`);
      return Date.now() - start >= milliseconds && field(value.report, 'presented') >= field(base.report, 'presented') + presents ? value : undefined;
    }, name);
  };
  const clickPause = () => evaluate('document.querySelector("#pause-world").click()');
  const pauseAndSettle = async name => {
    await clickPause();
    const requested = await read(`${name}Requested`);
    // This game's eight-update queue drains in two capped callbacks. Observe
    // three actual presents before the hold check instead of assuming a sleep
    // gave the browser enough callbacks to drain already accepted work.
    return until(async () => {
      const value = await read(name);
      return value.paused && field(value.report, 'presented') >= field(requested.report, 'presented') + 3 ? value : undefined;
    }, `${name} accepted-work drain`);
  };
  const firstPause = await pauseAndSettle('firstPause');
  await hold('pauseWithPresentation', firstPause, true, 12, 600);
  await evaluate('document.querySelector("[data-sky=sunrise]").click();const solar=document.querySelector("#solar-time");solar.value=18.48;solar.dispatchEvent(new Event("input",{bubbles:true}));document.querySelector("#camera-yaw").focus()');
  const before = await evaluate('Number(document.querySelector("#camera-yaw").value)');
  const yawStep = await evaluate('Number(document.querySelector("#camera-yaw").step)');
  for (const type of ['keyDown', 'keyUp']) await cdp.call('Input.dispatchKeyEvent', { type, key: 'ArrowRight', code: 'ArrowRight', windowsVirtualKeyCode: 39 }, sessionId);
  const after = await evaluate('Number(document.querySelector("#camera-yaw").value)');
  const edited = await hold('edited', firstPause, true, 24, 350);
  if (!Number.isFinite(yawStep) || yawStep <= 0 || Math.abs(after - before - yawStep) > 1e-6 || !Number.isFinite(edited.time) || Math.abs(edited.time - 18.48 / 24) > 1e-6) throw new Error(`Paused camera/solar controls did not apply: yaw ${before} -> ${after}; expected ${before + yawStep}; solar ${edited.time}; expected ${18.48 / 24}`);
  await game.setVisible(false);
  await hold('hiddenPaused', firstPause, true, 0, 350);
  await game.setVisible(true);
  const shown = await read('shown');
  await hold('shownStillPaused', firstPause, true, field(shown.report, 'presented') - field(firstPause.report, 'presented') + 12, 350);
  await game.setVisible(false);
  await clickPause();
  await hold('hiddenResume', firstPause, false, 0, 350);
  await game.setVisible(true);
  await until(async () => {
    const value = await read('resumed');
    return !value.paused && field(value.report, 'ticks') > field(firstPause.report, 'ticks');
  }, 'visible resume advances world');
  const secondPause = await pauseAndSettle('secondPause');
  const complete = await until(async () => {
    const value = await read('complete');
    if (!value.paused || field(value.report, 'ticks') !== field(secondPause.report, 'ticks')) throw new Error('Re-paused world advanced during continuous presentation');
    return value.complete && field(value.report, 'samples') === 600 && field(value.report, 'presented') >= 650 ? value : undefined;
  }, 'continuous presentation beyond 600 GPU samples');
  if (field(complete.report, 'overload_events') !== 0) throw new Error('Manual pause/visibility composition caused overload');
  // The browser view on its own: a step-0 slider is continuous, and every element id a control
  // would emit (its own and a slider's value id) is reserved against other controls, in either
  // order, and against the page's elements; a clash is refused once and not drawn.
  const view = await evaluate(`(async () => {
    const { mountControls } = await import("/thrum-controls.js");
    const control = (key, kind = "slider") => ({ key, kind, group: "", label: key, min: 0, max: 1, step: 0, value: kind === "text" ? "" : 0.5, text: "0.50" });
    const mount = (...list) => {
      const errors = [];
      const box = document.createElement("div");
      const view = mountControls(box, JSON.stringify({ controls: list }),
        { edit() {}, changes() {}, onError: (error) => errors.push(String(error.message)) });
      return { view, errors, rows: box.querySelectorAll(".tc-row").length, ids: [...box.querySelectorAll("[id]")].map((node) => node.id) };
    };
    const continuous = mount(control("sky.a"));
    const input = continuous.view.element("sky.a");
    input.value = 0.37;
    const pairs = {
      underscore: mount(control("sky.a_b"), control("sky_a.b")),
      valueFirst: mount(control("sky.a"), control("sky.a_value", "text")),
      valueSecond: mount(control("sky.a_value", "text"), control("sky.a")),
      page: mount(control("params.status", "text")),
    };
    return { step: input.step, value: input.valueAsNumber, pairs: Object.fromEntries(Object.entries(pairs).map(([name, { errors, rows, ids }]) => [name, { errors, rows, ids }])) };
  })()`);
  if (view.step !== 'any' || Math.abs(view.value - 0.37) > 1e-9) throw new Error(`A step-0 slider is not continuous: ${JSON.stringify(view)}`);
  const refused = (name, rows, fragment) => {
    const pair = view.pairs[name];
    if (pair.rows !== rows || pair.errors.length !== 1 || !pair.errors[0].includes(fragment) || new Set(pair.ids).size !== pair.ids.length) throw new Error(`Control ids (${name}) were not reserved: ${JSON.stringify(pair)}`);
  };
  refused('underscore', 1, '"sky-a-b" is already control sky.a_b');
  refused('valueFirst', 1, 'control sky.a_value cannot be drawn: its element id "sky-a-value" is already control sky.a');
  refused('valueSecond', 1, 'control sky.a cannot be drawn: its element id "sky-a-value" is already control sky.a_value');
  refused('page', 0, '"params-status" is already an element');
  return { snapshots, rangeKeyboard: { before, after }, view };
}

// Activate another real tab. No visibility overrides or direct lifecycle calls.
async function qualifyTabs(cdp, sessionId, targetId, poll, timeout, snapshots) {
  const deadline = Date.now() + timeout;
  const until = (check, description) => waitFor(check, Math.max(0, deadline - Date.now()), description);
  await until(async () => /^Running/.test((await poll()).status ?? ''), 'tab lifecycle startup');
  const game = await existingGame(cdp, sessionId);
  const observation = `{...${gameState},hidden:document.hidden,now:performance.now()}`;
  await game.invoke(`
    document.addEventListener('visibilitychange', () => {
      globalThis.__thrumTabBoundary = ${observation};
    }, {capture: true});
  `);
  const observe = async expression => {
    const state = await poll();
    if (!/^Running/.test(state.status ?? '')) throw new Error(`Tab lifecycle stopped: ${state.status}`);
    return game.invoke(`return ${expression};`);
  };
  const read = () => observe(observation);
  const counter = (state, key) => {
    const value = field(state.report, key);
    if (!Number.isFinite(value)) throw new Error(`Missing ${key} in tab lifecycle report`);
    return value;
  };
  const same = (left, right, keys) => keys.every(key => counter(left, key) === counter(right, key));
  const keyD = type => cdp.call('Input.dispatchKeyEvent', { type, key: 'd', code: 'KeyD', windowsVirtualKeyCode: 68 }, sessionId);
  const visible = async () => {
    const value = await read();
    return !value.hidden ? value : undefined;
  };
  const { targetId: other } = await cdp.call('Target.createTarget', { url: 'about:blank', background: true });
  try {
    await cdp.call('Target.activateTarget', { targetId });
    snapshots.initial = await until(visible, 'game tab initially visible');
    await keyD('keyDown');
    snapshots.moving = await until(async () => {
      const value = await visible();
      return value && playerX(value) > playerX(snapshots.initial) + 0.01 ? value : undefined;
    }, 'held movement before switching tabs');
    const switchTab = async (target, hidden, description) => {
      const before = await read();
      await cdp.call('Target.activateTarget', { targetId: target });
      return until(async () => {
        const { value, edge } = await observe(`{value:${observation},edge:globalThis.__thrumTabBoundary}`);
        return value.hidden === hidden && edge?.hidden === hidden && edge.now >= before.now ?
          { value, edge } : undefined;
      }, description);
    };
    const hiddenCounters = ['ticks', 'callbacks', 'presented', 'refused_ticks'];
    const unchangedWhileHidden = (left, right) => left.paused === right.paused &&
      left.time === right.time && same(left, right, hiddenCounters);
    const hide = async name => {
      const { value: start, edge } = await switchTab(other, true, `${name} document becomes hidden`);
      snapshots[`${name}Start`] = start;
      snapshots[`${name}Boundary`] = edge;
      if (!unchangedWhileHidden(edge, start)) {
        throw new Error(`Game advanced during its hidden visibility event: ${name}`);
      }
      await sleep(900);
      const end = await read();
      snapshots[`${name}End`] = end;
      if (!end.hidden || !unchangedWhileHidden(start, end)) {
        throw new Error(`Game advanced while its tab was hidden: ${name}`);
      }
      return end;
    };
    const show = async (hidden, name) => {
      const { value, edge } = await switchTab(targetId, false, 'game tab becomes visible again');
      snapshots[name] = value;
      snapshots[`${name}Boundary`] = edge;
      if (!unchangedWhileHidden(hidden, edge)) throw new Error(`Game advanced before its visible return event: ${name}`);
      return edge;
    };
    const hidden = await hide('runningHidden');
    if (hidden.paused) throw new Error('Hiding the tab changed manual pause preference');
    const shownEdge = await show(hidden, 'shown');
    const resumed = snapshots.resumed = await until(async () => {
      const value = await visible();
      return value && counter(value, 'ticks') > counter(hidden, 'ticks') + 8 &&
        counter(value, 'presented') >= counter(hidden, 'presented') + 3 ? value : undefined;
    }, 'simulation and presentation resume');
    const admitted = counter(resumed, 'ticks') - counter(hidden, 'ticks');
    const refused = counter(resumed, 'refused_ticks') - counter(hidden, 'refused_ticks');
    // Allow the eight ticks already accepted before the tab was hidden.
    const visibleTickBound = Math.ceil((resumed.now - shownEdge.now) * 60 / 1000) + 8;
    if (admitted + refused > visibleTickBound) throw new Error('Tab return replayed hidden time');
    if (!(Math.abs(playerX(resumed) - playerX(hidden)) <= 0.001)) throw new Error('Tab return left held movement latched');
    if (resumed.paused) throw new Error('Tab return changed manual pause preference');
    await game.invoke('document.querySelector("#pause-world").click();');
    const requested = await read();
    snapshots.paused = await until(async () => {
      const value = await visible();
      // Each callback can drain only one accepted tick under the work slice.
      // Drain the full eight-tick queue before measuring the paused endpoint.
      return value?.paused && counter(value, 'callbacks') >= counter(requested, 'callbacks') + 8 &&
        counter(value, 'presented') >= counter(requested, 'presented') + 3 ? value : undefined;
    }, 'manual pause settles before another tab switch');
    const pausedHidden = await hide('pausedHidden');
    if (!pausedHidden.paused || !same(snapshots.paused, pausedHidden, ['ticks'])) {
      throw new Error('Hiding a manually paused tab changed authority or pause preference');
    }
    await show(pausedHidden, 'pausedShown');
    snapshots.pausedReturn = await until(async () => {
      const value = await visible();
      return value && counter(value, 'presented') >= counter(pausedHidden, 'presented') + 3 ? value : undefined;
    }, 'paused tab presents after return');
    if (!snapshots.pausedReturn.paused || snapshots.pausedReturn.time !== pausedHidden.time ||
        !same(pausedHidden, snapshots.pausedReturn, ['ticks', 'refused_ticks'])) {
      throw new Error('Returning to a manually paused tab advanced authority');
    }
  } finally {
    try {
      await cdp.call('Target.activateTarget', { targetId });
      await keyD('keyUp');
    } finally {
      await cdp.call('Target.closeTarget', { targetId: other });
    }
  }
}

// A parameter file applies through the page: valid entries move the controls and the game,
// a typo is explained with the nearest key, and the reload button applies an edited file.
async function qualifyParams(cdp, sessionId, poll, timeout, files, output) {
  const deadline = Date.now() + timeout;
  const until = (check, description) => waitFor(check, Math.max(0, deadline - Date.now()), description);
  const page = `({status:document.querySelector('#params-status').textContent,hidden:document.querySelector('#params').hidden,hours:document.querySelector('#solar-time').valueAsNumber,label:document.querySelector('#solar-time-value').textContent,paused:document.querySelector('#pause-world').checked})`;
  const evaluate = async expression => {
    const result = await cdp.call('Runtime.evaluate', { expression, returnByValue: true }, sessionId);
    if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
    return result.result.value;
  };
  await until(async () => /^Running/.test((await poll()).status ?? ''), 'params demo startup');
  const game = await existingGame(cdp, sessionId);
  const first = await until(async () => { await poll(); const value = await evaluate(page); return value.status ? value : undefined; }, 'first parameter report');
  if (first.hidden || !first.status.startsWith('case.params.json: 2 changed, 0 unchanged, 1 refused') || !first.status.includes('did you mean "camera.yaw"')) throw new Error(`Parameter report wrong: ${first.status}`);
  if (first.hours !== 17.9 || first.label !== '17:54' || !first.paused) throw new Error(`Parameter file did not move the controls: ${JSON.stringify(first)}`);
  const held = await until(async () => { await poll(); const value = await game.read(); return value.paused ? value : undefined; }, 'parameter pause');
  // The pause drains already accepted ticks, so the clock may pass the file's time by a few ticks.
  await screenshot(cdp, sessionId, output, 'params-diagnostic');
  if (!(held.time >= 17.9 / 24 - 1e-6 && held.time < 17.9 / 24 + 30 / 18000)) throw new Error(`Game clock ignored the file: ${held.time}`);
  const bytes = Buffer.from('{"sky.solar_time": 6.5, "world.paused": true}');
  files.set('/case.params.json', { bytes, type: 'application/json', sha256: sha(bytes) });
  await evaluate('document.querySelector("#reload-params").click()');
  const second = await until(async () => { await poll(); const value = await evaluate(page); return value.status.startsWith('case.params.json: 1 changed, 1 unchanged, 0 refused') ? value : undefined; }, 'reloaded parameter report');
  const reloaded = await game.read();
  if (second.label !== '06:30' || Math.abs(reloaded.time - 6.5 / 24) > 1e-6) throw new Error(`Reload did not apply: ${JSON.stringify({ second, time: reloaded.time })}`);
  // The page combines ?assets with ?params: the cooked valley is drawn too.
  const cooked = JSON.parse(await game.invoke('return game.cooked_status();') ?? 'null');
  if (!cooked || !(cooked.drawn >= 1) || cooked.errors.length) throw new Error(`Cooked valley not drawn with ?params: ${JSON.stringify(cooked)}`);
  return { first, second, time: reloaded.time, cooked };
}

async function qualifyDeviceLoss(cdp, sessionId, poll, timeout, late, onDestroy) {
  const deadline = Date.now() + timeout;
  const until = (check, description) => waitFor(check, Math.max(0, deadline - Date.now()), description);
  await until(async () => /^Running/.test((await poll()).status ?? ''), 'loss demo startup');
  const game = await existingGame(cdp, sessionId);
  const snapshots = {};
  const read = async name => {
    await poll();
    const value = await game.read(); snapshots[name] = value; return value;
  };
  await until(async () => {
    const value = await read('beforeLoss');
    return Number.isFinite(playerX(await poll())) && (late ? value.complete : field(value.report, 'presented') >= 12);
  }, late ? 'healthy profile completes before loss' : 'healthy views before loss');
  await destroyActualDevice(cdp, sessionId, undefined, onDestroy);
  const fault = await until(async () => {
    const value = await read('lossObserved');
    return value.fault?.startsWith('Destroyed:') && /^Graphics fault: Destroyed:/.test((await poll()).status ?? '') ? value : undefined;
  }, 'persistent device-loss status');
  const assertStoppedGpu = value => {
    if (value.fault !== fault.fault || field(value.report, 'presented') !== field(fault.report, 'presented') || field(value.report, 'samples') !== field(fault.report, 'samples')) throw new Error(`Lost GPU was used or first fault changed: ${JSON.stringify(value)}`);
  };
  for (const type of ['keyDown', 'keyUp']) {
    const before = await poll();
    await cdp.call('Input.dispatchKeyEvent', { type, code: 'KeyD', key: 'd', windowsVirtualKeyCode: 68 }, sessionId);
    if (type === 'keyDown') {
      snapshots.inputStart = { x: playerX(before) };
      await new Promise(resolve => setTimeout(resolve, 700));
    }
  }
  await until(async () => {
    const value = await read('runningAfterLoss'); assertStoppedGpu(value);
    return field(value.report, 'ticks') > field(fault.report, 'ticks') + 5 && playerX(await poll()) > snapshots.inputStart.x + 0.01;
  }, 'same world and input advance after actual device loss');
  const clickPause = async () => {
    const result = await cdp.call('Runtime.evaluate', { expression: 'document.querySelector("#pause-world").click()' }, sessionId);
    if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
  };
  await clickPause();
  const requested = await read('pauseRequested');
  const paused = await until(async () => {
    const value = await read('pausedAfterLoss'); assertStoppedGpu(value);
    return value.paused && field(value.report, 'callbacks') >= field(requested.report, 'callbacks') + 3 ? value : undefined;
  }, 'accepted ticks drain without GPU');
  await until(async () => {
    const value = await read('heldPause'); assertStoppedGpu(value);
    if (field(value.report, 'ticks') !== field(paused.report, 'ticks')) throw new Error('Paused lost-GPU world advanced');
    return field(value.report, 'callbacks') >= field(paused.report, 'callbacks') + 12;
  }, 'lost-GPU pause holds through ongoing callbacks');
  await game.setVisible(false);
  await clickPause();
  const hidden = await read('hiddenResume');
  await sleep(350);
  const stillHidden = await read('hiddenHeld'); assertStoppedGpu(stillHidden);
  if (stillHidden.paused || field(stillHidden.report, 'ticks') !== field(hidden.report, 'ticks')) throw new Error('Lost GPU hidden gap advanced authority');
  await game.setVisible(true);
  await until(async () => {
    const value = await read('resumedAfterLoss'); assertStoppedGpu(value);
    return !value.paused && field(value.report, 'ticks') > field(paused.report, 'ticks') + 5;
  }, 'lost-GPU visibility resume without GPU polling');
  const beforeDelay = await read('beforeOverload');
  await cdp.call('Runtime.evaluate', { expression: '(()=>{const end=performance.now()+250;while(performance.now()<end){}return true;})()' }, sessionId);
  await until(async () => {
    const value = await read('overloadAfterLoss'); assertStoppedGpu(value);
    return field(value.report, 'overload_events') > field(beforeDelay.report, 'overload_events') && field(value.report, 'refused_ticks') > field(beforeDelay.report, 'refused_ticks');
  }, 'lost-GPU clock overload remains explicit');
  const finalState = await read('final'); assertStoppedGpu(finalState);
  if (late && !snapshots.beforeLoss.complete) throw new Error('Late loss did not follow profile completion');
  return { snapshots, scope: 'Actual GPUDevice.destroy; authority/input/pause/hooks/overload stay live; no graphics reconstruction' };
}

// Decode an 8-bit, non-interlaced RGB or RGBA PNG (Chrome's screenshots) to RGBA rows.
async function qualifyMaterialDisabled(cdp, sessionId, poll, timeout, files) {
  const deadline = Date.now() + timeout;
  const left = () => Math.max(0, deadline - Date.now());
  await waitFor(async () => /^Running/.test((await poll()).status ?? ''), left(), 'default page startup');
  const game = await existingGame(cdp, sessionId);
  const drawn = await waitFor(async () => {
    await poll();
    const text = await game.invoke('return game.cooked_status();');
    const value = text && JSON.parse(text);
    return value?.drawn != null && value.submittedFrames > 120 ? value : undefined;
  }, left(), 'cooked valley drawn on the default page');
  const evidence = { cooked: drawn };
  evidence.exports = await game.invoke('return ["reload_material", "material_report"].filter(name => typeof game[name] === "function");');
  evidence.materialHidden = await game.invoke('return document.querySelector("#material").hidden;');
  evidence.materialRequests = files.requested?.get('/case.material.wgsl') ?? 0;
  if (evidence.exports.length || !evidence.materialHidden || evidence.materialRequests) throw new Error(`The default page started material work: ${JSON.stringify(evidence)}`);
  evidence.final = await game.read();
  evidence.scope = 'Default page loaded with ?material=: no material exports, controls or hook fetch';
  return evidence;
}

async function qualifyMaterial(cdp, sessionId, poll, timeout, files, output, evidence, onDestroy) {
  const deadline = Date.now() + timeout;
  const until = (check, description) => waitFor(check, Math.max(0, deadline - Date.now()), description);
  const evaluate = async expression => {
    const result = await cdp.call('Runtime.evaluate', { expression, returnByValue: true, awaitPromise: true }, sessionId);
    if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
    return result.result.value;
  };
  const materialStatus = () => evaluate('document.querySelector("#material-status").textContent');
  const serve = source => { const bytes = Buffer.from(source); files.set('/case.material.wgsl', { bytes, type: 'text/plain; charset=utf-8', sha256: sha(bytes) }); };
  const awaitStatus = (pattern, description) => until(async () => { await poll(); const text = await materialStatus(); return pattern.test(text) ? text : undefined; }, description);
  await until(async () => /^Running/.test((await poll()).status ?? ''), 'material demo startup');
  const game = await existingGame(cdp, sessionId);
  if (!(await game.invoke('return typeof game.reload_material === "function";'))) throw new Error('The material case needs the development page: build it with tests/v1-game/web/build.sh --dev and pass its v1-game-web-dev folder as --web-root');
  evidence.statuses = {};
  evidence.statuses.initial = await awaitStatus(/material 1 \(case\.material\.wgsl\) installed/, 'initial identity hook drawn');
  const cooked = JSON.parse(await game.invoke('return game.cooked_status();') ?? 'null');
  if (!cooked || !(cooked.drawn >= 1) || cooked.errors.length) throw new Error(`Cooked valley not drawn: ${JSON.stringify(cooked)}`);
  await game.invoke('document.querySelector("[data-sky=noon]").click();document.querySelector("#scene-view").click();if(!game.paused())document.querySelector("#pause-world").click();return true;');
  await until(async () => (await game.read()).paused, 'paused world');
  const clip = await evaluate('(()=>{const r=document.querySelector("canvas").getBoundingClientRect();return {x:r.x,y:r.y,width:r.width,height:r.height,scale:1};})()');
  const settle = async () => {
    const start = field((await game.read()).report, 'presented');
    await until(async () => { await poll(); return field((await game.read()).report, 'presented') >= start + 8; }, 'eight presents');
  };
  const capture = async name => {
    await settle();
    const shot = await screenshot(cdp, sessionId, output, name, { clip, file: `material-${name}.png` });
    (evidence.captures ??= []).push(shot);
    return decodePng(await fs.readFile(path.join(output, shot.file)));
  };
  const identity = await capture('identity');

  // A visible valid reload through the real button, with the page's animation-frame intervals.
  await evaluate(`(()=>{const log=window.__materialFrames={intervals:[],marks:{}};let last;const tick=t=>{if(last!==undefined)log.intervals.push(t-last);last=t;if(!log.stop)requestAnimationFrame(tick);};requestAnimationFrame(tick);return true;})()`);
  await until(async () => { await poll(); return (await evaluate('window.__materialFrames.intervals.length')) >= 90; }, 'frames before the reload');
  // The shipped moss hook, made unique per run (a sub-visible change to the moss colour) so the
  // browser's and the system's shader caches cannot serve a compile from an earlier run.
  const nonce = 1 + Math.floor(Math.random() * 9000);
  const mossSource = (await fs.readFile(path.join(repo, 'tests/v1-game/materials/moss.material.wgsl'), 'utf8')).replace('vec3(0.10, 0.22, 0.05)', `vec3(0.10, 0.22, ${(0.05 + nonce * 1e-6).toFixed(6)})`);
  if (!mossSource.includes(`${(0.05 + nonce * 1e-6).toFixed(6)}`)) throw new Error('Moss hook no longer has the colour the case varies');
  serve(mossSource);
  await evaluate('window.__materialFrames.marks.request=window.__materialFrames.intervals.length;document.querySelector("#reload-material").click();true');
  evidence.statuses.moss = await awaitStatus(/material 2 \(case\.material\.wgsl\) installed/, 'moss hook drawn');
  await evaluate('window.__materialFrames.marks.promoted=window.__materialFrames.intervals.length;true');
  await until(async () => { await poll(); return (await evaluate('window.__materialFrames.intervals.length-window.__materialFrames.marks.promoted')) >= 90; }, 'frames after the reload');
  const frames = await evaluate('(()=>{window.__materialFrames.stop=true;return window.__materialFrames;})()');
  const span = (from, to) => { const values = frames.intervals.slice(from, to); const sorted = [...values].sort((a, b) => a - b); return { frames: values.length, medianMs: sorted[sorted.length >> 1], worstMs: sorted[sorted.length - 1] }; };
  const timing = /call ([\d.]+) ms, prepare ([\d.]+) ms, eligible ([\d.]+) ms, drawn ([\d.]+) ms/.exec(evidence.statuses.moss);
  evidence.reload = {
    engineMs: timing && { call: Number(timing[1]), prepare: Number(timing[2]), eligible: Number(timing[3]), drawn: Number(timing[4]) },
    before: span(0, frames.marks.request), during: span(frames.marks.request, frames.marks.promoted + 1), after: span(frames.marks.promoted + 1),
    scope: 'Headless Chrome, shared contended GPU, one run; requestAnimationFrame intervals of the page, including the fetch of the hook',
  };
  const moss = await capture('moss');
  evidence.mossChanged = changedFraction(identity, moss);
  if (!(evidence.mossChanged > 0.02)) throw new Error(`Valid reload was not visible: ${evidence.mossChanged}`);

  // A refused hook: the diagnostic names the hook's file and line, and the last pixels stay.
  serve(materialHooks.misspelt);
  await evaluate('document.querySelector("#reload-material").click();true');
  evidence.statuses.refused = await awaitStatus(/material 3 refused/, 'misspelt hook refused');
  if (!evidence.statuses.refused.includes('case.material.wgsl:3:21:')) throw new Error(`Refusal did not name the hook's file, line and column: ${evidence.statuses.refused}`);
  const refused = await capture('refused');
  evidence.refusedChanged = changedFraction(moss, refused);
  if (evidence.refusedChanged > 0.002) throw new Error(`Refused hook changed the pixels: ${evidence.refusedChanged}`);

  // A device replaced while a reload is outstanding: the request and the destruction run in one
  // task, so the candidate cannot publish; the replacement draws the last accepted hook.
  const prototype = await cdp.call('Runtime.evaluate', { expression: 'GPUDevice.prototype' }, sessionId);
  const { objects } = await cdp.call('Runtime.queryObjects', { prototypeObjectId: prototype.result.objectId }, sessionId);
  await cdp.call('Runtime.releaseObject', { objectId: prototype.result.objectId }, sessionId);
  const selected = await cdp.call('Runtime.callFunctionOn', { objectId: objects.objectId,
    functionDeclaration: 'function(){if(this.length!==1)throw new Error(`Expected one actual GPUDevice, found ${this.length}`);return this[0];}' }, sessionId);
  if (selected.exceptionDetails || !selected.result.objectId) throw new Error('Unique current GPUDevice unavailable');
  onDestroy();
  const outstanding = await cdp.call('Runtime.callFunctionOn', { objectId: selected.result.objectId, returnByValue: true,
    functionDeclaration: 'function(games,source){const serial=games[0].reload_material("case.material.wgsl",source);this.destroy();return serial;}',
    arguments: [{ objectId: game.objectId }, { value: materialHooks.green }] }, sessionId);
  if (outstanding.exceptionDetails || outstanding.result.value !== 4) throw new Error(`Outstanding reload not requested: ${JSON.stringify(outstanding)}`);
  await until(async () => (await game.read()).fault?.startsWith('Destroyed:') && await game.invoke('const button=document.querySelector("#restore-graphics");return !button.hidden&&!button.disabled;'), 'device destroyed with a reload outstanding');
  // A reload requested after the loss is observed is refused and calls nothing on the lost device;
  // the next reload on the replacement then takes serial 5.
  await watchDeviceCalls(cdp, sessionId, selected.result.objectId);
  await armDeviceCalls(cdp, sessionId, selected.result.objectId);
  evidence.afterLossRefusal = await game.invoke('try{game.reload_material("case.material.wgsl",args[0]);return null;}catch(error){return String(error?.message??error);}', [materialHooks.green]);
  if (evidence.afterLossRefusal !== 'graphics device is lost') throw new Error(`Reload after loss was not refused: ${evidence.afterLossRefusal}`);
  await game.invoke('document.querySelector("#restore-graphics").click();return true;');
  evidence.statuses.retired = await awaitStatus(/material 4 was prepared for a replaced device/, 'outstanding reload retired');
  await until(async () => { const value = await game.read(); return !value.fault && !value.recovering && /^Running/.test((await poll()).status ?? ''); }, 'replacement device drawing');
  // The accepted hook draws again only once it has validated on the new device.
  evidence.statuses.restored = await awaitStatus(/case\.material\.wgsl: the accepted material draws again/, 'accepted hook restored after validation');
  evidence.lostDeviceCalls = await lostDeviceCalls(cdp, sessionId, selected.result.objectId);
  const restored = await capture('restored');
  evidence.restoredChanged = changedFraction(moss, restored);
  if (evidence.restoredChanged > 0.002) throw new Error(`Replacement device did not draw the accepted hook: ${evidence.restoredChanged}`);
  await destroyRetainedDevice(cdp, sessionId, selected.result.objectId);
  await cdp.call('Runtime.releaseObject', { objectId: objects.objectId }, sessionId);

  // The replacement device takes new reloads.
  serve(materialHooks.green);
  await evaluate('document.querySelector("#reload-material").click();true');
  evidence.statuses.green = await awaitStatus(/material 5 \(case\.material\.wgsl\) installed/, 'green hook drawn on the replacement device');
  const green = await capture('green');
  evidence.greenChanged = changedFraction(moss, green);
  if (!(evidence.greenChanged > 0.02)) throw new Error(`Reload on the replacement device was not visible: ${evidence.greenChanged}`);
  evidence.final = await game.read();
  evidence.scope = 'Explicit material reloads on the cooked valley through the page; one actual GPUDevice.destroy with a reload outstanding, then a reload after the observed loss refused with no call on the lost device; frame intervals are contended headless observations';
}

async function qualifyDeviceRecovery(cdp, sessionId, poll, timeout, evidence, onDestroy, mode, capturePhase) {
  const failFirst = mode === 'device-recovery-retry';
  const loseDrawable = mode === 'device-recovery-acquire';
  const deadline = Date.now() + timeout;
  const until = (check, description) => waitFor(check, Math.max(0, deadline - Date.now()), description);
  await until(async () => /^Running/.test((await poll()).status ?? ''), 'recovery demo startup');
  const game = await existingGame(cdp, sessionId); // Retain this exact BrowserGame through both replacements.
  let lastTick = 0, devices, expectedRecoveryFailure = false;
  const read = async name => {
    await poll();
    const value = await game.read(); evidence.snapshots[name] = value;
    const tick = field(value.report, 'ticks');
    if (!Number.isFinite(tick) || tick < lastTick || !Number.isFinite(playerX(value))) throw new Error('World identity/position reset or became unavailable');
    lastTick = tick;
    if (value.recoveryError && !expectedRecoveryFailure) throw new Error(`Graphics replacement failed: ${value.recoveryError}`);
    return value;
  };
  const clickPause = () => game.invoke('document.querySelector("#pause-world").click();return true;');
  const pauseAndSettle = async name => {
    await clickPause(); const requested = await read(`${name}Requested`);
    return until(async () => {
      const value = await read(name);
      return value.paused && field(value.report, 'callbacks') >= field(requested.report, 'callbacks') + 3 ? value : undefined;
    }, `${name} accepted-work drain`);
  };
  // The recovered device both renders (capture oracle) and presents (canvas screenshot) the camera
  // and time changed during loss. A and A2 are observed with no view edit on the replacement device,
  // so only what reconstruction kept can appear in them; then B1/B2 each undo one edit, and C
  // restores both and must return to A. The control-model read below cannot prove the render side.
  const retainedView = async (round, generation, preLoss, editedYaw) => {
    const view = await gameView(game);
    if (Math.abs(view.yaw - editedYaw) > 0.01 || Math.abs(view.hours - 18.48) > 0.01) throw new Error(`Recovered game lost the edited view: ${JSON.stringify(view)}`);
    const clip = await game.invoke('const r=document.querySelector("canvas").getBoundingClientRect();return {x:r.x,y:r.y,width:r.width,height:r.height,scale:1};');
    const shot = async () => Buffer.from((await cdp.call('Page.captureScreenshot', { format: 'png', clip, captureBeyondViewport: true }, sessionId)).data, 'base64');
    const presents = async count => {
      const start = field((await read(`view${round}`)).report, 'presented');
      await until(async () => field((await read(`view${round}`)).report, 'presented') >= start + count, `view${round} presents`);
    };
    // `edit` is [yaw, hours] sent through the page's controls, or null to observe without an edit.
    const state = async (name, edit) => {
      if (edit) await game.invoke('for(const [selector,value] of [["#camera-yaw",args[0]],["#solar-time",args[1]]]){const input=document.querySelector(selector);input.value=value;input.dispatchEvent(new Event("input",{bubbles:true}));}return true;', edit);
      let previous, image, presented = 0;
      for (;;) {
        await presents(2); presented += 2;
        image = await shot();
        if (previous && previous.equals(image)) break;
        if (presented >= 30) throw new Error(`view${round} ${name}: presented frames did not converge in 30 presents`);
        previous = image;
      }
      const identity = await game.invoke('return game.begin_capture();');
      if (Number(/generation=(\d+)/.exec(identity)?.[1]) !== generation) throw new Error(`view${round} ${name}: capture from generation ${identity}, expected ${generation}`);
      const bytes = await until(async () => {
        await poll();
        return await game.invoke('const pixels=game.try_finish_capture();if(!pixels)return undefined;globalThis.__viewPixels=pixels;return pixels.length;') ?? undefined;
      }, `view${round} ${name} capture`);
      const digest = await cdp.call('Runtime.evaluate', { awaitPromise: true, returnByValue: true,
        expression: 'crypto.subtle.digest("SHA-256",globalThis.__viewPixels).then(d=>{delete globalThis.__viewPixels;return [...new Uint8Array(d)].map(b=>b.toString(16).padStart(2,"0")).join("");})' }, sessionId);
      if (digest.exceptionDetails || typeof digest.result.value !== 'string' || !bytes) throw new Error(`view${round} ${name}: capture digest unavailable`);
      const oracle = digest.result.value;
      const file = `${evidence.prefix}-view${round}-${name}.png`;
      if (['A', 'B1', 'B2'].includes(name)) await fs.writeFile(path.join(evidence.output, file), image);
      const after = await read(`view${round}${name}`);
      if (!after.paused || after.fault) throw new Error(`view${round} ${name}: world resumed or device faulted`);
      return { identity, oracle, screenshot: sha(image), presented, ...(['A', 'B1', 'B2'].includes(name) ? { file } : {}) };
    };
    const A = await state('A', null), A2 = await state('A2', null);
    const B1 = await state('B1', [Math.round(preLoss.yaw), 18.48]), B2 = await state('B2', [editedYaw, 12]);
    const C = await state('C', [editedYaw, 18.48]), C2 = await state('C2', null);
    const result = { preLoss, editedYaw, states: { A, A2, B1, B2, C, C2 } };
    (evidence.retainedViewAttempts ??= []).push(result);
    const judge = kind => {
      const repeats = A[kind] === A2[kind] && C[kind] === C2[kind];
      return { repeats, returns: A[kind] === C[kind], cameraRetained: A[kind] !== B1[kind], timeRetained: A[kind] !== B2[kind] };
    };
    result.oracle = judge('oracle');
    result.screenshot = judge('screenshot');
    const passes = verdict => verdict.repeats && verdict.returns && verdict.cameraRetained && verdict.timeRetained;
    if (!passes(result.oracle)) throw new Error(`view${round}: capture oracle does not show the retained view: ${JSON.stringify(result.oracle)}`);
    // A converged screenshot can be a compositor repeat of an old frame, so a presented claim needs
    // the full screenshot verdict; anything less is recorded as unqualified, never as a pass.
    if (result.screenshot.repeats) {
      if (!passes(result.screenshot)) throw new Error(`view${round}: presented frames do not show the retained view: ${JSON.stringify(result.screenshot)}`);
      result.presented = 'pass';
      result.presentedClaim = 'presented frames show the retained camera and time';
    } else {
      result.presented = 'unqualified';
      result.presentedClaim = 'not claimed: presented screenshots did not repeat (possible compositor repeat)';
    }
    return result;
  };
  await until(async () => field((await read('initial')).report, 'presented') >= 12, 'healthy views before recovery');
  for (let round = 1; round <= (failFirst || loseDrawable ? 1 : 2); round++) {
    const before = await read(`beforeLoss${round}`);
    const extent = await poll();
    if (!(extent.width > 0 && extent.height > 0)) throw new Error('Healthy canvas has no extent');
    if (before.fault || before.recovering || field(before.report, 'generation') !== round || field(before.report, 'recovered') !== round - 1) throw new Error('Unexpected graphics generation before loss');
    // A pre-loss solar time distinct from the 18.48 edited during loss, set while healthy.
    await game.invoke('const solar=document.querySelector("#solar-time");solar.value=12;solar.dispatchEvent(new Event("input",{bubbles:true}));return true;');
    const preLoss = await gameView(game);
    if (Math.abs(preLoss.hours - 12) > 0.01) throw new Error(`Pre-loss solar time not applied: ${JSON.stringify(preLoss)}`);
    devices = await destroyActualDevice(cdp, sessionId, devices?.allDevices, onDestroy);
    evidence.destroyedDeviceCounts.push(devices.count);
    const lost = await until(async () => {
      const value = await read(`lost${round}`);
      return value.fault?.startsWith('Destroyed:') && /^Graphics fault: Destroyed:/.test((await poll()).status ?? '') ? value : undefined;
    }, `generation${round} actual device loss`);
    if (failFirst) await capturePhase('lost');
    await watchDeviceCalls(cdp, sessionId, devices.device);
    await armDeviceCalls(cdp, sessionId, devices.device);
    // Turn the camera through the real control while the device is lost.
    const editedYaw = ((Math.round(preLoss.yaw) + 40 + 180) % 360) - 180;
    await game.invoke('const yaw=document.querySelector("#camera-yaw");yaw.value=args[0];yaw.dispatchEvent(new Event("input",{bubbles:true}));return true;', [editedYaw]);
    const lostView = await gameView(game);
    if (Math.abs(lostView.yaw - editedYaw) > 0.01) throw new Error(`Camera edit refused while lost: ${JSON.stringify(lostView)}`);
    const assertUnavailable = value => {
      if (value.fault !== lost.fault || field(value.report, 'generation') !== round || field(value.report, 'presented') !== field(lost.report, 'presented') || field(value.report, 'samples') !== field(lost.report, 'samples')) throw new Error('Unavailable generation performed GPU work or changed identity');
    };
    await game.invoke('game.set_controls(1,0);return true;');
    await until(async () => {
      const value = await read(`lostInput${round}`); assertUnavailable(value);
      return field(value.report, 'ticks') >= field(lost.report, 'ticks') + 6 && playerX(value) > playerX(lost) + 0.01;
    }, 'input advances the same lost-GPU world');
    const paused = await pauseAndSettle(`paused${round}`); assertUnavailable(paused);
    let injection;
    if (failFirst) {
      injection = await injectCanvasFailure(cdp, sessionId, 'configure', configureFailureSentinel);
      expectedRecoveryFailure = true;
    } else if (loseDrawable) {
      injection = await injectCanvasFailure(cdp, sessionId, 'getCurrentTexture', acquireFailureSentinel);
    }
    // First replacement also covers a zero-extent ready-candidate deferral.
    // Batch edits immediately after the REAL button click, before detached
    // preparation microtasks can complete. No production test hook is installed.
    const request = await game.invoke(`
      const button=document.querySelector('#restore-graphics');
      if(button.hidden||button.disabled)throw new Error('Restore button unavailable');
      button.click();const pending=game.recovering();
      ${round === 1 ? "document.querySelector('canvas').width=0;document.querySelector('canvas').height=0;" : ''}
      game.set_paused(false,performance.now());game.set_controls(1,0);
      ${round === 2 ? 'game.set_paused(true,performance.now());' : ''}
      const solar=document.querySelector('#solar-time');solar.value=18.48;solar.dispatchEvent(new Event('input',{bubbles:true}));
      return {pending,buttonDisabled:button.disabled,snapshot:${gameState}};`);
    evidence.snapshots[`requested${round}`] = request;
    if (!request.pending || !request.buttonDisabled || field(request.snapshot.report, 'recovery_attempts') !== round) throw new Error('Restore button did not admit one asynchronous attempt');
    let retained = request.snapshot;
    if (failFirst) {
      await until(async () => {
        const value = await read('configurePending'); assertUnavailable(value);
        if (!value.recovering) throw new Error('Zero-extent replacement stopped preparing before configure injection');
        return field(value.report, 'callbacks') >= field(request.snapshot.report, 'callbacks') + 3;
      }, 'pending configure attempt with ongoing CPU callbacks');
      await capturePhase('pending');
      await game.invoke('document.querySelector("canvas").width=args[0];document.querySelector("canvas").height=args[1];return true;', [extent.width, extent.height]);
      const expectedError = 'replacement canvas configuration did not become usable';
      const failed = await until(async () => {
        const value = await read('configureFailed'); assertUnavailable(value);
        if (value.recovering) return undefined;
        if (value.recoveryError !== expectedError || field(value.report, 'recovery_attempts') !== 1 || field(value.report, 'recovered') !== 0) throw new Error('Injected configure failure was not retained as a failed attempt');
        return value;
      }, 'injected configure failure ends the first attempt');
      evidence.configureInjection = await readCanvasInjection(cdp, sessionId, injection);
      if (evidence.configureInjection.hits !== 1 || !evidence.configureInjection.restored) throw new Error('Configure wrapper did not throw once and restore itself');
      if (!await game.invoke('const button=document.querySelector("#restore-graphics");return !button.hidden&&!button.disabled;')) throw new Error('Failed attempt did not offer an enabled retry button');
      await capturePhase('failed');
      await until(async () => {
        const value = await read('inputAfterFailure'); assertUnavailable(value);
        if (value.recovering || value.recoveryError !== expectedError || value.paused) throw new Error('Failed attempt lost its diagnostic or changed play state');
        return field(value.report, 'ticks') >= field(failed.report, 'ticks') + 6 && playerX(value) > playerX(failed) + 0.01;
      }, 'failed replacement keeps world and input live without GPU work');
      await pauseAndSettle('pausedAfterFailure');
      const retry = await game.invoke(`
        const button=document.querySelector('#restore-graphics');button.click();
        game.set_paused(false,performance.now());game.set_controls(1,0);game.set_paused(true,performance.now());
        const solar=document.querySelector('#solar-time');solar.value=18.48;solar.dispatchEvent(new Event('input',{bubbles:true}));
        return {pending:game.recovering(),buttonDisabled:button.disabled,snapshot:${gameState}};`);
      evidence.snapshots.retryRequested = retry;
      if (!retry.pending || !retry.buttonDisabled || retry.snapshot.recoveryError || field(retry.snapshot.report, 'recovery_attempts') !== 2) throw new Error('Real-button retry did not clear failure and admit one new attempt');
      expectedRecoveryFailure = false;
      retained = retry.snapshot;
    } else if (round === 1) {
      const pending = await until(async () => {
        const value = await read('zeroExtentPending'); assertUnavailable(value);
        if (!value.recovering) throw new Error('Zero-extent candidate published before a valid surface');
        return field(value.report, 'callbacks') >= field(request.snapshot.report, 'callbacks') + 6 && field(value.report, 'ticks') >= field(paused.report, 'ticks') + 4 && playerX(value) > playerX(paused) + 0.01 ? value : undefined;
      }, 'CPU input and clock continue during zero-extent preparation');
      if (pending.paused) throw new Error('Pending recovery ignored explicit resume');
      await pauseAndSettle('pendingPause');
      retained = await game.invoke(`
        const solar=document.querySelector('#solar-time');solar.value=18.48;solar.dispatchEvent(new Event('input',{bubbles:true}));
        document.querySelector('canvas').width=args[0];document.querySelector('canvas').height=args[1];return ${gameState};`,
      [extent.width, extent.height]);
    }
    evidence.snapshots[`retained${round}`] = retained;
    const targetGeneration = round + 1 + Number(failFirst);
    const targetAttempts = round + Number(failFirst);
    const ready = await until(async () => {
      const value = await read(`restored${round}`);
      if (!value.paused || field(value.report, 'ticks') !== field(retained.report, 'ticks') || Math.abs(playerX(value) - playerX(retained)) > 0.001 || Math.abs(value.time - retained.time) > 1e-6) throw new Error('Replacement restarted or changed paused world/player/solar state');
      if (value.recovering && field(value.report, 'generation') === round) { assertUnavailable(value); return undefined; }
      if (value.fault || field(value.report, 'generation') !== targetGeneration || field(value.report, 'recovered') !== round || field(value.report, 'recovery_attempts') !== targetAttempts) throw new Error('Replacement completion/generation mismatch');
      if (value.recovering) return undefined; // Published generation awaits its first actual present call.
      return field(value.report, 'presented') >= field(lost.report, 'presented') + 12 && field(value.report, 'samples') >= 12 && /^Running/.test((await poll()).status ?? '') ? value : undefined;
    }, `new generation${targetGeneration} presents and collects fresh samples`);
    if (loseDrawable) {
      evidence.acquireInjection = await readCanvasInjection(cdp, sessionId, injection);
      if (evidence.acquireInjection.hits !== 1 || !evidence.acquireInjection.restored || evidence.acquireInjection.configures !== 2) throw new Error('Expected one acquire exception bounded by the first configure and one reconfigure on the same candidate');
    }
    if (!await game.invoke('const button=document.querySelector("#restore-graphics");return button.hidden&&!button.disabled;')) throw new Error('Restore button did not return to healthy state');
    if (failFirst) await capturePhase('restored');
    (evidence.lostDeviceCalls ??= []).push(await lostDeviceCalls(cdp, sessionId, devices.device));
    (evidence.retainedView ??= []).push(await retainedView(round, targetGeneration, preLoss, editedYaw));
    await destroyRetainedDevice(cdp, sessionId, devices.device);
    await until(async () => {
      const value = await read(`oldDeviceRecheck${round}`);
      if (value.fault || value.recovering || field(value.report, 'generation') !== targetGeneration || !value.paused || field(value.report, 'ticks') !== field(ready.report, 'ticks')) throw new Error('Retained old device refaulted or changed the new generation');
      return field(value.report, 'presented') >= field(ready.report, 'presented') + 6;
    }, 'healthy new generation survives re-destroy of retained old device');
    await clickPause();
    await until(async () => {
      const value = await read(`resumed${round}`);
      return !value.paused && field(value.report, 'ticks') >= field(ready.report, 'ticks') + 6 && playerX(value) > playerX(ready) + 0.01;
    }, 'held controls survive GPU replacement');
    const released = await game.invoke(`game.set_controls(0,0);return ${gameState};`);
    await until(async () => {
      const value = await read(`released${round}`);
      if (Math.abs(playerX(value) - playerX(released)) > 0.001) throw new Error('Released controls moved the actor');
      return field(value.report, 'ticks') >= field(released.report, 'ticks') + 6;
    }, 'input release remains effective after recovery');
  }
  evidence.snapshots.final = await read('final');
  evidence.scope = failFirst
    ? 'Actual GPUDevice.destroy; one canvas configure exception leaves Restore available, then a real-button retry publishes generation 3 on the same world with fresh GPU samples.'
    : loseDrawable
      ? 'One drawable acquire exception after successful candidate configuration. The first Restore attempt reconfigures and presents generation 2 with fresh GPU samples.'
      : 'Two actual GPUDevice.destroy/button replacements on the same BrowserGame; generations1→2→3, CPU controls/lifecycle during pending zero extent, fresh GPU samples. Old-device re-destroy is not callback replay or display/cadence qualification.';
}

// The cooked valley arrives after the device is lost: its requests are held until the loss is
// observed, the attach must call nothing on the lost device, and the valley draws on the replacement.
async function qualifyLateAttach(cdp, sessionId, poll, timeout, output, onDestroy, held) {
  const deadline = Date.now() + timeout;
  const until = (check, description) => waitFor(check, Math.max(0, deadline - Date.now()), description);
  const evidence = {};
  const cookedStatus = game => game.invoke('return game.cooked_status();').then(value => JSON.parse(value ?? 'null'));
  const game = await until(async () => {
    await poll();
    if (!held.ids.length) return undefined;
    const candidate = await existingGame(cdp, sessionId);
    try { await candidate.invoke('return true;'); return candidate; } catch { return undefined; }
  }, 'game created with the cooked valley requests held');
  if (await cookedStatus(game) !== null) throw new Error('Valley attached before its requests were released');
  const devices = await destroyActualDevice(cdp, sessionId, null, onDestroy);
  await until(async () => (await game.invoke('return game.graphics_fault();'))?.startsWith('Destroyed:') || undefined, 'loss observed while the valley is held');
  await watchDeviceCalls(cdp, sessionId, devices.device);
  await armDeviceCalls(cdp, sessionId, devices.device);
  evidence.heldRequests = held.ids.length;
  held.released = true;
  for (const requestId of held.ids.splice(0)) await cdp.call('Fetch.continueRequest', { requestId }, sessionId);
  evidence.whileLost = await until(async () => {
    await poll();
    const status = await cookedStatus(game);
    const offered = await game.invoke('const button=document.querySelector("#restore-graphics");return !!button&&!button.hidden&&!button.disabled;');
    return status && offered ? status : undefined;
  }, 'valley attached while the device is lost');
  if (evidence.whileLost.drawn !== null || evidence.whileLost.errors.length) throw new Error(`Valley drew or failed on the lost device: ${JSON.stringify(evidence.whileLost)}`);
  evidence.callsWhileLost = await lostDeviceCalls(cdp, sessionId, devices.device);
  await game.invoke('document.querySelector("#restore-graphics").click();return true;');
  await until(async () => { const value = await game.read(); return !value.fault && !value.recovering && /^Running/.test((await poll()).status ?? '') ? value : undefined; }, 'replacement device running');
  evidence.lostDeviceCalls = await lostDeviceCalls(cdp, sessionId, devices.device);
  evidence.restored = await until(async () => {
    await poll();
    const status = await cookedStatus(game);
    if (status?.errors.length) throw new Error(`Valley failed on the replacement device: ${JSON.stringify(status)}`);
    return status?.drawn >= 1 && status.submittedFrames > 0 ? status : undefined;
  }, 'valley drawn on the replacement device');
  if (evidence.restored.swaps !== 1) throw new Error(`Late attach staged the valley ${evidence.restored.swaps} times on the replacement device`);
  await cdp.call('Fetch.disable', {}, sessionId);
  await destroyRetainedDevice(cdp, sessionId, devices.device);
  evidence.snapshots = { final: await game.read() };
  evidence.scope = 'Cooked valley requests held with CDP Fetch until an actual GPUDevice.destroy was observed; attach while lost with no call on the lost device; one real-button replacement drawing the valley. No timing claim.';
  return evidence;
}

async function qualifySkyReflections(cdp, sessionId, poll, timeout, output, evidence, routeFiles) {
  const deadline = Date.now() + timeout;
  const until = (check, description) => waitFor(check, Math.max(0, deadline - Date.now()), description);
  await until(async () => /^Running/.test((await poll()).status ?? ''), 'continuous sky demo startup');
  const game = await existingGame(cdp, sessionId);
  const controls = `({hours:document.querySelector('#solar-time').valueAsNumber,yaw:document.querySelector('#camera-yaw').valueAsNumber,pitch:document.querySelector('#camera-pitch').valueAsNumber,solarLabel:document.querySelector('#solar-time-value').textContent})`;
  const read = async () => {
    const state = await poll();
    const value = await game.read();
    if (!/^Running/.test(state.status ?? '') || !Number.isFinite(value.time) || value.fault || value.recovering || value.recoveryError || field(value.report, 'generation') !== 1 || field(value.report, 'recovery_attempts') !== 0 || field(value.report, 'recovered') !== 0) throw new Error('Sky capture lost its healthy original graphics generation');
    return value;
  };
  await game.invoke('document.querySelector("#pause-world").click();return true;');
  const requested = await read();
  evidence.pauseRequested = requested;
  const paused = await until(async () => {
    const value = await read();
    return value.paused && field(value.report, 'presented') >= field(requested.report, 'presented') + 3 ? value : undefined;
  }, 'sky pause drains accepted ticks through actual presents');
  evidence.paused = paused;
  const assertPaused = value => {
    if (!value.paused || field(value.report, 'ticks') !== field(paused.report, 'ticks')) throw new Error('Authoritative tick changed during paused sky captures');
  };
  const capture = async (name, file, clip) => {
    const before = await read(); assertPaused(before);
    const image = await screenshot(cdp, sessionId, output, name, { file, clip, maximumBytes: 56 * 1024 * 1024 - evidence.captureBytes });
    evidence.captureBytes += image.bytes;
    const after = await read(); assertPaused(after);
    return { ...image, clip: clip ?? null, before, after };
  };
  const held = async (name, body, expected, fullUi, phases = fullUi) => {
    const edited = await game.invoke(`${body};return {snapshot:${gameState},controls:${controls}};`);
    assertPaused(edited.snapshot);
    if (![edited.controls.hours, edited.controls.yaw, edited.controls.pitch, edited.snapshot.time].every(Number.isFinite) || Math.abs(edited.controls.hours - expected.hours) > 0.0051 || Math.abs(edited.controls.yaw - expected.yaw) > 0.5001 || Math.abs(edited.controls.pitch - expected.pitch) > 0.5001 || Math.abs(edited.snapshot.time - edited.controls.hours / 24) > 1e-6) throw new Error(`Sky controls did not apply ${name}: ${JSON.stringify(edited)}`);
    const settled = await until(async () => {
      const value = await read(); assertPaused(value);
      if (Math.abs(value.time - edited.snapshot.time) > 1e-6) throw new Error('Solar time changed while the world was paused');
      return field(value.report, 'presented') >= field(edited.snapshot.report, 'presented') + 3 ? value : undefined;
    }, `${name} three present calls after real UI edits`);
    const clip = await game.invoke(`const r=document.querySelector('canvas').getBoundingClientRect();return {x:r.x+scrollX,y:r.y+scrollY,width:r.width,height:r.height,scale:1};`);
    if (![clip.x, clip.y, clip.width, clip.height].every(Number.isFinite) || clip.width <= 0 || clip.height <= 0) throw new Error('Canvas screenshot clip unavailable');
    const record = { name, requested: expected, edited, settled, images: [] };
    // Retain partial metadata before I/O too, so a failed case is reviewable.
    (phases ? evidence.phases : evidence.motion).push(record);
    record.images.push(await capture(name, `${evidence.prefix}-${name}.png`, clip));
    if (fullUi) record.images.push(await capture(name, `${evidence.prefix}-${name}-ui.png`));
  };
  if (routeFiles) {
    for (const [file, source] of routeFiles) {
      const stop = routePreset.exec(file)[1];
      if (stop === 'sunset-clear-sun') continue;
      const preset = JSON.parse(source.bytes.toString('utf8'));
      const expected = { hours: preset['sky.solar_time'], yaw: preset['camera.yaw'], pitch: preset['camera.pitch'] };
      await held(stop, `
        for (const [selector, value] of [['#solar-time', ${expected.hours}], ['#camera-yaw', ${expected.yaw}], ['#camera-pitch', ${expected.pitch}]]) {
          const control = document.querySelector(selector);
          control.value = String(value);
          control.dispatchEvent(new Event('input', { bubbles: true }));
        }`, expected, false, true);
    }
    evidence.final = await read(); assertPaused(evidence.final);
    evidence.scope = 'Diagnostic scene without a cooked store, held at the route presets by the page controls.';
    return;
  }
  for (const [name, preset, sceneView, hours, yaw, pitch] of [
    ['phase-paused-scene-noon', 'noon', true, 12, 0, 0],
    ['phase-sunrise', 'sunrise', false, 6.1, 90, 0],
    ['phase-scene-sunrise', 'sunrise', true, 6.1, 0, 0],
    ['phase-noon', 'noon', false, 12, 0, 20],
    ['phase-sunset', 'sunset', false, 17.9, -90, 0],
    ['phase-twilight', 'twilight', false, 18.48, -90, 0],
    ['phase-scene-twilight', 'twilight', true, 18.48, 0, 0],
  ]) {
    await held(name, `document.querySelector('[data-sky=${preset}]').click();${sceneView ? 'document.querySelector("#scene-view").click();' : ''}`, { hours, yaw, pitch }, true);
  }
  for (const [name, pitch] of [['phase-scene-midnight', 0], ['phase-upslope-midnight', 7]]) {
    await held(name, `
      document.querySelector('#scene-view').click();
      for (const [selector, value] of [['#solar-time', 0], ['#camera-pitch', ${pitch}]]) {
        const control=document.querySelector(selector);
        control.value=String(value);control.dispatchEvent(new Event('input',{bubbles:true}));
      }`, { hours: 0, yaw: 0, pitch }, true);
  }
  // This is a sampled sequence, not a real-time playback or cadence recording.
  // Range step=1 quantizes camera yaw; record the actual accepted UI values.
  for (let index = 0; index < 24; index++) {
    const fraction = index / 23;
    const hours = 17.5 + 1.3 * fraction;
    const yaw = -10 + 20 * fraction;
    await held(`motion-${String(index).padStart(2, '0')}`, `
      document.querySelector('#scene-view').click();
      for(const [selector,value] of [['#solar-time',${hours}],['#camera-yaw',${yaw}],['#camera-pitch',0]]){
        const control=document.querySelector(selector);control.value=String(value);control.dispatchEvent(new Event('input',{bubbles:true}));
      }`, { hours, yaw, pitch: 0 }, false);
  }
  evidence.final = await read(); assertPaused(evidence.final);
  evidence.scope = 'One continuous built BrowserGame: nine paused held sky/scene phases and 24 range-driven camera/Sun samples, three present calls after every edit; healthy generation 1 and fixed authoritative tick. Canvas PNGs are compositor captures, not physical display cadence, GPU timing or transport-accuracy qualification.';
}

async function qualify(cdp, mode, origin, output, directory, wasm, timeout, assetsOrigin, assetsSource, files, verifyOwnedShutdown = false) {
  const { targetId } = await cdp.call('Target.createTarget', { url: 'about:blank' });
  let sessionId, state, response, input, game, pausedAt, pause, controls, params, tabs, otherTarget;
  // Requests the page makes to the dev server, in order, for the mesh edit's asset identity.
  const assetRequests = [];
  let failed = false;
  const lossCase = mode === 'device-loss' || mode === 'late-device-loss';
  const retryCase = mode === 'device-recovery-retry';
  const acquireCase = mode === 'device-recovery-acquire';
  const valleyRecovery = mode === 'valley-recovery';
  const lateAttach = mode === 'valley-late-attach';
  const recoveryCase = mode === 'device-recovery' || retryCase || acquireCase || valleyRecovery;
  const cloudCase = cloudCases.includes(mode);
  const destroyCase = lossCase || recoveryCase || lateAttach || mode === 'clouds-state';
  // valley-late-attach holds the cooked valley's requests until the device is lost.
  const held = { ids: [], released: false };
  const valleyCase = mode === 'valley';
  const materialCase = mode === 'material';
  const materialDisabled = mode === 'material-disabled';
  const tabCase = mode === 'tabs';
  const oracleCase = mode.startsWith('field-oracle-');
  const exitStop = mode.startsWith('exit-stop-');
  const exitClause = mode === 'exit-clauses';
  const exitQuery = exitStop || exitClause ? process.env.THRUM_SHOWCASE_EXIT_QUERY : undefined;
  const routeDiagnostic = mode === 'route-diagnostic';
  const routeCase = (mode.startsWith('route-') && !routeDiagnostic) || exitStop;
  const exitCase = mode === 'exit-scene' || mode === 'exit-sweep' || exitClause;
  const sweep = mode === 'exit-sweep';
  const g4Case = mode === 'g4-route';
  const scaleCase = mode === 'scale' || g4Case;
  const noCompile = mode === 'no-compile';
  const movingCase = scaleCase || noCompile || mode === 'moving-route' || mode.startsWith('moving-route-');
  const movingControl = mode.startsWith('moving-route-') ? mode.slice('moving-route-'.length) : undefined;
  const routeFile = routeCase ? `showcase-${mode.replace(/^(route|exit-stop)-/, '')}.params.json` : undefined;
  const skyCase = mode === 'sky-reflections' || routeDiagnostic || valleyCase;
  const faults = [], timeline = [];
  let loss, recovery, sky, material, oracle, route, exit, intentionalDestroys = 0;
  const onDestroy = () => { intentionalDestroys++; };
  const url = exitCase
    ? `${origin}/?scene=exit&assets=${encodeURIComponent(assetsOrigin)}${sweep ? `&measure&qualify&params=${encodeURIComponent(`showcase-${process.env.THRUM_EXIT_SWEEP_STOP || 'noon'}.params.json`)}` : exitClause ? '&route-check&params=showcase-noon.params.json' : ''}`
    : movingCase ? `${origin}/route.html?route=${files.movingRouteFile}&assets=${encodeURIComponent(assetsOrigin)}${movingControl === 'phi' ? '&phi=0.1' : ''}${files.movingRouteFile === 'exit-flythrough.json' ? '&scene=exit' : ''}` : routeCase ? `${origin}/?assets=${encodeURIComponent(assetsOrigin)}&params=${routeFile}&route-check` : routeDiagnostic ? `${origin}/?route-check` : materialCase || materialDisabled ? `${origin}/?assets=${encodeURIComponent(assetsOrigin)}&material=case.material.wgsl` : valleyCase || valleyRecovery || lateAttach ? `${origin}/?assets=${encodeURIComponent(assetsOrigin)}` : mode === 'params' ? `${origin}/?assets=${encodeURIComponent(assetsOrigin)}&params=case.params.json` : mode === 'controls' || tabCase || destroyCase || skyCase ? `${origin}/` : mode === 'field' ? `${origin}/?qualify&field` : mode === 'field-direct' ? `${origin}/?qualify&field&culling=direct` : mode === 'field-occlusion' ? `${origin}/?qualify&field&culling=occlusion` : oracleCase ? `${origin}/?field&culling=${mode.slice('field-oracle-'.length)}&params=field-oracle.params.json` : `${origin}/?qualify${['normal', 'input'].includes(mode) ? '' : `&${mode}-probe`}`;
  const log = line => { timeline.push(line); console.log(`${mode}: ${line}`); };
  const cullingQuery = scaleCase ? `&reconstruction=taau&scale-proof${g4Case ? '&g4-route' : ''}` : noCompile ? '&reconstruction=taau&no-compile-proof' : movingCase ? `&culling=${process.env.THRUM_ROUTE_CULLING ?? 'default'}&meshes=${process.env.THRUM_VALLEY_MESHES ?? 'off'}&reconstruction=${process.env.THRUM_RECONSTRUCTION ?? 'off'}${process.env.THRUM_CULLING_PROOF === 'on' ? '&culling-proof' : ''}` : '';
  try {
    ({ sessionId } = await cdp.call('Target.attachToTarget', { targetId, flatten: true }));
    cdp.event = packet => {
      if (packet.sessionId !== sessionId) return;
      if (packet.method === 'Runtime.exceptionThrown') faults.push(packet.params.exceptionDetails);
      if (packet.method === 'Runtime.consoleAPICalled' && packet.params.type === 'error') {
        const messages = packet.params.args.map(arg => arg.value ?? arg.description);
        const expectedDestroyed = (destroyCase || materialCase || oracleCase) && intentionalDestroys > 0 && messages.length === 1 && /^Graphics fault: Destroyed:/.test(messages[0] ?? '');
        const expectedConfigure = retryCase && intentionalDestroys > 0 && messages.length === 1 && /^Surface configuration failed:/.test(messages[0] ?? '') && messages[0].includes(configureFailureSentinel) && messages[0].includes('The surface will report as lost until it is successfully reconfigured.');
        const expectedAcquire = acquireCase && intentionalDestroys === 1 && messages.length === 1 && /^`getCurrentTexture` failed:/.test(messages[0] ?? '') && messages[0].includes(acquireFailureSentinel);
        if (!expectedDestroyed && !expectedConfigure && !expectedAcquire) faults.push(messages);
      }
      if (packet.method === 'Network.responseReceived' && packet.params.response.url === `${origin}/v1_game_bg.wasm`) response = packet.params;
      if (packet.method === 'Network.requestWillBeSent' && assetsOrigin && packet.params.request.url.startsWith(assetsOrigin)) assetRequests.push(packet.params.request.url.slice(assetsOrigin.length));
      if (packet.method === 'Fetch.requestPaused') {
        if (held.released) cdp.call('Fetch.continueRequest', { requestId: packet.params.requestId }, sessionId).catch(error => faults.push(String(error)));
        else held.ids.push(packet.params.requestId);
      }
    };
    for (const domain of ['Runtime', 'Page']) await cdp.call(`${domain}.enable`, {}, sessionId);
    if (noCompile) await cdp.call('Page.addScriptToEvaluateOnNewDocument', { source: `(() => {
      const methods = ['createShaderModule', 'createComputePipeline', 'createRenderPipeline',
        'createComputePipelineAsync', 'createRenderPipelineAsync'];
      const counts = Object.fromEntries(methods.map(method => [method, 0]));
      for (const method of methods) {
        const original = GPUDevice.prototype[method];
        if (typeof original !== 'function') throw new Error('Missing WebGPU method ' + method);
        GPUDevice.prototype[method] = function (...args) {
          counts[method]++;
          return original.apply(this, args);
        };
      }
      window.thrumCompileCreations = () => ({ ...counts });
    })()` }, sessionId);
    if (scaleCase) await cdp.call('Page.addScriptToEvaluateOnNewDocument', { source: `(() => {
      const methods = ['createTexture', 'createView', 'createBindGroup', 'createComputePipeline',
        'createRenderPipeline', 'createComputePipelineAsync', 'createRenderPipelineAsync',
        'createBuffer', 'createSampler', 'createQuerySet', 'createBindGroupLayout', 'createPipelineLayout',
        'createShaderModule'];
      const counts = Object.fromEntries(methods.map(method => [method, 0]));
      // Canvas acquisition supplies one drawable per present at every scale.
      const drawables = new WeakSet();
      const acquire = GPUCanvasContext.prototype.getCurrentTexture;
      GPUCanvasContext.prototype.getCurrentTexture = function (...args) {
        const texture = acquire.apply(this, args);
        drawables.add(texture);
        return texture;
      };
      for (const method of methods) {
        const owner = method === 'createView' ? GPUTexture.prototype : GPUDevice.prototype;
        const original = owner[method];
        owner[method] = function (...args) {
          if (method !== "createView" || !drawables.has(this)) counts[method]++;
          return original.apply(this, args);
        };
      }
      window.thrumScaleCreations = () => ({ ...counts });
    })()` }, sessionId);
    await cdp.call('Network.enable', { maxResourceBufferSize: wasm.bytes.length * 2, maxTotalBufferSize: wasm.bytes.length * 3 + (valleyCase || valleyRecovery || lateAttach || materialCase || materialDisabled || routeCase || movingCase || mode === 'params' ? 256 << 20 : 0) }, sessionId);
    await cdp.call('Network.setCacheDisabled', { cacheDisabled: true }, sessionId);
    await cdp.call('Page.addScriptToEvaluateOnNewDocument', { source: observeFaults }, sessionId);
    if (cloudCase) await cdp.call('Page.addScriptToEvaluateOnNewDocument', { source: cloudObserver(mode) }, sessionId);
    await installWasmReceipt(cdp, sessionId);
    await cdp.call('Emulation.setDeviceMetricsOverride', { width: 1280, height: 1100, deviceScaleFactor: 1, mobile: false }, sessionId);
    await cdp.call('Target.activateTarget', { targetId });
    // The hidden-start control loads the route page behind another active tab.
    if (movingControl === 'hidden-start') {
      ({ targetId: otherTarget } = await cdp.call('Target.createTarget', { url: 'about:blank' }));
      await cdp.call('Target.activateTarget', { targetId: otherTarget });
    }
    if (movingControl === 'generation') await publishSecondGeneration(assetsSource, output, timeout);
    if (lateAttach) await cdp.call('Fetch.enable', { patterns: [{ urlPattern: `${assetsOrigin}/*` }] }, sessionId);
    await cdp.call('Page.navigate', { url: mode === 'clouds-ground-controls' ? `${origin}/?clouds=ground-mist-far&cloud-check&reconstruction=taau&params=clouds-ground-study.params.json`
      : mode === 'clouds-controls' ? `${origin}/?clouds=sky&cloud-check&reconstruction=taau&params=clouds-low-sun.params.json`
      : mode === 'clouds-local-volumes' ? `${origin}/?clouds=world-light-local-volumes&cloud-check&reconstruction=taau&params=field-oracle.params.json`
      : cloudCase ? `${origin}/?clouds=sky&cloud-check&reconstruction=taau&params=field-oracle.params.json` :
      url + cullingQuery + (exitStop ? '&scene=exit' : '') + (exitQuery ? `&${exitQuery}` : '') + (oracleCase && mixedOracle ? '&field-meshes' : '') }, sessionId);
    let last = '', pressedAt, releasedAt;
    const poll = async () => {
      if (getInterrupted()) throw getInterrupted();
      const evaluated = await cdp.call('Runtime.evaluate', { expression: readState, returnByValue: true }, sessionId);
      if (evaluated.exceptionDetails) throw new Error(JSON.stringify(evaluated.exceptionDetails));
      state = JSON.parse(evaluated.result.value ?? '{}');
      if (state.status !== last) { log(state.status ?? ''); last = state.status; }
      if (faults.length || (/fault:/i.test(state.status ?? '') && !((destroyCase || materialCase || oracleCase) && intentionalDestroys > 0 && /^Graphics fault: Destroyed:/.test(state.status ?? '')))) throw new Error(`Browser fault: ${JSON.stringify(faults)} ${state.status}`);
      return state;
    };
    if (cloudCase) {
      await waitFor(async () => /^Running/.test((await poll()).status ?? ''), timeout, 'cloud game startup');
      const game = await existingGame(cdp, sessionId);
      const proof = await qualifyClouds({ cdp, sessionId, targetId, mode, poll, game, timeout, waitFor,
        destroy: async () => {
          const { device, allDevices } = await destroyActualDevice(cdp, sessionId, undefined, onDestroy);
          await cdp.call('Runtime.releaseObject', { objectId: device }, sessionId);
          await cdp.call('Runtime.releaseObject', { objectId: allDevices }, sessionId);
        } });
      if (!response || response.response.status !== 200) throw new Error('Cloud case did not load the game Wasm');
      const actualWasmSha256 = await readWasmReceipt(cdp, sessionId, `${origin}/v1_game_bg.wasm`, wasm.sha256, wasm.bytes.length);
      const record = { case: mode, ...proof, actualWasmSha256,
        source_revision: execFileSync('git', ['rev-parse', 'HEAD'], { cwd: repo, encoding: 'utf8' }).trim() };
      await fs.writeFile(path.join(output, `${mode}.json`), JSON.stringify(record, null, 2));
      if (['clouds-controls', 'clouds-ground-controls'].includes(mode)) {
        // The control proof is complete. Drain the device while the page can
        // still acknowledge its destruction, before unloading the document.
        cdp.event = () => {};
        const devices = await releaseGameGraphics(cdp, sessionId, game);
        log(`Released ${devices} WebGPU device(s) after cloud controls`);
      }
      if (['clouds-state', 'clouds-controls', 'clouds-ground-controls'].includes(mode)) {
        // Retire the WebGPU document before Chrome closes its target.
        // Target.closeTarget only accepts a close request and can overlap renderer teardown.
        await cdp.call('Runtime.releaseObject', { objectId: game.objectId }, sessionId);
        await unloadGamePage(cdp, sessionId, timeout);
        log(mode === 'clouds-state' ? 'Recovered WebGPU page unloaded' : 'WebGPU cloud page unloaded');
      }
      return record;
    }
    if (skyCase) {
      sky = { prefix: mode, phases: [], motion: [], captureBytes: 0 };
      await qualifySkyReflections(cdp, sessionId, poll, timeout, output, sky,
        routeDiagnostic ? files.routeExpected : undefined);
      if (valleyCase) {
        const cooked = JSON.parse(await (await existingGame(cdp, sessionId)).invoke('return game.cooked_status();') ?? 'null');
        sky.cooked = cooked;
        if (!cooked || !(cooked.drawn >= 1) || cooked.swaps < 1 || cooked.errors.length) throw new Error(`Cooked valley not drawn: ${JSON.stringify(cooked)}`);
        // Live edit: retint the shared base-colour texture in the watched copy; the page's
        // long poll must fetch and swap in the next generation with only that product uploaded.
        const valleyGame = await existingGame(cdp, sessionId);
        const settle = async () => {
          const start = field((await valleyGame.read()).report, 'presented');
          await waitFor(async () => field((await valleyGame.read()).report, 'presented') >= start + 3 || undefined, timeout, 'three presents');
        };
        await valleyGame.invoke('document.querySelector("[data-sky=noon]").click();document.querySelector("#scene-view").click();return true;');
        await settle();
        await screenshot(cdp, sessionId, output, `${mode}-before-edit`);
        await fs.writeFile(path.join(assetsSource, 'white.png'), solidPng([214, 150, 96]));
        const edited = await waitFor(async () => {
          await poll();
          const value = JSON.parse(await (await existingGame(cdp, sessionId)).invoke('return game.cooked_status();') ?? 'null');
          if (value?.errors.length) throw new Error(`Cooked edit failed: ${JSON.stringify(value)}`);
          return value?.drawn > cooked.drawn ? value : undefined;
        }, timeout, 'edited cooked publication drawn in Chrome');
        sky.cookedEdit = edited;
        if (edited.swaps !== cooked.swaps + 1 || !(edited.uploadedBytes > 0 && edited.uploadedBytes < cooked.uploadedBytes)) throw new Error(`Cooked edit uploaded more than the texture: ${JSON.stringify(edited)}`);
        await settle();
        await screenshot(cdp, sessionId, output, `${mode}-edited`);
        // Mesh-geometry edit on the same running page: the fetched generation must swap once,
        // fetch only the rock's product, and change pixels where the rock's silhouette grows.
        await settle();
        await screenshot(cdp, sessionId, output, `${mode}-edited-again`);
        const still = changedFraction(decodePng(await fs.readFile(path.join(output, `${mode}-edited-final.png`))), decodePng(await fs.readFile(path.join(output, `${mode}-edited-again-final.png`))));
        const requestsBefore = assetRequests.length;
        await stretchRock(assetsSource);
        const meshEdited = await waitFor(async () => {
          await poll();
          const value = JSON.parse(await (await existingGame(cdp, sessionId)).invoke('return game.cooked_status();') ?? 'null');
          if (value?.errors.length) throw new Error(`Cooked mesh edit failed: ${JSON.stringify(value)}`);
          return value?.drawn > edited.drawn ? value : undefined;
        }, timeout, 'mesh-edited cooked publication drawn in Chrome');
        await settle();
        await screenshot(cdp, sessionId, output, `${mode}-mesh-edited`);
        const fetched = assetRequests.slice(requestsBefore);
        // Sort fetched objects by their magic in the served store: one generation manifest, one product.
        const objects = await Promise.all([...new Set(fetched.filter(url => url.startsWith('/cas/')))].map(async url => {
          const hash = url.slice(5), head = (await fs.readFile(path.join(output, 'store', 'cas', hash.slice(0, 2), hash))).subarray(0, 8).toString('latin1');
          return { hash, manifest: head === 'THRMMANI' };
        }));
        const manifests = objects.filter(o => o.manifest).map(o => o.hash), products = objects.filter(o => !o.manifest).map(o => o.hash);
        const meshChanged = changedFraction(decodePng(await fs.readFile(path.join(output, `${mode}-edited-final.png`))), decodePng(await fs.readFile(path.join(output, `${mode}-mesh-edited-final.png`))));
        const cookLog = await fs.readFile(path.join(output, 'cook.log'), 'utf8');
        sky.cookedMeshEdit = { status: meshEdited, fetched, manifests, products, stillChanged: still, meshChanged, cookLines: cookLog.trim().split('\n').slice(-3) };
        if (meshEdited.drawn !== edited.drawn + 1 || meshEdited.swaps !== edited.swaps + 1) throw new Error(`Mesh edit was not exactly one drawn generation swap: ${JSON.stringify(sky.cookedMeshEdit)}`);
        if (manifests.length !== 1 || products.length !== 1 || !(meshEdited.uploadedBytes > 0 && meshEdited.uploadedBytes < cooked.uploadedBytes)) throw new Error(`Mesh edit replaced more than the rock's product: ${JSON.stringify(sky.cookedMeshEdit)}`);
        if (!(meshChanged >= 0.0005 && meshChanged > 20 * still)) throw new Error(`Mesh edit changed too few pixels: ${JSON.stringify(sky.cookedMeshEdit)}`);
      }
    } else if (lateAttach) {
      recovery = await qualifyLateAttach(cdp, sessionId, poll, timeout, output, onDestroy, held);
    } else if (recoveryCase) {
      recovery = { snapshots: {}, destroyedDeviceCounts: [] };
      Object.defineProperty(recovery, 'output', { value: output });
      Object.defineProperty(recovery, 'prefix', { value: mode });
      const cookedStatus = async () => JSON.parse(await (await existingGame(cdp, sessionId)).invoke('return game.cooked_status();') ?? 'null');
      if (valleyRecovery) {
        recovery.cookedBefore = await waitFor(async () => {
          if (!/^Running/.test((await poll()).status ?? '')) return undefined;
          const value = await cookedStatus();
          if (value?.errors.length) throw new Error(`Cooked valley failed: ${JSON.stringify(value)}`);
          return value?.drawn >= 1 ? value : undefined;
        }, timeout, 'cooked valley drawn before device loss');
      }
      await qualifyDeviceRecovery(cdp, sessionId, poll, timeout, recovery, onDestroy, mode, async phase => {
        const name = `${mode}-${phase}`;
        await screenshot(cdp, sessionId, output, name);
        (recovery.captures ??= []).push(`${name}-final.png`);
      });
      if (valleyRecovery) {
        // Each replacement device must prepare the newest fetched generation again: one full-set swap
        // per replacement, the same generation drawn, and frames still submitted on the new device.
        const before = recovery.cookedBefore;
        const after = await waitFor(async () => {
          await poll();
          const value = await cookedStatus();
          if (value?.errors.length) throw new Error(`Cooked valley failed after recovery: ${JSON.stringify(value)}`);
          return value?.swaps >= before.swaps + 2 && value.submittedFrames > before.submittedFrames + 12 ? value : undefined;
        }, timeout, 'cooked valley restaged on both replacement devices');
        recovery.cookedAfter = after;
        if (after.drawn !== before.drawn || after.swaps !== before.swaps + 2 || after.uploadedBytes !== before.uploadedBytes) throw new Error(`Cooked valley restage mismatch: ${JSON.stringify({ before, after })}`);
        await screenshot(cdp, sessionId, output, `${mode}-restored`);
        recovery.captures = [`${mode}-restored-final.png`];
      }
    } else if (lossCase) loss = await qualifyDeviceLoss(cdp, sessionId, poll, timeout, mode === 'late-device-loss', onDestroy);
    else if (materialCase) {
      material = {};
      await qualifyMaterial(cdp, sessionId, poll, timeout, files, output, material, onDestroy);
    }
    else if (materialDisabled) material = await qualifyMaterialDisabled(cdp, sessionId, poll, timeout, files);
    else if (mode === 'controls') controls = await qualifyControls(cdp, sessionId, poll, timeout);
    else if (tabCase) {
      tabs = {};
      await qualifyTabs(cdp, sessionId, targetId, poll, timeout, tabs);
    }
    else if (oracleCase) oracle = await captureFieldOracle(cdp, sessionId, poll, timeout, output, mode, onDestroy);
    else if (movingControl) route = await qualifyMovingControl(cdp, sessionId, targetId, poll, timeout, output, files, movingControl, otherTarget);
    else if (movingCase) route = await qualifyMovingRoute(cdp, sessionId, poll, timeout, output, files, mode);
    else if (routeCase) {
      route = await qualifyRoute(cdp, sessionId, poll, timeout, output, mode, routeFile, files);
      if (exitQuery) {
        game = await existingGame(cdp, sessionId);
        route.selections = await game.invoke('return JSON.parse(game.exit_selections());');
        route.controls = await game.invoke('return JSON.parse(game.controls_json()).controls;');
      }
      if (timeline.some(line => /params|refused/.test(line))) throw new Error(`Parameter problem reached #status: ${JSON.stringify(timeline)}`);
    }
    else if (exitClause) {
      await waitFor(async () => /^Running/.test((await poll()).status ?? ''), timeout, 'exit scene startup');
      game = await existingGame(cdp, sessionId);
      exit = await qualifyExitClauses(cdp, sessionId, poll, timeout, output, assetsSource, game);
    }
    else if (exitCase) {
      await waitFor(async () => /^Running|^adapter=/.test((await poll()).status ?? ''), timeout, 'exit scene startup');
      game = await existingGame(cdp, sessionId);
      const observe = async () => {
        await poll();
        const row = await game.invoke('return JSON.parse(game.exit_status());');
        const store = await game.invoke('return JSON.parse(game.cooked_status());');
        if (store.errors.length) throw new Error(JSON.stringify(store.errors));
        return store.drawn === 1 && row.row_generation === 1 && row.active === 10000 && row.culling === 'Frustum'
          ? { ...row, store } : undefined;
      };
      const loaded = await waitFor(observe, timeout, '10,000 active slots on published cooked rows');
      if (sweep) {
        await waitFor(async () => /^adapter=/.test((await poll()).status ?? ''), timeout, 'timed exit samples');
        const data = await game.invoke('return JSON.parse(game.exit_sweep_samples());');
        if (state.width !== 1920 || state.height !== 1080 || data.samples.length < 120 || data.samples.some(row => row.tick !== 0)) {
          throw new Error(`Incomplete held 1080p GPU timing: ${state.width}x${state.height}, ${data.samples.length} rows`);
        }
        exit = { loaded, ...data };
      } else {
        await waitFor(async () => (await poll()).status === 'Running 10,000 exit entities on cooked mesh rows',
          timeout, 'page reports its activated entity population');
        const advanced = await waitFor(async () => {
          const next = await observe();
          return next?.tick > loaded.tick && JSON.stringify(next.mover) !== JSON.stringify(loaded.mover) && next;
        }, timeout, 'mover follows committed ticks');
        await game.invoke('document.querySelector("#pause-world").click();');
        const paused = await observe();
        await sleep(700);
        const held = await observe();
        if (!paused || !held || held.tick !== paused.tick || JSON.stringify(held.mover) !== JSON.stringify(paused.mover)) {
          throw new Error(`Exit movers did not hold when paused: ${JSON.stringify({ paused, held })}`);
        }
        exit = { loaded, advanced, paused, held };
      }
      if (!assetRequests.some(request => request.includes('manifest')) && !assetRequests.some(request => request.includes('cas'))) {
        throw new Error('Missing cooked publication fetches');
      }
    }
    else if (mode === 'params') {
      params = await qualifyParams(cdp, sessionId, poll, timeout, files, output);
      // Parameter problems belong under the controls, never in the game status line.
      if (timeline.some(line => /params|camera\.yw|refused/.test(line))) throw new Error(`Parameter problem reached #status: ${JSON.stringify(timeline)}`);
    }
    else await waitFor(async () => {
      await poll();
      if (mode === 'pause' && /^Paused/.test(state.status ?? '')) {
        if (!game) {
          game = await existingGame(cdp, sessionId);
          const value = await game.read();
          pause = { startTick: field(value.report, 'ticks') };
          pausedAt = Date.now();
        } else if (pause.heldTick === undefined && Date.now() - pausedAt >= 600) {
          const value = await game.read();
          pause.heldTick = field(value.report, 'ticks');
          if (!Number.isFinite(pause.startTick) || pause.heldTick !== pause.startTick || value.complete) throw new Error('Existing game advanced while explicitly paused');
        }
      }
      if (mode === 'input') {
        const x = playerX(state);
        if (pressedAt === undefined && Number.isFinite(x)) {
          input = { initialX: x };
          await cdp.call('Input.dispatchKeyEvent', { type: 'keyDown', code: 'KeyD', key: 'd', windowsVirtualKeyCode: 68 }, sessionId);
          pressedAt = Date.now();
        }
        if (pressedAt !== undefined && releasedAt === undefined && Date.now() - pressedAt >= 700) {
          await cdp.call('Input.dispatchKeyEvent', { type: 'keyUp', code: 'KeyD', key: 'd', windowsVirtualKeyCode: 68 }, sessionId);
          releasedAt = Date.now();
        }
        if (releasedAt !== undefined && Date.now() - releasedAt >= 900 && input.stoppedX === undefined && Number.isFinite(x)) input.stoppedX = x;
      }
      return /^adapter=/.test(state.status ?? '');
    }, timeout, `${mode} 600 completed GPU samples`);
    const report = material?.final.report ?? sky?.final.report ?? recovery?.snapshots.final.report ?? loss?.snapshots.final.report ?? controls?.snapshots.complete.report ?? state.status;
    if (!destroyCase && !skyCase && !materialCase && !materialDisabled && !oracleCase && !routeCase && !movingCase && !tabCase && !exitCase && mode !== 'params' && (field(report, 'samples') !== 600 || !(field(report, 'presented') >= 600))) throw new Error('Qualification requires 600 GPU-complete samples and at least 600 present calls');
    if (state.hidden) throw new Error('Qualification target finished hidden');
    // The field pages must run the mode they were asked for, and Occlusion must hide: Frustum draws at least 21.6%
    // of the field at every tick of the native flythrough, so Occlusion's median stays under a fifth of active.
    const fieldMode = { field: 'Frustum', 'field-direct': 'Direct', 'field-occlusion': 'Occlusion' }[mode];
    if (fieldMode && /culling=(\w+)/.exec(report)?.[1] !== fieldMode) throw new Error(`${mode} page reports ${/culling=(\w+)/.exec(report)?.[1]}, not ${fieldMode}`);
    if (mode === 'field-occlusion' && !(field(report, 'culling_drawn_p50') * 5 < field(report, 'culling_active'))) throw new Error(`Occlusion hid too little: drawn p50 ${field(report, 'culling_drawn_p50')} of ${field(report, 'culling_active')}`);
    if (mode === 'pause' && (!timeline.some(line => /^Paused/.test(line)) || !timeline.some(line => /^Resumed/.test(line)) || field(state.status, 'overload_events') !== 0 || pause?.heldTick !== pause?.startTick || !Number.isFinite(pause?.heldTick) || !(field(state.status, 'ticks') > pause.heldTick))) throw new Error('Explicit two-second pause/resume was not observed without overload');
    if (mode === 'resize' && (state.width !== 960 || state.height !== 540 || !/extent=960x540;/.test(state.status))) throw new Error('Canvas/surface resize to 960x540 not applied');
    if (mode === 'overload' && !(field(state.status, 'overload_events') > 0 && field(state.status, 'refused_ticks') > 0)) throw new Error('Intentional visible delay did not report refused ticks');
    if (mode === 'input' && !(input?.stoppedX > input?.initialX + 0.01 && Math.abs(playerX(state) - input.stoppedX) <= 0.001)) throw new Error(`Held/released KeyD failed: ${JSON.stringify(input)}, final=${playerX(state)}`);
    // A route page hidden at start refuses before it loads the game, so it has no Wasm to identify.
    let actualWasmSha256 = null;
    if (movingControl !== 'hidden-start') {
      if (!response || response.response.status !== 200) throw new Error('Actual Wasm response missing or not HTTP 200');
      actualWasmSha256 = await readWasmReceipt(cdp, sessionId, `${origin}/v1_game_bg.wasm`, wasm.sha256, wasm.bytes.length);
      const disk = sha(await fs.readFile(path.join(directory, 'v1_game_bg.wasm')));
      if (actualWasmSha256 !== disk || disk !== wasm.sha256) throw new Error('Loaded Wasm differs from the built artifact on disk');
    } else if (response) throw new Error('The route page loaded the game while hidden at start');
    if (sky) sky.actualWasmSha256 = actualWasmSha256;
    if (faults.length) throw new Error(`Runtime faults: ${JSON.stringify(faults)}`);
    // The moving route page releases its game when done and records its own graphics fault check.
    if (!movingCase) game ??= await existingGame(cdp, sessionId);
    if (!movingCase && !lossCase && (await game.read()).fault) throw new Error('Graphics device fault invalidated qualification');
    await screenshot(cdp, sessionId, output, mode);
    if (faults.length) throw new Error(`Runtime faults: ${JSON.stringify(faults)}`);
    const scope = route?.scope ?? material?.scope ?? sky?.scope ?? recovery?.scope ?? (lossCase ? loss.scope : tabCase ? 'Actual Chrome tab activation, document visibility, input release and manual pause; no display cadence claim' : mode === 'params' ? 'Parameter file applied and reloaded through the page; no timing claim' : mode === 'controls' ? 'Manual pause with ongoing RAF and explicit visibility-hook composition; not actual tab visibility' : mode === 'pause' ? 'Explicit set_visible(false/true) hook; not actual tab visibility' : 'Headless WebGPU function; not display/cadence qualification');
    if (verifyOwnedShutdown && game) {
      // The case has captured its final state. Retire its devices while the
      // document can still acknowledge their destruction.
      cdp.event = () => {};
      const devices = await releaseGameGraphics(cdp, sessionId, game);
      log(`Released ${devices} WebGPU device(s) after the case`);
    }
    // Wait for document unload before Target.closeTarget can race Browser.close.
    await unloadGamePage(cdp, sessionId, timeout);
    log('WebGPU page unloaded');
    const result = { case: mode, ...(noCompile && { commit: execFileSync('git', ['rev-parse', 'HEAD'], { cwd: repo, encoding: 'utf8' }).trim() }), url: noCompile ? url + cullingQuery : url, state, actualWasmSha256, responseStatus: 200, input, pause, controls, tabs, params, loss, recovery, sky, material, oracle, route, exit, timeline, scope: oracle?.scope ?? scope };
    await fs.writeFile(path.join(output, `${mode}.json`), JSON.stringify(result, null, 2));
    log(`PASS actualWasmSha256=${actualWasmSha256}`);
    return result;
  } catch (error) {
    failed = true;
    log(`FAIL ${error.message}`);
    await fs.writeFile(path.join(output, `${mode}-failed.json`), JSON.stringify({ url, state, error: String(error), faults, timeline, tabs, recovery, sky, material, route, wasmResponse: response?.response }, null, 2));
    throw error;
  } finally {
    if (sessionId && failed) {
      try { await screenshot(cdp, sessionId, output, mode); }
      catch (error) { log(`Failure screenshot unavailable: ${error.message}`); }
    }
    await fs.writeFile(path.join(output, `${mode}.log`), timeline.join('\n') + '\n');
    try { await cdp.call('Target.closeTarget', { targetId }); }
    catch (error) { if (!failed) throw error; }
    cdp.event = () => {};
  }
}

// The moving proof route: route.html drives the actual authored camera one tick per step at the
// route's fixed in-tick phase, with no requestAnimationFrame. The web build must ship the checked-in
// route file byte for byte, and the served cooked store must be the generation and root it names.
async function closeBrowserConnections(socket, server) {
  socket?.close();
  if (server) {
    await new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        server.closeAllConnections();
        reject(new Error('Owned HTTP server did not close'));
      }, 3000);
      server.close(error => { clearTimeout(timer); error ? reject(error) : resolve(); });
    });
  }
}

function chromeGroupExited(pid) {
  try { process.kill(-pid, 0); return false; }
  catch (error) {
    if (error.code !== 'ESRCH') throw error;
    return true;
  }
}

async function cleanup(child, exited, cdp, server, profile, {
  graceMs = 10000, completedCost = false, ownedShutdown, allowTeardownWatchdog = false,
} = {}) {
  const failures = [];
  if (child?.pid && !exited()) {
    const closeRequested = cdp?.socket.readyState === WebSocket.OPEN;
    let exitedDuringGrace = false;
    if (closeRequested) {
      // Browser.close can close its own CDP connection without replying.
      void cdp.call('Browser.close').catch(() => {});
    } else {
      failures.push('Chrome could not be closed through its own DevTools connection');
      child.kill('SIGTERM');
    }
    try {
      await waitFor(() => exited(), graceMs, 'owned Chrome graceful exit');
      exitedDuringGrace = true;
    }
    catch (error) {
      if (!completedCost) failures.push(error.message);
      child.kill('SIGTERM');
      try { await waitFor(() => exited(), completedCost ? 15000 : 3000, 'owned Chrome SIGTERM exit'); }
      catch {
        child.kill('SIGKILL'); failures.push('Owned Chrome needed SIGKILL');
        try { await waitFor(() => exited(), completedCost ? 60000 : 3000, 'owned Chrome forced exit'); } catch (error) { failures.push(error.message); }
      }
    }
    if (ownedShutdown) {
      try {
        ownedShutdown.receipt.watchdog = child.exitCode === 2 && child.signalCode === null &&
          /^Teardown watchdog expired; recording dump and terminating\.$/m.test(await fs.readFile(ownedShutdown.log, 'utf8'));
        try { await waitFor(() => chromeGroupExited(child.pid), 5000, 'owned Chrome process group exit'); }
        catch (error) {
          if (!ownedShutdown.retireHelpers || !closeRequested || !exitedDuringGrace ||
              !ownedShutdown.receipt.watchdog || !allowTeardownWatchdog) throw error;
          // The validated fixture's detached browser has exited. Retire
          // helpers in that owned group and still require the group to exit.
          try { process.kill(-child.pid, 'SIGTERM'); }
          catch (signalError) { if (signalError.code !== 'ESRCH') throw signalError; }
          ownedShutdown.receipt.helper_signal = 'SIGTERM';
          await waitFor(() => chromeGroupExited(child.pid), graceMs, 'owned Chrome helper drain');
        }
        ownedShutdown.receipt.owned_processes_gone = true;
      } catch (error) { failures.push(error.message); }
    }
    if (child.exitCode !== 0 || child.signalCode) {
      // A completed cost take retains its submitted samples if Chrome has
      // already exited after closing the final target. Retain its exit code.
      const watchdogExit = allowTeardownWatchdog && closeRequested && exitedDuringGrace &&
        ownedShutdown?.receipt.watchdog && ownedShutdown.receipt.owned_processes_gone;
      if (!completedCost && !watchdogExit) {
        failures.push(`Chrome did not exit cleanly: code=${child.exitCode} signal=${child.signalCode}`);
      }
    }
  } else if (child?.pid) failures.push('Owned Chrome exited before graceful cleanup');
  try { await closeBrowserConnections(cdp?.socket, server); }
  catch (error) { failures.push(error.message); }
  if (profile && !failures.length) {
    try { await fs.rm(profile, { recursive: true }); } catch (error) { failures.push(`Profile cleanup: ${error.message}`); }
  }
  if (failures.length) throw new Error(`Cleanup failed; profile preserved at ${profile}: ${failures.join('; ')}`);
}

async function main() {
  const args = options(process.argv.slice(2));
  if (!args) { console.log('node scripts/check_v1_browser.mjs [--case all|effect-state|effect-tick|effect-simulate-draw|shipping-boundary|normal|pause|resize|overload|input|controls|tabs|params|device-loss|late-device-loss|device-recovery|device-recovery-retry|device-recovery-acquire|sky-reflections|valley|valley-recovery|valley-late-attach|material|material-disabled|field|field-direct|field-occlusion|field-oracle|route|moving-route|moving-route-controls|g4-route|no-compile|clouds-first-frame|clouds-local-volumes|clouds-state|clouds-controls|clouds-ground-controls|sprite-sheets|taau-reveal|taau-light|taau-crossing] [--web-root target/v1-game-web] [--cook target/debug/thrum-cook] [--assets-source tests/v1-game/assets/showcase] [--chrome /path/to/Chrome] [--output tmp/new-run] [--timeout-ms 90000]\nRequires Node 24+, an already-built game, and this Mac\'s Apple M3 Max/Metal Chrome. Controls checks manual pause with ongoing RAF; tabs switches real Chrome tabs and checks authority, input release and manual pause; params applies, explains and reloads a parameter file; visibility checks use the explicit hook, not tab hiding. Recovery uses the real Restore button. The retry case throws once during canvas configure and checks that a second click admits a new candidate. The acquire case throws once after configure and checks recovery on the same candidate. Sky reflections saves nine paused phases and 24 camera/Sun samples; valley repeats them on the cooked valley served by thrum-cook; valley-recovery runs device recovery with that valley attached; valley-late-attach holds the valley requests until the device is lost, then proves the attach made no GPU call on the lost device and the valley draws on the replacement; material reloads a WGSL hook on that valley (valid, refused, and outstanding across a destroyed device) and records contended frame intervals around the valid reload; it needs the development page (web/build.sh --dev), so all leaves it out. material-disabled loads the default page with ?material and proves it starts no material work. Field qualifies the 100,513-instance flythrough with Frustum camera culling; field-direct and field-occlusion qualify it with Direct and Occlusion for a paired comparison; field-oracle pauses three fresh pages and compares Frustum and Occlusion captures with Direct byte for byte. Route launches one fresh page per checked-in tests/v1-game/params/showcase-*.params.json preset with the cooked valley, after requiring the web root to ship each byte for byte and no others; it proves the preset applied and the valley drew, brackets navigation to the first observed cooked draw on the page clock, and captures the paused canvas. Moving-route (not in all) loads route.html with the checked-in tests/v1-game/routes/moving-v1.json against the served cooked store it names, captures the presented canvas at each checkpoint hold and saves the page\'s per-tick record; moving-route-controls runs its negative controls, one fresh page each: hidden at start, hidden mid-route, a clamped timestamp, refused edits plus a performance-stamped frame, a canvas resize, an undeclared second cooked generation (each must end in its named refusal), and phase 0.1 for the comparator. The other cases make no timing claim.'); return; }
  if (Number(process.versions.node.split('.')[0]) < 24 || typeof WebSocket !== 'function') throw new Error('Node 24+ with builtin WebSocket is required');
  if (args.case === 'sprite-sheets') {
    if (args.cook === 'target/debug/thrum-cook') {
      execFileSync('cargo', ['build', '--locked', '--offline', '-p', 'thrum-cook', '--bin', 'thrum-cook'], { cwd: repo, stdio: 'inherit' });
    }
    await fs.mkdir(path.join(repo, 'tmp'), { recursive: true });
    const capture = ['scripts/capture_v1_browser.mjs', '--scene', 'sprites-sheets',
      '--output', args.output ?? `tmp/sprite-sheets-chrome-${Date.now()}`, '--cook', args.cook, '--chrome', args.chrome];
    if (args['web-root'] !== 'target/v1-game-web') capture.push('--web-root', args['web-root']);
    execFileSync(process.execPath, capture, { cwd: repo, stdio: 'inherit', timeout: 600000 });
    return;
  }
  if (args.case === 'effect-after-opaque' || args.case === 'all') {
    execFileSync(process.execPath, ['--test', 'scripts/test_browser_capture_upload.mjs'], { cwd: repo, stdio: 'inherit' });
  }
  const taauOnly = taauCases.includes(args.case);
  // Default checks must work in a clean verifier checkout and use the current sources.
  // Explicit web roots remain caller-owned (including the development page).
  if (!taauOnly && args['web-root'] === 'target/v1-game-web') {
    const proving = !['material-disabled', 'shipping-boundary'].includes(args.case);
    execFileSync('sh', ['tests/v1-game/web/build.sh', ...(proving ? ['--proving'] : [])],
      { cwd: repo, env: { ...process.env, CARGO_TARGET_DIR: 'target', RUSTC_WRAPPER: '' }, stdio: 'inherit' });
    if (proving) args['web-root'] = 'target/v1-game-web-proving';
  }
  if (['exit-scene', 'rain', 'scale', 'g4-route', 'no-compile', 'interface-text', 'interface-text-visual', 'interface-status', 'interface-status-cost', 'interface-modal'].includes(args.case) && args.cook === 'target/debug/thrum-cook') {
    execFileSync('rustup', ['run', CHANNEL, 'cargo', 'build', '--locked', '--offline', '--target-dir', 'target', '-p', 'thrum-cook', '--bin', 'thrum-cook'],
      { cwd: repo, env: { ...process.env, RUSTC_WRAPPER: '' }, stdio: 'inherit' });
  }
  if (args.case === 'content-edits' && args.cook === 'target/debug/thrum-cook') {
    execFileSync('cargo', ['build', '--locked', '--offline', '-p', 'thrum-cook'], { cwd: repo, stdio: 'inherit' });
  }
  const directory = taauOnly ? null : await fs.realpath(path.resolve(repo, args['web-root']));
  const fixturePage = Buffer.from('<!doctype html><title>TAAU fixture</title>');
  const files = taauOnly
    ? new Map([['/index.html', { bytes: fixturePage, type: 'text/html', sha256: sha(fixturePage) }]])
    : await assets(directory);
  if (args.case === 'interface-modal') {
    const bytes = await fs.readFile(path.join(directory, 'interface-input.js'));
    files.set('/interface-input.js', { bytes, type: 'text/javascript', sha256: sha(bytes) });
  }
  if (['clouds-controls', 'clouds-ground-controls'].includes(args.case)) {
    const presets = args.case === 'clouds-controls' ? ['clear', 'fair', 'broken', 'overcast', 'low-sun']
      : ['dawn-mist', 'sea-fog', 'ground-study'];
    for (const name of presets) {
      const preset = `clouds-${name}.params.json`;
      const bytes = await fs.readFile(path.join(directory, preset));
      files.set(`/${preset}`, { bytes, type: 'application/json', sha256: sha(bytes) });
    }
  }
  if (args.case === 'shipping-boundary') {
    const bytes = await fs.readFile(path.join(directory, 'route.html'));
    files.set('/route.html', { bytes, type: 'text/html', sha256: sha(bytes) });
    for (const name of ['capture.html', 'capture.mjs', 'temporal.html', 'moving-v1.json']) {
      if (await fs.stat(path.join(directory, name)).catch(error => {
        if (error.code !== 'ENOENT') throw error;
      })) throw new Error(`The normal bundle contains ${name}`);
    }
  }
  mixedOracle = args.mixedOracle === true;
  if (args.case.startsWith('environment-') || ['exit-sweep', 'exit-clauses'].includes(args.case)) {
    await routeStops(files, directory);
  }
  // The params case's file: two valid entries and one typo; the case rewrites it to test reload.
  const caseParams = Buffer.from('{"world.paused": true, "sky.solar_time": 17.9, "camera.yw": 10}');
  files.set('/case.params.json', { bytes: caseParams, type: 'application/json', sha256: sha(caseParams) });
  // The field oracle's pages pause the world before their first animation frame.
  const oracleParams = Buffer.from('{"world.paused": true}');
  files.set('/field-oracle.params.json', { bytes: oracleParams, type: 'application/json', sha256: sha(oracleParams) });
  // The material case starts from the identity hook and rewrites the file for each reload.
  const caseMaterial = Buffer.from(materialHooks.identity);
  files.set('/case.material.wgsl', { bytes: caseMaterial, type: 'text/plain; charset=utf-8', sha256: sha(caseMaterial) });
  const output = path.resolve(repo, args.output ?? `tmp/v1-browser-${Date.now()}`);
  // The ignored scratch root is absent in a fresh verifier checkout.
  await fs.mkdir(path.join(repo, 'tmp'), { recursive: true });
  const temp = await fs.realpath(path.join(repo, 'tmp'));
  if (!output.startsWith(temp + path.sep)) throw new Error('--output must name a new directory under repository tmp/');
  const parent = await fs.realpath(path.dirname(output));
  if (parent !== temp && !parent.startsWith(temp + path.sep)) throw new Error('Output parent escapes repository tmp/');
  await fs.mkdir(output);
  const profile = await fs.mkdtemp(path.join(output, 'chrome-profile-'));
  const chromeLogPath = path.join(output, 'chrome.log');
  const statusCost = args.case === 'interface-status-cost';
  const verifyOwnedShutdown = args.verifyOwnedShutdown === true || statusCost || taauOnly;
  let server, child, cdp, cook, ended = false, failure;
  const results = [];
  try {
    const lent = ['lent-products', 'all'].includes(args.case) ? await prepareLent(files, output, args.cook) : undefined;
    const rows = args.case === 'mesh-rows' ? await prepareMeshRows(files, output, args.cook, args['assets-source']) : undefined;
    const content = args.case === 'content-edits' ? await loadContentEdits(files, output) : undefined;
    const governorPage = Buffer.from('<!doctype html><canvas width="1280" height="720"></canvas>');
    files.set('/governor.html', { bytes: governorPage, type: 'text/html', sha256: sha(governorPage) });
    const serving = await serve(files, (request, response) => rows?.receive(request, response) || lent?.receive(request, response) || content?.receive?.(request, response)); server = serving.server;
    const chromeLog = await fs.open(chromeLogPath, 'a');
    let startupError;
    child = spawn(args.chrome, [`--user-data-dir=${profile}`, '--remote-debugging-port=0', '--headless=new', '--no-first-run', '--no-default-browser-check', '--disable-background-networking', '--disable-component-update', '--window-size=1280,1100', 'about:blank'], { detached: verifyOwnedShutdown, stdio: ['ignore', chromeLog.fd, chromeLog.fd] });
    child.once('error', error => { startupError = error; ended = true; });
    child.once('exit', () => { ended = true; });
    await chromeLog.close();
    const endpoint = await waitFor(async () => {
      if (interrupted || startupError || ended) throw interrupted ?? startupError ?? new Error('Owned Chrome exited before DevTools startup');
      try { return (await fs.readFile(path.join(profile, 'DevToolsActivePort'), 'utf8')).trim().split('\n'); }
      catch (error) { if (error.code !== 'ENOENT') throw error; return undefined; }
    }, 15000, 'owned Chrome DevTools endpoint');
    if (!/^\d+$/.test(endpoint[0]) || !/^\/devtools\/browser\/[\w-]+$/.test(endpoint[1])) throw new Error('Malformed owned Chrome DevTools endpoint');
    const socket = new WebSocket(`ws://127.0.0.1:${endpoint[0]}${endpoint[1]}`);
    await new Promise((resolve, reject) => {
      const timer = setTimeout(() => { socket.close(); reject(new Error('Owned Chrome WebSocket did not open')); }, 15000);
      socket.addEventListener('open', () => { clearTimeout(timer); resolve(); }, { once: true });
      socket.addEventListener('error', error => { clearTimeout(timer); socket.close(); reject(error); }, { once: true });
    });
    cdp = new Cdp(socket);
    const version = await cdp.call('Browser.getVersion');
    const gpu = await cdp.call('SystemInfo.getInfo');
    await fs.writeFile(path.join(output, 'browser-gpu.json'), JSON.stringify({ version, gpu }, null, 2));
    hardware(gpu);
    // `all` checks the default page; `material` needs the development page, so it runs on its own.
    const modes = [];
    // The moving route is its own run: it needs route.html and makes a separate evidence record.
    for (const mode of args.case === 'all' ? cases.filter(mode => mode !== 'rain' && mode !== 'mesh-rows' && mode !== 'material' && mode !== 'shipping-boundary' && mode !== 'sprites-2d-cost' && mode !== 'sprites-crisp' && mode !== 'sprite-sheets' && mode !== 'route-diagnostic' && mode !== 'no-compile' && mode !== 'scale' && mode !== 'g4-route' && mode !== 'governor' && !mode.startsWith('interface-') && !mode.startsWith('sprites-field') && !mode.startsWith('moving-route') && !mode.startsWith('environment-') && !mode.startsWith('exit-') && !taauCases.includes(mode)) : [args.case]) {
      modes.push(...(mode === 'moving-route-controls' ? Object.keys(movingControls).map(control => `moving-route-${control}`) : mode === 'field-oracle' ? ['field-oracle-direct', 'field-oracle-frustum', 'field-oracle-occlusion'] : mode === 'route' || mode === 'exit-stops' ? (await routeStops(files, directory)).map(stop => mode === 'exit-stops' ? stop.replace(/^route-/, 'exit-stop-') : stop) : [mode]));
    }
    if (modes.some(mode => mode === 'scale' || mode === 'g4-route' || mode === 'no-compile' || mode.startsWith('moving-route'))) {
      await movingRouteFiles(files, directory, args.case === 'moving-route' && process.env.THRUM_SCENE === 'exit'
        ? 'exit-flythrough.json' : undefined);
    }
    const temporalDefinition = modes.includes('temporal')
      ? execFileSync('rustup', ['run', CHANNEL, 'cargo', 'run', '--locked', '--offline', '--quiet', '-p', 'thrum-render', '--example', 'temporal_witness'], { cwd: repo })
      : undefined;
    let assetsOrigin;
    let assetsSource;
    if (modes.includes('route-diagnostic')) await routeStops(files, directory);
    if (modes.some(mode => mode.startsWith('environment-') || ['rain', 'scale', 'g4-route', 'no-compile', 'temporal', 'valley', 'valley-recovery', 'valley-late-attach', 'params', 'material', 'material-disabled'].includes(mode) || (mode.startsWith('route-') && mode !== 'route-diagnostic') || mode.startsWith('moving-route') || mode.startsWith('exit-'))) ({ cook, origin: assetsOrigin, source: assetsSource } = await serveCooked(args, output, temporalDefinition));
    if (args.case.startsWith('interface-text') || args.case.startsWith('interface-status') || args.case === 'interface-modal') {
      ({ cook, origin: assetsOrigin, source: assetsSource } = await serveCooked({
        ...args, 'assets-source': 'tests/fixtures/game-ui/font-source',
      }, output));
    }
    for (const mode of modes) {
      if (taauCases.includes(mode)) results.push(await qualifyTaau({
        cdp, origin: serving.origin, output, mode, repo, timeout: args['timeout-ms'], waitFor, unloadGamePage,
      }));
      else if (mode === 'governor') results.push(await qualifyGovernor(cdp, serving.origin, output, files.get('/v1_game_bg.wasm')));
      else if (mode === 'extent') results.push(await qualifyExtent(cdp, serving.origin, output, args['timeout-ms'], files.get('/v1_game_bg.wasm')));
      else if (mode === 'shipping-boundary') results.push(await checkShippingBoundary(cdp, serving.origin, args['timeout-ms'], files.get('/v1_game_bg.wasm')));
      else if (mode === 'sprites-field' || mode === 'sprites-field-cost') results.push(await qualifySpriteField({
        cdp, origin: serving.origin, output, mode, timeout: args['timeout-ms'], wasm: files.get('/v1_game_bg.wasm'), existingGame, waitFor,
        commit: execFileSync('git', ['rev-parse', 'HEAD'], { cwd: repo, encoding: 'utf8' }).trim(),
      }));
      else if (mode === 'sprites-crisp') results.push(await qualifySpriteCrisp({
        cdp, origin: serving.origin, output, timeout: args['timeout-ms'],
        wasm: files.get('/v1_game_bg.wasm'), existingGame, waitFor, releaseGameGraphics, unloadGamePage,
        commit: execFileSync('git', ['rev-parse', 'HEAD'], { cwd: repo, encoding: 'utf8' }).trim(),
      }));
      else if (mode === 'interface-modal') results.push(await qualifyInterfaceModal({
        cdp, origin: serving.origin, fontOrigin: assetsOrigin, output, timeout: args['timeout-ms'],
        wasm: files.get('/v1_game_bg.wasm'), existingGame, waitFor, destroyActualDevice,
        releaseGameGraphics, unloadGamePage, encodePng,
        commit: execFileSync('git', ['rev-parse', 'HEAD'], { cwd: repo, encoding: 'utf8' }).trim(),
      }));
      else if (mode.startsWith('interface-status')) results.push(await qualifyInterfaceStatus({
        cdp, origin: serving.origin, fontOrigin: assetsOrigin, output,
        timeout: args['timeout-ms'], wasm: files.get('/v1_game_bg.wasm'), existingGame, waitFor, releaseGameGraphics, unloadGamePage,
        commit: execFileSync('git', ['rev-parse', 'HEAD'], { cwd: repo, encoding: 'utf8' }).trim(),
        costs: mode === "interface-status-cost", encodePng, oracle: path.join(repo, 'target/debug/examples/interface_status'),
      }));
      else if (mode.startsWith('interface-text')) results.push(await qualifyInterfaceText({
        cdp, origin: serving.origin, fontOrigin: assetsOrigin, source: assetsSource, output,
        timeout: args['timeout-ms'], wasm: files.get('/v1_game_bg.wasm'), existingGame, waitFor, releaseGameGraphics, unloadGamePage,
        commit: execFileSync('git', ['rev-parse', 'HEAD'], { cwd: repo, encoding: 'utf8' }).trim(),
        visual: mode === 'interface-text-visual', decodePng, encodePng,
      }));
      else if (mode.startsWith('interface-stage')) results.push(await qualifyInterface({
        cdp, origin: serving.origin, output, mode, timeout: args['timeout-ms'],
        wasm: files.get('/v1_game_bg.wasm'), existingGame, destroyActualDevice, waitFor,
        commit: execFileSync('git', ['rev-parse', 'HEAD'], { cwd: repo, encoding: 'utf8' }).trim(),
      }));
      else if (mode === 'sprites-2d' || mode === 'sprites-2d-cost') results.push(await qualifySprites({
        cdp, origin: serving.origin, output, mode, timeout: args['timeout-ms'],
        wasm: files.get('/v1_game_bg.wasm'), existingGame, destroyActualDevice, waitFor,
      }));
      else if (mode === 'rain') {
        const rainOutput = path.join(output, 'selected-store');
        await fs.mkdir(rainOutput);
        const selected = await serveCooked(args, rainOutput, undefined, true);
        try {
          const route = JSON.parse(await fs.readFile(path.join(repo, 'tests/v1-game/routes/exit-flythrough.json'), 'utf8'));
          const ordinaryHead = await cookedHead(output);
          const selectedHead = await cookedHead(rainOutput);
          if (ordinaryHead.root !== route.cooked_root || ordinaryHead.generation !== route.cooked_generation ||
              selectedHead.root === ordinaryHead.root || selectedHead.generation !== 1) {
            throw new Error(`Invalid exit stores: ordinary ${JSON.stringify(ordinaryHead)}, selected ${JSON.stringify(selectedHead)}`);
          }
          await fs.writeFile(path.join(output, 'rain-stores.json'), JSON.stringify({
            ordinary: ordinaryHead, selected: selectedHead,
          }, null, 2));
          results.push(await qualifyRainValley({
            cdp, origin: serving.origin, assetsOrigin, selectedAssetsOrigin: selected.origin,
            output, timeout: args['timeout-ms'], waitFor, existingGame,
          }));
        } finally {
          selected.cook.kill();
        }
      }
      else if (mode === 'lent-products') results.push(await lent.qualify(cdp, serving.origin, output, waitFor));
      else if (mode === 'mesh-rows') results.push(await rows.qualify(cdp, serving.origin, output, waitFor));
      else if (mode === 'temporal') results.push(await qualifyTemporal(cdp, serving.origin, output, args['timeout-ms'], assetsOrigin, waitFor, files, directory, temporalDefinition));
      else if (['effect-state', 'effect-after-opaque', 'effect-tick', 'effect-simulate-draw'].includes(mode)) {
        const { targetId } = await cdp.call('Target.createTarget', { url: 'about:blank' });
        const { sessionId } = await cdp.call('Target.attachToTarget', { targetId, flatten: true });
        try {
          await cdp.call('Runtime.enable', {}, sessionId);
          await cdp.call('Page.navigate', { url: `${serving.origin}/` }, sessionId);
          await waitFor(async () => {
            const r = await cdp.call('Runtime.evaluate', { expression: `document.querySelector('#status')?.textContent?.startsWith('Running')`, returnByValue: true }, sessionId);
            return r.result.value;
          }, args['timeout-ms'], 'effect page startup');
          const method = `qualify_${mode.replaceAll('-', '_')}`;
          const r = await cdp.call('Runtime.evaluate', { expression: `(async()=>{const game=await import('/v1_game.js');return await game.${method}();})()`, awaitPromise: true, returnByValue: true }, sessionId);
          if (r.exceptionDetails) throw new Error(JSON.stringify(r.exceptionDetails));
          const record = { case: mode, target: 'chrome-webgpu', exact: r.result.value };
          await fs.writeFile(path.join(output, `${mode}.json`), JSON.stringify(record, null, 2));
          if (mode === 'effect-tick') {
            record.released_devices = await releaseGameGraphics(cdp, sessionId, await existingGame(cdp, sessionId));
            await unloadGamePage(cdp, sessionId, args['timeout-ms']);
          }
          if (mode === 'effect-after-opaque') {
            await cdp.call('Page.navigate', { url: 'about:blank' }, sessionId);
            if (args.cook === 'target/debug/thrum-cook') execFileSync('rustup', ['run', CHANNEL, 'cargo', 'build', '--locked', '--offline', '-p', 'thrum-cook'], { cwd: repo, stdio: 'inherit' });
            const fixed = path.join(output, 'effect-after-opaque-fixed');
            const log = await fs.open(path.join(output, 'effect-fixed.log'), 'w');
            try {
              execFileSync(process.execPath, ['scripts/capture_v1_browser.mjs', '--mode', 'fixed', '--scene', 'noon', '--effect', 'slab', '--overlay', 'off', '--route-file', 'tests/v1-game/routes/effect-after-opaque.json', '--output', fixed, '--web-root', directory, '--cook', args.cook, '--chrome', args.chrome, '--assets-source', args['assets-source']], { cwd: repo, stdio: ['ignore', log.fd, log.fd], timeout: 180000 });
            } finally { await log.close(); }
            record.fixed_capture = path.relative(repo, path.join(fixed, 'manifest.json'));
          }
          await fs.writeFile(path.join(output, `${mode}.json`), JSON.stringify(record, null, 2));
          results.push(record);
        } finally { await cdp.call('Target.closeTarget', { targetId }); }
      } else if (mode === 'environment-off-parity') {
        const baseDirectory = path.resolve(process.env.THRUM_ENVIRONMENT_BASE_WEB);
        const baseFiles = await assets(baseDirectory);
        await routeStops(baseFiles, baseDirectory);
        results.push(await qualifyEnvironmentParity(cdp, serving.origin, output, args['timeout-ms'], assetsOrigin, baseFiles, serve, waitFor, existingGame));
      } else if (mode === 'environment-cost') {
        results.push(await qualifyEnvironmentCost(cdp, serving.origin, output, args['timeout-ms'], assetsOrigin, waitFor, existingGame));
      } else if (mode === 'environment') results.push(await qualifyEnvironment(cdp, serving.origin, output, args['timeout-ms'], waitFor, existingGame));
      else if (mode === 'content-edits') {
        const watched = await serveCooked(args, output);
        cook = watched.cook;
        results.push(await checkContentEdits(cdp, serving.origin, watched.origin, watched.source, output, waitFor, content));
      }
      else results.push(await qualify(cdp, mode, serving.origin, output, directory, files.get('/v1_game_bg.wasm'), args['timeout-ms'], assetsOrigin, assetsSource, files, args.verifyOwnedShutdown));
    }
    if (modes.includes('field-oracle-direct')) results.push(await compareFieldOracle(output, results));
  } catch (error) { failure = error; }
  finally {
    cook?.kill();
    // These cases may leave Chrome draining WebGPU resources after tab close.
    const drainGpuResources = taauOnly || statusCost || args.case === 'environment' || ['clouds-controls', 'clouds-ground-controls'].includes(args.case) || args.case === 'sprites-crisp' || args.case.startsWith('sprites-field');
    const shutdown = {};
    try {
      await cleanup(child, () => ended, cdp, server, profile, {
        graceMs: drainGpuResources ? 45000 : args.verifyOwnedShutdown ? 20000 : undefined,
        completedCost: args.case === 'sprites-field-cost' && results.length === 1,
        ownedShutdown: verifyOwnedShutdown ? { log: chromeLogPath, receipt: shutdown, retireHelpers: taauOnly } : undefined,
        // A fully sampled take has already retired its WebGPU device and
        // unloaded the page before requesting Chrome's own shutdown.
        allowTeardownWatchdog: (statusCost || taauOnly) && results.length === 1,
      });
    }
    catch (error) { failure = failure ? new AggregateError([failure, error], 'Qualification and cleanup failed') : error; }
    await fs.writeFile(path.join(output, 'run.json'), JSON.stringify({ chrome_shutdown: { exit_code: child?.exitCode, signal: child?.signalCode, ...shutdown }, passed: !failure, results, artifacts: Object.fromEntries([...files].map(([name, value]) => [name, value.sha256])), error: failure ? String(failure) : undefined, scope: taauOnly ? 'Production TAAU compute shader on procedural inputs; hardware Chrome readback, not a game or timing capture' : 'Actual built game; headless Apple M3 Max/Metal WebGPU function only; no timing/cadence claim' }, null, 2));
  }
  if (failure) throw failure;
  console.log(`PASS ${results.length} case(s); artifacts: ${output}`);
}

export { Cdp, addSnippets, assets, decodePng, serve, serveCooked, hardware, waitFor, cleanup, closeBrowserConnections, cookedHead, movingRouteFiles, destroyActualDevice, existingGame, releaseGameGraphics, unloadGamePage, injectCanvasFailure, readCanvasInjection };
if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main().catch(error => { console.error(error); process.exitCode = 1; });
}
