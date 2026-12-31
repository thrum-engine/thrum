// Cloud mode verification for check_water_browser.mjs.
import fs from 'node:fs/promises';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { CHANNEL } from './rust_compiler.mjs';
import { assert, delay, frameInfo, hash, lensRoute, png, until } from './check_water_browser_observers.mjs';

export async function runCloudsMode({
  mode, fullRain, cdp, sid, evaluate, pixels, navigate, lensClockOrigin, drive, capture, result, output,
  width, height, cloudSelection, cloudControls, cloudReflection, cloudMatrix, waterChroma, setNow,
}) {
  if (mode === 'clouds') {
    for(const [name,search] of cloudSelection==='matrix' ? cloudMatrix : [['clouds-fixed',route]]){
      if(search!==route){
        result.instantiated_wasm=await navigate(search);
        setNow(0);
      }
      await until(async()=>{
        if(!await evaluate('game.frame_ready()'))return false;
        await drive(0);
        const status=await evaluate('game.report()');
        if(status.startsWith('Asset load failed:'))throw Error(status);
        return /^Cooked generation [0-9]+ drawn/.test(status);
      },'water scene content drawn');
      const frame=await capture(name,0);
      assert(frame.submission>0,'no submitted water frame');
      frame.route=search;
      frame.faults=await evaluate('__faults');
      assert(frame.faults.length===0,JSON.stringify(frame.faults));
    }
    if(cloudControls){
      const read=()=>evaluate('__readGround()');
      const lighting=()=>evaluate('__readGroundLighting()');
      const settle=async()=>{
        for(let frame=0;frame<12;frame++){
          await until(()=>evaluate('game.frame_ready()'),'held lake stage frame');
          await drive(0);
        }
      };
      const stage=[];
      await evaluate("game.edit_control('sun.elevation',1)");
      for(const level of [0,0.35,1,0]){
        await evaluate(`game.edit_control('lake.stage',${level})`);
        await settle();
        const frame=await capture(`lake-stage-${stage.length}`,0);
        const ground=await read();
        assert(frame.tick===0, 'stage proof must hold the clock');
        assert(ground.lattice.join(',')==='-320,-225,2.5',JSON.stringify(ground));
        assert(Math.abs(ground.surface[0]-(12+level))<1e-5,JSON.stringify({level,ground}));
        const hashes=await lighting();
        // Force an independent refresh at the same Sun and weather tick.
        await evaluate("game.edit_control('sun.elevation',2)");
        await settle();
        await evaluate("game.edit_control('sun.elevation',1)");
        await settle();
        const refreshed=await lighting();
        assert(JSON.stringify(hashes)===JSON.stringify(refreshed),
          JSON.stringify({level,hashes,refreshed}));
        assert(frameInfo(await evaluate('game.frame_info()')).tick===0,'lighting comparison must hold the clock');
        stage.push({level,ground,hashes,refreshed,submission:frame.submission});
      }
      assert(stage[2].ground.surface[2]>stage[0].ground.surface[2], 'raised lake should move the sampled shore');
      assert(JSON.stringify(stage[0].ground.surface)===JSON.stringify(stage[3].ground.surface), 'original lake stage should restore the same ground');
      for(const name of Object.keys(stage[0].hashes)){
        assert(stage[0].hashes[name]!==stage[2].hashes[name],name+' did not respond to the raised lake');
        assert(stage[0].hashes[name]===stage[3].hashes[name],name+' did not return with the lake');
      }
      const sun=[];
      for(const elevation of [-8,60]){
        const sunRoute=route+`&sun-proof=${elevation}`;
        result.instantiated_wasm=await navigate(sunRoute);
        setNow(0);
        await until(()=>evaluate('game.frame_ready()'), 'Sun probe first frame');
        await drive(0);
        const initial=await read();
        await evaluate(`game.edit_control('sun.elevation',${elevation})`);
        const targetTick=1500;
        let tick=0;
        for(let frame=0;tick<targetTick&&frame<180;frame++){
          await until(()=>evaluate('game.frame_ready()'), 'Sun probe frame slot');
          await drive(tick<targetTick-24?250:1000/120);
          tick=frameInfo(await evaluate('game.frame_info()')).tick;
        }
        assert(tick===targetTick, `Sun probe stopped at tick ${tick}`);
        const frame=await capture(elevation<0?'lake-night':'lake-day',0);
        sun.push({elevation,tick:frame.tick,submission:frame.submission,initial:initial.amount,amount:(await read()).amount});
      }
      assert(sun[0].tick===sun[1].tick && sun[0].tick>1000,JSON.stringify(sun));
      assert(sun[0].initial===sun[1].initial && sun[0].amount>sun[1].amount+0.02,JSON.stringify(sun));
      result.ground_controls={stage,sun};
    }
    if(cloudReflection){
      const reflected=[];
      for(const swap of [false,true]){
        const writes=await evaluate('__reflectionWrites');
        await evaluate(`__setReflectionPaint(${swap})`);
        const frame=await capture(swap?'swapped-mip-zero':'painted-mip-zero',0);
        assert(await evaluate('__reflectionWrites')===writes+1,'reflection probe did not reach the next water pass');
        const rgba=await pixels('__capturePixels');
        reflected.push({swap,frame:frame.frame,left:waterChroma(rgba,0.14,0.36),right:waterChroma(rgba,0.64,0.86)});
        assert(frame.tick===0,'reflection probe must hold camera, waves and weather at tick zero');
      }
      const [a,b]=reflected;
      assert(a.left<a.right&&b.left>b.right&&b.left-a.left>20&&a.right-b.right>20,
        JSON.stringify(reflected));
      result.reflection_only=reflected;
    }
    result.extent=[width,height];
  }else if(mode==='under-light'){
    const sample=async(name,search,parameters)=>{
      result.pending_sample={name,search,parameters};
      if(search!==locationRoute){
        result.instantiated_wasm=await navigate(search);
        setNow(await lensClockOrigin());
        locationRoute=search;
      }
      const refusal=await evaluate(`game.apply_params(${JSON.stringify(JSON.stringify(parameters))})`);
      assert(!refusal,`${name}: ${refusal}`);
      await until(async()=>{
        const ready=await evaluate('game.frame_ready()');
        if(ready)await drive(1000/60);
        const state=await evaluate(`({
          report:game.report(),frame:game.frame_info(),visibility:document.visibilityState,
          problems:document.querySelector('#problems').textContent,faults:__faults,
        })`);
        result.pending_sample.state={ready,...state};
        assert(!state.problems&&!state.faults.length&&!cdp.faults.length
          &&!state.report.startsWith('Asset load failed:'),
          `${name}: ${JSON.stringify({...state,console:cdp.faults})}`);
        return ready&&/^Cooked generation [0-9]+ drawn/.test(state.report);
      },`${name} scene content drawn`);
      const frame=await capture(name,1000/60);
      delete result.pending_sample;
      return frame;
    };
    let locationRoute=route;
    const field=()=>evaluate("__readUnderLight('Sun-path irradiance field',512,512,13)");
    const shafts=()=>evaluate(`__readUnderLight('underwater Sun shafts',${width},${height},1)`);
    const activePixels=take=>take.extent[0]*take.extent[1];
    const lookingDown={'camera.depth':3,'camera.pitch':-45,'sun.elevation':60};
    // The authored dive craft casts a shadow even in calm water. Use the
    // bare witness for the unblocked zero-remainder check.
    await sample('calm-bed',route,{'camera.station':-6});
    const flat=await field();
    assert(flat.rungs.every(row=>row.deviation===0),'a flat field must be exactly one on each rung');
    const calmMarch=await shafts();
    assert(calmMarch.peak===0,'an unblocked calm march must write zero');
    const trade='?dive=trade&location=sea';
    await sample('trade-bed',trade,lookingDown);
    const initial=await field();
    const tradeMarch=await shafts();
    for(let step=0;step<6;step++){
      await until(()=>evaluate('game.frame_ready()'),'free trade frame',30000);
      await drive(1000/30);
    }
    const later=frameInfo(await evaluate('game.frame_info()'));
    assert(later.tick>0,'the trade field never advanced its fixed tick');
    const moved=await field();
    result.under_light={flat,calmMarch,initial,moved,tradeMarch,later};
    assert(moved.rungs.every(row=>Math.abs(row.mean-1)<0.08),
      `caustics must conserve light on each trade rung: ${JSON.stringify(moved.rungs)}`);
    assert(initial.depthDifference>0.01&&moved.temporal.some(d=>d>0.01),'trade ladder must change over depth and time');
    assert(tradeMarch.positive>0&&tradeMarch.negative>0,'a rippled view must retain both signs of scattered light');
    assert(tradeMarch.wet===activePixels(tradeMarch),'the submerged trade control must march over the full lens');
    const beach='?dive=trade&location=swash';
    await sample('beach-dry-shafts',beach,{'camera.depth':-2,'camera.pitch':-73,'camera.bearing':90,'camera.fov':105,'sun.elevation':60});
    const dryBeach=await shafts();
    assert(dryBeach.dry===activePixels(dryBeach)&&dryBeach.dryWithRadiance===0,'the admitted dry beach must write zero march results');
    await sample('beach-split-shafts',beach,{'camera.depth':0,'camera.pitch':0,'camera.bearing':90,'camera.fov':105,'sun.elevation':60});
    const splitBeach=await shafts();
    assert(splitBeach.dry>0&&splitBeach.wet>0&&splitBeach.dryWithRadiance===0&&splitBeach.peak>0,
      'the split beach must keep dry lanes clear and retain a signed march on the wet side');
    result.under_light.lensMarch={dryBeach,splitBeach,wetSea:tradeMarch};
    await sample('lake-low-sun','?dive=breeze&location=lake',{'camera.depth':1,'camera.pitch':65,'sun.elevation':15});
    result.under_light.lakeMarch=await shafts();
    const stations=[-9,-8.5,-8,-7.5,-7,-6.5,-6,-5.5,-5,-4.5,-4,-17];
    const readBed=async()=>evaluate(`(()=>{
      const center=(Math.floor(${height}/2)*${width}+Math.floor(${width}/2))*4;
      return __capturePixels[center+1];
    })()`);
    const shadowCentre=(clear,blocked)=>{
      const loss=clear.map((value,i)=>value-blocked[i]);
      const peak=Math.max(...loss);
      assert(peak>0.000008&&Math.abs(loss.at(-1))<0.1*peak,`no usable refracted shadow: ${loss}`);
      const weight=loss.map(x=>x>0.5*peak?x:0);
      const sum=weight.reduce((a,b)=>a+b,0);
      assert(sum>1.5*peak,`too few dark shadow stations: ${loss}`);
      return {centre:weight.reduce((a,b,i)=>a+b*stations[i],0)/sum,loss};
    };
    result.under_light.shadowStations={stations,tolerance:0.45};
    result.under_light.shadows=[];
    for(const shift of [0,8,11]){
      const shadowArms={};
      for(const [name,isWater] of [['clear-bed',false],['shadowed-bed',false],['clear-water',true],['shadowed-water',true]]){
        const search=`?under-light-probe=${name}&shadow-window-shift=${shift}`;
        await sample(`${name}-${shift}-start`,search,{'camera.station':stations[0]});
        const values=[];
        for(const [i,x] of stations.entries()){
          await evaluate(`game.edit_control('camera.station',${x})`);
          await until(()=>evaluate('game.frame_ready()'),'free Sun path frame',30000);
          if(isWater){
            await drive(1000/60);
            values.push((await shafts()).center);
          }else{
            await capture(`${name}-${shift}-${i}`,1000/60);
            values.push(await readBed());
          }
        }
        shadowArms[name]=values;
      }
      const bed=shadowCentre(shadowArms['clear-bed'],shadowArms['shadowed-bed']);
      const water=shadowCentre(shadowArms['clear-water'],shadowArms['shadowed-water']);
      result.under_light.shadows.push({shift,shadowArms,bed,water});
      assert(Math.abs(bed.centre-water.centre)<0.45,`bed and volume shadow centres differ: ${bed.centre}, ${water.centre}`);
    }
    await sample('ripple-with-net','?under-light-probe=ripple-with-net',{'camera.station':-6.5});
    const net=await pixels('__capturePixels');
    await sample('ripple-without-net','?under-light-probe=ripple-without-net',{'camera.station':-6.5});
    const even=await pixels('__capturePixels');
    let brighter=0,darker=0;
    for(let i=1;i<net.length;i+=4){
      brighter+=Number(net[i]>even[i]+2);
      darker+=Number(net[i]+2<even[i]);
    }
    result.under_light.receiver={brighter,darker};
    assert(brighter>100&&darker>100,'the shallow receiver must carry the alternating Sun net');
    const full=await sample('meter-default','?under-light-probe=meter',{'camera.station':-6.5});
    const unit=await sample('meter-unit','?under-light-probe=meter-unit',{'camera.station':-6.5});
    const half=await sample('meter-half','?under-light-probe=meter-half',{'camera.station':-6.5});
    const incident=words=>new Float32Array(Uint32Array.of(words[3]).buffer)[0];
    result.under_light.meter={full:full.exposure_words,unit:unit.exposure_words,half:half.exposure_words};
    assert(full.exposure_words&&unit.exposure_words&&half.exposure_words,'missing camera incident-light words');
    assert(full.exposure_words.slice(0,4).every((word,i)=>word===unit.exposure_words[i]),
      'the default and an explicit unit factor must have identical meter words');
    assert(incident(half.exposure_words)===Math.fround(incident(full.exposure_words)*0.5),
      'the physical incident meter must halve the measured light with a half factor');
    result.extent=[width,height];
  }else if(mode==='under'){
    const rustc=execFileSync('rustup',['which','--toolchain',CHANNEL,'rustc'],{encoding:'utf8'}).trim();
    const oracle=JSON.parse(execFileSync('rustup',['run',CHANNEL,'cargo','run','--quiet','--release',
      '--locked','--offline','-p','water-scene','--example','lens_oracle'],{
      env:{...process.env,PATH:path.dirname(rustc)+path.delimiter+process.env.PATH,RUSTC:rustc}
    }));
    assert(oracle.extent.join()===`${width},${height}`,'oracle and browser extents differ');
    result.extent=oracle.extent;
    result.lens={};
    const lensFailures=[];
    const take=async (fixture,arm,targetTick=1)=>{
      const search=lensRoute(fixture,arm);
      const instantiated_wasm=search===route?result.instantiated_wasm:await navigate(search);
      setNow(await lensClockOrigin());
      await until(async()=>{
        if(!await evaluate('game.frame_ready()'))return false;
        await drive(0);
        const status=await evaluate('game.report()');
        if(status.startsWith('Asset load failed:'))throw Error(status);
        return /^Cooked generation [0-9]+ drawn/.test(status);
      },'lens witness panel drawn');
      for(let tick=1;tick<targetTick;tick++){
        await until(()=>evaluate('game.frame_ready()'),'impact frame slot');
        await drive(oracle.step_ns/1e6);
      }
      await evaluate('__lensPasses={gather:0,cut:0,composition:0}');
      // Water presents between committed states. Tick one at alpha zero
      // gives model time zero, while the initial presentation is a step early.
      const frame=await capture(`${fixture}-${arm}${targetTick===1?'':`-tick-${targetTick}`}`,oracle.step_ns/1e6);
      frame.lens_passes=await evaluate('__lensPasses');
      frame.instantiated_wasm=instantiated_wasm;
      frame.faults=await evaluate('__faults');
      assert(frame.faults.length===0,JSON.stringify(frame.faults));
      assert(!(await evaluate('document.querySelector("#problems").textContent')),'lens page reports a problem');
      assert(Math.abs(frame.tick+frame.alpha-targetTick)<1e-5,`the fixture requires endpoint ${targetTick}: ${frame.frame}`);
      return {frame,rgba:await pixels('__capturePixels')};
    };
    for(const fixture of ['trade','lake','swash','lip','carried-crest','carried-gain','carried-weight','trough-wet']){
      const expected=oracle.cases[fixture];
      assert(expected?.length===width*height,`missing model pixels for ${fixture}`);
      const baseline=await take(fixture,'baseline'),split=await take(fixture,'split');
      const fraction=expected.filter(Boolean).length/expected.length;
      const proof={fraction,checked:0,checkedWet:0,checkedDry:0,obscured:[],wrong:[]};
      result.lens[fixture]=proof;
      const range=fixture==='trough-wet'?[0.1,0.4]:[0.25,0.75];
      assert(fraction>range[0]&&fraction<range[1],`${fixture} camera must have the modelled split`);
      assert(baseline.frame.lens_passes.composition===0,'baseline used lens composition');
      assert(split.frame.lens_passes.composition===1&&split.frame.lens_passes.gather===1&&split.frame.lens_passes.cut===1,'split lens did not cut the mesh and compose the gathered panel');
      for(let y=2;y<height-2;y++)for(let x=1;x<width-1;x++){
        const i=y*width+x,wet=expected[i];
        if([i-1,i+1,i-2*width,i+2*width].some(n=>expected[n]!==wet))continue;
        const ordinary=baseline.rgba[4*i],measured=split.rgba[4*i];
        if(ordinary<40){proof.obscured.push({x,y,ordinary});continue;}
        proof.checked++;
        proof[wet?'checkedWet':'checkedDry']++;
        if((measured<0.85*ordinary)!==wet)proof.wrong.push({x,y,wet,ordinary,measured});
      }
      assert(proof.checkedWet>0&&proof.checkedDry>0,`${fixture} oracle did not cover both sides`);
      if(proof.obscured.length||proof.wrong.length)lensFailures.push(`${fixture}: ${proof.wrong.length} disagreements and ${proof.obscured.length} obscured panel pixels`);
    }
    const dry=await take('sea','dry');
    assert(dry.frame.lens_passes.gather===0&&dry.frame.lens_passes.composition===0,'dry lens encoded underwater work');
    const trough=await take('short-trough','dry'),crest=await take('short-trough','split');
    assert(trough.frame.lens_passes.gather===0&&trough.frame.lens_passes.composition===0,'dry short-wave trough encoded underwater work');
    assert(crest.frame.lens_passes.gather===1&&crest.frame.lens_passes.composition===1,'short-wave crest omitted underwater work');
    // Ordinary surface optics can gather in the mapped fixture. The lens
    // must leave the submitted image unchanged and omit its composition.
    const mappedBase=await take('mapped-trough','dry-baseline');
    const mappedDry=await take('mapped-trough','dry'),mappedWet=await take('mapped-trough','split');
    assert(mappedDry.frame.lens_passes.gather===mappedBase.frame.lens_passes.gather &&
      mappedDry.frame.lens_passes.composition===0 &&
      mappedDry.frame.sha256_rgba===mappedBase.frame.sha256_rgba,'dry mapped trough changed the ordinary optical frame');
    assert(mappedWet.frame.lens_passes.gather===1&&mappedWet.frame.lens_passes.composition===1,'mapped short-wave crest omitted underwater work');
    const tradeDry=await take('trade-admission','dry'),tradeWet=await take('trade-admission','split');
    assert(tradeDry.frame.lens_passes.gather===0&&tradeDry.frame.lens_passes.composition===0,'dry Trade lens encoded underwater work');
    assert(tradeWet.frame.lens_passes.gather===1&&tradeWet.frame.lens_passes.composition===1,'submerged Trade lens omitted underwater work');
    const impactStill=await take('impact','split');
    assert(impactStill.frame.lens_passes.cut===0&&impactStill.frame.lens_passes.composition===0,'the calm lake lens must be dry before the impact');
    const ordinary=await take('impact','baseline',8),impact=await take('impact','split',8);
    let impactPixels=0;
    for(let i=0;i<ordinary.rgba.length;i+=4){
      if(ordinary.rgba[i]>40&&impact.rgba[i]<0.85*ordinary.rgba[i])impactPixels++;
    }
    result.lens.impact={pixels:impactPixels,tick:impact.frame.tick,alpha:impact.frame.alpha};
    assert(ordinary.frame.tick===impact.frame.tick&&ordinary.frame.alpha===impact.frame.alpha,'impact arms sampled different endpoints');
    assert(impactPixels>16&&impact.frame.lens_passes.cut===1&&impact.frame.lens_passes.composition===1,'the lake impact did not wet the lens');
    assert(lensFailures.length===0,lensFailures.join('; '));
  }else if(mode==='rain-ground'||fullRain){
    await until(async()=>{
      const status=await evaluate(`game.frame(${now});game.report()`);
      return /^Cooked generation [0-9]+ drawn/.test(status);
    },'cooked wet ground drawn');
    await evaluate("game.edit_control('camera.island',2);game.edit_control('sun.elevation',35);game.edit_control('rain.time_scale',600)");
    const steps=async count=>{
      for(let i=0;i<count;i++){
        await until(()=>evaluate('game.frame_ready()'),'wet ground frame slot');
        await drive(1000/60);
      }
    };
    const source=(await Promise.all(['bed_reaches.wgsl','canopy.wgsl','wet_ground.wgsl']
      .map(file=>fs.readFile('crates/thrum-water/src/'+file,'utf8')))).join('\n');
    // Read the production ground function against the texture bound for the captured render.
    const evaluator=await fs.readFile('scripts/wet_ground_browser.wgsl','utf8');
    const sample=()=>evaluate(`(async()=>{
      const d=__devices.at(-1);
      const field=(__island.filmBindings??__island.bindings).find(e=>e.binding===26);
      if(!field)throw Error('the water film has no shared wetness texture');
      const code=${JSON.stringify(source+evaluator)};
      const module=d.createShaderModule({code});
      const stage=GPUShaderStage.COMPUTE;
      const entries=[{binding:0,visibility:stage,buffer:{type:'storage'}},
         {binding:26,visibility:stage,texture:{sampleType:'unfilterable-float'}}];
      const layout=d.createBindGroupLayout({entries});
      const pipeline=await d.createComputePipelineAsync({layout:d.createPipelineLayout({bindGroupLayouts:[layout]}),
        compute:{module,entryPoint:'probe_wet_ground'}});
      const size=80;
      const buffer=d.createBuffer({size,usage:GPUBufferUsage.STORAGE|GPUBufferUsage.COPY_SRC});
      const readback=d.createBuffer({size,usage:GPUBufferUsage.COPY_DST|GPUBufferUsage.MAP_READ});
      const bind=d.createBindGroup({layout,entries:[{binding:0,resource:{buffer}},field]});
      const encoder=d.createCommandEncoder(), pass=encoder.beginComputePass();
      pass.setPipeline(pipeline);pass.setBindGroup(0,bind);pass.dispatchWorkgroups(1);pass.end();
      encoder.copyBufferToBuffer(buffer,0,readback,0,size);d.queue.submit([encoder.finish()]);
      await readback.mapAsync(GPUMapMode.READ);
      const values=Array.from(new Float32Array(readback.getMappedRange()));
      readback.unmap();readback.destroy();buffer.destroy();
      return {joint:values.slice(0,4),face:values.slice(4,8),shelter:values.slice(8,12), shiftedJoint:values.slice(12,16), oldJoint:values.slice(16,20)};
    })()`);
    await steps(2);
    await capture('ground-dry',0);
    const dry=await sample();
    await evaluate("game.edit_control('rain.rate',10)");
    await steps(21);
    await capture('ground-wet',0);
    const wet=await sample();
    await evaluate("game.edit_control('rain.rate',0);game.edit_control('rain.drying',100)");
    await steps(55);
    await capture('ground-dried',0);
    const dried=await sample();
    assert(dry.joint[0]===0&&dry.joint[1]===0,'joint starts dry');
    assert(wet.joint[0]>0.05&&wet.joint[1]>0&&wet.joint[2]>wet.face[2],
      `wetness should darken exposed paving and reach its joints first: ${JSON.stringify(wet)}`);
    assert(wet.shiftedJoint[2]>wet.oldJoint[2],'film follows the translated authored joint');
    assert(wet.shelter[0]===0&&wet.shelter[1]===0,'sheltered point must stay dry');
    assert(dried.joint[0]<wet.joint[0]*0.1&&dried.joint[2]===0,'film and then pores dry');
    assert(new Set(result.frames.map(frame=>frame.sha256_rgba)).size===3,'submitted ground states must differ');
    const layout=await evaluate(`(()=>{
      const device=__devices.at(-1), stage=GPUShaderStage.FRAGMENT;
      const count=entries=>entries.filter(e=>e.texture&&(e.visibility&stage)).length;
      return {forward:count(__island.forwardEntries),surface:count(__island.surfaceEntries),
        film:count(__island.filmEntries),limit:device.limits.maxSampledTexturesPerShaderStage};
    })()`);
    assert(layout.forward>0&&layout.surface>0&&layout.film>0&&
      [layout.forward,layout.surface,layout.film].every(count=>count<=layout.limit),'portable layouts');
    result.ground={dry,wet,dried,layout};
    if(fullRain){
      const state=()=>evaluate('(game.report(),{yard:waterRainYard,rings:__rainPasses,mirrors:__mirrorFilters,tiles:__island.yardDraws.length})');
      await evaluate("game.edit_control('camera.island',8);game.edit_control('rain.drying',0);game.edit_control('rain.rate',100)");
      await until(async()=>{
        await steps(4);
        const {yard}=await state();
        return yard[0]>18.112 && yard[1]>18.112;
      },'puddles standing beneath the full rain renderer');
      await evaluate("game.edit_control('rain.rate',10);game.edit_control('rain.time_scale',1)");
      await steps(65);
      const during=await state();
      assert(during.yard.slice(5).length===2&&during.yard.slice(5).every(n=>n>0)&&during.rings>0,
        `both rain bands must submit drops: ${JSON.stringify(during)}`);
      assert(during.mirrors>0&&during.tiles>0,'mirror views and the hollows surface must submit');
      await capture('puddles-and-film',0);
      if(mode==='rain-controls'){
        const preset=await fs.readFile('tests/water/rain.params.json','utf8');
        const refusal=await evaluate(`game.apply_params(${JSON.stringify(preset)})`);
        assert(!refusal,`rain preset was refused: ${refusal}`);
        assert(await evaluate("game.edit_control('rain.enabled',false);true"),'rain toggle');
        await evaluate("game.edit_control('rain.drying',3)");
        await steps(18);
        const fading=await state();
        assert(fading.yard.slice(5).some(n=>n>0),'existing rings must outlive the rain toggle');
        await steps(54);
        const stopped=await state();
        assert(stopped.yard.slice(5).every(n=>n===0),'all old drops should expire');
        await steps(4);
        assert(stopped.rings===(await state()).rings,'stopped rain still dispatched');
        await evaluate("game.edit_control('rain.enabled',true);game.edit_control('rain.drying',0)");
        await steps(15);
        const resumed=await state();
        assert(resumed.yard.slice(5).some(n=>n>0)&&resumed.rings>stopped.rings,'rain did not resume');
        result.live_rain={during,fading,stopped,resumed};
        const light=[];
        for(const [name,hour] of [['dawn',6.5],['noon',12],['sunset',18],['night',0.5]]){
          await evaluate(`game.edit_control('sky.solar_time',${hour})`);
          await steps(2);
          const value=await evaluate("JSON.parse(game.controls_json()).controls.find(c=>c.key==='sky.solar_time').value");
          assert(Math.abs(value-hour)<0.001,`solar time edit was not applied: ${value}`);
          const frame=await capture(`yard-${name}`,0);
          light.push({name,hour,image:frame.file,sha256:frame.sha256_rgba});
        }
        assert(new Set(light.map(frame=>frame.sha256)).size===light.length,'solar time produced identical submitted images');
        result.solar_time=light;
      }else{
        result.live_rain={during};
      }
    }
  }else if(mode==='rain-footfall'){
    await until(async()=>{
      const status=await evaluate(`game.frame(${now});game.report()`);
      return /^Cooked generation [0-9]+ drawn/.test(status);
    },'cooked footfall yard drawn');
    const step=async()=>{
      await until(()=>evaluate('game.frame_ready()'),'footfall frame slot');
      await drive(1000/60);
      return evaluate('(game.report(),globalThis.waterRainYard)');
    };
    await evaluate("game.edit_control('camera.island',8);game.edit_control('rain.rate',100);game.edit_control('rain.time_scale',600);game.edit_control('sun.elevation',29)");
    const separate=await until(async()=>{
      const state=await step();
      return state[0]>state[1] && state[1]>18.016 ? state : null;
    },'both puddles wet with a dry sill');
    await evaluate("game.edit_control('rain.rate',0);game.edit_control('rain.time_scale',1)");
    for(let i=0;i<65;i++)await step();
    await capture('still-puddles',0);
    await evaluate("game.edit_control('rain.walk',1)");
    const samples=[];
    for(let i=0;i<23;i++){
      await step();
      const {tick}=frameInfo(await evaluate('game.frame_info()'));
      const {fine}=await evaluate(`__readWake(${tick},[],null,[147.0,66.39,148.44])`);
      samples.push({tick,...fine});
    }
    const first=samples.find(row=>row.source>0.0004);
    const crossing=samples.find(row=>first&&row.tick>first.tick+3&&row.front>Math.max(0.00025,4*first.front));
    assert(first&&crossing,`no footfall propagated in the source puddle: ${JSON.stringify(samples)}`);
    assert(samples.every(row=>row.beyond===0&&row.beyondPotential===0),'wave leaked across the dry sill');
    await capture('footfall-in-motion',0);
    assert(result.frames[0].sha256_rgba!==result.frames[1].sha256_rgba,'the submitted footfall frame did not change');
    result.footfall={separate,first,crossing,samples};
  }else if(mode==='rain-rings'){
    await until(async()=>{
      const status=await evaluate(`game.frame(${now});game.report()`);
      return /^Cooked generation [0-9]+ drawn/.test(status);
    },'cooked rain yard drawn');
    const state=()=>evaluate('(game.report(),{yard:globalThis.waterRainYard,passes:globalThis.__rainPasses})');
    const frames=async count=>{
      for(let i=0;i<count;i++){
        await until(()=>evaluate('game.frame_ready()'),'rain frame slot');
        await drive(1000/60);
      }
      return state();
    };
    await evaluate("game.edit_control('camera.island',4);game.edit_control('rain.rate',100);game.edit_control('rain.time_scale',600)");
    await until(async()=>{
      const {yard}=await frames(4);
      return yard?.[0]>18.112 && yard[1]>18.112;
    },'filled paving puddle');
    await evaluate("game.edit_control('rain.rate',50);game.edit_control('rain.time_scale',1)");
    const wet=await frames(12);
    assert(wet.yard.slice(5).every(count=>count>0)&&wet.passes>0,`both rain bands must submit real drops: ${JSON.stringify(wet)}`);
    assert(wet.yard[3]===null,'roof column stayed dry');
    result.rain_layout=await evaluate(`(()=>{
      const device=__devices.at(-1), limits=device.limits;
      const count=stage=>Object.fromEntries(['texture','sampler','buffer'].map(type=>
        [type,__island.surfaceEntries.filter(entry=>(entry.visibility&stage)&&entry[type]).length]));
      return {
        field:__island.fieldLayout, textures:__island.rainTextures,
        vertex:count(GPUShaderStage.VERTEX), fragment:count(GPUShaderStage.FRAGMENT),
        limits:{texture:limits.maxSampledTexturesPerShaderStage,sampler:limits.maxSamplersPerShaderStage},
      };
    })()`);
    const {field,textures}=result.rain_layout;
    assert(field.find(entry=>entry.binding===20)?.texture?.sampleType==='unfilterable-float',
      'canopy must be a read-only texture');
    assert(field.find(entry=>entry.binding===21)?.sampler,'rain samples the shared array with its own sampler');
    assert(textures.some(({label,size})=>label==='sea filtered fields'&&
      (size.depthOrArrayLayers??size[2])===19),'shared cascade array must include the four rain planes');
    assert(!textures.some(({label})=>label==='rain bands'),'no separate rain field texture');
    for(const stage of ['vertex','fragment'])for(const type of ['texture','sampler'])
      assert(result.rain_layout[stage][type]<=result.rain_layout.limits[type],`${stage} ${type} limit`);
    await capture('rings-yard',0);
    await evaluate("game.edit_control('camera.island',6)");
    await frames(4);
    await capture('rings-lake',0);
    await evaluate("game.edit_control('rain.rate',0)");
    const fading=await frames(24);
    assert(fading.yard.slice(5).every(count=>count>0)&&fading.passes>wet.passes,'existing rings must run after the stop');
    const dry=await frames(44);
    assert(dry.yard[5]===0&&dry.yard[6]===0,'old rings must expire');
    const later=await frames(4);
    assert(dry.passes===later.passes,'dry rain passes must skip');
    await capture('still-lake',0);
    assert(result.frames[1].sha256_rgba!==result.frames[2].sha256_rgba,'lake appearance must change when the rings expire');
    result.rain={wet,fading,dry,later};
  }
}
