//! The names of types and functions, as a game writes them.
//!
//! The compiler spells an item out with the crate that defines it, and the engine's is
//! `thrum_game`. A game reaches it as `thrum`. These names are more than text for a person: a
//! save, a recording and the digest of a world hold them. So the engine's own items are always
//! `thrum`'s, whichever crate they are in.

use std::borrow::Cow;

mod sdk;
mod upstream;

use sdk::MOVED;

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

/// A type's own name, without the modules it is in.
pub(crate) fn short(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

pub(crate) fn engine(name: &str) -> bool {
    name.starts_with(OWN) || name.starts_with(REACHED)
}

/// A borrowed frame acquired a lifetime. The module declaration became an alias for
/// one particular function type. Replace each whole argument, including any nested
/// compiler crate name, before visiting the next argument of the enclosing type.
fn concrete(path: &str) -> Option<(&'static str, usize)> {
    for spelling in ["frame::clock::Frame<'_>", "frame::Frame<'_>"] {
        if path.starts_with(spelling) {
            return Some(("thrum::frame::Frame", spelling.len()));
        }
    }
    let rest = path.strip_prefix("game::rules_module::Declaration<fn() -> ")?;
    let game = rest
        .strip_prefix(OWN)
        .or_else(|| rest.strip_prefix(REACHED))?;
    let tail = game
        .strip_prefix("game::host::description::Game>")
        .or_else(|| game.strip_prefix("game::Game>"))?;
    Some((
        "thrum::game::rules_module::RulesModule",
        path.len() - tail.len(),
    ))
}

/// Match a qualified path up to a type argument or punctuation. For a method,
/// try the enclosing type as well. Leave its suffix in the original text.
fn moved(
    source: &str,
    rows: &[(&str, &'static str)],
    skip: usize,
) -> Option<(&'static str, usize)> {
    let end = source
        .find(|c| c != ':' && !ident(c))
        .unwrap_or(source.len());
    let mut path = source[..end].trim_end_matches(':');
    loop {
        if let Ok(index) = rows.binary_search_by(|&(current, _)| current[skip..].cmp(path)) {
            return Some((rows[index].1, path.len()));
        }
        path = path.rsplit_once(':')?.0.trim_end_matches(':');
    }
}

fn spelling(source: &str) -> Option<(&'static str, usize)> {
    let own = source.strip_prefix(OWN);
    let Some(path) = own.or_else(|| source.strip_prefix(REACHED)) else {
        return source
            .strip_prefix("thrum_")
            .and_then(|_| moved(source, upstream::MOVED, 0));
    };
    let prefix = source.len() - path.len();
    concrete(path)
        .or_else(|| moved(path, MOVED, REACHED.len()))
        .map(|(original, len)| (original, prefix + len))
        .or_else(|| own.map(|_| (REACHED, prefix)))
}

fn ident(letter: char) -> bool {
    letter == '_' || letter.is_alphanumeric()
}

/// Apply relocations at complete path boundaries. A move of Entity does
/// not change EntityRef or an unrelated crate's path ending in thrum.
fn presented_parts(text: &str, mut emit: impl FnMut(&str, &str)) -> &str {
    let mut from = 0;
    for (start, _) in text.match_indices("thrum") {
        if start < from {
            continue;
        }
        let before = &text[..start];
        let before = before.strip_suffix("::").unwrap_or(before);
        let source = &text[start..];
        // Early saves replaced the compiler crate prefix even inside a local name.
        // Only apply a declaration move at the start of a qualified path.
        let replacement = if before.chars().next_back().is_some_and(ident) {
            source.starts_with(OWN).then_some((REACHED, OWN.len()))
        } else {
            spelling(source)
        };
        if let Some((name, len)) = replacement {
            emit(&text[from..start], name);
            from = start + len;
        }
    }
    &text[from..]
}

pub(crate) fn presented(text: &str) -> Cow<'_, str> {
    let mut shown = String::new();
    let tail = presented_parts(text, |prefix, name| {
        if shown.is_empty() {
            shown.reserve(text.len());
        }
        shown.push_str(prefix);
        shown.push_str(name);
    });
    if shown.is_empty() {
        return Cow::Borrowed(text);
    }
    shown.push_str(tail);
    Cow::Owned(shown)
}

/// Compare an action's compiler spelling with a saved key without making a temporary string.
#[cfg(any(test, all(target_arch = "wasm32", thrum_ui)))]
pub(crate) fn presented_as(text: &str, saved: &str) -> bool {
    let mut left = Some(saved);
    let tail = presented_parts(text, |prefix, name| {
        left = left.and_then(|s| s.strip_prefix(prefix)?.strip_prefix(name));
    });
    left == Some(tail)
}

/// Recordings made during a move may already use an intermediate spelling,
/// including a nested ModelAsset. Normalize such names at the same boundaries.
pub(crate) fn recorded_as(registered: &str, recorded: &str) -> bool {
    let name = presented(registered);
    name == recorded
        || (recorded.contains("thrum") && !recorded.contains(OWN) && name == presented(recorded))
}

/// Text that may name the engine's own items, with the names a game gives them.
pub(crate) fn as_reached(text: String) -> String {
    match presented(&text) {
        Cow::Borrowed(_) => text,
        Cow::Owned(shown) => shown,
    }
}

/// Engine derives pin the original module for old schemas. An exact stream
/// name must agree with it, including as an argument to a generic game item.
pub(crate) const fn keeps_origin(registered: &str, origin: &str) -> bool {
    const fn equal(a: &[u8], b: &[u8]) -> bool {
        if a.len() != b.len() {
            return false;
        }
        let mut i = 0;
        while i < a.len() {
            if a[i] != b[i] {
                return false;
            }
            i += 1;
        }
        true
    }
    let (_, current) = reached(registered);
    let mut i = 0;
    while i < MOVED.len() {
        let (here, then) = MOVED[i];
        if equal(current, here.as_bytes().split_at(REACHED.len()).1) {
            return equal(origin.as_bytes(), then.as_bytes().split_at(REACHED.len()).1);
        }
        i += 1;
    }
    equal(current, origin.as_bytes())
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
    fn input_views_and_recorded_orders_keep_their_nested_names() {
        use crate::__derive::{Deal, DeviceInput, InputAdmission, InputCursor};
        use crate::input::orders::RestorePiece;
        #[cfg(feature = "multiplayer")]
        use crate::input::profile::Piece;
        type Sample = (
            DeviceInput<'static>,
            InputCursor<'static>,
            InputAdmission,
            crate::Device,
            crate::InputContext,
        );
        assert_eq!(
            type_name::<Sample>(),
            "(thrum::frame::input::DeviceInput<'_>, thrum::input::frame::Cursor<'_>, thrum::input::frame::Admission, thrum::frame::pad::Device, thrum::frame::input::InputContext)"
        );
        assert_eq!(
            type_name::<(Deal, RestorePiece)>(),
            "(thrum::input::offer::Deal, thrum::game::save::Piece)"
        );
        #[cfg(feature = "multiplayer")]
        assert_eq!(
            type_name::<(Deal, RestorePiece, Piece)>(),
            "(thrum::input::offer::Deal, thrum::game::save::Piece, thrum::game::save::profile::Piece)"
        );
    }

    #[cfg(feature = "multiplayer")]
    #[test]
    fn the_lobby_builder_and_callbacks_keep_their_declared_names() {
        assert_eq!(
            type_name::<crate::Lobby>(),
            "thrum::game::multiplayer::lobby::Lobby"
        );
        assert_eq!(
            type_name::<crate::StandardLobby>(),
            "thrum::game::multiplayer::lobby::StandardLobby"
        );
        assert_eq!(
            type_name::<dyn crate::HostPanel<(), ()>>(),
            "dyn thrum::game::multiplayer::lobby::setup::HostPanel<(), ()>"
        );
    }

    #[test]
    fn scenes_rules_and_nested_query_arguments_keep_their_declared_names() {
        type Builder = (crate::SceneCamera, crate::Tileset, crate::ConfiguredRules);
        type Roster = (crate::Scene, crate::PlayerLine<'static>);
        type Parameter = crate::Query<'static, Entity, crate::Disabled>;
        type Draw = (
            crate::__derive::Invocation<()>,
            crate::Random,
            crate::__derive::Duration,
        );
        assert_eq!(
            type_name::<Builder>(),
            "(thrum::scene::SceneCamera, thrum::level::tiles::Tileset, thrum::rule::ConfiguredRules)"
        );
        assert_eq!(
            type_name::<Roster>(),
            "(thrum::scene::Scene, thrum::scene::players::PlayerLine<'_>)"
        );
        assert_eq!(
            type_name::<Parameter>(),
            "thrum::rule::query::Query<'_, thrum::entity::Entity, thrum::rule::query::Disabled>"
        );
        assert_eq!(
            type_name::<Draw>(),
            "(thrum::rule::Invocation<()>, thrum::rule::params::Random, thrum::scene::Duration)"
        );
        #[cfg(not(thrum_flat))]
        assert_eq!(
            type_name::<crate::Noises3d>(),
            "thrum::walkers3d::senses::Noises3d"
        );
    }

    #[test]
    fn each_move_points_directly_to_its_original_name() {
        assert!(super::MOVED.windows(2).all(|p| p[0].0 < p[1].0));
        for &(current, original) in super::MOVED {
            assert!(current.starts_with(super::REACHED) && original.starts_with(super::REACHED));
            assert_eq!(
                presented(&format!("{current}:in use")),
                format!("{original}:in use")
            );
            assert_eq!(presented(current), original);
            assert_eq!(presented(original), original);
            let name = current.replacen(super::REACHED, super::OWN, 1);
            let nested = format!("local::{current}, (<{name}>, {current}::new, {current}Ref)");
            assert_eq!(
                presented(&nested),
                format!("local::{current}, (<{original}>, {original}::new, {current}Ref)")
            );
        }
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

    #[cfg(not(thrum_flat))]
    #[test]
    fn recorded_level_assets_keep_their_qualified_spelling_inside_aggregates() {
        type Village = (Option<crate::LevelAsset>, [crate::LevelAsset; 2]);
        assert_eq!(
            type_name::<Village>(),
            "(core::option::Option<thrum::level3d::file::LevelAsset>, [thrum::level3d::file::LevelAsset; 2])"
        );
    }

    #[test]
    fn generic_rule_names_keep_their_original_stream() {
        fn roll<T>(_: crate::Random) {
            let _ = std::marker::PhantomData::<T>;
        }
        fn label<T>(_: &T) -> String {
            type_name::<T>().into_owned()
        }
        let rule = label(&roll::<crate::Game>);
        assert!(rule.ends_with("::roll<thrum::game::Game>"), "{rule}");
        assert_eq!(
            type_name::<(crate::RulesModule, crate::Frame<'static>, crate::Split)>(),
            "(thrum::game::rules_module::RulesModule, thrum::frame::Frame, thrum::game::seating::Split)"
        );
        assert!(super::recorded_as(
            "turn::Move<thrum_game::definition::view::Split>",
            "turn::Move<thrum::frame::Split>"
        ));
        assert_eq!(
            presented("mythrum_game::definition::view::Split"),
            "mythrum::definition::view::Split"
        );
    }

    #[test]
    fn qualified_dependency_markers_are_exact_and_idempotent() {
        let routes = super::upstream::MOVED;
        assert!(routes.windows(2).all(|p| p[0].0 < p[1].0));
        for &(current, original) in routes {
            let rule = format!("map::roll<({current}, {current}::value, Option<{current}>)>");
            let old = format!("map::roll<({original}, {original}::value, Option<{original}>)>");
            assert_eq!(presented(&rule), old);
            assert!(super::presented_as(&rule, &old));
            assert_eq!(presented(&old), old);
            assert!(super::recorded_as(&rule, &old));
            let local = format!("({current}Ref, {current}_2, my{current}, world::{current})");
            assert!(matches!(presented(&local), std::borrow::Cow::Borrowed(_)));
        }
    }
}
