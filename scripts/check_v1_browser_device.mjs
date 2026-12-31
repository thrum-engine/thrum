// Shared HTTP/cooked serving, PNG encoding/decoding, and WebGPU device helpers for check_v1_browser.mjs.
import fs from 'node:fs/promises';
import { createServer } from 'node:http';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import zlib from 'node:zlib';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { CHANNEL } from './rust_compiler.mjs';

export const repo = fileURLToPath(new URL('../', import.meta.url));
export const sleep = ms => new Promise(resolve => setTimeout(resolve, ms));
export const sha = bytes => createHash('sha256').update(bytes).digest('hex');
let interrupted;
export function setInterrupted(error) { interrupted = error; }
export function getInterrupted() { return interrupted; }

export async function waitFor(check, milliseconds, description) {
  const deadline = Date.now() + milliseconds;
  while (Date.now() < deadline) {
    const value = await check();
    if (value) return value;
    await sleep(100);
  }
  throw new Error(`Timed out: ${description}`);
}

export class Cdp {
  constructor(socket) {
    this.socket = socket;
    this.next = 0;
    this.pending = new Map();
    this.event = () => {};
    socket.addEventListener('message', event => {
      const packet = JSON.parse(event.data);
      if (!packet.id) return this.event(packet);
      const item = this.pending.get(packet.id);
      if (!item) return;
      clearTimeout(item.timer);
      this.pending.delete(packet.id);
      packet.error ? item.reject(new Error(JSON.stringify(packet.error))) : item.resolve(packet.result);
    });
    socket.addEventListener('close', () => {
      for (const item of this.pending.values()) { clearTimeout(item.timer); item.reject(new Error('CDP connection closed')); }
      this.pending.clear();
    });
  }
  call(method, params = {}, sessionId, timeoutMs = 15000) {
    return new Promise((resolve, reject) => {
      if (this.socket.readyState !== WebSocket.OPEN) { reject(new Error(`CDP connection is not open: ${method}`)); return; }
      const id = ++this.next;
      const timer = setTimeout(() => { this.pending.delete(id); reject(new Error(`CDP timeout: ${method}`)); }, timeoutMs);
      this.pending.set(id, { resolve, reject, timer });
      try { this.socket.send(JSON.stringify({ id, method, params, ...(sessionId ? { sessionId } : {}) })); }
      catch (error) { clearTimeout(timer); this.pending.delete(id); reject(error); }
    });
  }
}

export async function assets(directory) {
  const result = new Map();
  for (const [name, type] of [['index.html', 'text/html'], ['v1_game.js', 'text/javascript'], ['v1_game_bg.wasm', 'application/wasm'], ['thrum-controls.js', 'text/javascript'], ['host-page.js', 'text/javascript']]) {
    const bytes = await fs.readFile(path.join(directory, name));
    result.set(`/${name}`, { bytes, type, sha256: sha(bytes) });
  }
  await addSnippets(result, directory);
  return result;
}

// Serve the scripts that crates bring to a build. wasm-bindgen puts them in `snippets`, and the
// page's module does not load without them.
export async function addSnippets(files, directory, under = '') {
  const folder = path.join(directory, 'snippets');
  for (const name of await fs.readdir(folder, { recursive: true }).catch(() => [])) {
    if (!name.endsWith('.js')) continue;
    const bytes = await fs.readFile(path.join(folder, name));
    files.set(`${under}/snippets/${name}`, { bytes, type: 'text/javascript', sha256: sha(bytes) });
  }
}


export async function serve(files, receive) {
  const server = createServer((request, response) => {
    if (receive?.(request, response)) return;
    let pathname;
    try { pathname = new URL(request.url, 'http://localhost').pathname; }
    catch { response.writeHead(400).end(); return; }
    const file = files.get(pathname === '/' ? '/index.html' : pathname);
    // Requests per path, so a check can prove the page never fetched a file.
    files.requested ??= new Map();
    files.requested.set(pathname, (files.requested.get(pathname) ?? 0) + 1);
    if (!file || !['GET', 'HEAD'].includes(request.method)) { response.writeHead(404).end(); return; }
    response.writeHead(200, { 'Content-Type': file.type, 'Content-Length': file.bytes.length, 'Cache-Control': 'no-store' });
    response.end(request.method === 'HEAD' ? undefined : file.bytes);
  });
  await new Promise((resolve, reject) => { server.once('error', reject); server.listen(0, '127.0.0.1', resolve); });
  return { server, origin: `http://127.0.0.1:${server.address().port}` };
}

