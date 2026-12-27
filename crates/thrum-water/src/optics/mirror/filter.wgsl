@group(3) @binding(0) var source_colour: texture_2d<f32>;
@group(3) @binding(1) var source_depth: texture_depth_2d;
@group(3) @binding(2) var<uniform> source_view: SecondaryViewRecord;
@group(3) @binding(3) var base_colour: texture_storage_2d<rgba16float, write>;
@group(3) @binding(7) var<storage, read_write> mirror_output: MirrorStorage;
@group(3) @binding(8) var<uniform> output_layer: vec4<u32>;
@group(3) @binding(5) var mip_source: texture_2d<f32>;
@group(3) @binding(6) var mip_output: texture_storage_2d<rgba16float, write>;


// A long, shallow skyline advances by one texel at a time in the
// secondary view. Find the ends of its local stair and reconstruct
// partial coverage on either side. Keep the sampled depth for rays.
fn mirror_edge(p: vec2i, edge: vec2i, covered: bool, side: vec2i, tangent: vec2i) -> f32 {
    var share = 0.;
    let reach = 12;
    for (var sign_side=-1; sign_side<=1;sign_side+=2) {
        let step = sign_side * tangent;
        var a = 1;
        for (;a<=reach;a++) {
            let at = clamp(p+a*step,vec2i(0),edge);
            if (textureLoad(source_depth,at,0)>0.) != covered { break; }
        }
        if a > reach { continue; }
        var b = 1;
        for (;b<=reach;b++) {
            let at = clamp(p+side-b*step,vec2i(0),edge);
            if (textureLoad(source_depth,at,0)>0.) == covered { break; }
        }
        let fill = 0.5-(f32(a)-0.5)/f32(a+b-1);
        share = max(share, fill);
    }
    return share;
}

fn mirror_silhouette(p:vec2i, source:vec4f, depth:f32)->vec4f{
    let edge=vec2i(source_view.extent.xy)-1;
    let covered=depth>0.;
    let x=vec2i(1,0);
    let y=vec2i(0,1);
    let a=textureLoad(source_depth,max(p-y,vec2i(0)),0)>0.;
    let b=textureLoad(source_depth,min(p+y,edge),0)>0.;
    let c=textureLoad(source_depth,max(p-x,vec2i(0)),0)>0.;
    let d=textureLoad(source_depth,min(p+x,edge),0)>0.;
    if (a==b && c==d) {return source;}
    var at=vec2i(0);
    var share=0.;
    if a!=b {
        at=select(-y,y,a==covered);
        share=mirror_edge(p,edge,covered,at,x);
    }
    if c!=d {
        let shift=select(-x,x,c==covered);
        let other=mirror_edge(p,edge,covered,shift,y);
        if other>share {share=other;at=shift;}
    }
    if share==0. {return source;}
    let across=textureLoad(source_colour,p+at,0);
    return mix(source,vec4(across.rgb*across.a,across.a),share);
}

@compute @workgroup_size(8, 8)
fn copy_mirror(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= textureDimensions(base_colour)) { return; }
    if all(id.xy == vec2(0u)) { mirror_output.state.records[output_layer.x] = source_view; }
    var colour = vec4(0.0);
    var depth = 0.0;
    if all(id.xy < vec2<u32>(source_view.extent.xy)) {
        let source = textureLoad(source_colour, id.xy, 0);
        colour = vec4(source.rgb * source.a, source.a);
        depth = textureLoad(source_depth, id.xy, 0);
        colour = mirror_silhouette(vec2i(id.xy), colour, depth);
        colour = mirror_air(vec2<f32>(id.xy) + 0.5, depth, colour);
    }
    textureStore(base_colour, id.xy, colour);
    mirror_store_depth(id.xy, depth);
}

@compute @workgroup_size(8, 8)
fn filter_mirror(@builtin(global_invocation_id) id: vec3<u32>) {
    let output_size = textureDimensions(mip_output);
    if any(id.xy >= output_size) { return; }
    let source_size = textureDimensions(mip_source);
    let start = id.xy * source_size / output_size;
    let end = (id.xy + 1u) * source_size / output_size;
    var sum = vec4(0.0);
    for (var y = start.y; y < end.y; y++) {
        for (var x = start.x; x < end.x; x++) {
            sum += textureLoad(mip_source, vec2(x, y), 0);
        }
    }
    textureStore(mip_output, id.xy, sum / f32((end.x - start.x) * (end.y - start.y)));
}
