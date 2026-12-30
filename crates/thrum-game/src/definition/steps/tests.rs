use super::*;

#[test]
fn the_scene_installs_a_setting_only_for_its_own_step() {
    let defaults = step_defaults();
    let (name, make, _) = defaults[0];
    assert_eq!(name, "thrum::physics::step");
    let settings = make();
    assert_eq!(settings.id(), TypeId::of::<flat::Physics2d>());
    assert_eq!(step_for(settings.id()), name);
    assert!(is_step(name) && is_own(name));
    assert!(!is_step("game::physics::step"));
    assert!(!is_own("game::physics::step"));
    #[cfg(thrum_flat)]
    assert_eq!(defaults.len(), 1);
    #[cfg(not(thrum_flat))]
    {
        let expected = [
            ("thrum::physics3d::step", TypeId::of::<spatial::Physics3d>()),
            ("thrum::walkers3d::step", TypeId::of::<spatial::Walkers3d>()),
            ("thrum::doors3d::step", TypeId::of::<spatial::Hung>()),
        ];
        assert_eq!(defaults.len(), expected.len() + 1);
        for (&(name, make, _), (expected_name, id)) in defaults[1..].iter().zip(expected) {
            assert_eq!(name, expected_name);
            assert_eq!(make().id(), id);
            assert!(is_own(name));
            assert_eq!(is_step(name), name == STEP3D_NAME);
        }
        assert_eq!(step_for(TypeId::of::<spatial::Physics3d>()), STEP3D_NAME);
        assert!(is_own("thrum::level3d::bring_in"));
        assert!(!is_step("thrum::level3d::bring_in"));
    }
}

#[test]
fn a_moved_declaration_keeps_its_recorded_name_inside_a_game_type() {
    use crate::names::type_name;
    assert_eq!(
        type_name::<(crate::Body2d, flat::Physics2d, Option<flat::Contact2d>)>(),
        "(thrum::physics::Body2d, thrum::physics::Physics2d, core::option::Option<thrum::physics::Contact2d>)"
    );
    #[cfg(not(thrum_flat))]
    {
        fn rule<T>(_: T) -> std::borrow::Cow<'static, str> {
            type_name::<T>()
        }
        assert_eq!(
            type_name::<(crate::Body3d, spatial::Physics3d, spatial::Contact3d)>(),
            "(thrum::physics3d::Body3d, thrum::physics3d::Physics3d, thrum::physics3d::Contact3d)"
        );
        assert_eq!(
            type_name::<(crate::Door3d, crate::DoorUsed3d, spatial::Hung)>(),
            "(thrum::doors3d::Door3d, thrum::doors3d::DoorUsed3d, thrum::doors3d::leaf::Hung)"
        );
        assert_eq!(
            type_name::<(
                crate::Walker3d,
                crate::Going,
                crate::Noticed3d,
                crate::Goal3d
            )>(),
            "(thrum::walkers3d::Walker3d, thrum::walkers3d::Going, thrum::walkers3d::senses::Noticed3d, thrum::walkers3d::Goal3d)"
        );
        assert_eq!(rule(crate::doors3d::step), DOORS3D_NAME);
    }
}
