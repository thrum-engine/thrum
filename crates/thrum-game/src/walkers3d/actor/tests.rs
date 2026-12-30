use crate::{Layer, walkers3d::ground::four};

#[test]
fn standing_and_walking_choose_the_same_four_layers_in_the_same_order() {
    let [a, b, c, d, e] = ["brick", "tile", "sand", "soil", "stone"].map(Layer::new);
    let empty = crate::Layers::of(a).without(a);
    assert_eq!(four(&empty), ([None; 4], true));
    let four_names = crate::Layers::of((d, a, d, c, b));
    let (on, all) = four(&four_names);
    assert!(all);
    assert_eq!(four(&crate::Layers::of((a, b, c, d))), (on, true));
    assert_eq!(crate::Walker3d::new().on(four_names).on, on);
    let many = crate::Layers::of((b, a, e, c, d));
    let (kept, all) = four(&many);
    assert!(!all);
    let mut sorted = [a, b, c, d, e];
    sorted.sort_unstable();
    assert_eq!(kept, std::array::from_fn(|i| Some(sorted[i])));
    let walker = crate::Walker3d::new().on(many);
    assert_eq!(walker.on, kept);
    assert!(walker.crowded);
}

#[test]
fn the_walker_keeps_the_recorded_declaration_including_its_search_state() {
    use crate::{Data, Walker3d};
    // Epoch one included the fields' visibility in the declaration, even
    // inside the nested Leg. These IDs come from the original declarations.
    assert_eq!(
        Walker3d::FORMER_SCHEMA_ID,
        0x7a1a_2132_f147_1ad9_f306_45fe_c3e8_66f3
    );
    assert_eq!(
        Walker3d::SCHEMA_ID,
        0x4c87_05b0_94a7_b9b0_a368_ae92_e496_eac4
    );
    assert_eq!(
        Walker3d::SAVED_ID,
        0x1db2_7340_0e38_6b02_b9ba_e8ad_689e_887a
    );
}