export function hardware(gpu) {
  const devices = JSON.stringify(gpu.gpu.devices);
  if (/swiftshader|llvmpipe|lavapipe|software raster|basic render/i.test(devices)) throw new Error(`Software GPU rejected: ${devices}`);
  if (!/Apple M3 Max/i.test(devices) || !/Metal/i.test(devices)) throw new Error(`Expected this qualification target's Apple M3 Max/Metal GPU: ${devices}`);
  if (gpu.gpu.featureStatus.webgpu !== 'enabled') throw new Error(`Hardware WebGPU unavailable: ${gpu.gpu.featureStatus.webgpu}`);
}

const observeFaults = `document.addEventListener('DOMContentLoaded', () => {
  const status = document.querySelector('#status');
  if (!status) return;
  const inspect = () => { if (/fault:/i.test(status.textContent)) console.error(status.textContent); };
  new MutationObserver(inspect).observe(status, {childList:true,subtree:true,characterData:true}); inspect();
});`;
const readState = `JSON.stringify({status:document.querySelector('#status')?.textContent,player:document.querySelector('#player')?.textContent,width:document.querySelector('canvas')?.width,height:document.querySelector('canvas')?.height,hidden:document.hidden})`;
const playerX = state => { const match = /player x=([-\d.]+)/.exec(state.player ?? ''); return match ? Number(match[1]) : undefined; };
const field = (status, key) => Number(new RegExp(`(?:^|[ ;])${key}=(\\d+)(?:[ ;]|$)`).exec(status)?.[1]);
const gameState = '({report:game.report(),complete:game.complete?.() ?? false,paused:game.paused(),time:game.time_of_day(),fault:game.graphics_fault(),recovering:game.recovering(),recoveryError:game.graphics_recovery_error(),player:game.controlled_position()})';

// A 4x4 opaque RGB PNG of one colour.
export function solidPng(rgb) {
  return encodePng(4, 4, Buffer.from(Array.from({ length: 16 }, () => rgb).flat()), 3);
}

export function encodePng(width, height, pixels, channels = 4) {
  const crc = buffer => { let c = ~0; for (const byte of buffer) { c ^= byte; for (let k = 0; k < 8; k++) c = c & 1 ? (c >>> 1) ^ 0xedb88320 : c >>> 1; } return ~c >>> 0; };
  const chunk = (type, data) => { const body = Buffer.concat([Buffer.from(type), data]); const out = Buffer.alloc(body.length + 8); out.writeUInt32BE(data.length, 0); body.copy(out, 4); out.writeUInt32BE(crc(body), body.length + 4); return out; };
  const header = Buffer.alloc(13); header.writeUInt32BE(width, 0); header.writeUInt32BE(height, 4); header[8] = 8; header[9] = channels === 4 ? 6 : 2;
  const stride = width * channels;
  const rows = Buffer.alloc(height * (1 + stride));
  for (let y = 0; y < height; y++) {
    pixels.copy(rows, y * (1 + stride) + 1, y * stride, (y + 1) * stride);
  }
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', header), chunk('IDAT', zlib.deflateSync(rows)), chunk('IEND', Buffer.alloc(0))]);
}

