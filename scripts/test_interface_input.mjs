// Exercise the exported adapter directly. Node EventTarget uses the dispatch target like the DOM.
import assert from 'node:assert/strict';
import { copyFile, mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

class NodeTarget extends EventTarget {
  constructor(control = false) {
    super();
    this.control = control;
  }
  closest() { return this.control ? this : null; }
  style = {};
  width = 400;
  height = 300;
  getBoundingClientRect() { return { left: 0, top: 0, width: 200, height: 150 }; }
  setPointerCapture() {}
}

globalThis.document = new NodeTarget();
globalThis.window = new NodeTarget();
globalThis.Element = NodeTarget;
globalThis.location = { hash: '' };
const root = await mkdtemp(join(tmpdir(), 'thrum-input-'));
async function loadAdapters() {
  try {
    await writeFile(join(root, 'package.json'), '{"type":"module"}');
    for (const name of ['interface-input.js', 'host-page.js', 'thrum-controls.js']) {
      const crate = name === 'thrum-controls.js' ? 'thrum-controls' : 'thrum-app';
      await copyFile(join('crates', crate, 'web', name), join(root, name));
    }
    const load = name => import(pathToFileURL(join(root, name)));
    return { ...await load('interface-input.js'), ...await load('host-page.js') };
  } finally {
    await rm(root, { recursive: true, force: true });
  }
}
const { mountInterfaceInput, mountPage } = await loadAdapters();
const canvas = new NodeTarget();
const field = new NodeTarget(true);
const held = new Set();
const calls = [];
let interruptions = 0;
mountInterfaceInput(canvas, {
  key(code, down) {
    calls.push([code, down]);
    if (down) held.add(code);
    else held.delete(code);
  },
  pointer(kind, phase, id) {
    const key = kind + id;
    if (phase === 'down' || phase === 'move') held.add(key);
    else held.delete(key);
  },
  interrupt() {
    interruptions++;
    held.clear();
  },
});

function send(to, type, target, detail = {}) {
  const event = new Event(type, { cancelable: true });
  Object.defineProperty(event, 'target', { value: target });
  Object.assign(event, { code: 'KeyW', button: 0, pointerType: 'touch', pointerId: 7, ...detail });
  to.dispatchEvent(event);
  return event.defaultPrevented;
}

assert.equal(send(window, 'keydown', field), false);
assert.deepEqual(calls, []);
assert.equal(send(window, 'keydown', canvas), true);
assert.equal(send(window, 'keyup', field), false, 'DOM controls own default key handling');
assert.deepEqual(calls, [['KeyW', true], ['KeyW', false]], 'release held keys even over a field');
for (const [target, type, origin] of [
  [document, 'focusin', field], [window, 'blur', window], [document, 'visibilitychange', document],
]) {
  const previous = interruptions;
  send(window, 'keydown', canvas);
  send(canvas, 'pointerdown', canvas);
  send(canvas, 'mousedown', canvas);
  assert.equal(held.size, 3);
  send(document, 'focusin', canvas);
  document.hidden = false;
  send(document, 'visibilitychange', document);
  assert.equal(interruptions, previous);
  document.hidden = type === 'visibilitychange';
  send(target, type, origin);
  assert.equal(interruptions, previous + 1, type);
  assert.equal(held.size, 0);
  send(window, 'mousemove', field);
  send(canvas, 'pointermove', canvas);
  assert.equal(held.size, 0, 'old contacts stay cancelled');
  const end = calls.length;
  send(window, 'keyup', field);
  assert.equal(calls.length, end, 'interrupted press cannot generate another release');
}
console.log('PASS held keyup, DOM focus, blur, visibility and cancelled mouse/touch contacts');

document.hidden = false;
const physical = [];
const page = mountPage({
  key(code, down) { physical.push([code, down]); return true; },
  focus_lost() { physical.push('lost'); },
  set_visible() {},
}, { canFrame: () => false });
send(window, 'keydown', canvas);
send(window, 'keyup', field);
send(window, 'keydown', canvas);
send(document, 'focusin', field);
send(window, 'keydown', canvas, { repeat: true });
send(window, 'keyup', field);
assert.deepEqual(physical, [['KeyW', true], ['KeyW', false], ['KeyW', true], 'lost']);
page.stop();
console.log('PASS physical hotkeys and interrupted repeat');
