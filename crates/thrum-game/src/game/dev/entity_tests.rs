//! Names shown by live inspection must identify one complete registered type.
use super::{Reply, TestGame};
use crate::dev::{Group, Request};
use crate::{Component, Game, PerPlayer, Result, Scene};
use serde_json::{Value, json};

#[derive(Component, Default)]
struct Heart(u32);

#[derive(Component)]
struct Meter<T>(T);

fn build() -> Game {
    Game::new("Instruments")
        .component::<Meter<Heart>>()
        .resource(PerPlayer::<Heart>::default())
        .scene(|_: &mut Scene| {})
}

fn reply(game: &mut TestGame, request: Request) -> Result<Value> {
    let Reply::Now(value) = game.dev_request(37, request)? else {
        panic!("a committed read does not wait for a tick")
    };
    Ok(value)
}

fn read_entity(game: &mut TestGame, id: &str, components: &[String]) -> Result<Value> {
    reply(
        game,
        Request::Entity {
            entity: id.to_owned(),
            components: components.to_vec(),
            field: vec![],
        },
    )
}

#[test]
fn the_component_in_a_tool_reply_names_the_whole_generic_type() -> Result {
    let mut game = build().test()?;
    let entity = game.spawn((Meter(Heart(5)),))?;
    let id = format!("{:x}", entity.0);
    let row = read_entity(&mut game, &id, &[])?;
    assert_eq!(row["has"], json!(["Meter<Heart>"]));
    let read = read_entity(&mut game, &id, &["Meter<Heart>".into()])?;
    let full = crate::names::type_name::<Meter<Heart>>();
    let components = &row["components"];
    assert_eq!(
        read["components"]["Meter<Heart>"],
        components[full.as_ref()]
    );
    assert!(!components[full.as_ref()].is_null());
    let name = row["has"][0].as_str().expect("component name");
    let rows = reply(
        &mut game,
        Request::Entities {
            group: Group::Component { name: name.into() },
            has: Some(name.into()),
            components: vec![name.into()],
            limit: 1,
        },
    )?;
    assert_eq!(rows, json!([read]));
    Ok(())
}

#[test]
fn a_resource_can_be_read_by_its_whole_short_name() -> Result {
    let mut game = build().test()?;
    let read = |name: String| Request::Resource {
        name,
        field: vec![],
    };
    let value = reply(&mut game, read("PerPlayer<Heart>".into()))?;
    let canonical = crate::names::type_name::<PerPlayer<Heart>>().into_owned();
    assert_eq!(value, reply(&mut game, read(canonical))?);
    Ok(())
}

#[test]
fn shared_short_names_still_require_the_full_generic_type() -> Result {
    mod other {
        #[derive(crate::Component)]
        pub(super) struct Heart(pub(super) u32);
    }
    let mut game = build().component::<Meter<other::Heart>>().test()?;
    let entity = game.spawn((Meter(Heart(5)), Meter(other::Heart(8))))?;
    let id = format!("{:x}", entity.0);
    let row = read_entity(&mut game, &id, &[])?;
    let names = row["has"].as_array().expect("two distinct components");
    assert_eq!(names.len(), 2);
    assert_ne!(names[0], names[1]);
    for name in names {
        let name = name.as_str().expect("component name");
        let read = read_entity(&mut game, &id, &[name.into()])?;
        assert_eq!(read["components"][name], row["components"][name]);
        assert!(!read["components"][name].is_null());
    }
    let error = read_entity(&mut game, &id, &["Meter<Heart>".into()]).unwrap_err();
    assert!(error.to_string().contains("ambiguous component"), "{error}");
    Ok(())
}

#[test]
fn the_watch_and_world_snapshot_follow_the_committed_run() -> Result {
    let mut left = build().test()?;
    let mut right = build().test()?;
    let entity = left.spawn((Meter(Heart(29)),))?;
    assert_eq!(entity, right.spawn((Meter(Heart(31)),))?);
    let id = format!("{:032x}", entity.0);
    let full = crate::names::type_name::<Meter<Heart>>();
    for (game, expected) in [(&left, 29), (&right, 31)] {
        let view = game.inspect_entities();
        let watch = view.watch(&id, vec!["Meter<Heart>".into()], vec![])?;
        let watched = view.watched(&watch)?;
        assert_eq!(watched["components"]["Meter<Heart>"]["0"]["0"], expected);
        let all = game.dev_world()?;
        assert_eq!(
            all["entities"][&id]["components"][full.as_ref()]["0"]["0"],
            expected
        );
    }
    let watch = left.inspect_entities().watch(&id, vec![], vec![])?;
    assert!(left.despawn(entity)?);
    let replacement = left.spawn((Meter(Heart(44)),))?;
    assert_ne!(entity, replacement);
    assert!(left.inspect_entities().watched(&watch)?.is_null());
    Ok(())
}