// Cook the valley into a fresh store under the run directory and serve it with the G5 dev server.
export async function serveCooked(args, output, temporalDefinition, rain = false) {
  const log = await fs.open(path.join(output, 'cook.log'), 'a');
  // Watch a copy, so the live-edit step never touches repository sources.
  const source = path.join(output, 'source');
  await fs.cp(path.resolve(repo, args['assets-source']), source, { recursive: true });
  if (args.case === 'interface-status') {
    execFileSync('cargo', ['build', '--locked', '--offline', '-p', 'v1-game', '--example', 'interface_status'],
      { cwd: repo, stdio: 'inherit' });
  }
  if (args.case === 'content-edits' ) {
    execFileSync('python3', ['scripts/edit_valley_content.py', source, 'prepare'], { cwd: repo });
  }
  if (['exit-scene', 'exit-stops', 'rain'].includes(args.case)) {
    const exit = path.join(repo, 'tests/v1-game/assets/exit');
    for (const name of await fs.readdir(exit)) {
      if (/^(terrain|exit-.*)\.(bin|gltf|png)$/.test(name)) {
        await fs.copyFile(path.join(exit, name), path.join(source, name));
      }
    }
  }
  if (rain) {
    const patch = path.join(repo, 'tests/v1-game/assets/rain/patch');
    for (const name of await fs.readdir(patch)) {
      if (/\.(bin|gltf)$/.test(name)) await fs.copyFile(path.join(patch, name), path.join(source, name));
    }
  }
  if (temporalDefinition) {
    const fixture=JSON.parse(temporalDefinition);
    const v=fixture.volume, bytes=Buffer.alloc(16+v.extent.reduce((a,b)=>a*b,1),v.density);
    bytes.write('TVOL',0,'ascii');v.extent.forEach((n,i)=>bytes.writeUInt32LE(n,4+i*4));
    await fs.writeFile(path.join(source,`${v.name}.tvol`),bytes);
  }
  const cook = spawn(path.resolve(repo, args.cook), ['watch', source, path.join(output, 'store'), '--serve', '127.0.0.1:0'], { stdio: ['ignore', log.fd, log.fd] });
  await log.close();
  let exited = false;
  cook.once('exit', () => { exited = true; });
  const origin = await waitFor(async () => {
    if (exited) throw new Error('thrum-cook exited before serving');
    const text = await fs.readFile(path.join(output, 'cook.log'), 'utf8');
    const served = /^serving (http:\/\/\S+)$/m.exec(text);
    return served && /generation 1\b/.test(text) ? served[1] : undefined;
  }, 120000, 'cooked valley dev server');
  return { cook, origin, source };
}

// Stretch the showcase rock to twice its height in the watched copy: only its POSITION data and
// bounds change, so any pixel change after the swap comes from geometry, not texture or material.
export async function stretchRock(source) {
  const gltfPath = path.join(source, 'rock.gltf');
  const gltf = JSON.parse(await fs.readFile(gltfPath, 'utf8'));
  const position = gltf.accessors[gltf.meshes[0].primitives[0].attributes.POSITION];
  const view = gltf.bufferViews[position.bufferView];
  if (position.componentType !== 5126 || position.type !== 'VEC3' || gltf.buffers.length !== 1) throw new Error('Rock POSITION layout changed');
  const binPath = path.join(source, gltf.buffers[0].uri);
  const bin = await fs.readFile(binPath);
  const start = (view.byteOffset ?? 0) + (position.byteOffset ?? 0), stride = view.byteStride ?? 12;
  for (let i = 0; i < position.count; i++) bin.writeFloatLE(bin.readFloatLE(start + i * stride + 4) * 2, start + i * stride + 4);
  position.min[1] *= 2;
  position.max[1] *= 2;
  await fs.writeFile(binPath, bin);
  await fs.writeFile(gltfPath, JSON.stringify(gltf));
}

export async function existingGame(cdp, sessionId) {
  const prototype = await cdp.call('Runtime.evaluate', { expression: "import('/v1_game.js').then(m => m.BrowserGame.prototype)", awaitPromise: true }, sessionId);
  if (prototype.exceptionDetails || !prototype.result.objectId) throw new Error('Existing BrowserGame prototype unavailable');
  const { objects } = await cdp.call('Runtime.queryObjects', { prototypeObjectId: prototype.result.objectId }, sessionId);
  await cdp.call('Runtime.releaseObject', { objectId: prototype.result.objectId }, sessionId);
  const invoke = async (body, args = []) => {
    const result = await cdp.call('Runtime.callFunctionOn', { objectId: objects.objectId, returnByValue: true, awaitPromise: true,
      functionDeclaration: `function(...args){if(this.length!==1)throw new Error(\`Expected one existing BrowserGame, found \${this.length}\`);const game=this[0];${body}}`,
      arguments: args.map(value => ({ value })) }, sessionId);
    if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
    return result.result.value;
  };
  return {
    objectId: objects.objectId,
    read: () => invoke(`return ${gameState};`),
    setVisible: visible => invoke('game.set_visible(args[0],performance.now());return true;', [visible]),
    invoke,
  };
}

