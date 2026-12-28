// The page's own script for its pipelines, run as the page loads it. The browser's compiler is a stand-in that
// finishes a pipeline when the test says so.
import assert from 'node:assert/strict';
import { test } from 'node:test';

const PROCESSORS = 4;
Object.defineProperty(globalThis, 'navigator', { value: { hardwareConcurrency: PROCESSORS }, configurable: true });
const settle = () => new Promise(resolve => setImmediate(resolve));

/** A page with a fresh script and a device whose compiler waits for `finish`. */
let pages = 0;
async function page() {
  const compiling = new Map();
  const drawn = [];
  const atOnce = [];
  class Pass {
    setPipeline(pipeline) { drawn.push(['pipeline', pipeline.made]); }
    setBindGroup(index, group) { drawn.push(['group', index, group.layout]); }
    draw() { drawn.push(['draw']); }
    dispatchWorkgroups() { drawn.push(['dispatch']); }
  }
  const pipeline = label => ({ made: label, getBindGroupLayout: index => `${label} layout ${index}` });
  class Device {
    createShaderModule({ code }) { return { code }; }
    createPipelineLayout({ bindGroupLayouts }) { return { bindGroupLayouts }; }
    createBindGroup({ layout }) { return { layout }; }
    createCommandEncoder() { return { beginComputePass: () => new Pass(), beginRenderPass: () => new Pass() }; }
    createRenderPipeline({ label }) { atOnce.push(label); return pipeline(label); }
    createComputePipeline({ label }) { atOnce.push(label); return pipeline(label); }
    createRenderPipelineAsync({ label }) {
      return new Promise((resolve, reject) => compiling.set(label, why => (why ? reject(Error(why)) : resolve(pipeline(label)))));
    }
    createComputePipelineAsync(descriptor) { return this.createRenderPipelineAsync(descriptor); }
  }
  Object.assign(globalThis, {
    GPUDevice: Device, GPUComputePassEncoder: Pass, GPURenderPassEncoder: class extends Pass {}, GPURenderBundleEncoder: class extends Pass {},
  });
  for (const kind of ['GPURenderPassEncoder', 'GPURenderBundleEncoder']) {
    Object.assign(globalThis[kind].prototype, { setPipeline: Pass.prototype.setPipeline, setBindGroup: Pass.prototype.setBindGroup });
  }
  const script = await import(`../crates/thrum-app/src/web/pipelines.js?page=${pages += 1}`);
  script.installPipelines(['picture']);
  const device = new Device();
  return {
    script, device, drawn, atOnce,
    /** What the browser compiles now. */
    get compiles() { return [...compiling.keys()]; },
    /** Ask for a pipeline whose program is so long. */
    ask(label, length = 1, code = label.padEnd(length)) {
      return device.createComputePipeline({ label, layout: {}, compute: { module: device.createShaderModule({ code }), entryPoint: 'main' } });
    },
    async finish(label, why) {
      const done = compiling.get(label);
      compiling.delete(label);
      done(why);
      await settle();
    },
    /** Record a picture that draws with these, and say whether it lacks one. */
    picture(...pipelines) {
      script.beginPicture();
      for (const pipeline of pipelines) {
        const pass = device.createCommandEncoder({ label: 'picture' }).beginComputePass();
        pass.setPipeline(pipeline);
        pass.dispatchWorkgroups(1, 1, 1);
      }
      return script.pictureLacks();
    },
  };
}

test('a picture waits for what it draws with, and draws nothing until then', async () => {
  const { script, drawn, ask, picture, finish } = await page();
  const sky = ask('sky');
  ask('later');
  assert.equal(picture(sky), true);
  assert.deepEqual([drawn, script.pictureWaits(), script.pipelinesReady()], [[], true, [0, 1]]);
  await finish('sky');
  assert.deepEqual([script.pictureWaits(), script.pipelinesReady()], [false, [1, 1]]);
  assert.equal(picture(sky), false);
  assert.deepEqual(drawn, [['pipeline', 'sky'], ['dispatch']]);
});

test('the longest that a picture waits for comes first, and of the rest the shortest', async () => {
  const at = await page();
  const names = Array.from({ length: 12 }, (_, index) => `${index}`);
  const all = names.map((name, index) => at.ask(name, 100 + index));
  await settle();
  assert.deepEqual(at.compiles, ['0', '1', '2', '3'], 'nobody has said yet what is wanted');
  // The page is busy while it records, so it asks for twice as many as run at once.
  at.picture(...all.slice(5, 12));
  assert.deepEqual(at.compiles, ['0', '1', '2', '3', '11', '10', '9', '8']);
  for (const name of ['0', '1', '2', '3', '11']) await at.finish(name);
  assert.deepEqual(at.compiles, ['10', '9', '8', '7']);
  for (const name of ['10', '9', '8']) await at.finish(name);
  assert.deepEqual(at.compiles, ['7', '6', '5', '4']);
});

