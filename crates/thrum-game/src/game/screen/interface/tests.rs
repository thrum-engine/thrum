//! What the host's UI tests can observe about layout and interaction.
//! The router, layout cache and their keys stay private to the display.
use super::{Canvas, Display, Group, Held, Interface, State, Type, art::Art, layout, nodes};
use crate::{
    SpriteAsset, Theme,
    frame::{touch::TouchOverlay, ui::Place},
};
use thrum_ui::{Atlas, Box2, FaceError, Plate, Spoken};

pub(in crate::game) fn font(theme: &Theme) -> Result<Atlas, (&'static str, FaceError)> {
    Type::new(theme).map(|font| font.atlas)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::game) enum Part {
    Panel(usize, usize),
    Control(u64, u8),
    Element,
    Other,
}

pub(in crate::game) struct Item {
    pub(in crate::game) key: Part,
    pub(in crate::game) rect: [f64; 4],
    pub(in crate::game) plate: Option<Plate>,
    pub(in crate::game) button: bool,
    pub(in crate::game) clipped: bool,
    pub(in crate::game) seen: [f64; 4],
}

impl From<&layout::Item> for Item {
    fn from(item: &layout::Item) -> Self {
        let key = match item.key {
            nodes::Identity::Panel(group, slot) => Part::Panel(group, slot),
            nodes::Identity::Control(control, part) => Part::Control(control, part),
            nodes::Identity::Element(..) => Part::Element,
            _ => Part::Other,
        };
        let plate = match &item.draw {
            layout::Draw::Plate(plate, _) => Some(*plate),
            _ => None,
        };
        Self {
            key,
            rect: item.rect,
            plate,
            button: matches!(item.draw, layout::Draw::Button { .. }),
            clipped: item.shown.clip.is_some(),
            seen: item.seen(),
        }
    }
}

#[derive(Debug)]
pub(in crate::game) struct Line {
    pub(in crate::game) text: String,
    pub(in crate::game) place: Place,
    pub(in crate::game) pixels: u32,
    pub(in crate::game) rect: [f64; 4],
    pub(in crate::game) scrolls: bool,
    pub(in crate::game) cut: bool,
}

pub(in crate::game) struct Band {
    pub(in crate::game) place: Place,
    pub(in crate::game) view: [f64; 4],
    pub(in crate::game) at: f64,
    pub(in crate::game) most: f64,
}

pub(in crate::game) struct Placed {
    pub(in crate::game) items: Vec<Item>,
    pub(in crate::game) over: Vec<Item>,
    pub(in crate::game) lines: Vec<Line>,
    pub(in crate::game) cut: Vec<String>,
    pub(in crate::game) bands: Vec<Band>,
}

impl From<&layout::Placed> for Placed {
    fn from(placed: &layout::Placed) -> Self {
        Self {
            items: placed.items.iter().map(Item::from).collect(),
            over: placed.over.iter().map(Item::from).collect(),
            lines: placed
                .lines
                .iter()
                .map(|line| Line {
                    text: line.text.clone(),
                    place: line.place,
                    pixels: line.pixels,
                    rect: line.rect,
                    scrolls: line.scrolls,
                    cut: placed.cut.contains(line),
                })
                .collect(),
            cut: placed.cut.iter().map(|line| line.text.clone()).collect(),
            bands: placed
                .bands
                .iter()
                .map(|band| Band {
                    place: band.key.0,
                    view: band.view,
                    at: band.at,
                    most: band.most,
                })
                .collect(),
        }
    }
}

/// Keep the same font and shaping cache over a series of layout samples.
pub(in crate::game) struct Page<'a> {
    theme: &'a Theme,
    kind: Type,
}

impl<'a> Page<'a> {
    pub(in crate::game) fn new(theme: &'a Theme) -> Self {
        Self {
            theme,
            kind: Type::new(theme).expect("the SDK's font"),
        }
    }

    pub(in crate::game) fn layout(
        &mut self,
        groups: &[Group],
        (extent, density): ([u32; 2], f64),
        touch: Option<&TouchOverlay>,
    ) -> Placed {
        let canvas = Canvas::new(extent, [0.0; 4], density, self.theme.scale);
        let held = [Held::of(State::Idle); 64];
        self.place(canvas, groups, touch, &held)
    }

    pub(in crate::game) fn cut(
        &mut self,
        extent: [u32; 2],
        insets: [f64; 4],
        scale: f32,
        groups: &[Group],
    ) -> Vec<String> {
        self.place(Canvas::new(extent, insets, 1.0, scale), groups, None, &[])
            .cut
    }

    fn place(
        &mut self,
        canvas: Canvas,
        groups: &[Group],
        touch: Option<&TouchOverlay>,
        held: &[Held],
    ) -> Placed {
        let scene = layout::Scene {
            canvas,
            theme: self.theme,
            groups: &groups.iter().collect::<Vec<_>>(),
            touch,
            art: &Art::default(),
            held,
            scrolled: &std::collections::HashMap::new(),
        };
        Placed::from(&layout::page::place(&mut self.kind, &scene))
    }
}

impl Display {
    pub(in crate::game) fn geometry(&self) -> Placed {
        Placed::from(&self.placed)
    }

    pub(in crate::game) fn test_art(&mut self, images: &[(SpriteAsset, [f32; 2])]) {
        self.art = Art::of(images);
        self.canvas = None;
    }

    pub(in crate::game) fn slider(&self, at: usize) -> [f64; 4] {
        self.placed
            .grips
            .iter()
            .filter_map(|grip| match grip.part {
                layout::Part::Track(track) => Some(track),
                _ => None,
            })
            .nth(at)
            .expect("a slider's track")
    }

    pub(in crate::game) fn node_bounds(&self, id: u32) -> Box2 {
        self.router.bounds(id).expect("its box")
    }

    pub(in crate::game) fn hit_box(&self, id: u64) -> Box2 {
        self.node_bounds(self.identities[&nodes::Identity::Control(id, 0)])
    }

    pub(in crate::game) const fn work(&self) -> [u64; 2] {
        [self.layouts, self.lists]
    }

    pub(in crate::game) fn reports(&self) -> impl Iterator<Item = &str> {
        self.said.iter().map(|(_, words)| words.as_str())
    }

    pub(in crate::game) fn prepare_reload(&mut self) {
        self.submitted_keys.insert(4, 25);
        self.open = true;
        self.activation = Some(4);
    }

    pub(in crate::game) const fn is_open(&self) -> bool {
        self.open
    }

    pub(in crate::game) fn after_reload(
        &self,
    ) -> (bool, Option<u32>, usize, Option<thrum_ui::Viewport>) {
        (
            self.open,
            self.activation,
            self.submitted_keys.len(),
            self.last_viewport,
        )
    }

    pub(in crate::game) const fn label_layouts(&self) -> u64 {
        self.labels.laid
    }

    pub(in crate::game) fn first_label(&self) -> [f64; 2] {
        self.labels.stands().next().expect("a name").0
    }

    pub(in crate::game) fn label_clarity(&self, group: usize) -> f32 {
        let (_, index) = self.order[group];
        self.labels.clear_of(index).expect("in the picture")
    }

    pub(in crate::game) fn row_count(&self) -> usize {
        self.painted.as_ref().expect("a list").rows.len()
    }

    pub(in crate::game) fn spoken(&self, interface: &Interface) -> Spoken {
        self.sight().spoken(interface, true)
    }
}