export async function queryActualDevices(cdp, sessionId) {
  const prototype = await cdp.call('Runtime.evaluate', { expression: 'GPUDevice.prototype' }, sessionId);
  if (prototype.exceptionDetails || !prototype.result.objectId) throw new Error('Actual WebGPU device prototype unavailable');
  try {
    const { objects } = await cdp.call('Runtime.queryObjects', { prototypeObjectId: prototype.result.objectId }, sessionId);
    return objects;
  } finally {
    await cdp.call('Runtime.releaseObject', { objectId: prototype.result.objectId }, sessionId);
  }
}

export async function destroyActualDevice(cdp, sessionId, previous, onDestroy) {
  const objects = await queryActualDevices(cdp, sessionId);
  const selected = await cdp.call('Runtime.callFunctionOn', { objectId: objects.objectId,
    functionDeclaration: 'function(previous){const fresh=this.filter(device=>!previous?.includes(device));if(fresh.length!==1)throw new Error(`Expected one fresh actual GPUDevice, found ${fresh.length}`);return fresh[0];}',
    arguments: [previous ? { objectId: previous } : { value: null }] }, sessionId);
  if (selected.exceptionDetails || !selected.result.objectId) throw new Error('Unique current GPUDevice unavailable');
  onDestroy();
  await destroyRetainedDevice(cdp, sessionId, selected.result.objectId);
  const count = await cdp.call('Runtime.callFunctionOn', { objectId: objects.objectId,
    functionDeclaration: 'function(){return this.length;}', returnByValue: true }, sessionId);
  return { allDevices: objects.objectId, device: selected.result.objectId, count: count.result.value };
}

export async function destroyRetainedDevice(cdp, sessionId, objectId) {
  const result = await cdp.call('Runtime.callFunctionOn', { objectId,
    functionDeclaration: 'function(){this.destroy();return true;}', returnByValue: true }, sessionId);
  if (result.exceptionDetails || result.result.value !== true) throw new Error('Actual WebGPU device destruction failed');
}

// Count WebGPU calls on one actual device and its queue once armed. The page reaches WebGPU through
// wasm-bindgen's instance method calls, so own-property wrappers see every call on this device.
// Armed after a loss is observed, the count proves no GPU work reaches the lost device.
export async function watchDeviceCalls(cdp, sessionId, objectId) {
  const result = await cdp.call('Runtime.callFunctionOn', { objectId, returnByValue: true,
    functionDeclaration: `function(){
      if(this.__thrumCalls)return true;
      const state={armed:false,calls:{}};
      const wrap=(target,prototype,names)=>{for(const name of names){const original=prototype[name];if(typeof original!=='function')continue;
        Object.defineProperty(target,name,{configurable:true,writable:true,value:function(...args){if(state.armed)state.calls[name]=(state.calls[name]??0)+1;return Reflect.apply(original,this,args);}});}};
      wrap(this,GPUDevice.prototype,Object.getOwnPropertyNames(GPUDevice.prototype).filter(name=>/^(create|import|pushErrorScope|popErrorScope)/.test(name)));
      wrap(this.queue,GPUQueue.prototype,['submit','writeBuffer','writeTexture','copyExternalImageToTexture','onSubmittedWorkDone']);
      this.__thrumCalls=state;return true;}` }, sessionId);
  if (result.exceptionDetails || result.result.value !== true) throw new Error(`Device call watch unavailable: ${JSON.stringify(result.exceptionDetails)}`);
}

export async function armDeviceCalls(cdp, sessionId, objectId) {
  const result = await cdp.call('Runtime.callFunctionOn', { objectId, returnByValue: true,
    functionDeclaration: 'function(){this.__thrumCalls.armed=true;return true;}' }, sessionId);
  if (result.exceptionDetails || result.result.value !== true) throw new Error('Device call watch could not be armed');
}

export async function lostDeviceCalls(cdp, sessionId, objectId) {
  const result = await cdp.call('Runtime.callFunctionOn', { objectId, returnByValue: true,
    functionDeclaration: 'function(){return this.__thrumCalls.calls;}' }, sessionId);
  if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
  const calls = result.result.value;
  if (Object.keys(calls).length) throw new Error(`GPU calls reached the lost device: ${JSON.stringify(calls)}`);
  return calls;
}

