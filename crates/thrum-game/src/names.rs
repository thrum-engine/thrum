//! The names of types and functions, as a game writes them.
//!
//! The compiler spells an item out with the crate that defines it, and the engine's is
//! `thrum_game`. A game reaches it as `thrum`. These names are more than text for a person: a
//! save, a recording and the digest of a world hold them. So the engine's own items are always
//! `thrum`'s, whichever crate they are in.

use std::borrow::Cow;

/// How the compiler spells the engine's own crate, and what a game calls it.
const OWN: &str = "thrum_game::";
const REACHED: &str = "thrum::";

/// A borrowed key for engine-internal registrations. Before writing it to a
/// file, a digest or a person, use [`presented`]. This borrows only a compiler
/// literal and holds nothing after the registration is gone.
pub(crate) fn registered<T: ?Sized>() -> &'static str {
    std::any::type_name::<T>()
}

/// The name of a type or function as the game sees it.
pub(crate) fn type_name<T: ?Sized>() -> Cow<'static, str> {
    presented(registered::<T>())
}

pub(crate) fn engine(name: &str) -> bool {
    name.starts_with(OWN) || name.starts_with(REACHED)
}

/// A declaration's original module is part of early recordings, even
/// when its type appears inside another type. Keep both paths qualified
/// as a game spells them. The type's schema has its own explicit origin.
const MOVED: &[(&str, &str)] = &[
    (
        "thrum::definition::model::Model",
        "thrum::frame::model::Model",
    ),
    (
        "thrum::definition::model::Solid",
        "thrum::frame::model::Solid",
    ),
    (
        "thrum::definition::model::shape::Form",
        "thrum::frame::model::shape::Form",
    ),
    (
        "thrum::definition::model::shape::Asked",
        "thrum::frame::model::shape::Asked",
    ),
    (
        "thrum::definition::model::shape::Shape",
        "thrum::frame::model::shape::Shape",
    ),
    (
        "thrum::definition::model::shape::Made",
        "thrum::frame::model::shape::Made",
    ),
    (
        "thrum::definition::model::shape::Stance",
        "thrum::frame::model::shape::Stance",
    ),
    (
        "thrum::definition::model::shape::build::Section",
        "thrum::frame::model::shape::build::Section",
    ),
    (
        "thrum::definition::model::shape::build::Turned",
        "thrum::frame::model::shape::build::Turned",
    ),
    (
        "thrum::definition::model::shape::build::Built",
        "thrum::frame::model::shape::build::Built",
    ),
    (
        "thrum::definition::model::shape::construct::Cut",
        "thrum::frame::model::shape::Cut",
    ),
    (
        "thrum::definition::model::shape::construct::SurfaceCuts",
        "thrum::frame::model::shape::SurfaceCuts",
    ),
    (
        "thrum::definition::material::Material",
        "thrum::frame::model::Material",
    ),
    (
        "thrum::definition::material::Laid",
        "thrum::frame::model::surface::Laid",
    ),
    (
        "thrum::definition::material::Cover",
        "thrum::frame::model::surface::Cover",
    ),
    (
        "thrum::definition::material::Pattern",
        "thrum::frame::model::surface::Pattern",
    ),
    (
        "thrum::definition::material::Under",
        "thrum::frame::model::surface::Under",
    ),
    (
        "thrum::definition::material::shade::Shade",
        "thrum::frame::model::shade::Shade",
    ),
    (
        "thrum::definition::material::shade::Given",
        "thrum::frame::model::shade::Given",
    ),
    (
        "thrum::definition::shader::ShaderAsset",
        "thrum::scene::ShaderAsset",
    ),
    (
        "thrum::definition::shader::ShaderInput",
        "thrum::frame::shader::ShaderInput",
    ),
    (
        "thrum::definition::shader::ShaderInputs",
        "thrum::frame::shader::ShaderInputs",
    ),
    (
        "thrum::definition::shader::ShaderEntry",
        "thrum::frame::shader::ShaderEntry",
    ),
    (
        "thrum::definition::picture::SpriteAsset",
        "thrum::frame::look::SpriteAsset",
    ),
    (
        "thrum::definition::picture::ClipAsset",
        "thrum::frame::look::ClipAsset",
    ),
    (
        "thrum::definition::picture::TileAsset",
        "thrum::frame::look::TileAsset",
    ),
    (
        "thrum::definition::picture::TilesAsset",
        "thrum::frame::look::TilesAsset",
    ),
    (
        "thrum::definition::picture::EffectAsset",
        "thrum::frame::look::EffectAsset",
    ),
    (
        "thrum::definition::picture::SoundAsset",
        "thrum::frame::look::SoundAsset",
    ),
    (
        "thrum::definition::picture::Color",
        "thrum::frame::look::Color",
    ),
    (
        "thrum::definition::picture::Sprite",
        "thrum::frame::look::Sprite",
    ),
    (
        "thrum::definition::picture::Shape2d",
        "thrum::frame::look::Shape2d",
    ),
    (
        "thrum::definition::picture::Shape",
        "thrum::frame::look::Shape",
    ),
    (
        "thrum::definition::clip::Name",
        "thrum::frame::model::asset::Name",
    ),
    (
        "thrum::definition::clip::ModelClip",
        "thrum::frame::model::asset::ModelClip",
    ),
    (
        "thrum::definition::clip::Play",
        "thrum::frame::model::asset::Play",
    ),
    (
        "thrum::definition::clip::Moment",
        "thrum::frame::model::asset::Moment",
    ),
    (
        "thrum::definition::clip::Playing",
        "thrum::frame::model::asset::Playing",
    ),
    (
        "thrum::definition::clip::PlayedPose",
        "thrum::frame::model::asset::PlayedPose",
    ),
    (
        "thrum::definition::clip::Acting",
        "thrum::frame::model::asset::Acting",
    ),
    (
        "thrum::definition::clip::Played",
        "thrum::frame::model::asset::Played",
    ),
    (
        "thrum::definition::clip::geometry::ModelAsset",
        "thrum::frame::model::asset::geometry::ModelAsset",
    ),
    ("thrum::observation::Place", "thrum::sketch::Place"),
    ("thrum::ids::entity::Entity", "thrum::entity::Entity"),
    ("thrum::player::identity::Player", "thrum::player::Player"),
    ("thrum::number::Rect", "thrum::space::Rect"),
    (
        "thrum::transform::Quaternion",
        "thrum::transform::rotation::Quaternion",
    ),
    (
        "thrum::space::path::edit::Moving2d",
        "thrum::transform::Moving2d",
    ),
    (
        "thrum::space::path::edit::Moving3d",
        "thrum::transform::Moving3d",
    ),
    (
        "thrum::space::filter::Layers",
        "thrum::space::query::Layers",
    ),
    ("thrum::space::material::Feel", "thrum::solid_layer::Feel"),
    (
        "thrum::space::material::SolidLayer",
        "thrum::solid_layer::SolidLayer",
    ),
    ("thrum::space::layer::Layer", "thrum::space::Layer"),
    ("thrum::space::collider::Geometry", "thrum::space::Geometry"),
    (
        "thrum::space::collider::Collider2d",
        "thrum::space::Collider2d",
    ),
    ("thrum::space::collider::CellSize", "thrum::space::CellSize"),
];

