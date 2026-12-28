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
    assert_eq!(crate::runtime::Value::name(&weather), Weather::SCHEMA);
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