// The game's camera yaw (display degrees, from its control model) and solar time (hours, from the
// committed world), read from the game rather than the page's sliders.
export async function gameView(game) {
  return game.invoke(`const model=JSON.parse(game.controls_json());const entries=Array.isArray(model)?model:model.controls;
    const yaw=entries.find(entry=>entry.key==='camera.yaw');if(!yaw||typeof yaw.value!=='number')throw new Error('camera.yaw control has no value');
    return {yaw:yaw.value,hours:game.time_of_day()*24};`);
}

export async function injectCanvasFailure(cdp, sessionId, method, sentinel) {
  const result = await cdp.call('Runtime.evaluate', { expression: `(()=>{
    const prototype=GPUCanvasContext.prototype;
    const method=${JSON.stringify(method)};
    const descriptor=Object.getOwnPropertyDescriptor(prototype,method);
    if(typeof descriptor?.value!=='function'||(!descriptor.configurable&&!descriptor.writable))throw new Error('Canvas method cannot be wrapped: '+method);
    const canvas=document.querySelector('canvas');const state={hits:0};
    state.restored=()=>Object.getOwnPropertyDescriptor(prototype,method).value===descriptor.value;
    if(method==='getCurrentTexture'){
      const configure=Object.getOwnPropertyDescriptor(prototype,'configure');
      state.configures=0;
      Object.defineProperty(prototype,'configure',{...configure,value:function(...args){
        const result=Reflect.apply(configure.value,this,args);
        if(this.canvas===canvas)state.configures++;
        return result;
      }});
      state.restoreConfigure=()=>Object.defineProperty(prototype,'configure',configure);
    }
    const wrapper=function(...args){
      if(this.canvas!==canvas)return Reflect.apply(descriptor.value,this,args);
      state.hits++;
      Object.defineProperty(prototype,method,descriptor);
      throw new Error(${JSON.stringify(sentinel)});
    };
    Object.defineProperty(prototype,method,{...descriptor,value:wrapper});
    if(prototype[method]!==wrapper)throw new Error('Canvas failure wrapper was not installed: '+method);
    return state;
  })()` }, sessionId);
  if (result.exceptionDetails || !result.result.objectId) throw new Error(`Canvas failure injection unavailable for ${method}: ${JSON.stringify(result.exceptionDetails)}`);
  return result.result.objectId;
}

export async function readCanvasInjection(cdp, sessionId, objectId) {
  const result = await cdp.call('Runtime.callFunctionOn', { objectId, returnByValue: true,
    functionDeclaration: 'function(){this.restoreConfigure?.();return {hits:this.hits,restored:this.restored(),configures:this.configures};}' }, sessionId);
  if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
  return result.result.value;
}


export function decodePng(bytes) {
  let offset = 8, width, height, channels;
  const data = [];
  while (offset < bytes.length) {
    const length = bytes.readUInt32BE(offset), type = bytes.toString('latin1', offset + 4, offset + 8);
    const body = bytes.subarray(offset + 8, offset + 8 + length);
    if (type === 'IHDR') {
      width = body.readUInt32BE(0); height = body.readUInt32BE(4);
      if (body[8] !== 8 || ![2, 6].includes(body[9]) || body[12] !== 0) throw new Error('Unsupported screenshot PNG');
      channels = body[9] === 6 ? 4 : 3;
    } else if (type === 'IDAT') data.push(body);
    offset += length + 12;
  }
  const raw = zlib.inflateSync(Buffer.concat(data)), stride = width * channels, rgba = Buffer.alloc(width * height * 4);
  let previous = Buffer.alloc(stride);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)], line = Buffer.from(raw.subarray(y * (stride + 1) + 1, (y + 1) * (stride + 1)));
    for (let i = 0; i < stride; i++) {
      const a = i >= channels ? line[i - channels] : 0, b = previous[i], c = i >= channels ? previous[i - channels] : 0;
      const p = a + b - c, pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
      line[i] = (line[i] + [0, a, b, (a + b) >> 1, pa <= pb && pa <= pc ? a : pb <= pc ? b : c][filter]) & 255;
    }
    for (let x = 0; x < width; x++) {
      for (let k = 0; k < 3; k++) rgba[(y * width + x) * 4 + k] = line[x * channels + k];
      rgba[(y * width + x) * 4 + 3] = channels === 4 ? line[x * channels + 3] : 255;
    }
    previous = line;
  }
  return { width, height, rgba };
}

