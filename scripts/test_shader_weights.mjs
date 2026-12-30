// Exercise first-picture selection without Chrome or a graphics adapter.
import assert from 'node:assert/strict';
import { FIRST_PICTURE_LIMIT, entries, firstPicture } from '../site/shader_weights.mjs';

const stage = entries('vertex: 123 operations\n  100  5 x light, 20 each\npixel: 40000 operations\n');
const requested = [
  { asked: 10, to: 11, programs: [[0, 'vertex'], [0, 'pixel']] },
  { asked: 12, to: 23, programs: [[1, null]] },
  { asked: 12, to: null, programs: [[0, 'pixel']] },
  { asked: 13, programs: [[2, 'deep']] },
];
const calls = [];
const rows = await firstPicture(requested, 12, module => {
  calls.push(module);
  return [stage, entries('dispatch: 39999 operations')][module];
});
assert.deepEqual(calls, [0, 1]);
assert.deepEqual(rows.map(row => row.entry), ['pixel', 'dispatch', 'vertex']);
assert.deepEqual(rows.filter(row => row.operations >= FIRST_PICTURE_LIMIT).map(row => row.entry), ['pixel']);
assert.throws(() => entries(''), /no entry/);
assert.throws(() => entries('a: 1 operations\na: 2 operations'), /Duplicate/);
for (const programs of [[], [[0, null]], [[0, 'stale']], [[null, 'vertex']]]) {
  await assert.rejects(firstPicture([{ asked: 0, programs }], 1, () => stage), /[Mm]issing|Uncaptured/);
}
await assert.rejects(firstPicture([], 1, () => stage), /No first-picture/);
console.log('First-picture shader selection and 40,000-operation cutoff passed.');
