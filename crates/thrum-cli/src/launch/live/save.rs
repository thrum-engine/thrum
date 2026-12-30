//! Decide what the running game needs from one saved edition.

use super::receipt;
use crate::{
    Result,
    catalog::{self, Assets},
    engine::Cargo,
    launch::changes,
};
use std::sync::MutexGuard;

pub(super) struct Prepared {
    pub(super) next: changes::Edition,
    pub(super) plan: changes::Plan,
    pub(super) held: Option<Vec<u8>>,
    pub(super) assets: Option<Assets>,
}

pub(super) fn prepare<'a>(
    project: &Cargo<'_>,
    changes: &mut changes::Changes,
    accepted: &changes::Edition,
    unconfirmed: &receipt::Unconfirmed,
    admit: impl FnOnce() -> MutexGuard<'a, ()>,
) -> Result<Prepared> {
    changes.retarget(project)?;
    let keep_records = accepted.records.is_some();
    let mut next = changes.read(keep_records)?;
    let first = unconfirmed.plan(next.since(accepted));
    let mut needs_build = first.code;
    let scenery = project.directory.join(catalog::SCENERY);
    let held = first
        .world
        .then(|| crate::fs::read(&scenery).ok())
        .flatten();
    let assets = if needs_build || first.world {
        let _gate = admit();
        let assets = project.assets.refresh(project.directory, true)?;
        // A generated catalog may have gained its own includes.
        changes.retarget(project)?;
        next = changes.read(keep_records)?;
        if !needs_build {
            // Placements use the data path. Model hulls and standalone
            // cameras are values in generated code, even on a worker.
            let current = crate::fs::read(&scenery).unwrap_or_default();
            needs_build =
                !thrum_cook::same_scenery_constants(held.as_deref().unwrap_or_default(), &current);
        }
        Some(assets)
    } else {
        None
    };

    // Reading the refreshed edition consumes saves that arrived while
    // acquiring the catalog lock. Promote every input in that edition.
    let mut plan = unconfirmed.plan(next.since(accepted));
    plan.code |= needs_build;
    Ok(Prepared {
        next,
        plan,
        held,
        assets,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs;
    use serde_json::json;
    use std::sync::Mutex;
    use thrum_cook::demo::{Part, level_glb};

    #[test]
    fn a_save_while_admitting_a_moved_house_gets_the_action_its_bytes_need() {
        let home = thrum_test_support::Scratch::new("admit-house");
        let compiler = home.join("rustc");
        fs::write(&compiler, "").unwrap();
        crate::direct::tests::with_game(home.path(), &compiler, home.path(), |cargo| {
            let base = cargo.directory;
            let source = base.join("src/lib.rs");
            let assets = base.join("assets");
            fs::create_dir_all(&assets).unwrap();
            let place = |at: f32| {
                let nodes = json!([{"name":"House","mesh":0,"translation":[at,0,0]}]);
                let meshes = [("House", vec![Part::cuboid([0.0; 3], [1.0; 3])])];
                fs::write(
                    assets.join("yard.level.glb"),
                    level_glb(&meshes, &nodes, &json!({})),
                )
                .unwrap();
            };
            let gate = Mutex::new(());
            let mut missed = Vec::new();
            let shader = assets.join("sky.wgsl");
            for (edit, unconfirmed, sky) in [
                (false, false, false),
                (false, true, false),
                (true, false, false),
                (false, false, true),
            ] {
                fs::write(
                    &shader,
                    "fn shade_sprite(s: SpriteSample) -> vec4f { return s.color; }",
                )
                .unwrap();
                fs::write(&source, "pub const SPEED:u8=1;").unwrap();
                place(1.0);
                let catalog = cargo.assets.refresh(base, true).unwrap();
                let project = Cargo {
                    assets: &catalog,
                    ..cargo.clone()
                };
                let mut changes = changes::Changes::new(&project).unwrap();
                let prior = changes.read(false).unwrap();
                place(2.0);
                let mut pending = receipt::Unconfirmed::default();
                if unconfirmed {
                    pending.sent(receipt::Write::Program);
                }
                let update = prepare(&project, &mut changes, &prior, &pending, || {
                    if edit {
                        fs::write(&source, "pub const SPEED:u8=2;").unwrap();
                    }
                    if sky {
                        fs::write(
                            &shader,
                            "fn shade_sprite(s: SpriteSample) -> vec4f { return s.color * 0.5; }",
                        )
                        .unwrap();
                    }
                    gate.lock().unwrap()
                })
                .unwrap();
                let bytes = update.next.since(&prior);
                assert!(bytes.world && update.plan.content, "the house moved");
                assert_eq!(bytes.code, edit, "which Rust this edition contains");
                assert!(update.held.is_some(), "keep a rollback for the placement");
                assert!(
                    !changes.ready().unwrap(),
                    "the second sample consumed the save"
                );
                assert!(!changes.settling());
                assert_eq!(bytes.shaders, sky);
                if update.plan.shaders != sky {
                    missed.push("shader");
                }
                if update.plan.code != (edit || unconfirmed) {
                    missed.push(if unconfirmed {
                        "unconfirmed"
                    } else if edit {
                        "source"
                    } else {
                        "placement"
                    });
                }
            }
            assert!(missed.is_empty(), "actions for admitted bytes: {missed:?}");
        });
    }
}
