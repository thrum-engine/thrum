//! What each row of the painted interface is, for whoever points at it.

use super::{nodes::Identity, paint::Run};
use crate::{
    frame::ui::{Element, Group, Kind, Rank},
    ids::location::Made,
};

/// One thing of the interface, as the game's code knows it.
pub(in crate::game) struct Painted {
    pub(in crate::game) what: &'static str,
    pub(in crate::game) text: Option<String>,
    pub(in crate::game) place: Option<String>,
    pub(in crate::game) made: Made,
}

impl Painted {
    /// How many rows each thing of the last paint list has, in its order, and what it is. `draft`
    /// is the description that the list was laid out from.
    pub(super) fn rows(
        runs: &[Run],
        order: &[(bool, usize)],
        draft: &[Group],
    ) -> Vec<(usize, Self)> {
        let runs = runs.iter().map(|&(rows, label, identity)| {
            // A label is laid out by itself, whatever its number was then.
            let group = |of: usize| {
                let one = (label.is_some(), label.unwrap_or(of));
                order.iter().position(|other| *other == one)
            };
            (rows, Painted::of(identity, group, draft))
        });
        runs.collect()
    }

    fn plain(what: &'static str) -> Self {
        Self {
            what,
            text: None,
            place: None,
            made: Made::default(),
        }
    }

    fn of(identity: Identity, group: impl Fn(usize) -> Option<usize>, draft: &[Group]) -> Self {
        let element = |group: usize, index: usize| {
            let group = draft.get(group)?;
            let element = group.elements.get(index)?;
            let (what, text) = match element {
                Element::Text(text, rank, _) => (
                    match rank {
                        Rank::Text => "text",
                        Rank::Title => "title",
                        Rank::Banner | Rank::Poster => "banner",
                    },
                    Some(text.text.clone()),
                ),
                Element::Bar(bar) => ("bar", Some(bar.words.clone())),
                Element::Image(_) => ("picture", element.words().map(str::to_owned)),
                Element::Mark(_) => ("mark on a map", element.words().map(str::to_owned)),
                Element::Open(nest) => (
                    match nest.kind {
                        Kind::Row => "row",
                        Kind::Column => "column",
                        Kind::Grid(_) => "grid",
                        Kind::List(_) => "list",
                        Kind::Tile => "tile",
                        Kind::Map(_) => "map",
                    },
                    None,
                ),
                Element::Close | Element::Space => return None,
                Element::Prompt(prompt) => ("prompt", prompt.caption.clone()),
                Element::Control(control) => ("control", Some(control.label.clone())),
            };
            Some(Self {
                what,
                text: text.filter(|text| !text.is_empty()),
                place: Some(format!("{:?}", group.place)),
                made: group.made.get(index).copied().unwrap_or_default(),
            })
        };
        let found = match identity {
            Identity::Element(of, index, _) => group(of).and_then(|of| element(of, index)),
            Identity::Control(id, _) => draft.iter().enumerate().find_map(|(at, group)| {
                let is = |element: &Element| matches!(element, Element::Control(of) if of.id == id);
                element(at, group.elements.iter().position(is)?)
            }),
            // A panel is known by the first thing on it.
            Identity::Panel(of, _) => group(of).and_then(|of| element(of, 0)).map(|first| Self {
                what: "panel",
                ..first
            }),
            Identity::TouchStick(_) => Some(Self::plain("touch stick")),
            Identity::TouchButton(..) => Some(Self::plain("touch button")),
            Identity::Thumb(..) => Some(Self::plain("scroll thumb")),
            Identity::Scrim => Some(Self::plain("scrim")),
        };
        found.unwrap_or_else(|| Self::plain("interface"))
    }
}
