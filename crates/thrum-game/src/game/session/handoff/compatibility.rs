//! Compare the recorded layout before applying any world image.
//! Replay and live replacement share this decision.
use super::{NamedSchema, PrefabShape, ResourceShape, SceneShape, WorldShape};

impl WorldShape {
    pub(in crate::game) fn compare(&self, rebuilt: &Self) -> Result<(), String> {
        let Self {
            epoch,
            capacity,
            components,
            global_resources,
            scenes,
            prefabs,
            // Diagnostic names can change even when no stored value uses them.
            content_records: _,
            level_maps: _,
            offer_types: _,
            random_rules,
        } = self;
        if *epoch != rebuilt.epoch {
            return Err("world digest epoch changed".to_owned());
        }
        if *capacity != rebuilt.capacity {
            return Err(format!(
                "world capacity changed from {} to {}",
                capacity, rebuilt.capacity
            ));
        }
        // An old image without a directory retains its historical length check.
        if !random_rules.is_empty() && random_rules != &rebuilt.random_rules {
            return Err("the named rules using Random changed".to_owned());
        }
        // A prefab declaration, or a rule's first use of 3D space, can add or remove engine-owned
        // columns such as Origin. Name what the author can change.
        if let Some(reason) = compare_prefabs(prefabs, &rebuilt.prefabs) {
            return Err(reason);
        }
        if let Some(reason) = compare_space3d(scenes, &rebuilt.scenes) {
            return Err(reason);
        }
        if let Some(reason) = compare_named("component", components, &rebuilt.components) {
            return Err(reason);
        }
        if let Some(reason) = compare_resources(global_resources, &rebuilt.global_resources) {
            return Err(reason);
        }
        if let Some(reason) = compare_scenes(scenes, &rebuilt.scenes) {
            return Err(reason);
        }
        Ok(())
    }
}

fn short_name(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

fn compare_named(kind: &str, old: &[NamedSchema], new: &[NamedSchema]) -> Option<String> {
    for (index, left) in old.iter().enumerate() {
        match new.get(index) {
            Some(right) if left == right => {}
            Some(right) if left.name == right.name => {
                return Some(format!(
                    "{kind} {} changed its layout",
                    short_name(&left.name)
                ));
            }
            Some(right) => {
                return Some(format!(
                    "{kind} order changed: {} vs {}",
                    short_name(&left.name),
                    short_name(&right.name)
                ));
            }
            None => {
                return Some(format!("{kind} {} was removed", short_name(&left.name)));
            }
        }
    }
    if let Some(added) = new.get(old.len()) {
        return Some(format!("{kind} {} was added", short_name(&added.name)));
    }
    None
}

fn compare_resources(old: &[ResourceShape], new: &[ResourceShape]) -> Option<String> {
    for (index, left) in old.iter().enumerate() {
        match new.get(index) {
            Some(right) if left == right => {}
            Some(right) if left.name == right.name => {
                return Some(format!(
                    "resource {} changed its layout",
                    short_name(&left.name)
                ));
            }
            Some(right) => {
                return Some(format!(
                    "resource order changed: {} vs {}",
                    short_name(&left.name),
                    short_name(&right.name)
                ));
            }
            None => {
                return Some(format!("resource {} was removed", short_name(&left.name)));
            }
        }
    }
    if let Some(added) = new.get(old.len()) {
        return Some(format!("resource {} was added", short_name(&added.name)));
    }
    None
}

fn compare_space3d(old: &[SceneShape], new: &[SceneShape]) -> Option<String> {
    let (_, right) = old
        .iter()
        .zip(new)
        .find(|(left, right)| left.name == right.name && left.space3d != right.space3d)?;
    let uses = if right.space3d {
        "now use"
    } else {
        "no longer use"
    };
    Some(format!(
        "the rules of scene {} {uses} 3D space or a 3D level",
        short_name(&right.name)
    ))
}

fn compare_scenes(old: &[SceneShape], new: &[SceneShape]) -> Option<String> {
    for (index, left) in old.iter().enumerate() {
        match new.get(index) {
            Some(right) if left.name != right.name => {
                return Some(format!(
                    "scene {} changed to {}",
                    short_name(&left.name),
                    short_name(&right.name)
                ));
            }
            Some(right) if left.schema != right.schema => {
                return Some(format!(
                    "scene {} changed its fields",
                    short_name(&left.name)
                ));
            }
            Some(right) if left.phases != right.phases => {
                let changed_phase = right
                    .phases
                    .iter()
                    .zip(&left.phases)
                    .find_map(|(new_p, old_p)| (new_p != old_p).then_some(new_p.as_str()))
                    .or_else(|| {
                        if right.phases.len() > left.phases.len() {
                            right.phases.get(left.phases.len()).map(String::as_str)
                        } else {
                            left.phases.get(right.phases.len()).map(String::as_str)
                        }
                    })
                    .unwrap_or("phase");
                return Some(format!(
                    "phase {} changed in scene {}",
                    changed_phase,
                    short_name(&left.name)
                ));
            }
            Some(right) => {
                if let Some(reason) =
                    compare_named("scene resource", &left.resources, &right.resources)
                {
                    return Some(format!("{reason} in scene {}", short_name(&left.name)));
                }
            }
            None => {
                return Some(format!("scene {} was removed", short_name(&left.name)));
            }
        }
    }
    if let Some(added) = new.get(old.len()) {
        return Some(format!("scene {} was added", short_name(&added.name)));
    }
    None
}

fn compare_prefabs(old: &[PrefabShape], new: &[PrefabShape]) -> Option<String> {
    for (index, left) in old.iter().enumerate() {
        match new.get(index) {
            Some(right) if left == right => {}
            Some(right) => {
                return Some(format!(
                    "prefab order changed: {} vs {}",
                    left.name, right.name
                ));
            }
            None => {
                return Some(format!("prefab {} was removed", left.name));
            }
        }
    }
    if let Some(added) = new.get(old.len()) {
        return Some(format!("prefab {} was added", added.name));
    }
    None
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;

    #[test]
    fn diagnostic_names_can_change_but_a_different_capacity_cannot_load() -> Result {
        let mut old = Game::new("Harbour")
            .scene(|_: &mut Scene| {})
            .test()?
            .world_shape();
        let mut current = old.clone();
        old.content_records.insert(1, "keel".into());
        old.level_maps.insert(2, "yard".into());
        old.offer_types.insert(3, "tow".into());
        assert_eq!(old.compare(&current), Ok(()));
        current.capacity += 1;
        assert!(old.compare(&current).unwrap_err().contains("capacity"));
        Ok(())
    }

    #[test]
    fn removing_the_last_prefab_names_the_game_declaration() -> Result {
        let after = Game::new("Harbour")
            .scene(|_: &mut Scene| {})
            .test()?
            .world_shape();
        // These disappear together. Origin is an internal column introduced
        // by the first prefab, absent from the game's own source.
        let mut before = after.clone();
        before.components.push(super::NamedSchema {
            name: "thrum::prefab::Origin".into(),
            schema: 1,
        });
        before.prefabs.push(super::PrefabShape {
            name: "buoy".into(),
            key: 2,
        });
        assert_eq!(
            before.compare(&after),
            Err("prefab buoy was removed".into())
        );
        Ok(())
    }
}
