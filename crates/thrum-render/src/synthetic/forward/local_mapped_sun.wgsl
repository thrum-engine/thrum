fn distant_cascade(index: u32, receiver: ShadowReceiver, local: CascadeReceiver, size: f32,
    search_layer: u32, remote: CascadeReceiver, gap_bound: f32, split: f32, near: BlockerSearch,
    near_filtered: f32) -> f32 {
    let far = nearest_blocker(search_layer, remote, size,
        min(SUN_SEARCH_TEXELS, gap_bound * SUN_TAN_RADIUS / remote.texel_metres), split, NO_BLOCKER);
    return min(near_filtered, remote_visibility(index, receiver, local, size, split, NO_BLOCKER, far.nearest, near));
}
