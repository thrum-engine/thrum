//! What stands on the screen, told to the shell in words: for the reader of a player who does not see
//! it, and so that the system's own keyboard comes up for a field. What either asks comes back here.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use thrum_ui::{Box2, Spoken, SpokenPart, SpokenRole};

use super::{
    labels::Labels,
    layout::{Item, Placed},
    nodes::{Identity, UiKey},
};
use crate::{
    Spot3d,
    frame::{
        spot::Spot,
        ui::{Control, Element, Group, Interface, Thing, Works, key_id},
    },
};
use std::time::Duration;
use thrum_ui::{NodeId, Router};

/// How often a reader is told of a screen on which only the words change, such as a clock's.
const OFTEN: Duration = Duration::from_millis(250);

/// The one place where a shell reads what its game says.
#[derive(Clone, Default)]
pub(in crate::game) struct Reader(Arc<Shared>);

#[derive(Default)]
struct Shared {
    /// Whether anybody listens, and not only the system's keyboard.
    wanted: AtomicBool,
    /// What the shell has not taken yet.
    latest: Mutex<Option<Spoken>>,
}

impl Reader {
    /// Whether a reader listens from here on.
    pub(in crate::game) fn want(&self, wanted: bool) {
        self.0.wanted.store(wanted, Ordering::Relaxed);
    }

    /// What the screen says now, once each time it says another thing.
    pub(in crate::game) fn take(&self) -> Option<Spoken> {
        self.0.latest.lock().expect("spoken screen").take()
    }
}

/// What the shell was last told.
#[derive(Default)]
pub(super) struct Told {
    reader: Reader,
    spoken: Spoken,
    at: Duration,
    whole: bool,
}

impl Told {
    pub(super) fn read_by(&mut self, reader: &Reader) {
        self.reader = reader.clone();
    }

    /// Avoid building spoken rows while no listener needs another report.
    pub(super) fn request(&self, interface: &Interface, now: Duration) -> Option<bool> {
        let whole = self.reader.0.wanted.load(Ordering::Relaxed);
        let writing = interface.writing();
        let same =
            writing == self.spoken.writing && (!whole || interface.focus == self.spoken.focus);
        let soon = now.saturating_sub(self.at) < OFTEN;
        // A field on its own is told of at once and only while it is written in.
        if same && (soon && whole == self.whole || !whole && writing.is_none()) {
            return None;
        }
        Some(whole)
    }

    pub(super) fn announce(&mut self, spoken: Spoken, now: Duration, whole: bool) {
        (self.at, self.whole) = (now, whole);
        if spoken != self.spoken {
            self.spoken.clone_from(&spoken);
            *self.reader.0.latest.lock().expect("spoken screen") = Some(spoken);
        }
    }
}

/// Borrow only the places and names in the submitted picture. A reader
/// cannot change the layout while describing it to the shell.
pub(super) struct Sight<'a> {
    pub(super) router: &'a Router<UiKey>,
    pub(super) submitted_keys: &'a HashMap<NodeId, u64>,
    pub(super) order: &'a [(bool, usize)],
    pub(super) labels: &'a Labels,
    pub(super) placed: &'a Placed,
}

