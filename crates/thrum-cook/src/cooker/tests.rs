use super::*;

#[test]
fn a_restored_source_retries_an_interrupted_plan_without_another_notice() {
    let root = thrum_test_support::Scratch::new("restored-plan");
    let source = root.join("source");
    std::fs::create_dir_all(&source).expect("source");
    crate::demo::write_grid_gltf(&source, "a", 2, 0.1).expect("mesh");
    let path = source.join("a.gltf");
    let original = std::fs::read(&path).expect("original source");
    let mut cooker = Cooker::open(CookConfig {
        source: source.clone(),
        store: root.join("store"),
        profiles: vec![Profile::Portable],
        quality: Quality::Fast,
        durability: Durability::Process,
    })
    .expect("open");
    let scan = cooker.stat.scan_all(&source).expect("scan valid bytes");
    // The writer interrupts planning after the scan, then finishes with exactly the
    // original bytes. Hash equality alone cannot mean the failed plan is now published.
    std::fs::write(&path, b"{").expect("interrupted save");
    let failed = cooker
        .cycle(scan, Duration::ZERO)
        .expect("failed plan report");
    assert_eq!(failed.failed.len(), 1);
    assert!(failed.published.is_none());
    std::fs::write(&path, original).expect("finished save");
    let now = SystemTime::now() + Duration::from_secs(2);
    let repaired = cooker
        .sweep(now, || true)
        .expect("sweep")
        .expect("restoration is a change");
    assert!(repaired.failed.is_empty(), "{repaired:?}");
    assert!(repaired.published.is_some());
    assert!(
        cooker
            .sweep(now, || true)
            .expect("unchanged sweep")
            .is_none()
    );
    drop(cooker);
}

