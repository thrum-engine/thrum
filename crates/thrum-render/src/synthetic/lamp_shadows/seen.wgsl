// Where a point lies in a lamp's map, and how the surface it lies on goes on through the texels round it.
//
// Sixteen texels for every lamp make a room's light step dear, so the map is unfolded once, at the point, and
// not at each texel. Between two of its folds the direction of a texel, before its length is made one, goes on
// evenly from texel to texel, and so does how far it runs along the surface's normal. Its length does too, to a
// two-thousandth part within the filter. A fold passes through the filter of a twentieth of all directions, and
// `lamp_block_at_a_fold` unfolds the map at each texel there.
struct LampLook {
    texel: vec2<f32>,
    nearness: f32,
    // How much longer the direction of a texel is than the point's, for each texel across and down.
    longer: vec2<f32>,
    // How much further it runs along the normal of the surface.
    steeper: vec2<f32>,
    at_a_fold: bool,
}
// Texels from the point to the middle of the furthest texel of the filter, and a half to spare.
const LAMP_FILTER_REACH: f32 = 2.5;
fn lamp_look(lifted: vec3<f32>, distance: f32, height: f32, lit_normal: vec3<f32>) -> LampLook {
    let size = abs(lifted);
    let across = 1.0/(size.x+size.y+size.z);
    let p = lifted.xy*across;
    let side = select(vec2(-1.0),vec2(1.0),p >= vec2(0.0));
    let upper = lifted.z >= 0.0;
    let square = select((1.0-abs(p.yx))*side,p,upper);
    // How the direction changes across the map and down it, on the side of the folds that the point is on.
    let turn = -side.x*side.y;
    let along_x = select(vec3(0.0,turn,-side.x),vec3(1.0,0.0,-side.x),upper);
    let along_y = select(vec3(turn,0.0,-side.y),vec3(0.0,1.0,-side.y),upper);
    let step = 2.0/(LAMP_MAP_SIDE*across);
    // The map is folded along its two middles, along the square between their ends, and along its rim.
    let folds = abs(square);
    let near = 2.0*LAMP_FILTER_REACH/LAMP_MAP_SIDE;
    return LampLook(
        LAMP_MAP_GUTTER+(square*0.5+0.5)*LAMP_MAP_SIDE,
        1.0/distance,
        vec2(dot(lifted,along_x),dot(lifted,along_y))*(step/(distance*distance)),
        vec2(dot(lit_normal,along_x),dot(lit_normal,along_y))*(step/height),
        any(folds < vec2(near)) || any(folds > vec2(1.0-near)) || abs(folds.x+folds.y-1.0) < 2.0*near);
}

// Four texels of a lamp's map beside the point. Each block is a value of its own and not a row of an array,
// which costs a room of four lamps a quarter of a millisecond more.
struct LampBlock {
    // How far off what each of four texels sees is, and whether it stands clear of the point.
    far: vec4<f32>,
    clear: vec4<f32>,
}
fn lamp_block(look: LampLook, corner: vec2<f32>, far: vec4<f32>) -> LampBlock {
    // From the point to each texel. A gather answers in the order (0,1), (1,1), (1,0), (0,0).
    let x = corner.x-look.texel.x+vec4(0.5,1.5,1.5,0.5);
    let y = corner.y-look.texel.y+vec4(1.5,1.5,0.5,0.5);
    let longer = 1.0+look.longer.x*x+look.longer.y*y;
    // Toward the horizon of a surface its plane runs off to nothing, and anything behind the
    // point would shade it. What shades it is nearer than the point itself.
    let plane = max(longer,1.0+look.steeper.x*x+look.steeper.y*y);
    return LampBlock(far,step(lamp_nearest(x,y)*longer,far*look.nearness*plane));
}
// How near the lamp something may stand for its distance to the plane of the surface, and not shade the point.
fn lamp_nearest(x: vec4<f32>, y: vec4<f32>) -> vec4<f32> {
    // A wall that meets the surface beside the point stands nearer the lamp the further its
    // texel lies to the side, without standing in the way. It does so the faster the more light
    // grazes it, as it does a door set back in its frame: three lets one through that light
    // meets at a third of a right angle.
    return 0.995-3.0*LAMP_MAP_STEP*sqrt(x*x+y*y);
}

