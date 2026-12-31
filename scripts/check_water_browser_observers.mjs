// Browser GPU observers and pixel/field inspection helpers for check_water_browser.mjs.
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import zlib from 'node:zlib';
import { CHANNEL } from './rust_compiler.mjs';

export const waterHistoryObserver = `
  const writeWaterBuffer=GPUQueue.prototype.writeBuffer;
  globalThis.__waterParameters=null;
  globalThis.__lensHistory=null;
  GPUQueue.prototype.writeBuffer=function(buffer,offset,data,start,size){
    if(buffer.label==='water lens history inputs'&&offset===0){
      const byteStart=(start??0)*(data.BYTES_PER_ELEMENT??1);
      const source=new DataView(data.buffer??data,(data.byteOffset??0)+byteStart,96);
      __lensHistory={lens_admitted:source.getUint32(84,true)!==0,
        lens_previous_admitted:source.getUint32(88,true)!==0,
        lens_medium_compared:source.getUint32(92,true)!==0};
    }
    if(buffer.label==='water parameters'&&offset===0){
      const byteStart=(start??0)*(data.BYTES_PER_ELEMENT??1);
      const source=new DataView(data.buffer??data,(data.byteOffset??0)+byteStart,16);
      __waterParameters={water_history_valid:source.getFloat32(8,true)===0,
        water_previous_seconds:source.getFloat32(4,true)};
    }
    return writeWaterBuffer.apply(this,arguments);
  };
`;
export const delay = ms => new Promise(r=>setTimeout(r,ms));
export const assert = (ok,text) => {if(!ok) throw Error(text);};
export const hash = bytes => createHash('sha256').update(bytes).digest('hex');
export const lensRoute = (fixture, arm) => `?lens=${fixture}&arm=${arm}`;
export const forcingObserver = `
  globalThis.__forcingUploads=[];
  const sendForcingBytes=GPUQueue.prototype.writeBuffer;
  GPUQueue.prototype.writeBuffer=function(buffer,offset,data,start,size){
    if(buffer.label==='sea forcing powers'){
      __forcingUploads.push({offset,bytes:size??data.byteLength});
    }
    return sendForcingBytes.apply(this,arguments);
  };
`;
export const lensClock = `
  globalThis.__lensPasses={gather:0,cut:0,composition:0};
  let lensGame;
  Object.defineProperty(window,'game',{
    configurable:true,
    get:()=>lensGame,
    set(game){
      lensGame=game;
      const setVisible=game.set_visible.bind(game);
      game.set_visible=(visible,timestamp)=>{
        globalThis.__lensClockOrigin??=timestamp;
        return setVisible(visible,timestamp);
      };
    },
  });
`;
export const lensObserver = lensClock+`
  const watchLensPipeline=(prototype, label, kind)=>{
    const setPipeline=prototype.setPipeline;
    prototype.setPipeline=function(pipeline){
      if(pipeline.label===label)__lensPasses[kind]++;
      return setPipeline.call(this,pipeline);
    };
  };
  watchLensPipeline(GPUComputePassEncoder.prototype,'water gather','gather');
  watchLensPipeline(GPURenderPassEncoder.prototype,'water through lens','composition');
  watchLensPipeline(GPUComputePassEncoder.prototype,'water lens cut','cut');
`;
// Read the published Ground and sky lighting products from ordinary scene submissions.
export const cloudObserver = `
  let groundSurface;
  const lighting = {};
  const createTexture=GPUDevice.prototype.createTexture;
  GPUDevice.prototype.createTexture=function(desc){
    if(['sky overlay','atmosphere specular cube'].includes(desc.label)){
      const texture=createTexture.call(this,{...desc,usage:desc.usage|GPUTextureUsage.COPY_SRC});
      lighting[desc.label]=texture;
      return texture;
    }
    if(desc.label!=='cloud surface field')return createTexture.call(this,desc);
    groundSurface=createTexture.call(this,{...desc,usage:desc.usage|GPUTextureUsage.COPY_SRC});
    return groundSurface;
  };
  const groundBuffers={};
  const createBuffer=GPUDevice.prototype.createBuffer;
  GPUDevice.prototype.createBuffer=function(desc){
    if(!['cloud ground frame','cloud fog table'].includes(desc.label))return createBuffer.call(this,desc);
    const buffer=createBuffer.call(this,{...desc,usage:desc.usage|GPUBufferUsage.COPY_SRC});
    groundBuffers[desc.label]=buffer;
    return buffer;
  };
  globalThis.__readGround=async()=>{
    const device=__devices.at(-1);
    const stage=device.createBuffer({size:256,usage:GPUBufferUsage.COPY_DST|GPUBufferUsage.MAP_READ});
    const commands=device.createCommandEncoder();
    // [180,5] is a node of the example's (-320,-225), 2.5 m bed lattice.
    commands.copyTextureToBuffer({texture:groundSurface,origin:[200,92,0]},
      {buffer:stage,bytesPerRow:256},[1,1,1]);
    commands.copyBufferToBuffer(groundBuffers['cloud ground frame'],0,stage,16,16);
    commands.copyBufferToBuffer(groundBuffers['cloud fog table'],32,stage,32,16);
    device.queue.submit([commands.finish()]);
    await stage.mapAsync(GPUMapMode.READ);
    const values=Array.from(new Float32Array(stage.getMappedRange(),0,12));
    stage.unmap();stage.destroy();
    return {surface:values.slice(0,3),lattice:values.slice(4,7),amount:values[9]};
  };
  globalThis.__readGroundLighting=async()=>{
    const device=__devices.at(-1);
    const hashes={};
    for(const name of ['sky overlay','atmosphere specular cube']){
      const texture=lighting[name];
      const {width,height,depthOrArrayLayers}=texture;
      const pitch=Math.ceil(width*8/256)*256;
      const stage=device.createBuffer({size:pitch*height*depthOrArrayLayers,
        usage:GPUBufferUsage.COPY_DST|GPUBufferUsage.MAP_READ});
      const commands=device.createCommandEncoder();
      commands.copyTextureToBuffer({texture},{buffer:stage,bytesPerRow:pitch,rowsPerImage:height},
        [width,height,depthOrArrayLayers]);
      device.queue.submit([commands.finish()]);
      await stage.mapAsync(GPUMapMode.READ);
      const bytes=new Uint8Array(width*8*height*depthOrArrayLayers);
      const mapped=new Uint8Array(stage.getMappedRange());
      for(let row=0;row<height*depthOrArrayLayers;row++){
        bytes.set(mapped.subarray(row*pitch,row*pitch+width*8),row*width*8);
      }
      stage.unmap();stage.destroy();
      const digest=await crypto.subtle.digest('SHA-256',bytes);
      hashes[name]=Array.from(new Uint8Array(digest),byte=>byte.toString(16).padStart(2,'0')).join('');
    }
    return hashes;
  };
`;
// Change only reflection mip zero immediately before the real water pass.
export const reflectionObserver = `
  let reflection, paint;
  globalThis.__reflectionWrites=0;
  const createTexture=GPUDevice.prototype.createTexture;
  GPUDevice.prototype.createTexture=function(desc){
    const texture=createTexture.call(this,desc);
    if(desc.label==='atmosphere specular cube') reflection=texture;
    return texture;
  };
  globalThis.__setReflectionPaint=swap=>{
    const device=__devices.at(-1);
    const shader=device.createShaderModule({code:\`
      @group(0) @binding(0) var output: texture_storage_2d_array<rgba16float,write>;
      @compute @workgroup_size(8,8)
      fn paint(@builtin(global_invocation_id) id:vec3<u32>) {
        let size=textureDimensions(output);
        if any(id.xy>=size) { return; }
        let q=2.0*(vec2<f32>(id.xy)+0.5)/vec2<f32>(size)-1.0;
        let z=array<f32,6>(-q.x,q.x,q.y,-q.y,1.0,-1.0)[id.z];
        let red=vec4(500.0,8.0,4.0,0.0);
        let blue=vec4(4.0,8.0,500.0,0.0);
        textureStore(output,vec2<i32>(id.xy),i32(id.z),select(blue,red,z*\${swap?-1:1}.0>0.0));
      }\`});
    const pipeline=device.createComputePipeline({layout:'auto',compute:{module:shader,entryPoint:'paint'}});
    const view=reflection.createView({dimension:'2d-array',baseMipLevel:0,mipLevelCount:1});
    const group=device.createBindGroup({layout:pipeline.getBindGroupLayout(0),entries:[{binding:0,resource:view}]});
    paint={pipeline,group};
  };
  const beginRender=GPUCommandEncoder.prototype.beginRenderPass;
  GPUCommandEncoder.prototype.beginRenderPass=function(desc){
    if(paint&&desc.label?.endsWith('water surface')){
      const pass=this.beginComputePass({label:'reflection-only water inspection'});
      pass.setPipeline(paint.pipeline);pass.setBindGroup(0,paint.group);
      pass.dispatchWorkgroups(Math.ceil(reflection.width/8),Math.ceil(reflection.height/8),6);pass.end();
      paint=undefined;
      __reflectionWrites++;
    }
    return beginRender.call(this,desc);
  };
`;