#[test]
fn a_model_waits_for_an_image_saved_during_its_cook() {
    use crate::demo::{ModelWriter, Part};
    let root = thrum_test_support::Scratch::new("restored-image");
    let source = root.join("source");
    std::fs::create_dir_all(&source).expect("source");
    let mut model = ModelWriter::default();
    let texture = model.texture(4, 4, |_, _| [200; 4]).expect("image");
    let json =
        format!(r#"{{"pbrMetallicRoughness":{{"baseColorTexture":{{"index":{texture}}}}}}}"#);
    let material = model.material(&json).expect("material");
    let panel = Part::panel([0.0; 3], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
    model.part(panel, Some(material));
    model.write_gltf(&source, "a").expect("model");
    let path = source.join("a 0.png");
    let original = std::fs::read(&path).expect("original image");
    let mut cooker = Cooker::open(CookConfig {
        source: source.clone(),
        store: root.join("store"),
        profiles: vec![Profile::Portable],
        quality: Quality::Fast,
        durability: Durability::Process,
    })
    .expect("open");
    let scan = cooker.stat.scan_all(&source).expect("scan valid bytes");
    std::fs::write(&path, &original[..40]).expect("interrupted save");
    let early = cooker.cycle(scan, Duration::ZERO).expect("cycle");
    // Published without its map, the model would lose its colour for as long as the save takes.
    let failed: Vec<_> = early.failed.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(failed, ["a", "a 0", "a#0.colour"]);
    assert_eq!((early.notes.len(), early.published), (0, None));
    std::fs::write(&path, original).expect("finished save");
    let now = SystemTime::now() + Duration::from_secs(2);
    let whole = cooker
        .sweep(now, || true)
        .expect("sweep")
        .expect("restoration is a change");
    assert_eq!((whole.failed.len(), whole.notes.len()), (0, 0));
    assert!(whole.published.is_some());
}

#[test]
fn legacy_grid_refusal_keeps_the_font_private_and_publishes_new_siblings() {
    for (rename, legacy_refused_first) in [(false, false), (true, false), (false, true)] {
        let root = thrum_test_support::Scratch::new("legacy-grid");
        let source = root.join("source");
        let folder = source.join("hud");
        std::fs::create_dir_all(&folder).expect("font folder");
        let grid = folder.join("grid.png");
        let icon = folder.join("icon.png");
        crate::demo::write_checker_png(&grid, 8, [200, 20, 40]).expect("grid");
        crate::demo::write_checker_png(&icon, 4, [20, 200, 40]).expect("public icon");
        let description = folder.join("font.json");
        let original = r#"{"kind":"pixel","file":"grid.png","cell":[4,4],"baseline":3,"characters":[{"character":"A","cell":[0,0],"advance":4}]}"#;
        std::fs::write(&description, original).expect("font description");
        let open = || {
            Cooker::open(CookConfig {
                source: source.clone(),
                store: root.join("store"),
                profiles: Profile::ALL.to_vec(),
                quality: Quality::Fast,
                durability: Durability::Process,
            })
            .expect("open store")
        };
        let mut cooker = open();
        assert_eq!(cooker.cook_all().expect("initial cook").failed, []);
        // Select a legacy manifest with the same products and original cook records.
        let products = cooker.published.clone();
        let legacy = cooker.publish(&products, &FontInputs::new()).unwrap();
        let reader = cooker.store().clone();
        let before = reader.load_manifest(&legacy).unwrap();
        assert!(before.font_inputs().is_none());
        drop(cooker);

        let edit = if rename {
            original
                .replace("grid.png", "icon.png")
                .replace("[4,4]", "[3,3]")
        } else {
            original.replace("[4,4]", "[3,3]")
        };
        std::fs::write(&description, edit).expect("refused edit");
        if rename {
            crate::demo::write_checker_png(&icon, 4, [40, 200, 20])
                .expect("edit proposed input");
        }
        if legacy_refused_first {
            // The old cooker writes the edited hashes after refusing the font, without
            // changing the published manifest or creating a successful action for the edit.
            let mut stat = StatCache::default();
            stat.scan_all(&source).expect("legacy scan of refused edit");
            stat.save(&root.join("store/stat-cache.bin"))
                .expect("legacy stat save");
        }
        let refused = |report: &CookReport| {
            assert!(report.failed.iter().any(|(name, reason)| {
                name == "hud" && reason.contains("pixel font cells must divide the image")
            }));
        };
        if !legacy_refused_first {
            let report = open().cook_all().expect("refuse font");
            refused(&report);
            assert!(report.published.is_none());
        }
        assert_eq!(reader.read_head().unwrap(), Some(legacy));

        crate::demo::write_checker_png(&folder.join("badge.png"), 4, [20, 40, 200])
            .expect("add an independent sibling in a later save");
        let notes = Path::new("notes.txt");
        std::fs::write(source.join(notes), "unrelated edit").expect("unrelated source");
        let report = open().cook_all().expect("reopen and cook the badge");
        refused(&report);
        let next = report.published.expect("badge publishes during refusal");
        let after = reader.load_manifest(&next).unwrap();
        assert_eq!(
            after.resolve("hud", &[Profile::Portable]),
            before.resolve("hud", &[Profile::Portable])
        );
        if legacy_refused_first {
            assert!(after.font_inputs().is_none());
            let saved = StatCache::load(&root.join("store/stat-cache.bin"));
            assert_eq!(
                saved.hash(notes),
                Some(ContentHash::of(b"unrelated edit")),
                "unrelated scan entries still advance while ownership is unresolved"
            );
        } else {
            assert_eq!(
                after.font_inputs(),
                Some(br#"{"hud":"hud/grid"}"#.as_slice())
            );
        }
        assert!(!after.entries().any(|entry| entry.name == "hud/grid"));
        for profile in Profile::ALL {
            assert!(
                after
                    .entries()
                    .any(|entry| entry.name == "hud/badge" && entry.profile == profile)
            );
            assert_eq!(
                after.resolve("hud/icon", &[profile]),
                before.resolve("hud/icon", &[profile])
            );
        }
        let report = open()
            .cook_all()
            .expect("reopen after the badge publication");
        refused(&report);
        assert!(report.published.is_none());
        if legacy_refused_first {
            // Another refused scan or unrelated publication must never broaden the
            // legacy candidate set, including for a previously unreadable new sibling.
            let mark = folder.join("mark.png");
            std::fs::write(&mark, b"invalid PNG").expect("add unfinished sibling");
            let report = open().cook_all().expect("refuse the unfinished sibling");
            assert!(report.failed.iter().any(|(name, _)| name == "hud/mark"));
            crate::demo::write_checker_png(&mark, 4, [40, 20, 200]).expect("repair sibling");
            let report = open().cook_all().expect("publish the repaired sibling");
            refused(&report);
            let after = reader.load_manifest(&report.published.unwrap()).unwrap();
            for profile in Profile::ALL {
                assert!(
                    after
                        .entries()
                        .any(|entry| { entry.name == "hud/mark" && entry.profile == profile })
                );
            }
            assert!(!after.entries().any(|entry| entry.name == "hud/grid"));
            std::fs::write(&description, original).expect("repair font");
            let report = open().cook_all().expect("publish recovered ownership");
            assert!(report.failed.is_empty(), "{report:?}");
            let after = reader.load_manifest(&report.published.unwrap()).unwrap();
            assert_eq!(
                after.font_inputs(),
                Some(br#"{"hud":"hud/grid"}"#.as_slice())
            );
        }
    }
}

#[test]
fn a_source_edited_during_its_cook_is_not_cached_under_the_old_key() {
    let root = thrum_test_support::Scratch::new("cook-race");
    let source = root.join("source");
    std::fs::create_dir_all(&source).expect("dir");
    crate::demo::write_checker_png(&source.join("a.png"), 16, [200, 0, 0]).expect("png");
    let mut cooker = Cooker::open(CookConfig {
        source: source.clone(),
        store: root.join("store"),
        profiles: vec![Profile::Portable],
        quality: Quality::Fast,
        durability: Durability::Process,
    })
    .expect("open");
    let first = cooker.cook_all().expect("publish the last good texture");
    let first_head = first.published.expect("initial publication");
    let store = thrum_asset::AssetStore::new(root.join("store"));
    assert_eq!(store.read_head().expect("initial HEAD"), Some(first_head));
    crate::demo::write_checker_png(&source.join("a.png"), 16, [0, 200, 0])
        .expect("save that starts the next cook");
    let scan = cooker.stat.scan_all(&source).expect("scan green bytes");
    // The next save lands after the scan hashed the green bytes and before the cooker reads them.
    crate::demo::write_checker_png(&source.join("a.png"), 16, [0, 0, 200]).expect("edit");
    let raced = cooker.cycle(scan, Duration::ZERO).expect("raced cook");
    assert_eq!(
        raced.failed,
        vec![("a".into(), CookError::SourceChanged.to_string())]
    );
    assert!(raced.published.is_none());
    assert_eq!(store.read_head().expect("retained HEAD"), Some(first_head));
    let corrected = cooker.cook_all().expect("cook latest stable bytes");
    assert!(corrected.failed.is_empty(), "{corrected:?}");
    let head = corrected.published.expect("corrected publication");
    assert_eq!(head.generation, first_head.generation + 1);
    assert_ne!(head.manifest, first_head.manifest);
    drop(cooker);
}