// Fraction of pixels whose channels differ by more than 12 between two same-size images.
export function changedFraction(first, second) {
  if (first.width !== second.width || first.height !== second.height) throw new Error('Compared captures differ in size');
  let changed = 0;
  for (let i = 0; i < first.rgba.length; i += 4) {
    if (Math.max(...[0, 1, 2].map(k => Math.abs(first.rgba[i + k] - second.rgba[i + k]))) > 12) changed++;
  }
  return changed / (first.width * first.height);
}

const materialHooks = {
  identity: 'fn cooked_surface(surface: CookedSurface, at: CookedSurfacePoint) -> CookedSurface {\n    return surface;\n}\n',
  // A misspelt identifier on line 3, column 21.
  misspelt: 'fn cooked_surface(surface: CookedSurface, at: CookedSurfacePoint) -> CookedSurface {\n    var out = surface;\n    out.roughness = roughnes * 0.5;\n    return out;\n}\n',
  green: 'fn cooked_surface(surface: CookedSurface, at: CookedSurfacePoint) -> CookedSurface {\n    var out = surface;\n    out.base_colour = vec4(0.2, 1.0, 0.3, 1.0);\n    out.roughness = 0.3;\n    return out;\n}\n',
};

// Explicit material reloads on the cooked valley: a visible valid reload, a refused hook that
// leaves the last pixels with its file and line, and a device replaced while a reload is
// outstanding. Animation-frame intervals around the valid reload are recorded; headless Chrome
// on a shared GPU, so they are contended observations, not a performance claim.
// The default page with ?material: the reload is compiled out, so the page exports no material
// methods, shows no material controls and never fetches the hook.

export async function screenshot(cdp, sessionId, output, mode, options = {}) {
  const image = await cdp.call('Page.captureScreenshot', { format: 'png', ...(options.clip ? { clip: options.clip, captureBeyondViewport: true } : {}) }, sessionId);
  const bytes = Buffer.from(image.data, 'base64');
  if (options.maximumBytes !== undefined && bytes.length > options.maximumBytes) throw new Error('Screenshot image budget exceeded');
  const file = options.file ?? `${mode}-final.png`;
  await fs.writeFile(path.join(output, file), bytes);
  return { file, bytes: bytes.length, sha256: sha(bytes), width: bytes.readUInt32BE(16), height: bytes.readUInt32BE(20) };
}


export async function unloadGamePage(cdp, sessionId, timeout) {
  const { errorText } = await cdp.call('Page.navigate', { url: 'about:blank' }, sessionId);
  if (errorText) throw new Error(`Could not unload the WebGPU page: ${errorText}`);
  await waitFor(async () => {
    const { result } = await cdp.call('Runtime.evaluate', {
      expression: "location.href === 'about:blank' && document.readyState === 'complete'",
      returnByValue: true,
    }, sessionId).catch(error => {
      if (/execution context was destroyed|cannot find context/i.test(error.message)) return {};
      throw error;
    });
    return result?.value === true;
  }, timeout, 'WebGPU page unloaded');
}

export async function releaseGameGraphics(cdp, sessionId, game) {
  await game.setVisible(false);
  const { objectId } = await queryActualDevices(cdp, sessionId);
  try {
    const result = await cdp.call('Runtime.callFunctionOn', { objectId, awaitPromise: true, returnByValue: true,
      functionDeclaration: `async function() {
        document.querySelector('#scene')?.getContext('webgpu')?.unconfigure();
        await Promise.all(this.map(device => {
          device.destroy();
          return device.lost;
        }));
        return this.length;
      }`,
    }, sessionId);
    if (result.exceptionDetails) throw new Error(JSON.stringify(result.exceptionDetails));
    return result.result.value;
  } finally {
    await cdp.call('Runtime.releaseObject', { objectId }, sessionId);
  }
}