export function waterChromaAt(bytes, start, end, width, height){
  let sum=0,count=0;
  for(let y=Math.floor(0.68*height);y<0.88*height;y++){
    for(let x=Math.floor(start*width);x<end*width;x++){
      const at=4*(y*width+x);
      sum+=bytes[at]-bytes[at+2];count++;
    }
  }
  return sum/count;
}

export const underLightObserver = `
  const mappingBuffers=new WeakSet();
  const gatherBuffers=new WeakSet();
  let submittedShaftExtent;
  const createBuffer=GPUDevice.prototype.createBuffer;
  GPUDevice.prototype.createBuffer=function(desc){
    const buffer=createBuffer.call(this,desc);
    if(desc.label==='Sun-path window mapping') mappingBuffers.add(buffer);
    if(desc.label==='water gather regions') gatherBuffers.add(buffer);
    return buffer;
  };
  const writeBuffer=GPUQueue.prototype.writeBuffer;
  GPUQueue.prototype.writeBuffer=function(buffer,offset,data,...rest){
    // Move only the light window, keeping both the receiver and the caster fixed.
    const shift=Number(new URLSearchParams(location.search).get('shadow-window-shift'));
    if(offset===0&&(gatherBuffers.has(buffer)||(shift&&mappingBuffers.has(buffer)))){
      const bytes=new Uint8Array(data.buffer??data,data.byteOffset??0,data.byteLength);
      const elementBytes=data.BYTES_PER_ELEMENT??1;
      const start=(rest[0]??0)*elementBytes;
      const end=rest[1]===undefined?bytes.length:start+rest[1]*elementBytes;
      if(gatherBuffers.has(buffer)){
        // OpticsInputs.shaft_extent follows five 16-byte vectors in the uniform.
        const extentOffset=5*16;
        const inputs=new DataView(bytes.buffer,bytes.byteOffset+start,end-start);
        submittedShaftExtent=[inputs.getUint32(extentOffset,true),inputs.getUint32(extentOffset+4,true)];
        return writeBuffer.call(this,buffer,offset,data,...rest);
      }
      const copy=bytes.slice(start,end);
      if(copy.length<16)throw Error('incomplete Sun-path window upload');
      const window=new DataView(copy.buffer);
      window.setFloat32(4,window.getFloat32(4,true)+shift,true);
      return writeBuffer.call(this,buffer,offset,copy);
    }
    return writeBuffer.call(this,buffer,offset,data,...rest);
  };
  const lightTextures=new Map();
  const createTexture=GPUDevice.prototype.createTexture;
  GPUDevice.prototype.createTexture=function(desc){
    const texture=createTexture.call(this,desc);
    if(['Sun-path irradiance field','underwater Sun shafts'].includes(desc.label)){
      lightTextures.set(desc.label,texture);
    }
    return texture;
  };
  function half(bits){
    const sign=bits&32768?-1:1, exponent=(bits>>10)&31, significand=bits&1023;
    return exponent===0?sign*significand*2**-24:sign*(1+significand/1024)*2**(exponent-15);
  }
  globalThis.__readUnderLight=async(label,width,height,layers)=>{
    const texture=lightTextures.get(label);
    if(!texture)throw Error('missing submitted '+label);
    const isShafts=label==='underwater Sun shafts';
    let divisor;
    if(isShafts){
      const capacity=[texture.width,texture.height];
      divisor=[2,3,4].find(value=>[width,height].every((view,axis)=>
        Math.min(Math.ceil(view/value),capacity[axis])===submittedShaftExtent?.[axis]));
      if(divisor===undefined)throw Error('invalid submitted shaft extent '+submittedShaftExtent);
      [width,height]=submittedShaftExtent;
    }
    const device=__devices.at(-1), encoder=device.createCommandEncoder();
    const stride=Math.ceil(width*8/256)*256;
    const buffer=device.createBuffer({size:stride*height*layers,usage:GPUBufferUsage.COPY_DST|GPUBufferUsage.MAP_READ});
    encoder.copyTextureToBuffer({texture},{buffer,bytesPerRow:stride,rowsPerImage:height},{width,height,depthOrArrayLayers:layers});
    device.queue.submit([encoder.finish()]);
    await buffer.mapAsync(GPUMapMode.READ);
    const words=new Uint16Array(buffer.getMappedRange());
    let dry=0, wet=0, dryWithRadiance=0;
    if(isShafts){
      for(let y=0;y<height;y++)for(let x=0;x<width;x++){
        const offset=y*stride/2+x*4;
        if(half(words[offset+3])===-1){
          dry++;
          dryWithRadiance+=Number([0,1,2].some(channel=>half(words[offset+channel])!==0));
        }else{
          wet++;
        }
      }
    }
    const values=Array.from({length:layers},(_,layer)=>{
      const field=new Float32Array(width*height);
      for(let y=0;y<height;y++)for(let x=0;x<width;x++){
        field[y*width+x]=half(words[(layer*height+y)*stride/2+x*4]);
      }
      return field;
    });
    buffer.unmap();buffer.destroy();
    if(isShafts){
      const field=values[0];
      const centrePixel=[Math.floor(width/2),Math.floor(height/2)];
      return {negative:field.filter(x=>x<0).length,positive:field.filter(x=>x>0).length,
        peak:field.reduce((a,b)=>Math.max(a,Math.abs(b)),0), center:field[centrePixel[1]*width+centrePixel[0]],
        extent:[width,height],divisor,centrePixel,
        dry,wet,dryWithRadiance};
    }
    const difference=(a,b)=>a.reduce((n,x,i)=>n+Math.abs(x-b[i]),0)/a.length;
    let temporal=null;
    if(globalThis.__lastCaustics)temporal=values.map((field,i)=>difference(field,__lastCaustics[i]));
    globalThis.__lastCaustics=values;
    return {rungs:values.map(field=>({mean:field.reduce((n,x)=>n+x,0)/field.length,
      deviation:field.reduce((n,x)=>n+Math.abs(x-1),0)/field.length})),
      depthDifference:difference(values[2],values[10]),temporal};
  };
`;
export const fallObserver = `
  const fallViews=new WeakMap();
  const makeTexture=GPUDevice.prototype.createTexture;
  GPUDevice.prototype.createTexture=function(desc){
    if(desc.format==='rg16float'||desc.format==='r8unorm'||desc.format==='depth32float'){
      desc={...desc,usage:desc.usage|GPUTextureUsage.COPY_SRC};
    }
    return makeTexture.call(this,desc);
  };
  const makeView=GPUTexture.prototype.createView;
  GPUTexture.prototype.createView=function(...args){
    const view=makeView.apply(this,args);
    fallViews.set(view,this);
    return view;
  };
  const render=GPUCommandEncoder.prototype.beginRenderPass;
  globalThis.__fallDraws=0;
  let fallSamples, background, sheetDepth, watchFall=false;
  globalThis.__watchFall=()=>{fallSamples=undefined;watchFall=true;};
  GPUCommandEncoder.prototype.beginRenderPass=function(desc){
    const solid=desc.label?.endsWith('waterfall sheet');
    const colour=desc.label?.endsWith('waterfall translucency');
    if(!solid&&!colour)return render.call(this,desc);
    if(solid)__fallDraws++;
    if(!watchFall)return render.call(this,desc);
    const device=__devices.at(-1);
    const copy=(view,bytes,aspect)=>{
      const source=fallViews.get(view);
      const stride=Math.ceil(source.width*bytes/256)*256;
      const buffer=device.createBuffer({size:stride*source.height,usage:GPUBufferUsage.COPY_DST|GPUBufferUsage.MAP_READ});
      this.copyTextureToBuffer({texture:source,aspect},
        {buffer,bytesPerRow:stride},[source.width,source.height]);
      return {buffer,stride};
    };
    // Read depth before either fall pass, then read the rendered motion
    // and coverage after the colour pass that writes those attachments.
    if(solid){
      const depth=desc.depthStencilAttachment.view;
      background=copy(depth,4,'depth-only');
      const pass=render.call(this,desc);
      const end=pass.end.bind(pass);
      pass.end=()=>{end();sheetDepth=copy(depth,4,'depth-only');};
      return pass;
    }
    if(!background||!sheetDepth)throw Error('waterfall colour drawn without the depth pass');
    watchFall=false;
    const pass=render.call(this,desc);
    const end=pass.end.bind(pass);
    pass.end=()=>{
      end();
      fallSamples=[
        copy(desc.colorAttachments[1].view,4,'all'),
        copy(desc.colorAttachments[2].view,1,'all'),
        sheetDepth,
        background
      ];
      background=undefined;
      sheetDepth=undefined;
    };
    return pass;
  };
  globalThis.__fallInputs=async(width,height)=>{
    if(!fallSamples)throw Error('waterfall frame attachments were not seen');
    const [m,r,d,b]=await Promise.all(fallSamples.map(async({buffer,stride})=>{
      await buffer.mapAsync(GPUMapMode.READ);
      const view=new DataView(buffer.getMappedRange().slice(0));
      buffer.unmap();buffer.destroy();
      return {view,stride};
    }));
    const half=h=>{
      const bits=(h>>>10)&31, fraction=(h&1023)/1024;
      return (h&32768?-1:1)*(bits===0?fraction*2**-14:(1+fraction)*2**(bits-15));
    };
    const rows=[];
    for(let y=0;y<height;y++){
      let count=0,sum=0,minDepth=1,maxDepth=0;
      for(let x=Math.floor(width*.18);x<Math.floor(width*.82);x++){
        const coverage=r.view.getUint8(y*r.stride+x);
        const movement=-half(m.view.getUint16(y*m.stride+4*x+2,true));
        if(coverage<45||movement<=.03||movement>40)continue;
        const depth=d.view.getFloat32(y*d.stride+4*x,true);
        // Contact spray writes its own motion but leaves the opaque depth.
        // The two speed stations use moving fragments on the sheet itself.
        if(depth<=b.view.getFloat32(y*b.stride+4*x,true))continue;
        minDepth=Math.min(depth,minDepth);maxDepth=Math.max(depth,maxDepth);
        count++;sum+=movement;
      }
      if(count>3)rows.push({y,count,motion:sum/count,minDepth,maxDepth});
    }
    return rows;
  };
`;
export function riverLookAt(rgba, station, width, height) {
  // Windows stay within the submitted water for the three fixed river lenses.
  const windows={
    riffle:[[0.53,0.64,0.50,0.55]],
    pool:[[0.56,0.64,0.66,0.78]],
    ledge:[[0.24,0.40,0.47,0.60],[0.62,0.75,0.66,0.76]],
  };
  return windows[station].map(([x0,x1,y0,y1])=>{
    let edge=0,bright=0,count=0;
    for(let y=Math.floor(y0*height);y<y1*height;y+=2){
      for(let x=Math.floor(x0*width);x<x1*width;x+=2){
        const at=(y*width+x)*4;
        const [r,g,b]=rgba.subarray(at,at+3);
        const delta=(r+g+b-rgba[at+8]-rgba[at+9]-rgba[at+10])/3;
        edge+=delta*delta;
        if(Math.min(r,g,b)>145&&Math.max(r,g,b)-Math.min(r,g,b)<55)bright++;
        count++;
      }
    }
    return {edge_rms:Math.sqrt(edge/count),bright_cover:bright/count};
  });
}
export const frameInfo = text => Object.fromEntries(
  text.split(' ').map(pair => pair.split('=')).map(([key, value]) => [key, Number(value)]),
);
export async function until(fn,label,timeout=180000) {
  const end=Date.now()+timeout;
  while(Date.now()<end) {const v=await fn(); if(v)return v; await delay(50);}
  throw Error(`Timed out: ${label}`);
}
class Cdp {
  constructor(socket) {
    this.socket=socket; this.next=0; this.pending=new Map(); this.faults=[];
    socket.onmessage=({data})=>{
      const p=JSON.parse(data), pending=this.pending.get(p.id);
      if(pending) {this.pending.delete(p.id);clearTimeout(pending.timer);p.error?pending.reject(Error(JSON.stringify(p.error))):pending.resolve(p.result);}
      if(p.method==='Runtime.exceptionThrown')this.faults.push(p.params);
      if(p.method==='Runtime.consoleAPICalled'&&p.params.type==='error')this.faults.push(p.params.args.map(a=>a.value??a.description).join(' '));
    };
    socket.onclose=event=>{for(const p of this.pending.values()){clearTimeout(p.timer);p.reject(Error(`CDP closed ${event.code}: ${event.reason}`));}this.pending.clear();};
  }
  call(method,params={},sessionId) {
    return new Promise((resolve,reject)=>{
      const id=++this.next, timer=setTimeout(()=>reject(Error(`CDP timeout ${method}`)),120000);
      this.pending.set(id,{resolve,reject,timer});this.socket.send(JSON.stringify({id,method,params,...(sessionId?{sessionId}:{})}));
    });
  }
}
export function png(rgba,width,height) {
  const chunk=(name,data)=>{
    const body=Buffer.concat([Buffer.from(name),data]);let crc=~0;
    if(!zlib.crc32)for(const b of body){crc^=b;for(let k=0;k<8;k++)crc=crc&1?(crc>>>1)^0xedb88320:crc>>>1;}
    const out=Buffer.alloc(body.length+8);out.writeUInt32BE(data.length);body.copy(out,4);out.writeUInt32BE(zlib.crc32?.(body)??(~crc>>>0),body.length+4);return out;
  };
  const header=Buffer.alloc(13);header.writeUInt32BE(width);header.writeUInt32BE(height,4);header[8]=8;header[9]=6;
  const rows=Buffer.concat(Array.from({length:height},(_,y)=>Buffer.concat([Buffer.from([0]),rgba.subarray(y*width*4,(y+1)*width*4)])));
  return Buffer.concat([Buffer.from([137,80,78,71,13,10,26,10]),chunk('IHDR',header),chunk('IDAT',zlib.deflateSync(rows,{level:1})),chunk('IEND',Buffer.alloc(0))]);
}
// This observer only appends copies to the ordinary frame encoder. No field shader is replaced.
export const pageObserver = `
  globalThis.__devices=[];globalThis.__buffers={};globalThis.__faults=[];
  // The inspection supplies the page's frame opportunities from one RAF loop.
  globalThis.__requestCaptureFrame=window.requestAnimationFrame.bind(window);
  window.requestAnimationFrame=()=>-1;
  const request=GPUAdapter.prototype.requestDevice;
  GPUAdapter.prototype.requestDevice=async function(...args){
    const d=await request.apply(this,args);__devices.push(d);
    globalThis.__deviceLoss=null;
    d.lost.then(info=>{
      if(d===__devices.at(-1))globalThis.__deviceLoss=info.reason+' '+info.message;
    });
    d.addEventListener('uncapturederror',e=>__faults.push(String(e.error.message)));
    return d;
  };
`;
export const observer = pageObserver+`
  const create=GPUDevice.prototype.createBuffer;
  GPUDevice.prototype.createBuffer=function(desc){
    if(['sea parameters','interaction sample settings','foam settings','surf field settings'].includes(desc.label))desc={...desc,usage:desc.usage|GPUBufferUsage.COPY_SRC};
    const b=create.call(this,desc);
    if(desc.label?.startsWith('sea ')||desc.label?.startsWith('interaction ')||desc.label?.startsWith('foam ')||['surf field cache','surf field settings','water surface vertices'].includes(desc.label))__buffers[desc.label]=b;
    return b;
  };
  globalThis.__readFoam=async(points=[])=>{
    const device=__devices.at(-1), commands=device.createCommandEncoder();
    const stages=['foam settings','foam endpoints',...(points.length?['foam transport']:[])].map(name=>{
      const source=__buffers[name];
      if(!source)throw Error('missing submitted '+name);
      const stage=device.createBuffer({size:source.size,usage:GPUBufferUsage.COPY_DST|GPUBufferUsage.MAP_READ});
      commands.copyBufferToBuffer(source,0,stage,0,source.size);
      return stage;
    });
    device.queue.submit([commands.finish()]);
    const [settings,state,transport]=await Promise.all(stages.map(async stage=>{
      await stage.mapAsync(GPUMapMode.READ);
      const bytes=stage.getMappedRange().slice(0);
      stage.unmap();stage.destroy();
      return bytes;
    }));
    const bank=new Uint32Array(settings,64,4)[1];
    const stride=256;
    const side=new Uint32Array(settings,settings.byteLength-32,1)[0];
    const cells=new Float32Array(state);
    let cover=0,peak=0,filmCells=0;
    for(let z=0;z<side;z++){
      for(let x=0;x<side;x++){
        const at=4*(2*bank*stride*stride+z*stride+x);
        const film=cells[at+1]+cells[at+2];
        cover+=film;
        peak=Math.max(peak,film);
        filmCells+=Number(film>0.01);
      }
    }
    const dt=new Float32Array(settings,80,1)[0];
    const parcels = dt>0 ? points.map(([x,z]) => {
      const [ox,oz] = new Int32Array(settings,0,2);
      const ix=Math.floor(x/0.25)-ox, iz=Math.floor(z/0.25)-oz;
      if(ix<0||ix>=side||iz<0||iz>=side)throw Error('point outside submitted fine foam window');
      const state=new Float32Array(transport,(iz*stride+ix)*32,8);
      return {point:[x,z],speed:[state[4]*0.25/dt,state[5]*0.25/dt],film:state[1]+state[2]};
    }) : [];
    return {mean:side>0 ? cover/(side*side) : 0,peak,filmCells,parcels};
  };
  const wakeWitnesses=new Map();
  globalThis.__readWake=async(tick,points=[],hull=null,footfall=null)=>{
    const device=__devices.at(-1), commands=device.createCommandEncoder();
    const stages=['interaction sample settings','interaction wave endpoints'].map(name=>{
      const source=__buffers[name];
      if(!source)throw Error('missing submitted '+name);
      const buffer=device.createBuffer({size:source.size,usage:GPUBufferUsage.COPY_DST|GPUBufferUsage.MAP_READ});
      commands.copyBufferToBuffer(source,0,buffer,0,source.size);return buffer;
    });
    device.queue.submit([commands.finish()]);
    const [settings,state]=await Promise.all(stages.map(async buffer=>{
      await buffer.mapAsync(GPUMapMode.READ);
      const bytes=buffer.getMappedRange().slice(0);buffer.unmap();buffer.destroy();return bytes;
    }));
    const rows=new Float32Array(settings),bases=new Uint32Array(settings,80,4);
    const cells=new Float32Array(state);
    const interpolate=([x,z])=>[2,3].reduce((sum,plane)=>{
      const cx=(x-rows[plane*4])/rows[plane*4+2],cz=(z-rows[plane*4+1])/rows[plane*4+2];
      if(cx<0||cz<0||cx>=255||cz>=255)return sum;
      const i=2*(bases[plane]+Math.floor(cz)*256+Math.floor(cx));
      const fx=cx%1,fz=cz%1;
      const a=cells[i]+fx*(cells[i+2]-cells[i]);
      const b=cells[i+512]+fx*(cells[i+514]-cells[i+512]);
      return sum+a+fz*(b-a);
    },0);
    wakeWitnesses.set(tick,interpolate);
    while(wakeWitnesses.size>4)wakeWitnesses.delete(wakeWitnesses.keys().next().value);
    let radialMoment=0,nearEnergy=0,outsideHull=0;
    const peak=[2,3].map(plane=>{
      let value=0;
      for(let cell=0;cell<256*256;cell++){
        const height=cells[2*(bases[plane]+cell)];
        value=Math.max(value,Math.abs(height));
        if(plane===2&&hull){
          const x=rows[8]+(cell%256)*rows[10]-hull[0];
          const z=rows[9]+Math.floor(cell/256)*rows[10]-hull[1];
          if(x*x+z*z>36)outsideHull=Math.max(outsideHull,Math.abs(height));
        }
        if(plane===2&&points.length){
          const x=rows[8]+(cell%256)*rows[10]-points[0][0];
          const z=rows[9]+Math.floor(cell/256)*rows[10]-points[0][1];
          radialMoment+=(x*x+z*z)*height*height;
          nearEnergy+=height*height;
        }
      }
      return value;
    });
    let fine=null;
    if(footfall){
      const [x,z,sill]=footfall;
      const [ox,oz,spacing]=new Float32Array(settings,112,4);
      const base=new Uint32Array(settings,144,4)[1];
      const at=([x,z])=>[Math.round((x-ox)/spacing),Math.round((z-oz)/spacing)];
      const [right]=at([149.35,66.35]);
      if(!(right>0&&right<255))throw Error('receiving puddle is outside the fine witness window');
      if(new Float32Array(settings,128,4)[2]!==1)throw Error('no submitted fine level');
      let source=0,front=0,beyond=0,beyondPotential=0;
      for(let index=0;index<256*256;index++){
        const px=ox+(index%256)*spacing,pz=oz+Math.floor(index/256)*spacing;
        const height=Math.abs(cells[2*(base+index)]),potential=Math.abs(cells[2*(base+index)+1]);
        const radius=Math.hypot(px-x,pz-z);
        if(radius<0.12)source=Math.max(source,height);
        if(radius>0.22&&radius<0.43)front=Math.max(front,height);
        if(px>sill){
          beyond=Math.max(beyond,height);
          beyondPotential=Math.max(beyondPotential,potential);
        }
      }
      fine={source,front,beyond,beyondPotential,origin:[ox,oz],spacing,right};
    }
    return {tick,peak,heights:points.map(interpolate),outsideHull,radius:nearEnergy>0?Math.sqrt(radialMoment/nearEnergy):0,fine};
  };
  globalThis.__checkWakeSample=([tick,used,requested,x,z,height])=>{
    const sample=wakeWitnesses.get(tick);
    if(!sample||used!==requested)return null;
    return {tick,x,z,height,expected:sample([x,z])};
  };
  globalThis.__rainPasses=0;
  const begin=GPUCommandEncoder.prototype.beginComputePass;
  GPUCommandEncoder.prototype.beginComputePass=function(desc){
    if(desc?.label?.includes('sea long waves'))this.__sea=true;
    if(desc?.label?.endsWith('rain bands'))globalThis.__rainPasses++;
    return begin.call(this,desc);
  };
  const finish=GPUCommandEncoder.prototype.finish;
  GPUCommandEncoder.prototype.finish=function(...args){
    if(globalThis.__probeNext&&this.__sea){
      __probeNext=false;globalThis.__readbacks=[];
      for(const name of ['sea parameters','sea long field','sea cascades']){
        const src=__buffers[name],d=__devices.at(-1);
        const b=d.createBuffer({size:src.size,usage:GPUBufferUsage.COPY_DST|GPUBufferUsage.MAP_READ});
        this.copyBufferToBuffer(src,0,b,0,src.size);__readbacks.push(b);
      }
    }
    return finish.apply(this,args);
  };
  globalThis.__readFields=async()=>{
    const result=[];
    for(const [i,b] of __readbacks.entries()){
      await b.mapAsync(GPUMapMode.READ);const a=new Float32Array(b.getMappedRange());
      if(i===0)result.push(Array.from(a));
      else if(i===1)result.push(Array.from({length:64},(_,j)=>{
        const level=j%8,pixel=(j*4051+137)%16384;
        return {level,pixel,value:Array.from(a.slice((4096+level*16384+pixel)*12,(4096+level*16384+pixel)*12+12))};
      }));
      else result.push(Array.from({length:3},(_,band)=>Array.from({length:32},(_,j)=>{
        const pixel=(j*4051+137)%65536;return Array.from(a.slice((band*65536+pixel)*12,(band*65536+pixel)*12+12));
      })));
      b.unmap();b.destroy();
    }
    return result;
  };
`;
export const islandObserver = `
  globalThis.__island = {draws:[], layouts:new WeakMap(), pipelines:new WeakMap()};
  function wrap(proto,name,observe){
    const original=proto[name];
    proto[name]=function(...args){
      const result=original.apply(this,args);
      observe.call(this,result,...args);
      return result;
    };
  }
  wrap(GPUDevice.prototype,'createShaderModule',(shader,d)=>{
    if(d.label==='water surface')__island.source=d.code;
  });
  __island.surfTextures=[];
  __island.rainTextures=[];
  wrap(GPUDevice.prototype,'createTexture',(_,d)=>{
    if(['surf lags','surf exposures','breaker section','surf bed pyramid'].includes(d.label))__island.surfTextures.push(d);
    if(['sea filtered fields','rain canopy and depth response','rain bands'].includes(d.label))__island.rainTextures.push(d);
  });
  wrap(GPUDevice.prototype,'createComputePipeline',(_,d)=>{
    if(d.label==='surf field cache')__island.surfEntries=__island.pipelines.get(d.layout).flatMap(layout=>__island.layouts.get(layout)??[]);
  });
  wrap(GPUDevice.prototype,'createBindGroupLayout',(layout,d)=>{
    __island.layouts.set(layout,d.entries);
    if(d.label==='water field')__island.fieldLayout=d.entries;
  });
  wrap(GPUDevice.prototype,'createPipelineLayout',(layout,d)=>__island.pipelines.set(layout,d.bindGroupLayouts));
  wrap(GPUDevice.prototype,'createBindGroup',(group,d)=>{
    if(d.label==='water field')__island.bindings=d.entries;
    if(d.label==='standing film field')__island.filmBindings=d.entries;
  });
  wrap(GPUDevice.prototype,'createRenderPipeline',(pipeline,d)=>{
    const entries=()=>__island.pipelines.get(d.layout)?.flatMap(layout=>__island.layouts.get(layout)??[])??[];
    if(d.label==='prepared opaque synthetic role')__island.forwardEntries=entries();
    if(d.label==='shore film')__island.filmEntries=entries();
    if(d.label!=='water surface')return;
    __island.surface=pipeline;
    __island.surfaceEntries=__island.pipelines.get(d.layout).flatMap(layout=>__island.layouts.get(layout)??[]);
  });
  wrap(GPURenderPassEncoder.prototype,'setPipeline',function(_,pipeline){this.__water=pipeline===__island.surface;});
  wrap(GPURenderPassEncoder.prototype,'draw',function(_,count,instances,first){
    if(this.__water)__island.draws.push([first,count]);
  });
  __island.yardDraws=[];
  wrap(GPURenderPassEncoder.prototype,'setIndexBuffer',function(_,buffer){
    this.__yardIndices=buffer.label==='water hollows tile indices';
  });
  wrap(GPURenderPassEncoder.prototype,'drawIndexed',function(_,count,instances,first){
    if(this.__water)__island.draws.push([first,count]);
    if(this.__water&&this.__yardIndices)__island.yardDraws.push(count);
  });
`;

