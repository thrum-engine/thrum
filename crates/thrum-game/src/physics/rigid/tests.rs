use super::{Bindings, Hooks, TypeId};
use crate::{Body2d, Collider2d, Transform2d};

#[test]
fn polygon_shape_checks_survive_without_a_body_column() {
    let absent = Bindings::default();
    let adapter = |id| Hooks::for_write(id, &absent).map(|hooks| hooks.collider_id);
    let polygon = Some(TypeId::of::<Collider2d>());
    assert_eq!(adapter(TypeId::of::<Body2d>()), polygon);
    assert_eq!(adapter(TypeId::of::<Collider2d>()), polygon);
    assert_eq!(adapter(TypeId::of::<Transform2d>()), None);
    assert_eq!(adapter(TypeId::of::<u32>()), None);
    #[cfg(not(thrum_flat))]
    {
        assert_eq!(adapter(TypeId::of::<crate::Body3d>()), None);
        assert_eq!(adapter(TypeId::of::<crate::Collider3d>()), None);
        assert_eq!(adapter(TypeId::of::<crate::Transform3d>()), None);
    }
}

#[cfg(not(thrum_flat))]
#[test]
fn a_control_settles_one_final_shape_before_the_next_rule_and_a_refusal_rolls_back() -> crate::Result
{
    use crate::prelude::*;

    #[derive(Resource)]
    struct Seen(Num);

    let mut game = Game::new("Shape of the character")
        .resource(Seen(Num::ZERO))
        .scene(|scene: &mut Scene| {
            scene
                .players()
                .spawn(|| {
                    (
                        Transform3d::at(0, 4, 0),
                        Body3d::dynamic(),
                        Collider3d::cuboid(1, 1, 1),
                    )
                })
                .control(|at: &mut Moving3d, collider: &mut Collider3d| {
                    at.scale = if at.scale == Num::ONE {
                        num(2.0)
                    } else {
                        Num::ZERO
                    };
                    *collider = Collider3d::cuboid(1, 2, 4);
                });
            scene.rules((
                |bodies: Query<'_, &Body3d>, mut seen: ResMut<'_, Seen>| {
                    for body in &bodies {
                        seen.0 = body.mass_now();
                    }
                },
                physics3d::step,
            ));
        })
        .test()?;
    let initial = game.digest();
    game.step()?;
    let who = game.character(Player::FIRST)?;
    let committed = game.digest();
    assert_eq!(game.resource::<Seen>()?.0, num(64.0));
    assert_eq!(game.get::<Body3d>(who)?.mass_now(), num(64.0));
    let refused = game
        .step()
        .expect_err("the next control gave the body zero scale");
    assert_eq!(refused.code(), "T0252");
    let reason = refused.to_string();
    assert!(reason.contains(&format!("entity {who}")), "{reason}");
    assert!(reason.contains("scale of the entity"), "{reason}");
    assert_eq!(game.digest(), committed);
    assert_eq!(game.get::<Transform3d>(who)?.scale, num(2.0));
    game.rewind(1)?;
    assert_eq!(game.digest(), initial);
    assert!(game.replay_next()?);
    assert_eq!(game.digest(), committed);
    Ok(())
}