impl Sight<'_> {
    pub(super) fn spoken(&self, interface: &Interface, whole: bool) -> Spoken {
        let writing = interface.writing();
        let modal = interface.modal();
        let mut parts = Vec::new();
        let mut same = HashMap::new();
        let groups = interface.submitted.iter().enumerate();
        let groups = groups.filter(|(_, group)| !modal || group.exclusive());
        for (number, group) in groups {
            if !whole {
                let field = group.elements.iter().find_map(|element| match element {
                    Element::Control(control) if Some(control.id) == writing.map(|(id, _)| id) => {
                        Some(control)
                    }
                    _ => None,
                });
                parts.extend(field.and_then(|field| self.control(field)));
                continue;
            }
            // What is said keeps its number as names over heads come and go.
            let over = group.over.and_then(|over| match over.thing {
                Thing::Entity(entity) | Thing::Spot(Spot3d(Spot::On(entity, _))) => Some(entity),
                _ => None,
            });
            let count = same.entry(over).or_insert(0_u64);
            *count += 1;
            self.speak_group(&mut parts, (number, key_id((over, *count))), group);
        }
        Spoken {
            parts,
            focus: interface.focus,
            writing,
            menu: interface.modal_title().filter(|_| whole).map(str::to_owned),
        }
    }

    fn speak_group(
        &self,
        parts: &mut Vec<SpokenPart>,
        (number, whose): (usize, u64),
        group: &Group,
    ) {
        // What stands on a tile is said with it, up to the close of its box.
        let mut tile: Option<(usize, usize)> = None;
        let mut deep = 0_usize;
        for (at, element) in group.elements.iter().enumerate() {
            match element {
                Element::Open(_) => deep += 1,
                Element::Close => {
                    tile = tile.filter(|(_, of)| *of < deep);
                    deep = deep.saturating_sub(1);
                }
                _ => {}
            }
            if let Element::Control(control) = element {
                parts.extend(self.control(control));
                let on = matches!(control.works, Works::Tile) && !parts.is_empty();
                tile = on.then(|| (parts.len() - 1, deep)).or(tile);
                continue;
            }
            if let Some((tile, _)) = tile {
                if let Some(words) = element.words() {
                    add(&mut parts[tile], words);
                }
                continue;
            }
            let mut words = element.words().unwrap_or_default().to_owned();
            let (role, value) = match element {
                Element::Text(_, rank, _) if rank.heading() => (SpokenRole::Heading, None),
                Element::Text(..) => (SpokenRole::Text, None),
                Element::Image(_) | Element::Mark(_) if !words.is_empty() => {
                    (SpokenRole::Picture, None)
                }
                Element::Bar(bar) => (SpokenRole::Meter(f64::from(bar.fraction)), None),
                Element::Prompt(prompt) => {
                    // What it does comes first, and then the key that does it.
                    let value = prompt
                        .caption
                        .clone()
                        .map(|does| std::mem::replace(&mut words, does));
                    (SpokenRole::Text, value)
                }
                _ => continue,
            };
            let Some(bounds) = self.place_of_element(number, at) else {
                continue;
            };
            parts.push(SpokenPart {
                id: key_id((whose, at, "part")),
                role,
                words,
                value,
                enabled: true,
                chosen: false,
                bounds,
            });
        }
    }

    fn control(&self, control: &Control) -> Option<SpokenPart> {
        let bounds = self.place_of_control(control.id)?;
        let role = match &control.works {
            Works::Toggle(on) => SpokenRole::Switch(*on),
            Works::Slider(track) => SpokenRole::Slider {
                low: f64::from(track.low),
                high: f64::from(track.high),
                now: f64::from(track.value),
            },
            Works::Field(_) => SpokenRole::Field,
            works if works.holds_value() => SpokenRole::Choice,
            _ => SpokenRole::Button,
        };
        let chosen = matches!(&control.works, Works::Slot(cell) if cell.selected);
        // One of a thing goes without saying, as it does without a number.
        let value = match &control.works {
            Works::Slot(cell) => cell
                .count
                .filter(|count| *count > 1 || *count == 0 && cell.picture.is_some())
                .map(|count| count.to_string()),
            works => works.shown(),
        };
        Some(SpokenPart {
            id: control.id,
            role,
            words: control.label.clone(),
            value: value.or_else(|| control.detail.clone()),
            enabled: control.enabled,
            chosen,
            bounds,
        })
    }

    /// Where a control stands, in output pixels: its left and top edge, width and height.
    pub(super) fn place_of_control(&self, id: u64) -> Option<[f64; 4]> {
        let (node, _) = self.submitted_keys.iter().find(|(_, key)| **key == id)?;
        let Box2 { origin, size } = self.router.bounds(*node)?;
        Some([origin[0], origin[1], size[0], size[1]])
    }

    /// Where an element stands, by its group and its place in it.
    pub(super) fn place_of_element(&self, group: usize, element: usize) -> Option<[f64; 4]> {
        let &(over, group) = self.order.get(group)?;
        let (items, by) = if over {
            self.labels.of(group)?
        } else {
            let items = if self.placed.over.is_empty() {
                &self.placed.items
            } else {
                &self.placed.over
            };
            (&items[..], [0.0; 2])
        };
        // A label is laid out by itself, whatever its number was then.
        let own = |item: &&Item| matches!(item.key, Identity::Element(of, at, _) if at == element && (over || of == group));
        let parts = items.iter().filter(own).map(|item| {
            let [x, y, wide, high] = item.seen();
            let low = [x + by[0], y + by[1]];
            [low, [low[0] + wide, low[1] + high]]
        });
        let [low, high] = parts.reduce(|[low, high], [from, to]| {
            [
                [low[0].min(from[0]), low[1].min(from[1])],
                [high[0].max(to[0]), high[1].max(to[1])],
            ]
        })?;
        Some([low[0], low[1], high[0] - low[0], high[1] - low[1]])
    }
}

fn add(part: &mut SpokenPart, words: &str) {
    if part.words.contains(words) {
        return;
    }
    let value = part.value.get_or_insert_default();
    if !value.is_empty() {
        value.push_str(", ");
    }
    value.push_str(words);
}