export async function inspectChannelRipples(evaluate) {
  // Isolate a marker wave with the actual departure functions and map used
  // by the WebGPU surface. The Metal probe fits it to submitted depth.
  const windows=[0,0.4,0.8,1,1.8,1.95,2.8,3.8,3.95,5,7.95,59.95,279.95];
  const samples=await evaluate(`(async()=>{
    const d=__devices.at(-1), source=__island.source;
    const start=source.indexOf('fn cascade_departure');
    const end=source.indexOf('// Two readings',start);
    const departure=source.slice(start,end);
    if (start<0 || end<0 || !source.includes('cascade_motion(input.rest, row.current') ||
        !source.includes('cascade_motion(point, row.current, row.track, water.carriage.w, water.carriage.y)')) {
      throw Error('submitted vertex and fragment carriage functions unavailable');
    }
    const map=('const BODY_LIMIT'+source.split('const BODY_LIMIT')[1].split('fn surface_body')[0])
      .replace('WATER_MAP_GROUP = 3u','WATER_MAP_GROUP = 0u');
    const starts=${JSON.stringify(windows)};
    const count=starts.length*5;
    const size=count*16;
    const code=departure+map+\`
      @group(0) @binding(0) var<storage, read_write> drift: array<vec4<f32>>;

      fn chart_motion(place: vec2<f32>, seconds: f32) -> CascadeMotion {
        let row = map_sample(place);
        let current = row.row.water.yz;
        return cascade_motion(place, current, map_wave_track(place, row.body, current), seconds, 4.0);
      }

      @compute @workgroup_size(1)
      fn probe(@builtin(global_invocation_id) id: vec3<u32>) {
        let index = id.x;
        let windows = array<f32, \${starts.length}>(\${starts.map(t=>t.toFixed(2)).join(',')});
        let reach = index % 5u;
        let start = windows[index / 5u];
        let end = start + 0.2;
        let k = 0.7853981634;
        let omega = sqrt(9.81 * k);
        var before: f32;
        var after: f32;
        var gradient = 1.0;
        var track: f32;
        var speed: f32;
        if reach < 3u {
            speed = array<f32, 3>(0.0, 0.5, 1.5)[reach];
            let point = vec2(11.0, -3.0);
            let current = vec2(speed, 0.0);
            before = cascade_motion(point, current, vec4(0.0), start, 4.0).departure.x;
            after = cascade_motion(point, current, vec4(0.0), end, 4.0).departure.x;
        } else {
            let point = vec2(select(228.0, 256.0, reach == 4u), 5.0);
            let row = map_sample(point);
            speed = row.row.water.y;
            track = map_wave_track(point, row.body, row.row.water.yz).w;
            before = chart_motion(point, start).departure.x;
            after = chart_motion(point, end).departure.x;
            let left = chart_motion(point - vec2(0.1, 0.0), 0.0).departure.x;
            let right = chart_motion(point + vec2(0.1, 0.0), 0.0).departure.x;
            gradient = (right - left) / 0.2;
        }
        let delta = k * (after - before) - omega * (end - start);
        drift[index] = vec4(atan2(sin(delta), cos(delta)), gradient, speed, track);
      }
    \`;
    const module=d.createShaderModule({code});
    const layout=d.createBindGroupLayout({entries:[
      {binding:0,visibility:GPUShaderStage.COMPUTE,buffer:{type:'storage'}},
      {binding:5,visibility:GPUShaderStage.COMPUTE,texture:{sampleType:'unfilterable-float',viewDimension:'2d-array'}},
      {binding:6,visibility:GPUShaderStage.COMPUTE,buffer:{type:'uniform'}}
    ]});
    const pipe=await d.createComputePipelineAsync({layout:d.createPipelineLayout({bindGroupLayouts:[layout]}),
      compute:{module,entryPoint:'probe'}});
    const storage=d.createBuffer({size,usage:GPUBufferUsage.STORAGE|GPUBufferUsage.COPY_SRC});
    const staging=d.createBuffer({size,usage:GPUBufferUsage.COPY_DST|GPUBufferUsage.MAP_READ});
    const group=d.createBindGroup({layout,entries:[{binding:0,resource:{buffer:storage}},
      ...__island.bindings.filter(e=>e.binding===5||e.binding===6)]});
    const enc=d.createCommandEncoder(), pass=enc.beginComputePass();
    pass.setPipeline(pipe);pass.setBindGroup(0,group);pass.dispatchWorkgroups(count);pass.end();
    enc.copyBufferToBuffer(storage,0,staging,0,size);d.queue.submit([enc.finish()]);
    await staging.mapAsync(GPUMapMode.READ);
    const phases=Array.from(new Float32Array(staging.getMappedRange()));
    staging.unmap();staging.destroy();storage.destroy();
    return {phases,departure,map};
  })()`);
  const k=2*Math.PI/8, duration=0.2;
  const rows=windows.map((start,i)=>{
    const still=samples.phases[i*20];
    assert(Math.abs(still+Math.sqrt(9.81*k)*duration)<0.001,'incorrect still marker phase');
    const reaches=Array.from({length:5},(_,j)=>{
      const [phase,gradient,expected,track]=samples.phases.slice(i*20+j*4,i*20+j*4+4);
      const speed=(still-phase)/(k*duration*gradient);
      if(j>=3)assert(track===1&&gradient>0&&expected>0,'live chart phase track unavailable');
      assert(Math.abs(speed-expected)<(j>=3?0.065:0.02),'browser ripple reversed or drifted: '+JSON.stringify({start,j,speed,expected}));
      return {speed,expected,phase,gradient,track};
    });
    assert(reaches[4].speed>reaches[3].speed+0.6,'live chart narrows did not carry the marker faster');
    return {start,duration,reaches};
  });
  return {source_sha256:hash(samples.departure+samples.map),rows};
}