/// Apply relocations at complete path boundaries. A move of Entity does
/// not change EntityRef or an unrelated crate's path ending in thrum.
pub(crate) fn presented(text: &str) -> Cow<'_, str> {
    let mut shown = if text.contains(OWN) {
        Cow::Owned(text.replace(OWN, REACHED))
    } else {
        Cow::Borrowed(text)
    };
    if !shown.contains(REACHED) {
        return shown;
    }
    let ident = |letter: char| letter == '_' || letter.is_alphanumeric();
    for &(current, original) in MOVED {
        let mut next = String::new();
        let mut from = 0;
        for (start, _) in shown.match_indices(current) {
            let end = start + current.len();
            let before = &shown[..start];
            let before = before.strip_suffix("::").unwrap_or(before);
            if before.chars().next_back().is_some_and(ident)
                || shown[end..].chars().next().is_some_and(ident)
            {
                continue;
            }
            next.push_str(&shown[from..start]);
            next.push_str(original);
            from = end;
        }
        if from != 0 {
            next.push_str(&shown[from..]);
            shown = Cow::Owned(next);
        }
    }
    shown
}

/// Text that may name the engine's own items, with the names a game gives them.
pub(crate) fn as_reached(text: String) -> String {
    match presented(&text) {
        Cow::Borrowed(_) => text,
        Cow::Owned(shown) => shown,
    }
}

