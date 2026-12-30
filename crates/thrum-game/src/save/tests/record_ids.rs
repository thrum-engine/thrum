//! A save records the kind of a content ID. A runtime column also needs
//! the module so unrelated record declarations stay separate.
use crate::{data::schema_id, definition::save::check_bytes, prelude::*, save::SlotBytes};

mod first {
    use crate::prelude::*;
    #[derive(Content)]
    pub(super) struct Enemy {
        pub(super) hp: u32,
    }
    #[derive(Component)]
    pub(super) struct State(pub(super) Id<Enemy>);
    #[derive(Data)]
    pub(super) struct Selection(pub(super) Id<Enemy>);
    #[derive(Save)]
    pub(super) struct Progress {
        pub(super) items: List<Option<Selection>, 3>,
    }
    #[derive(Save)]
    pub(super) struct Checkpoint {
        pub(super) item: Selection,
        pub(super) kept: Kept<Transform2d>,
    }
}

mod moved {
    use crate::prelude::*;
    #[derive(Content)]
    pub(super) struct Enemy {
        pub(super) hp: u32,
    }
    #[derive(Component)]
    pub(super) struct State(pub(super) Id<Enemy>);
    #[derive(Data)]
    pub(super) struct Selection(pub(super) Id<Enemy>);
    #[derive(Save)]
    pub(super) struct Progress {
        pub(super) items: List<Option<Selection>, 3>,
    }
    #[derive(Save)]
    pub(super) struct Checkpoint {
        pub(super) item: Selection,
        pub(super) kept: Kept<Transform2d>,
    }
}

#[test]
fn nested_record_ids_keep_the_save_layout_and_retain_distinct_runtime_schemas() {
    use crate::{Data, SaveType};
    #[derive(Content)]
    struct Ally;
    type Parts<T> = (List<Option<T>, 3>, [T; 2], PerPlayer<Option<T>>, Prefab<T>);
    type Here = Id<first::Enemy>;
    type There = Id<moved::Enemy>;
    assert_ne!(Here::SCHEMA_ID, There::SCHEMA_ID);
    assert_ne!(Here::SAVED_ID, Id::<Ally>::SAVED_ID);
    assert_eq!(Here::SAVED_ID, There::SAVED_ID);
    assert_ne!(Parts::<Here>::SCHEMA_ID, Parts::<There>::SCHEMA_ID);
    assert_eq!(Parts::<Here>::SAVED_ID, Parts::<There>::SAVED_ID);
    assert_eq!(first::Progress::LAYOUT, moved::Progress::LAYOUT);
    assert_eq!(first::Checkpoint::LAYOUT, moved::Checkpoint::LAYOUT);
    assert_ne!(
        first::Checkpoint::LAYOUT_WITH_CONTENT_PATHS,
        moved::Checkpoint::LAYOUT_WITH_CONTENT_PATHS
    );

    // Reproduce the actual old field formula without the compatibility constant.
    let selection = schema_id("Selection{0}", &[Here::SCHEMA_ID]);
    let list = schema_id("thrum::List", &[schema_id("Option", &[selection]), 3]);
    assert_eq!(
        first::Progress::LAYOUT_WITH_CONTENT_PATHS,
        schema_id("{items}", &[list])
    );
}

#[test]
fn a_content_id_reads_an_older_slot_then_moves_without_losing_the_record() -> Result {
    use crate::SaveType;
    let setup = || Game::new("Items").scene(|_: &mut Scene| {}).test_setup();
    let mut items = List::new();
    assert!(items.push(Some(first::Selection(test_id("bat")))));
    let progress = first::Progress { items };
    let slot = SlotBytes::encode(&progress)?;
    assert!(!slot.is_former::<first::Progress>());

    let mut old = slot.clone();
    old.0[12..28].copy_from_slice(&first::Progress::LAYOUT_WITH_CONTENT_PATHS.to_le_bytes());
    let checksum = check_bytes(&old.0[..28], &old.0[36..]);
    old.0[28..36].copy_from_slice(&checksum.to_le_bytes());
    assert!(old.is_former::<first::Progress>());
    let read = setup()
        .with_content("bat", first::Enemy { hp: 11 })
        .with_save_bytes(Slot::AUTO, old.0)
        .start()?;
    assert_eq!(
        read.slot::<first::Progress>(Slot::AUTO),
        Loaded::Ready(progress)
    );

    let mut items = List::new();
    assert!(items.push(Some(moved::Selection(test_id("bat")))));
    let read = setup()
        .with_content("bat", moved::Enemy { hp: 23 })
        .with_save_bytes(Slot::AUTO, slot.0.clone())
        .start()?;
    assert_eq!(
        read.slot::<moved::Progress>(Slot::AUTO),
        Loaded::Ready(moved::Progress { items })
    );
    let missing = setup().with_save_bytes(Slot::AUTO, slot.0).start()?;
    assert!(matches!(
        missing.slot::<moved::Progress>(Slot::AUTO),
        Loaded::Failed(_)
    ));
    Ok(())
}

#[test]
fn same_named_kinds_keep_their_own_records_and_runtime_columns() -> Result {
    let mut items = List::new();
    assert!(items.push(Some(first::Selection(test_id("other")))));
    let invalid = SlotBytes::encode(&first::Progress { items })?;
    let mut game = Game::new("Two tables")
        .scene(|scene: &mut Scene| {
            scene.rules(|_: Query<'_, (&first::State, &moved::State)>| {});
        })
        .test_setup()
        .with_content("bat", first::Enemy { hp: 11 })
        .with_content("bat", moved::Enemy { hp: 23 })
        .with_content("other", moved::Enemy { hp: 41 })
        .with_save_bytes(Slot::AUTO, invalid.0)
        .start()?;
    let entity = game.spawn((first::State(test_id("bat")), moved::State(test_id("bat"))))?;
    assert_eq!(game.content(game.get::<first::State>(entity)?.0)?.hp, 11);
    assert_eq!(game.content(game.get::<moved::State>(entity)?.0)?.hp, 23);
    assert!(matches!(
        game.slot::<first::Progress>(Slot::AUTO),
        Loaded::Failed(_)
    ));
    Ok(())
}
