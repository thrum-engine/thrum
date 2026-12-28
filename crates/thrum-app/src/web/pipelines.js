// The pipelines of a page. A browser compiles one after another in `createComputePipeline` and
// `createRenderPipeline`, holding the whole page up, and side by side in their `Async` forms. wgpu calls only
// the first two, so from `install` on they return a stand-in, and the stand-in's pipeline is compiled behind it.
//
// A picture is recorded as if every pipeline were there. One that meets a stand-in whose pipeline is not says so,
// is thrown away, and its pipelines come before all others. So the first picture waits for what it draws with
// and for nothing else, and what the game needs later is compiled while somebody plays.
// scripts/test_page_pipelines.mjs runs this file as it is.

const KINDS = ['createComputePipeline', 'createRenderPipeline'];
const DRAWS = ['draw', 'drawIndexed', 'drawIndirect', 'drawIndexedIndirect', 'multiDrawIndirect', 'multiDrawIndexedIndirect',
  'dispatchWorkgroups', 'dispatchWorkgroupsIndirect', 'executeBundles'];
const nothing = () => {};

const native = {};
/** The labels of the encoders whose work may be thrown away. */
let pictures;
let generation = 0;
/** Stand-ins that nobody has begun to compile, the longest first. The next one is at the end. */
const asked = [];
let compiling = 0;
/** How many stand-ins have no pipeline yet. While it is zero nothing here costs a picture anything. */
let unmade = 0;
/** What the picture being recorded has missed, and what the last one that was thrown away waits for. */
const missed = new Set();
let wanted = new Set();
/** Of all that pictures have waited for, how many are ready and how many there are. */
const waits = { ready: 0, all: 0 };
/** What the browser would not build, and who waits until nothing is left to compile. */
let refused = false;
const refusals = [];
const idle = [];
const passes = new WeakSet();
// Once the host has accepted a scene, late surface and UI passes must draw in full.
let sealed = true;
/** Each module's text by a number, and how long it is, which tells roughly how long it compiles. */
const modules = new WeakMap();
const texts = new Map();
let numbered = 0;
/**
 * The programs that are being compiled, and what waits for one of them. The browser compiles the same program
 * twice when it is asked for twice at once, and in no time when it has done it before.
 */
const programs = new Map();

const processors = globalThis.navigator?.hardwareConcurrency || 4;
/** Whether somebody plays. */
let plays = false;