/// What a game calls an item that `text` starts with, in two parts to be read one after the other.
pub(crate) const fn reached(text: &str) -> (&[u8], &[u8]) {
    let (text, own) = (text.as_bytes(), OWN.as_bytes());
    let mut index = 0;
    while index < own.len() {
        if index == text.len() || text[index] != own[index] {
            return (&[], text);
        }
        index += 1;
    }
    (REACHED.as_bytes(), text.split_at(own.len()).1)
}

#[cfg(test)]
mod tests {
    use super::{as_reached, engine, presented, reached, registered, type_name};
    use crate::{Data, Entity};

    #[test]
    fn the_engines_items_have_the_names_a_game_gives_them() {
        assert_eq!(type_name::<u8>(), "u8");
        assert_eq!(type_name::<crate::sketch::Place>(), "thrum::sketch::Place");
        let key = registered::<Vec<Entity>>();
        let named = type_name::<Vec<Entity>>();
        assert!(named.starts_with("alloc::vec::Vec<thrum::"), "{named}");
        assert_eq!(key.as_ptr(), registered::<Vec<Entity>>().as_ptr());
        assert_eq!(named, presented(key));
        assert!(matches!(
            type_name::<u8>(),
            std::borrow::Cow::Borrowed("u8")
        ));
        assert!(engine(registered::<Entity>()));
        assert!(engine("thrum::Transform2d"));
        assert!(!engine(key));

        assert_eq!(as_reached(type_name::<u8>().into()), "u8");
        assert_eq!(as_reached(Entity::SCHEMA.into()).find("thrum::"), Some(0));
        assert_eq!(
            reached("thrum_game::Angle"),
            (&b"thrum::"[..], &b"Angle"[..])
        );
        assert_eq!(reached("thrum_game"), (&b""[..], &b"thrum_game"[..]));
    }

    #[test]
    fn the_registered_player_and_bounds_keep_their_original_stream_names() {
        assert_eq!(type_name::<crate::Player>(), "thrum::player::Player");
        assert_eq!(type_name::<crate::Rect>(), "thrum::space::Rect");
        assert_eq!(type_name::<crate::Layers>(), "thrum::space::query::Layers");
    }

    #[test]
    fn level_materials_keep_their_nested_stream_names() {
        type Tile = (Option<crate::SolidLayer>, [crate::space::material::Feel; 2]);
        assert_eq!(
            type_name::<Tile>(),
            "(core::option::Option<thrum::solid_layer::SolidLayer>, [thrum::solid_layer::Feel; 2])"
        );
    }

    #[test]
    fn original_paths_apply_to_whole_names_including_nested_arguments() {
        let path = "thrum::ids::entity::Entity";
        let old = "thrum::entity::Entity";
        let nested = format!("fn(&::{path}, [Option<{path}>; 8]) -> <{path} as Thing>::Value");
        let expected = format!("fn(&::{old}, [Option<{old}>; 8]) -> <{old} as Thing>::Value");
        assert_eq!(presented(&nested), expected);
        assert_eq!(as_reached(nested), expected);
        assert_eq!(
            presented("thrum_game::ids::entity::Entity::read"),
            "thrum::entity::Entity::read"
        );
        let other = format!("({path}Ref, {path}_x, {path}2, my{path}, local::{path})");
        assert!(matches!(presented(&other), std::borrow::Cow::Borrowed(text) if text == other));
    }
}