// `lamp_block` where the map is folded. `slant` is how far off the point is for how far off its plane is.
fn lamp_block_at_a_fold(look: LampLook, slant: f32, lit_normal: vec3<f32>, corner: vec2<f32>, far: vec4<f32>) -> LampBlock {
    let x = corner.x+vec4(0.5,1.5,1.5,0.5);
    let y = corner.y+vec4(1.5,1.5,0.5,0.5);
    let slopes = lamp_map_slopes((x-LAMP_MAP_GUTTER)/LAMP_MAP_SIDE,(y-LAMP_MAP_GUTTER)/LAMP_MAP_SIDE,lit_normal);
    let plane = max(vec4(1.0),slopes*slant);
    return LampBlock(far,step(lamp_nearest(x-look.texel.x,y-look.texel.y),far*look.nearness*plane));
}
// How much of the filter is lit, whose middle lies `part` of a texel past the middle of its first texels.
fn lamp_filtered(part: vec2<f32>, a: LampBlock, b: LampBlock, c: LampBlock, d: LampBlock) -> f32 {
    // How far off the furthest thing is that shades the point.
    let shades = max(max(a.far*(1.0-a.clear),b.far*(1.0-b.clear)),max(c.far*(1.0-c.clear),d.far*(1.0-d.clear)));
    let shade = max(max(shades.x,shades.y),max(shades.z,shades.w));
    if shade == 0.0 { return 1.0; }
    // A gather answers in the order (0,1), (1,1), (1,0), (0,0), and the outer texels count for the part of them
    // that lies under the filter.
    let low = 1.0-part;
    let seen = dot(a.clear*step(vec4(shade),a.far),vec4(low.x,1.0,1.0,low.x)*vec4(1.0,1.0,low.y,low.y))
        +dot(b.clear*step(vec4(shade),b.far),vec4(1.0,part.x,part.x,1.0)*vec4(1.0,1.0,low.y,low.y))
        +dot(c.clear*step(vec4(shade),c.far),vec4(low.x,1.0,1.0,low.x)*vec4(part.y,part.y,1.0,1.0))
        +dot(d.clear*step(vec4(shade),d.far),vec4(1.0,part.x,part.x,1.0)*vec4(part.y,part.y,1.0,1.0));
    return clamp(seen*1.5/9.0-0.5,0.0,1.0);
}

// How much of a lamp's light reaches this point past what stands round the lamp, filtered over
// three texels.
//
// Each texel is compared with the plane of the surface in that texel's own direction, so a surface seen at a
// slant does not shade itself. A texel that sees something nearer than what shades the point is no sign of
// light: it looks at the front of the same thing, or at the foot of a wall that the point stands behind.
//
// The edge runs a third of the way into the lit side only: past the middle of the filter a texel sees round the
// foot of a wall into the next room. Were it to run further, whatever lay beside a frame, a book or a strip of
// paper would be black for a texel or two, and the whole room would look drawn round in ink.
fn lamp_seen(index: u32, point: vec3<f32>, normal: vec3<f32>, arrives: vec3<f32>) -> f32 {
    if index >= 256u || all(arrives <= vec3(0.0)) { return 1.0; }
    let map = lamp_map_of(index);
    if map.w < 0.0 { return 1.0; }
    let away = point-map.xyz;
    // Winding flips under mirrored transforms and light falls on a leaf's either side. The side
    // that faces the lamp is the lit one.
    let lit_normal = select(normal,-normal,dot(normal,away) > 0.0);
    let lifted = away+lit_normal*(0.01+0.004*length(away));
    let distance = length(lifted);
    let height = dot(lifted,lit_normal);
    if distance <= 1e-4 || height >= -1e-5 { return 1.0; }
    let look = lamp_look(lifted,distance,height,lit_normal);
    let first = floor(look.texel-0.5)-1.0;
    let part = look.texel-0.5-floor(look.texel-0.5);
    let layer = u32(map.w);
    let a = lamp_map_block(first,layer);
    let b = lamp_map_block(first+vec2(2.0,0.0),layer);
    let c = lamp_map_block(first+vec2(0.0,2.0),layer);
    let d = lamp_map_block(first+vec2(2.0,2.0),layer);
    // Keep both exits inline. Moving them to a helper costs the room half a millisecond on M2 Pro.
    // The plane factor is at least the length factor, even across a fold (where the
    // latter is one). Round the maximum lamp_nearest outwards.
    let nearest = min(min(a,b),min(c,d));
    if all(nearest >= vec4(distance*0.99501)) { return 1.0; }
    // Away from a fold every offset is at most two texels on either axis. Bound the
    // length from below and the plane from above, rounding outwards at both limits.
    // A filter of zeros has no blocker by lamp_filtered's convention.
    let high = max(max(a,b),max(c,d));
    let farthest = max(max(high.x,high.y),max(high.z,high.w));
    let spread = 2.0*(abs(look.longer.x)+abs(look.longer.y));
    let tilt = 2.0*(abs(look.steeper.x)+abs(look.steeper.y));
    let ceiling = 1.0 + max(spread, tilt);
    let least = (0.9949 - 3.0*LAMP_MAP_STEP*2.83)*(1.0-spread);
    if !look.at_a_fold && farthest > 0.0 && farthest * ceiling < distance * least { return 0.0; }
    if look.at_a_fold {
        let slant = distance/height;
        return lamp_filtered(part,
            lamp_block_at_a_fold(look,slant,lit_normal,first,a),
            lamp_block_at_a_fold(look,slant,lit_normal,first+vec2(2.0,0.0),b),
            lamp_block_at_a_fold(look,slant,lit_normal,first+vec2(0.0,2.0),c),
            lamp_block_at_a_fold(look,slant,lit_normal,first+vec2(2.0,2.0),d));
    }
    return lamp_filtered(part,
        lamp_block(look,first,a),
        lamp_block(look,first+vec2(2.0,0.0),b),
        lamp_block(look,first+vec2(0.0,2.0),c),
        lamp_block(look,first+vec2(2.0,2.0),d));
}
