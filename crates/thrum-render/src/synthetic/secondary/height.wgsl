// Cascades are local to the mirror. Shelter belongs to the same
// view cluster as the camera looking into it.
@group(0) @binding(7) var scene_height_maps: texture_depth_2d_array;
fn scene_height(texel:vec2<i32>)->f32{
    return textureLoad(scene_height_maps,texel,i32(SHADOW_HEIGHT_LAYER),0);
}
