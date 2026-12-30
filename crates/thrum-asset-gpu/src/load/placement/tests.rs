#[cfg(not(target_arch = "wasm32"))]
#[test]
fn shared_images_keep_the_hit_colour_of_each_portable_product() {
    use crate::load::texture::HitColours;
    use thrum_asset::Products as Source;
    use thrum_asset::{AssetStore, ContentHash, Profile};
    use thrum_cook::{CookConfig, Cooker, Durability, Quality, demo};

    let scratch = thrum_test_support::Scratch::new("named-hit-colours");
    let source = scratch.join("source");
    let textures = source.join("textures");
    std::fs::create_dir_all(&textures).unwrap();
    demo::write_checker_png(&textures.join("red.png"), 8, [220, 49, 25]).unwrap();
    demo::write_checker_png(&textures.join("blue.png"), 8, [30, 90, 200]).unwrap();
    let store = AssetStore::new(scratch.join("store"));
    let mut cooker = Cooker::open(CookConfig {
        source,
        store: store.root().to_path_buf(),
        profiles: vec![Profile::Portable],
        quality: Quality::Fast,
        durability: Durability::Process,
    })
    .unwrap();
    assert_eq!(cooker.cook_all().unwrap().failed, []);
    let manifest = store
        .load_manifest(&store.read_head().unwrap().unwrap())
        .unwrap();
    let source = Source::Store(&store, &manifest);
    let sampled = ContentHash::of(b"one shared compressed image");
    let previous = HitColours::default();
    let mut now = HitColours::default();
    // A non-ray world uploaded the sampled texture already. No new
    // image is opened when the first ray world reuses it.
    let red = now
        .named(&previous, source, "textures/red", sampled, None)
        .unwrap()
        .unwrap();
    let blue = now
        .named(&previous, source, "textures/blue", sampled, None)
        .unwrap()
        .unwrap();
    assert!(red[0] > red[2]);
    assert!(blue[2] > blue[0]);
    assert_eq!(now.colour(&sampled), None);

    // The portable product can change while the sampled texture stays.
    std::fs::copy(textures.join("blue.png"), textures.join("red.png")).unwrap();
    assert_eq!(cooker.cook_all().unwrap().failed, []);
    let newer = store
        .load_manifest(&store.read_head().unwrap().unwrap())
        .unwrap();
    let source = Source::Store(&store, &newer);
    let mut reused = HitColours::default();
    reused.include(&now);
    let mut next = HitColours::default();
    assert_eq!(
        next.named(&reused, source, "textures/red", sampled, None)
            .unwrap(),
        Some(blue)
    );
    assert_eq!(
        next.named(&reused, source, "textures/missing", sampled, None)
            .unwrap(),
        None
    );
}