class Pipeline {
  #generation = generation;
  #device; #kind; #descriptor; #made;
  /** Why there is no pipeline, once the browser has refused it. */
  refused;
  begun = false;
  constructor(device, kind, descriptor) {
    this.#device = device;
    this.#kind = kind;
    this.#descriptor = descriptor;
    // The part of it that takes longest.
    const stage = descriptor.fragment ?? descriptor.compute ?? descriptor.vertex;
    const { text, size } = modules.get(stage.module) ?? { size: 0 };
    this.size = size;
    this.program = `${text} ${stage.entryPoint} ${JSON.stringify(stage.constants ?? {})}`;
    unmade += 1;
  }
  get label() { return this.#descriptor.label ?? ''; }
  get ready() { return this.#made !== undefined; }
  /** The pipeline, made at once if it has to be. */
  get made() {
    if (!this.#made) this.#take(native[this.#kind].call(this.#device, this.#descriptor));
    return this.#made;
  }
  #take(pipeline) {
    if (this.#generation !== generation || this.#made) return;
    this.#made = pipeline;
    this.#descriptor = { label: this.label, layout: this.#descriptor.layout };
    if (!this.refused) this.#settle();
  }
  #settle() {
    unmade -= 1;
    if (wanted.delete(this) && !this.refused) waits.ready += 1;
    if (unmade) return;
    texts.clear();
    for (const tell of idle.splice(0)) tell();
  }
  /** A group's layout. Where the browser works the layouts out from the shader, it has to have compiled it. */
  getBindGroupLayout(index) {
    const known = this.#descriptor.layout?.groups?.[index];
    if (known || this.ready) return known ?? this.#made.getBindGroupLayout(index);
    return new Layout(this, index);
  }
  /** Compile it, or wait until the same program is compiled for another pipeline. */
  begin() {
    this.begun = true;
    const twins = programs.get(this.program);
    if (twins) twins.push(this);
    else this.#compile();
  }
  async #compile() {
    programs.set(this.program, []);
    compiling += 1;
    try {
      this.#take(await this.#device[`${this.#kind}Async`](this.#descriptor));
    } catch (error) {
      if (this.#generation === generation && !this.#made) {
        this.refused = `${this.label || 'a pipeline with no label'}: ${error.message}`;
        console.warn(this.refused);
        refusals.push(this.refused);
        refused = true;
        this.#settle();
      }
    }
    if (this.#generation !== generation) return;
    compiling -= 1;
    const twins = programs.get(this.program);
    programs.delete(this.program);
    for (const twin of twins) if (!twin.ready) twin.begin();
    next();
  }
}

/** The layout of a group that a pipeline which is not there yet will name. */
class Layout {
  constructor(pipeline, index) {
    this.pipeline = pipeline;
    this.index = index;
  }
  get made() { return this.pipeline.made.getBindGroupLayout(this.index); }
}

/** A bind group of such a layout, made when a pass binds it. */
class Group {
  #device; #descriptor; #made;
  constructor(device, descriptor) {
    this.#device = device;
    this.#descriptor = descriptor;
    this.pipeline = descriptor.layout.pipeline;
  }
  get ready() { return this.pipeline.ready; }
  get made() {
    if (!this.#made) {
      this.#made = native.createBindGroup.call(this.#device, whole(this.#descriptor));
      this.#descriptor = undefined;
    }
    return this.#made;
  }
}

/** The descriptor of a bind group with a layout that is there. */
const whole = descriptor => ({ label: descriptor.label, layout: descriptor.layout.made, entries: descriptor.entries });

/**
 * Begin up to `limit` that a picture waits for. The rest fills the processors that are left, and only a part of
 * them while somebody plays. Of the rest the shortest come first. Many of them are what the second picture uses
 * and the first did not, and the longest would hold up what a picture waits for now.
 */
function next(limit = processors) {
  for (const pipeline of wanted) {
    if (compiling >= limit) return;
    if (!pipeline.begun) pipeline.begin();
  }
  const most = plays ? Math.max(1, processors >> 2) : processors;
  while (asked.length && compiling < most) {
    const pipeline = asked.pop();
    if (!pipeline.begun && !pipeline.ready) pipeline.begin();
  }
}

/** A pass of a picture that lacks a pipeline draws nothing more, because nobody will see it. */
function hollow(pass) {
  for (const draw of DRAWS) if (draw in pass) pass[draw] = nothing;
}

/** From now on the page's pipelines are stand-ins. `labels` are those that a picture's encoders carry. */
export function installPipelines(labels) {
  // A retired device may still finish or reject outstanding work. Its callbacks
  // cannot settle the replacement's promises, count towards it or refuse it.
  generation += 1;
  for (const tell of idle.splice(0)) tell();
  asked.length = 0;
  programs.clear();
  texts.clear();
  missed.clear();
  wanted.clear();
  waits.ready = waits.all = compiling = unmade = 0;
  refused = plays = false;
  sealed = true;
  refusals.length = 0;
  pictures = labels;
  if (native.createCommandEncoder) return;
  const device = GPUDevice.prototype;
  for (const name of [...KINDS, 'createBindGroup', 'createCommandEncoder', 'createPipelineLayout', 'createShaderModule']) native[name] = device[name];
  for (const kind of KINDS) {
    device[kind] = function (descriptor) {
      const pipeline = new Pipeline(this, kind, descriptor);
      // The code that asked runs on first, so what it uses straight away is compiled once.
      if (!asked.length) queueMicrotask(() => next());
      const shorter = asked.findIndex(other => other.size <= pipeline.size);
      asked.splice(shorter < 0 ? asked.length : shorter, 0, pipeline);
      return pipeline;
    };
  }
  device.createShaderModule = function (descriptor) {
    const module = native.createShaderModule.call(this, descriptor);
    const { code } = descriptor;
    if (!texts.has(code)) texts.set(code, numbered += 1);
    modules.set(module, { text: texts.get(code), size: code.length });
    return module;
  };
  device.createPipelineLayout = function (descriptor) {
    const groups = [...descriptor.bindGroupLayouts].map(group => (group instanceof Layout ? group.made : group));
    const layout = native.createPipelineLayout.call(this, { label: descriptor.label, bindGroupLayouts: groups });
    layout.groups = groups;
    return layout;
  };
  device.createBindGroup = function (descriptor) {
    if (!(descriptor.layout instanceof Layout)) return native.createBindGroup.call(this, descriptor);
    const group = new Group(this, descriptor);
    return group.ready ? group.made : group;
  };
  device.createCommandEncoder = function (descriptor) {
    const encoder = native.createCommandEncoder.call(this, descriptor);
    if ((unmade || refused) && pictures.includes(descriptor?.label)) {
      for (const begin of ['beginComputePass', 'beginRenderPass']) {
        const of = encoder[begin];
        encoder[begin] = function (pass) {
          const begun = of.call(this, pass);
          passes.add(begun);
          return begun;
        };
      }
    }
    return encoder;
  };
  for (const encoder of ['GPUComputePassEncoder', 'GPURenderPassEncoder', 'GPURenderBundleEncoder']) {
    const { prototype } = globalThis[encoder];
    const { setPipeline, setBindGroup } = prototype;
    prototype.setPipeline = function (pipeline) {
      if (!(pipeline instanceof Pipeline)) return setPipeline.call(this, pipeline);
      if (pipeline.ready || sealed || !passes.has(this)) return setPipeline.call(this, pipeline.made);
      missed.add(pipeline);
      hollow(this);
    };
    prototype.setBindGroup = function (index, group, ...offsets) {
      if (!(group instanceof Group)) return setBindGroup.call(this, index, group, ...offsets);
      if (group.ready || sealed || !passes.has(this)) return setBindGroup.call(this, index, group.made, ...offsets);
      missed.add(group.pipeline);
      hollow(this);
    };
  }
}

/** Nothing has been recorded of the next picture. */
export function beginPicture(everyPipelineFirst = false) {
  // A counted tick cannot be replayed. A pipeline created during the tick, after
  // the initial asynchronous preparation, has to be ready at its first draw.
  sealed = everyPipelineFirst;
  missed.clear();
}

/** The host has checked for misses and is about to acquire a drawable. */
export function sealPicture() {
  sealed = true;
}

/** Whether anything recorded since then lacks a pipeline. */
export const pictureMisses = () => missed.size > 0;

/**
 * Whether what was recorded since `beginPicture` lacks a pipeline. Those it lacks are compiled before all others.
 * Throws the browser's words if it would not build one of them.
 */
export function pictureLacks() {
  if (!missed.size) return false;
  const never = [...missed].map(pipeline => pipeline.refused).filter(Boolean);
  if (never.length) throw Error(never.join('\n'));
  const fresh = [...missed].filter(pipeline => !pipeline.ready && !wanted.has(pipeline));
  if (fresh.length) {
    waits.all += fresh.length;
    // The one that takes longest decides how long the picture waits, so it is begun first.
    wanted = new Set([...wanted, ...fresh].sort((one, other) => other.size - one.size));
    // The page is busy, so what is finished has not been told yet. The browser keeps the others in this order.
    next(2 * processors);
  }
  return true;
}

/** Whether a picture that was thrown away still waits for a pipeline. */
export const pictureWaits = () => wanted.size > 0;

/** Say whether somebody plays. Until then the page may use all there is. */
export function somebodyPlays(now) {
  if (plays === now) return;
  plays = now;
  next();
}

/** How many of the pipelines that pictures have waited for are ready, and how many there are. */
export const pipelinesReady = () => [waits.ready, waits.all];

/** Wait until every pipeline asked for is there, and answer what the browser would not build since the last call. */
export async function everyPipeline() {
  // What is asked for in the meantime counts too.
  const started = generation;
  await null;
  while (unmade && started === generation) await new Promise(tell => idle.push(tell));
  if (started !== generation) return ['graphics device retired during preparation'];
  return refusals.splice(0);
}
