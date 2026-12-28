// Exercise the page script and the JSON that a browser turn returns to the tool.
import { test } from 'node:test';
import assert from 'node:assert/strict';

globalThis.window = {};
let time = 0;
globalThis.requestAnimationFrame = resolve => resolve(++time);
await import('../crates/thrum-cli/support/review_capture.js');

async function pictures(worlds) {
  let index = -1;
  let next;
  let ended = false;
  window.thrum = {
    capture() {},
    frame() {
      index++;
      next = {
        pixels: new Uint8Array(4), width: 1, height: 1,
        submission: 73 + index, tick: worlds[index].commit_tick,
      };
      return true;
    },
    witness: () => JSON.stringify(worlds[index]),
    poll() {
      const current = next;
      next = undefined;
      return current;
    },
    endCapture() { ended = true; },
  };
  const turn = await window.thrumTake.capture({ frames: worlds.length, durationMs: 200, settings: [] });
  assert.equal(ended, true);
  return JSON.parse(JSON.stringify(turn.pictures)).map(picture => picture.world);
}

test('two submissions at the same tick keep their own 3D camera and timeline', async () => {
  const view3d = x => ({ eye: [x, 1, 2], forward: [0, 0, -1], up: [0, 1, 0], fov: 50 });
  const expected = [1, 2].map(x => ({ timeline: 7, view: null, view3d: view3d(x) }));
  const shown = await pictures(expected.map(world => ({ ...world, commit_tick: 10, extra: true })));
  assert.deepEqual(shown, expected);
});

test('a flat take needs no extra camera', async () => {
  const world = { timeline: 3, view: { centre: [4, 5], height: 10 } };
  assert.deepEqual(await pictures([{ ...world, commit_tick: 18 }]), [world]);
});