export async function inspectIsland(evaluate, result) {
  const rustc=execFileSync('rustup',['which','--toolchain',CHANNEL,'rustc'],{encoding:'utf8'}).trim();
  const oracle=JSON.parse(execFileSync('rustup',['run',CHANNEL,'cargo','run','--quiet','--release',
    '--locked','--offline','-p','water-scene','--example','map_oracle'],{
    maxBuffer:8<<20,env:{...process.env,PATH:path.dirname(rustc)+path.delimiter+process.env.PATH,RUSTC_WRAPPER:''}
  }));
  const probe=await fs.readFile('crates/thrum-water/tests/map_probe.wgsl','utf8');
  const report=await evaluate(`(async()=>{
    const d=__devices.at(-1);
    const entries=__island.surfaceEntries;
    const limits={};
    for(const name of ['maxSampledTexturesPerShaderStage','maxStorageTexturesPerShaderStage',
      'maxStorageBuffersPerShaderStage','maxUniformBuffersPerShaderStage','maxTextureArrayLayers',
      'maxTextureDimension2D'])limits[name]=d.limits[name];
    const stages=[GPUShaderStage.VERTEX,GPUShaderStage.FRAGMENT].map(stage=>{
      const used=entries.filter(e=>e.visibility&stage);
      return {sampled:used.filter(e=>e.texture).length,
        storageFormats:used.filter(e=>e.storageTexture).map(e=>e.storageTexture.format),
        storageBuffers:used.filter(e=>e.buffer&&e.buffer.type?.includes('storage')).length,
        uniforms:used.filter(e=>e.buffer&&(!e.buffer.type||e.buffer.type==='uniform')).length};
    });
    const points=${JSON.stringify(oracle.points)};
    const code=__island.source.split('const BODY_LIMIT')[1].split('fn surface_body')[0];
    const shader=d.createShaderModule({code:('const BODY_LIMIT'+code).replace('WATER_MAP_GROUP = 3u','WATER_MAP_GROUP = 0u')+
      ${JSON.stringify(probe)}});
    const values=new Float32Array(points.length*8);
    points.forEach(([x,z],i)=>values.set([x,z],i*8));
    const input=d.createBuffer({size:values.byteLength,usage:GPUBufferUsage.STORAGE|GPUBufferUsage.COPY_DST});
    d.queue.writeBuffer(input,0,values);
    const size=points.length*48;
    const output=d.createBuffer({size,usage:GPUBufferUsage.STORAGE|GPUBufferUsage.COPY_SRC});
    const staging=d.createBuffer({size,usage:GPUBufferUsage.COPY_DST|GPUBufferUsage.MAP_READ});
    const binding=GPUShaderStage.COMPUTE;
    const layout=d.createBindGroupLayout({entries:[
      {binding:0,visibility:binding,buffer:{type:'read-only-storage'}},
      {binding:1,visibility:binding,buffer:{type:'storage'}},
      {binding:5,visibility:binding,texture:{sampleType:'unfilterable-float',viewDimension:'2d-array'}},
      {binding:6,visibility:binding,buffer:{type:'uniform'}}
    ]});
    const pipe=await d.createComputePipelineAsync({layout:d.createPipelineLayout({bindGroupLayouts:[layout]}),
      compute:{module:shader,entryPoint:'probe'}});
    const group=d.createBindGroup({layout,entries:[
      {binding:0,resource:{buffer:input}},{binding:1,resource:{buffer:output}},
      ...__island.bindings.filter(e=>e.binding===5||e.binding===6)
    ]});
    const enc=d.createCommandEncoder(), pass=enc.beginComputePass();
    pass.setPipeline(pipe);pass.setBindGroup(0,group);pass.dispatchWorkgroups(Math.ceil(points.length/64));pass.end();
    enc.copyBufferToBuffer(output,0,staging,0,size);d.queue.submit([enc.finish()]);
    await staging.mapAsync(GPUMapMode.READ);
    const answers=Array.from(new Float32Array(staging.getMappedRange()));
    staging.unmap();
    input.destroy();output.destroy();staging.destroy();
    return {answers,stages,limits,draws:__island.draws.slice(-3)};
  })()`);
  const seen=[0,0,0,0], err={bed:0,depth:0,level:0,current:0};
  oracle.expected.forEach(([body,level,bed,depth,current],i)=>{
    const [id,h,bottom,d,cx,cz,hasBed]=report.answers.slice(12*i,12*i+7);
    assert(id===(body??-1),`island map owner at ${oracle.points[i]}: ${id}, expected ${body}`);
    assert(Boolean(hasBed)===(bed!==null),'bed extent differs');
    if(bed!==null)err.bed=Math.max(err.bed,Math.abs(bottom-bed));
    if(body!==null){
      err.level=Math.max(err.level,Math.abs(h-level));
      err.current=Math.max(err.current,Math.abs(cx-current[0]),Math.abs(cz-current[1]));
      if(depth!==null)err.depth=Math.max(err.depth,Math.abs(d-depth));
      else assert(d>1e29,'unbounded water reports finite depth');
    }
    seen[body??3]++;
  });
  assert(seen.every(n=>n>=30)&&oracle.shore_crossings.every(n=>n>=20),'every island shore must be covered');
  assert(Math.max(err.bed,err.depth,err.level)<0.00004&&err.current<0.000004,JSON.stringify(err));
  assert(report.draws.length===3&&report.draws.every((d,i)=>d[1]>0&&d[0]===(i===0?0:report.draws[i-1][0]+report.draws[i-1][1])),'island body draws are absent');
  for(const stage of report.stages) {
    assert(stage.sampled<=Math.min(16,report.limits.maxSampledTexturesPerShaderStage),'sampled texture budget');
    assert(stage.storageFormats.length===0&&stage.storageBuffers===0,'surface must use sampled map data');
    assert(stage.uniforms<=report.limits.maxUniformBuffersPerShaderStage,'uniform budget');
  }
  result.map={scattered:4096,points:oracle.points.length,shore_crossings:oracle.shore_crossings,
    classifications:seen,max_absolute_error:err,...{stages:report.stages,limits:report.limits,draws:report.draws}};
}
export async function inspectSurf(evaluate,result,frame) {
  const witness=await evaluate(`(async()=>{
    const device=__devices.at(-1);
    const names=['surf field settings','water surface vertices','surf field cache'];
    const encoder=device.createCommandEncoder();
    const staging=names.map(name=>{
      const source=__buffers[name];
      if(!source)throw Error('missing surf product: '+name);
      const buffer=device.createBuffer({size:source.size,usage:GPUBufferUsage.COPY_DST|GPUBufferUsage.MAP_READ});
      encoder.copyBufferToBuffer(source,0,buffer,0,buffer.size);
      return buffer;
    });
    device.queue.submit([encoder.finish()]);
    const [settings,mesh,cache]=await Promise.all(staging.map(async buffer=>{
      await buffer.mapAsync(GPUMapMode.READ);
      const values=new Float32Array(buffer.getMappedRange().slice(0));
      buffer.unmap();buffer.destroy();return values;
    }));
    const nodes=[],samples=[];
    for(let i=0;i<mesh.length/4;i++){
      const [x,z,spacing,body]=mesh.subarray(i*4,i*4+4);
      const halfWidth=spacing<=0.5?64:spacing===1?80:spacing===2?48:spacing===8?40:32;
      const cacheOffset=i*12;
      if(cache[cacheOffset+3]===0 || (body===0&&Math.max(Math.abs(x),Math.abs(z))>=halfWidth*spacing))continue;
      if(i%6!==0)continue;
      nodes.push(body===0?[x+Math.floor(settings[0]),z+Math.floor(settings[1]),body]:[x,z,body]);
      samples.push(Array.from(cache.subarray(cacheOffset,cacheOffset+3)));
    }
    const entries=__island.surfEntries;
    const limits={};
    for(const name of ['maxSampledTexturesPerShaderStage','maxStorageBuffersPerShaderStage',
      'maxStorageBufferBindingSize','maxTextureArrayLayers','maxTextureDimension2D'])limits[name]=device.limits[name];
    return {nodes,samples,limits,textures:__island.surfTextures,
      layout:{sampled:entries.filter(e=>e.texture).length,storage:entries.filter(e=>e.buffer?.type?.includes('storage')).length},
      storageBytes:__buffers['surf field cache'].size,draws:__island.draws.slice(-3)};
  })()`);
  const {limits,layout,textures,storageBytes,nodes,samples,draws}=witness;
  assert(textures.length===4&&draws.length===3,'surf products or body draws missing');
  assert(layout.sampled<=limits.maxSampledTexturesPerShaderStage&&layout.storage<=limits.maxStorageBuffersPerShaderStage,'surf bindings exceed portable limits');
  assert(storageBytes<=limits.maxStorageBufferBindingSize,'surf field cache exceeds storage limit');
  for(const {size} of textures) {
    const [width,height,layers]=Array.isArray(size)?size:[size.width,size.height,size.depthOrArrayLayers];
    assert(Math.max(width,height)<=limits.maxTextureDimension2D&&layers<=limits.maxTextureArrayLayers,'surf texture exceeds portable limits');
  }
  const rustc=execFileSync('rustup',['which','--toolchain',CHANNEL,'rustc'],{encoding:'utf8'}).trim();
  const time=(frame.tick-1+frame.alpha)/60;
  const oracle=JSON.parse(execFileSync('rustup',['run',CHANNEL,'cargo','run','--quiet','--release',
    '--locked','--offline','-p','water-scene','--example','surf_oracle'],{
    input:JSON.stringify({time,nodes}),maxBuffer:16<<20,
    env:{...process.env,PATH:path.dirname(rustc)+path.delimiter+process.env.PATH,RUSTC_WRAPPER:''}
  }));
  let checked=0,maxError=0,worst=null;
  oracle.answers.forEach((expected,i)=>{
    if(expected===null)return;
    checked++;
    expected.forEach((value,j)=>{
      const error=Math.abs(samples[i][j]-value);
      if(error>maxError){maxError=error;worst={node:nodes[i],component:j,actual:samples[i],expected};}
    });
  });
  result.surf={time,checked,maxError,worst,limits,layout,textures,storageBytes,draws};
  assert(checked>200&&maxError<0.015,`surf field comparison: ${checked} samples, ${maxError} m maximum error`);
}