test('somebody who plays keeps most of the processors', async () => {
  const at = await page();
  for (let index = 0; index < 8; index += 1) at.ask(`${index}`, 10 + index);
  at.script.somebodyPlays(true);
  await settle();
  assert.deepEqual(at.compiles, ['0']);
  at.script.somebodyPlays(false);
  assert.equal(at.compiles.length, PROCESSORS);
});

test('one program is compiled once at a time', async () => {
  const at = await page();
  const [first, second] = [at.ask('first', 50, 'same'), at.ask('second', 50, 'same')];
  assert.equal(at.picture(first, second), true);
  assert.equal(at.compiles.length, 1);
  await at.finish(at.compiles[0]);
  assert.equal(at.compiles.length, 1, 'the other one follows');
  await at.finish(at.compiles[0]);
  assert.equal(at.picture(first, second), false);
});

test('work that is in no picture has its pipeline at once', async () => {
  const at = await page();
  const table = at.ask('table');
  at.device.createCommandEncoder({ label: 'a table' }).beginComputePass().setPipeline(table);
  assert.deepEqual([at.atOnce, at.drawn], [['table'], [['pipeline', 'table']]]);
  await at.script.everyPipeline();
});

test('a bind group whose layout is in a pipeline waits for it', async () => {
  const at = await page();
  const own = at.device.createComputePipeline({ label: 'own', layout: 'auto', compute: { module: at.device.createShaderModule({ code: '' }), entryPoint: 'main' } });
  const group = at.device.createBindGroup({ layout: own.getBindGroupLayout(1), entries: [] });
  const record = () => {
    at.script.beginPicture();
    at.device.createCommandEncoder({ label: 'picture' }).beginComputePass().setBindGroup(1, group);
    return at.script.pictureLacks();
  };
  assert.equal(record(), true);
  await at.finish('own');
  assert.equal(record(), false);
  assert.deepEqual(at.drawn, [['group', 1, 'own layout 1']]);
});

test('what the browser refuses is told in its words, and only a picture that needs it fails', async () => {
  const at = await page();
  const [sky, bad] = [at.ask('sky'), at.ask('bad')];
  const said = [];
  const { warn } = console;
  console.warn = line => said.push(line);
  await settle();
  await at.finish('sky');
  await at.finish('bad', 'too many bindings');
  console.warn = warn;
  assert.deepEqual(said, ['bad: too many bindings']);
  assert.equal(at.picture(sky), false);
  assert.throws(() => at.picture(bad), /^Error: bad: too many bindings$/);
  assert.deepEqual(await at.script.everyPipeline(), ['bad: too many bindings']);
});

test('a counted route draws pipelines first requested inside the tick', async () => {
  const { script, ask, device, atOnce, drawn } = await page();
  await script.everyPipeline();
  script.beginPicture(true);
  const wet = ask('wet');
  const pass = device.createCommandEncoder({ label: 'picture' }).beginComputePass();
  pass.setPipeline(wet);
  pass.dispatchWorkgroups(1, 1, 1);
  assert.deepEqual(atOnce, ['wet']);
  assert.equal(drawn.length, 2);
  assert.equal(script.pictureLacks(), false);
  await script.everyPipeline();
});

test('a late surface pass on an accepted encoder cannot go blank', async () => {
  const { script, ask, device, atOnce, drawn } = await page();
  const surface = ask('surface');
  const group = device.createBindGroup({ layout: surface.getBindGroupLayout(0), entries: [] });
  script.beginPicture();
  const encoder = device.createCommandEncoder({ label: 'picture' });
  assert.equal(script.pictureMisses(), false);
  script.sealPicture();
  const late = encoder.beginRenderPass();
  late.setBindGroup(0, group);
  late.setPipeline(surface);
  late.draw();
  assert.deepEqual(atOnce, ['surface']);
  assert.deepEqual(drawn, [['group', 0, 'surface layout 0'], ['pipeline', 'surface'], ['draw']]);
  assert.equal(script.pictureMisses(), false);
  await script.everyPipeline();
});

test('a late rejection on a lost device leaves its replacement alone', async () => {
  const at = await page();
  assert.equal(at.picture(at.ask('old')), true);
  const old = at.script.everyPipeline();
  at.script.installPipelines(['picture']);
  assert.equal(at.picture(at.ask('new')), true);
  await at.finish('old', 'device lost');
  assert.match((await old)[0], /retired/);
  assert.deepEqual(at.script.pipelinesReady(), [0, 1]);
  await at.finish('new');
  assert.deepEqual(at.script.pipelinesReady(), [1, 1]);
  assert.deepEqual(await at.script.everyPipeline(), []);
});
