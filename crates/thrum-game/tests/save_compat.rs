//! This checkpoint was written and restored by the SDK at 59c219a.
//! The field has no soil entries. Its encoded row still has to fit after
//! shader inputs change the alignment of each layer in memory.

#![expect(
    clippy::needless_pass_by_value,
    reason = "SDK rule parameters are passed by value"
)]

use thrum::prelude::*;

#[derive(Data, Copy)]
struct Layer {
    soil: Option<SoilAsset>,
    token: i128,
}

#[derive(Component)]
struct Saved(Option<[Layer; 40]>);

#[derive(Save)]
#[save(max_kib = 1)]
struct Checkpoint {
    packs: Kept<Saved>,
}

#[derive(Scene, Default)]
struct Play;

// This test shares its executable with unrelated games. Register the prefab
// only while this game is running.
static DECLARATION: thrum::__derive::Declaration = thrum::__derive::Declaration::new(
    "pack",
    module_path!(),
    "PACK",
    Prefab::<()>::__requirement(),
);
const PACK: Prefab = Prefab::__declared(&DECLARATION);

fn capture(keep: Keep<'_>) -> Checkpoint {
    Checkpoint {
        packs: keep.all(PACK),
    }
}

fn save(mut saving: Saving<'_>) {
    saving.request::<Checkpoint>(Slot::AUTO);
}

fn resume(mut entities: Entities<'_>, load: Restored<'_, Checkpoint>) {
    if let Some(saved) = load.get() {
        entities.respawn(saved);
    }
}

#[test]
fn old_checkpoint_respawns_the_same_kept_entity() -> Result {
    // At 59c219a spawn PACK.at(1,2), step once and take save_bytes(Slot::AUTO).
    const SLOT: [u8; 64] = [
        84, 72, 82, 85, 77, 83, 86, 49, 1, 0, 0, 0, 179, 177, 56, 173, 113, 200, 181, 17, 128, 17,
        85, 13, 149, 7, 90, 232, 26, 14, 200, 21, 126, 149, 206, 228, 1, 0, 0, 0, 4, 0, 0, 0, 112,
        97, 99, 107, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
    ];
    thrum::__library_load_scope(|| {
        DECLARATION.__register();
        let mut game = Game::new("Delivery")
            .prefab(PACK, (Saved(None),))
            .save(capture)
            .scene(|scene: &mut Scene<Play>| {
                scene.accepts::<Play>();
                scene.on_enter(resume);
                scene.rules(save);
            })
            .test_setup()
            .with_save_bytes(Slot::AUTO, SLOT.to_vec())
            .start()?;
        let loaded = game.slot::<Checkpoint>(Slot::AUTO);
        let Loaded::Ready(saved) = loaded else {
            panic!("59c219a slot should still open, got {loaded:?}");
        };
        game.restore(Play, saved)?;
        assert_eq!(game.count::<With<Saved>>(), 1);
        game.step()?;
        assert!(matches!(
            game.save_status(Slot::AUTO),
            SaveStatus::Written { .. }
        ));
        let written = game
            .save_bytes(Slot::AUTO)?
            .expect("replacement checkpoint");
        assert_eq!(&written[36..], &SLOT[36..]);
        Ok(())
    })
}
