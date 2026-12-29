// The height layer includes the terrain horizon, refraction and shelter.
fn scene_height(texel:vec2<i32>)->f32{
    return textureLoad(shadow_maps,texel,i32(SHADOW_HEIGHT_LAYER),0);
}
