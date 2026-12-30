//! An epoch changes the digest, never the bytes in an existing save slot.
use crate::{Data, Game, Physics2d, SaveType, Scene, Weather, physics, prelude::*};

mod first {
    #[derive(crate::Component)]
    pub(super) struct State {
        /// A comment in one declaration only.
        pub value: crate::Num,
    }
}

mod second {
    #[derive(crate::Component)]
    pub(super) struct State {
        value: crate::Num,
    }
}

#[derive(Data)]
struct Token {
    speed: Num,
    travel: Angle,
    grid: [Option<Transform3d>; 2],
}

#[derive(Save)]
struct KeptGame {
    laps: List<Num, 4>,
    choice: Token,
    kept: Kept<Transform2d>,
}

#[derive(Save)]
struct Chapter {
    records: List<Token, 4>,
    time: Seconds,
}

#[test]
fn game_types_keep_the_module_and_only_the_semantic_shape() {
    assert_eq!(
        first::State::SCHEMA,
        concat!(module_path!(), "::first::State{value}")
    );
    assert_eq!(
        second::State::SCHEMA,
        concat!(module_path!(), "::second::State{value}")
    );
    assert_ne!(first::State::SCHEMA_ID, second::State::SCHEMA_ID);
    assert_eq!(first::State::SAVED_ID, second::State::SAVED_ID);
    assert_eq!(
        first::State::SAVED_ID,
        0xf43d_a4bd_a14f_e44c_c3fc_4230_3068_aaa6
    );
}

#[test]
fn library_paths_and_docs_do_not_name_engine_columns_or_resources() {
    let column = crate::rule::access::Column::of::<Transform2d>();
    assert_eq!(column.stable_schema().0, Transform2d::SCHEMA_ID);
    assert_eq!(
        column.schema_id(ids::Epoch::Original),
        149_811_049_780_846_065_233_541_998_233_429_718_491
    );
    assert_eq!(Vec2::SCHEMA, "thrum::Vec2");
    assert_eq!(Num::SCHEMA, "thrum::Num");
    assert_eq!(Transform3d::SCHEMA, "thrum::Transform3d");
    assert_eq!(Weather::SCHEMA, "thrum::Weather");
    assert_eq!(
        crate::weather::Air::SCHEMA,
        "thrum::__internal::weather::Air"
    );
    let weather = Weather::fair();
    assert_eq!(crate::data::value::Value::name(&weather), Weather::SCHEMA);
}

#[test]
fn reading_a_slot_keeps_the_earlier_layouts() {
    assert_eq!(
        Transform3d::FORMER_SCHEMA_ID,
        0x2c24_7f68_ba93_c97d_717a_e079_3f00_e022
    );
    assert_eq!(
        Transform2d::FORMER_SCHEMA_ID,
        0x4bd4_5b00_40b3_d441_8d9b_905e_f7c0_6c8f
    );
    assert_eq!(KeptGame::LAYOUT, 0xe61b_d385_c786_0ad2_c7e7_1b2f_5a46_18a4);
    assert_eq!(Chapter::LAYOUT, 0x6172_f082_dd05_b27b_3e08_7e8f_cf5a_aaf6);
    assert_eq!(
        Transform2d::SAVED_ID,
        0xfb68_fe65_8079_1f69_8ca0_a1f9_def8_41e5
    );
    assert_eq!(Num::SAVED_ID, 0x8a74_f5d0_a8c2_a1a1_39da_c8fe_008a_fdaa);
}

// Epoch 1 records the actual column ID even when this world has
// registered the type but has yet to spawn a value of it.
#[test]
fn original_images_keep_the_component_ids_from_before_the_module_moves() {
    fn original<T: Data>() -> u128 {
        crate::rule::access::Column::of::<T>().schema_id(ids::Epoch::Original)
    }
    assert_eq!(
        original::<Player>(),
        0x6033_c8ed_89c5_c0c4_ab52_631a_82ba_3eb3
    );
    assert_eq!(
        original::<Collider2d>(),
        0xa5b0_13b5_3b05_130f_b87e_7324_d7f3_703f
    );
    assert_eq!(
        original::<crate::prefab::Origin>(),
        0xf974_d6dc_9569_fdd6_5c04_e8d4_7d41_53b6
    );
}

#[test]
fn the_epoch_locks_the_digest_of_a_scene_with_engine_resources() {
    let room = Game::new("Digests")
        .scene(|scene: &mut Scene| {
            scene.weather(Weather::fair());
            scene.physics2d(Physics2d::default());
            scene.rules(physics::step);
        })
        .test()
        .expect("world");
    assert_eq!(super::WORLD_DIGEST_EPOCH, 2);
    assert_eq!(room.digest(), 10_135_942_391_283_943_710);
}

#[test]
fn an_entity_keeps_its_original_label_inside_aggregate_fields() {
    type Group = (Option<Entity>, [Entity; 2]);
    type Entries = [Option<Group>; 2];
    let original = ids::Epoch::Original;
    assert_eq!(Entity::SCHEMA, "thrum::Entity");
    assert_eq!(
        crate::names::type_name::<Entity>().to_string(),
        "thrum::entity::Entity"
    );
    assert_eq!(
        crate::names::type_name::<Group>().to_string(),
        "(core::option::Option<thrum::entity::Entity>, [thrum::entity::Entity; 2])"
    );
    assert_eq!(
        crate::rule::access::Column::of::<Entity>().schema_id(original),
        277_146_583_150_828_905_907_849_582_833_539_777_436
    );
    assert_eq!(
        crate::rule::access::Column::of::<Group>().schema_id(original),
        169_484_156_987_015_032_765_174_328_873_530_408_902
    );
    let entries = crate::rule::access::Column::of::<Entries>();
    assert_eq!(
        entries.schema_id(original),
        310_547_542_208_704_567_858_286_332_985_271_223_210
    );
    assert_eq!(
        entries.stable_schema().0,
        323_262_095_850_848_159_829_253_279_315_048_742_651
    );
    assert_eq!(
        Entries::SAVED_ID,
        312_940_518_089_877_078_994_343_459_268_211_443_319
    );
}
