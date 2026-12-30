//! Files supply missing fields after a pose has been staged and before
//! the file's property edits run.

use std::sync::{Arc, Mutex};

use super::{Prepared, SpawnPatch, SpawnPatches, staging::Staging};
use crate::{Entity, Result, Transform2d, data::Stored, definition::column::Column};

#[test]
fn the_first_default_stays_and_an_explicit_value_wins() -> Result {
    let first = Transform2d::at(1, 2);
    let second = Transform2d::at(3, 4);
    let mut prepared = Prepared::default();
    prepared.set_if_missing(&Stored(first))?;
    let fields = Arc::clone(&prepared.fields[0]);
    prepared.set_if_missing(&Stored(second))?;
    assert!(Arc::ptr_eq(&fields, &prepared.fields[0]));
    assert_eq!(prepared.get::<Transform2d>(), Some(first));
    SpawnPatches::set(&mut prepared, &Stored(second))?;
    prepared.set_if_missing(&Stored(first))?;
    assert_eq!(prepared.get::<Transform2d>(), Some(second));
    Ok(())
}

#[test]
fn a_default_preserves_both_template_and_staged_values() -> Result {
    let first = Transform2d::at(1, 2);
    let second = Transform2d::at(3, 4);
    let mut template = Prepared::default();
    template.set_if_missing(&Stored(first))?;
    let column = Column::of::<Transform2d>();
    let staging = Mutex::new(Staging::new(&[column], 2));
    let mut patch = SpawnPatch {
        staging: &staging,
        entity: Entity(1),
        template: Some(&template),
        changed: false,
    };
    patch.set_if_missing(&Stored(second))?;
    assert!(!patch.changed);
    assert!(staging.lock().unwrap().get(Entity(1), column).is_none());
    patch.set(&Stored(second))?;
    patch.set_if_missing(&Stored(first))?;
    assert_eq!(patch.baseline::<Transform2d>()?, second);

    patch.entity = Entity(2);
    patch.template = None;
    patch.changed = false;
    patch.set_if_missing(&Stored(second))?;
    assert!(patch.changed);
    patch.changed = false;
    patch.set_if_missing(&Stored(first))?;
    assert!(!patch.changed);
    assert_eq!(patch.baseline::<Transform2d>()?, second);
    Ok(())
}

#[test]
fn a_missing_unregistered_default_still_refuses_the_birth() {
    let staging = Mutex::new(Staging::new(&[], 0));
    let mut patch = SpawnPatch {
        staging: &staging,
        entity: Entity(1),
        template: None,
        changed: false,
    };
    let failed = patch
        .set_if_missing(&Stored(Transform2d::at(1, 2)))
        .expect_err("no column");
    assert_eq!(failed.code(), "T0301");
    assert!(!patch.changed);
}
