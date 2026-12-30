use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use thrum_app::{GameError, OutputMetrics};
use thrum_ui::{
    Box2, Button, ButtonState, InputLayout, InterfaceConfig, InterfaceSheets, NodeId, PaintList,
    Router, Scope, Viewport,
};

use crate::{
    Theme,
    frame::{
        touch::TouchOverlay,
        ui::{Element, Group, Interface, Place, toward},
    },
    game::assets::Assets,
};

mod art;
mod nodes;
use nodes::{FINGER, Identity, MODAL, ROWS, UiKey, node};
#[cfg(feature = "dev")]
pub(in crate::game) mod ink;
mod labels;
mod layout;
mod paint;
#[cfg(feature = "dev")]
mod pick;
#[cfg(feature = "dev")]
pub(in crate::game) use pick::Painted;
mod reach;
pub(in crate::game) mod reader;
pub(in crate::game) mod route;
#[cfg(feature = "dev")]
pub(in crate::game) mod trace;
mod typing;

use layout::{Canvas, Draw, Held, Placed, State, Type};

/// Only the catalog and its current sheet source cross into a display.
/// A reload can change them without lending the renderer or the world.
#[derive(Clone, Copy)]
pub(in crate::game) struct Sheets<'a> {
    pub(in crate::game) catalog: &'a Assets,
    pub(in crate::game) lease:
        Option<&'a std::sync::Arc<dyn thrum_render::sprite::SpriteSheetSource>>,
}

pub(in crate::game) struct Display {
    #[cfg(feature = "dev")]
    routes: Option<Vec<serde_json::Value>>,
    theme: Theme,
    /// How much larger than its theme the player wants the interface.
    enlarged: f32,
    /// Whether the system's own keyboard is up for a finger.
    writing: bool,
    kind: Type,
    output: Option<OutputMetrics>,
    art: art::Art,
    /// What was described last, but for the labels over things.
    description: Vec<Group>,
    labels: labels::Labels,
    /// Whether each group described last is a label over a thing, and which of its kind it is.
    order: Vec<(bool, usize)>,
    painted: Option<PaintList>,
    /// Whose the rows of the last list are, in their order.
    #[cfg(feature = "dev")]
    runs: Vec<paint::Run>,
    /// How many times it was laid out and drawn anew, over the run.
    layouts: u64,
    lists: u64,
    touch_overlay: Option<TouchOverlay>,
    placed: Placed,
    /// How each control was held when it was last drawn, in the order described.
    held: Vec<Held>,
    /// How far each control's look has come, by its number.
    looks: HashMap<u64, Held>,
    canvas: Option<Canvas>,
    last_viewport: Option<Viewport>,
    identities: HashMap<Identity, NodeId>,
    draft: Option<Draft>,
    router: Router<UiKey>,
    submitted_keys: HashMap<NodeId, u64>,
    scale: u32,
    open: bool,
    activation: Option<NodeId>,
    /// The control that the game knows to have the focus. Where it names another, a menu moved it.
    focus: Option<u64>,
    reaching: reach::Reaching,
    told: reader::Told,
    /// When it began to wait for its pictures.
    since: Option<Duration>,
    /// The start of each text already said to be cut and where it stood, so each is said once.
    said: HashSet<(Identity, String)>,
    error: Option<String>,
}

struct Draft {
    layout: Option<InputLayout>,
    keys: HashMap<NodeId, u64>,
    has_modal: bool,
    scale: u32,
}

impl Display {
    fn gestures(&mut self) -> reach::Gestures<'_> {
        reach::Gestures {
            placed: &self.placed,
            router: &self.router,
            submitted_keys: &self.submitted_keys,
            scale: self.scale,
            open: self.open,
            reaching: &mut self.reaching,
        }
    }

    fn focused(&self) -> Option<u64> {
        reach::focused(&self.router, &self.submitted_keys)
    }

    #[cfg(target_arch = "wasm32")]
    pub(in crate::game) fn takes_scroll(&self, at: [f64; 2]) -> bool {
        self.open || self.placed.band_at(self.open, at).is_some()
    }

    #[cfg(feature = "dev")]
    pub(in crate::game) fn painted(&self, draft: &[Group]) -> Vec<(usize, Painted)> {
        Painted::rows(&self.runs, &self.order, draft)
    }

    #[cfg(feature = "dev")]
    pub(in crate::game) fn control_bounds(&self, id: u64) -> Option<[f64; 4]> {
        self.sight().place_of_control(id)
    }

    #[cfg(feature = "dev")]
    pub(in crate::game) fn element_bounds(&self, group: usize, element: usize) -> Option<[f64; 4]> {
        self.sight().place_of_element(group, element)
    }

    #[cfg(feature = "dev")]
    pub(in crate::game) fn focused_control(&self) -> Option<u64> {
        self.submitted_keys.get(&self.router.focus()?).copied()
    }

    #[cfg(feature = "dev")]
    pub(in crate::game) fn last_extent(&self) -> Option<[u32; 2]> {
        self.last_viewport.map(|viewport| viewport.extent)
    }

    fn sight(&self) -> reader::Sight<'_> {
        reader::Sight {
            router: &self.router,
            submitted_keys: &self.submitted_keys,
            order: &self.order,
            labels: &self.labels,
            placed: &self.placed,
        }
    }

    /// The same display, which speaks to the shell through this reader.
    pub(in crate::game) fn read_by(mut self, reader: &reader::Reader) -> Self {
        self.told.read_by(reader);
        self
    }

    /// Tell the shell what the submitted picture says when a listener needs it.
    pub(in crate::game) fn tell(&mut self, interface: &Interface, now: Duration) {
        if let Some(whole) = self.told.request(interface, now) {
            let spoken = self.sight().spoken(interface, whole);
            self.told.announce(spoken, now, whole);
        }
    }

    pub(in crate::game) fn new(theme: &Theme) -> Result<Self, GameError> {
        Ok(Self {
            #[cfg(feature = "dev")]
            routes: None,
            theme: *theme,
            enlarged: 1.0,
            writing: false,
            since: None,
            kind: typeface(theme)?,
            output: None,
            art: art::Art::default(),
            description: Vec::new(),
            labels: labels::Labels::default(),
            order: Vec::new(),
            painted: None,
            #[cfg(feature = "dev")]
            runs: Vec::new(),
            layouts: 0,
            lists: 0,
            touch_overlay: None,
            placed: Placed::default(),
            held: Vec::new(),
            looks: HashMap::new(),
            canvas: None,
            last_viewport: None,
            draft: None,
            router: Router::default(),
            identities: HashMap::new(),
            submitted_keys: HashMap::new(),
            scale: 1,
            open: false,
            activation: None,
            focus: None,
            reaching: reach::Reaching::default(),
            told: reader::Told::default(),
            said: HashSet::new(),
            error: None,
        })
    }

    #[cfg(all(feature = "dev", any(target_os = "macos", test)))]
    pub(in crate::game) fn for_reload(
        theme: Option<&Theme>,
        output: Option<OutputMetrics>,
    ) -> Result<Option<Self>, GameError> {
        let Some(theme) = theme else {
            return Ok(None);
        };
        // Start with a fresh layout and router. Only the window metrics survive.
        let mut display = Self::new(theme)?;
        display.output = output;
        Ok(Some(display))
    }

    /// A new world must submit its own layout before it can receive input, and may have a new
    /// theme. The window and the glyph page are still the same.
    #[cfg(all(
        feature = "dev",
        any(target_os = "macos", target_arch = "wasm32", test)
    ))]
    pub(in crate::game) fn clear_for_reload(&mut self, theme: &Theme) {
        self.routes = None;
        if self.theme != *theme {
            let epoch = self.kind.atlas.sheet().epoch;
            match Type::new(theme) {
                Ok(mut kind) => {
                    kind.atlas.restart_after(epoch);
                    self.kind = kind;
                }
                Err((name, error)) => crate::notice::say(&format!("{name}: {error}")),
            }
            self.theme = *theme;
        }
        self.painted = None;
        self.labels.clear();
        self.looks.clear();
        self.description.clear();
        self.touch_overlay = None;
        self.placed = Placed::default();
        self.held.clear();
        self.canvas = None;
        self.last_viewport = None;
        self.draft = None;
        self.router = Router::default();
        self.identities.clear();
        self.submitted_keys.clear();
        self.scale = 1;
        self.open = false;
        self.activation = None;
        self.reaching = reach::Reaching::default();
        self.said.clear();
        self.error = None;
    }

    /// What its stage draws from: the page of letters, and the game's own sheets.
    pub(in crate::game) fn config(assets: Sheets<'_>) -> InterfaceConfig {
        InterfaceConfig {
            sheets: Vec::new(),
            cooked: assets.lease.cloned().map(|source| InterfaceSheets {
                names: assets
                    .catalog
                    .sheets
                    .iter()
                    .take(art::SHEETS)
                    .cloned()
                    .collect(),
                source,
            }),
            row_capacity: ROWS,
            glyphs: true,
        }
    }

    pub(in crate::game) fn output(&mut self, output: OutputMetrics) {
        self.output = Some(output);
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "interface viewport points fit f32"
    )]
    pub(in crate::game) fn touch_metrics(&self, extent: [u32; 2]) -> ([f32; 2], [f32; 4]) {
        let (scale, insets) = self.scale_and_insets();
        let viewport = [
            extent[0] as f32 / scale as f32,
            extent[1] as f32 / scale as f32,
        ];
        (viewport, insets.map(|v| v as f32))
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "record the same point-space insets as the touch sampler"
    )]
    pub(in crate::game) fn recorded_layout(&self) -> Option<crate::game::observation::Layout> {
        let (scale, insets) = self.scale_and_insets();
        (scale != 1 || insets.iter().any(|&v| v != 0.0)).then(|| crate::game::observation::Layout {
            scale,
            insets: insets.map(|n| n as f32),
        })
    }

    /// What the system's own keyboard leaves of the picture, while a finger writes in a field. A
    /// shell knows only later how high it stands, and it is a little less than this on every phone.
    fn over_keyboard(&self, [wide, high]: [u32; 2], insets: [f64; 4]) -> [f64; 4] {
        let share = if high > wide { 0.44 } else { 0.56 };
        let [left, top, right, bottom] = insets;
        let keyboard = if self.writing {
            f64::from(high) * share
        } else {
            0.0
        };
        [left, top, right, bottom.max(keyboard)]
    }

    /// The display's density as touch controls and recordings know it, and the insets in its points.
    fn scale_and_insets(&self) -> (u32, [f64; 4]) {
        self.output.map_or((1, [0.0; 4]), |output| {
            let scale = whole_density(output.density);
            (
                scale,
                output
                    .insets
                    .map(|value| value * output.density / f64::from(scale)),
            )
        })
    }

    /// Draw the interface at the size its player asks for from now on.
    fn enlarge(&mut self, scale: f32, writing: bool) {
        self.enlarged = scale;
        self.writing = writing;
    }

    /// Take in the game's pictures as their sheets arrive.
    pub(in crate::game) fn renew(&mut self, assets: Sheets<'_>) {
        if self
            .art
            .renew(assets.lease.map(std::sync::Arc::as_ref), assets.catalog)
        {
            self.canvas = None;
            self.labels.clear();
        }
    }

    /// Whether an interface with pictures waits for them. A game begins before its art is here, and a
    /// page would be laid out for pictures of no known shape and jump when they come. Art that takes
    /// longer than a second is not waited for.
    pub(in crate::game) fn awaits_art(
        &mut self,
        assets: Sheets<'_>,
        groups: &[Group],
        now: Duration,
    ) -> bool {
        const PATIENCE: Duration = Duration::from_secs(1);
        if self.art.here() || assets.lease.is_none() || assets.catalog.sheets.is_empty() {
            return false;
        }
        let skins = self.theme.skins;
        let framed = skins.panel.or(skins.button).or(skins.slot).is_some();
        let mut elements = groups.iter().flat_map(|group| &group.elements);
        (framed || elements.any(Element::pictured))
            && now.saturating_sub(*self.since.get_or_insert(now)) < PATIENCE
    }

    /// How each control is held: those of the labels over things after those of the rest.
    fn hold(
        &mut self,
        description: &[Group],
        passed: Duration,
        mut highlight: impl FnMut(NodeId),
    ) -> (HashMap<NodeId, u64>, [Vec<Held>; 2]) {
        let mut keys = HashMap::new();
        let mut held = [Vec::new(), Vec::new()];
        let looks = std::mem::take(&mut self.looks);
        for group in description {
            for element in &group.elements {
                let Element::Control(control) = element else {
                    continue;
                };
                let node = node(&mut self.identities, Identity::Control(control.id, 0));
                keys.insert(node, control.id);
                let state = match self.router.button_state(node) {
                    ButtonState::Pressed => State::Pressed,
                    ButtonState::Focused => {
                        highlight(node);
                        State::Focused
                    }
                    _ => State::Idle,
                };
                let mut look = Held::of(state);
                // What a player does shows at once, and fades when it is over.
                if let Some(before) = looks.get(&control.id).filter(|_| !passed.is_zero()) {
                    let after = |now: f32, before: f32| {
                        let eased = toward(before, now, passed.as_secs_f32() * 1.6);
                        if now >= before || eased < 0.02 {
                            now
                        } else {
                            eased
                        }
                    };
                    look.lit = after(look.lit, before.lit);
                    look.sunk = after(look.sunk, before.sunk);
                }
                self.looks.insert(control.id, look);
                held[usize::from(group.place == Place::Over)].push(look);
            }
        }
        (keys, held)
    }

    pub(in crate::game) fn paint(
        &mut self,
        extent: [u32; 2],
        description: &[Group],
        touch: Option<&TouchOverlay>,
        highlight: impl FnMut(NodeId),
    ) -> PaintList {
        let (scale, insets) = self.scale_and_insets();
        let density = f64::from(scale);
        let canvas = Canvas::new(
            extent,
            self.over_keyboard(extent, insets.map(|inset| inset * density)),
            density,
            self.theme.scale * self.enlarged,
        );
        let (moved, passed) = self.reaching.ease();
        let moved = moved | std::mem::take(&mut self.reaching.dragged);
        let (keys, [held, labels_held]) = self.hold(description, passed, highlight);
        let (mut over, mut groups) = (Vec::new(), Vec::new());
        self.order.clear();
        for group in description {
            let label = group.place == Place::Over;
            let kind = if label { &mut over } else { &mut groups };
            self.order.push((label, kind.len()));
            kind.push(group);
        }
        let mut same = self.painted.is_some()
            && !moved
            && !self.reaching.follow
            && self.canvas == Some(canvas)
            && self.held == held
            && self.touch_overlay.as_ref() == touch
            && self.description.iter().eq(groups.iter().copied());
        let mut anew = !same;
        for _ in 0..2 {
            let epoch = self.kind.atlas.sheet().epoch;
            if !same {
                self.lay_out(canvas, &groups, (&held, touch), &keys);
                self.say_cut(extent);
                self.held.clone_from(&held);
                self.canvas = Some(canvas);
                if !self.description.iter().eq(groups.iter().copied()) {
                    self.description = groups.iter().map(|group| (*group).clone()).collect();
                }
                self.touch_overlay = touch.cloned();
            }
            // A page that was begun again has none of the letters that were laid out before.
            if self.kind.atlas.sheet().epoch != epoch {
                self.labels.clear();
            }
            let scene = layout::Scene {
                canvas,
                theme: &self.theme,
                groups: &over,
                touch: None,
                art: &self.art,
                held: &labels_held,
                scrolled: &self.reaching.scrolled,
            };
            anew |= self.labels.place(&mut self.kind, &scene);
            if !self.kind.atlas.full() {
                break;
            }
            self.kind.atlas.restart();
            self.labels.clear();
            (same, anew) = (false, true);
        }
        self.last_viewport = Some(Viewport {
            extent,
            insets,
            scale,
        });
        let modal = !self.placed.over.is_empty();
        let paint = if anew {
            self.drawn(extent)
        } else {
            self.painted.clone().expect("a painted interface")
        };
        self.painted = Some(paint.clone());
        let layout = (anew
            || scale != self.scale
            || self.open != modal
            || self.submitted_keys != keys
            || self.draft.is_some())
        .then(|| {
            let mut layout = self.input_layout();
            layout.set_finger(FINGER * density);
            layout
        });
        self.draft = Some(Draft {
            layout,
            keys,
            has_modal: modal,
            scale,
        });
        paint
    }

    fn lay_out(
        &mut self,
        canvas: Canvas,
        groups: &[&Group],
        (held, touch): (&[Held], Option<&TouchOverlay>),
        keys: &HashMap<NodeId, u64>,
    ) {
        let mut place = |scrolled: &HashMap<_, f64>| {
            let scene = layout::Scene {
                canvas,
                theme: &self.theme,
                groups,
                touch,
                art: &self.art,
                held,
                scrolled,
            };
            layout::page::place(&mut self.kind, &scene)
        };
        let mut placed = place(&self.reaching.scrolled);
        let focus = self.router.focus();
        let focus = focus.and_then(|node| keys.get(&node).copied());
        if self.reaching.laid_out(&placed.bands, focus) {
            placed = place(&self.reaching.scrolled);
        }
        self.placed = placed;
        self.layouts += 1;
    }

    /// Everything that was placed, as rows: what is over the world, the interface over play, and
    /// what stands over that.
    fn drawn(&mut self, extent: [u32; 2]) -> PaintList {
        let mut rows = paint::List::default();
        let items = || self.placed.items.iter().chain(&self.placed.over);
        let own: usize = items().map(|item| item.draw.rows()).sum();
        let most = (ROWS as usize).saturating_sub(own);
        self.labels.draw(&mut rows, &self.art, most);
        for item in items() {
            rows.draw(item, &self.art);
        }
        self.lists += 1;
        #[cfg(feature = "dev")]
        {
            self.runs = std::mem::take(&mut rows.runs);
        }
        rows.finish(extent, self.kind.atlas.sheet())
    }

    /// Where each control is, for the router: the ones on labels under the rest.
    fn input_layout(&mut self) -> InputLayout {
        let mut layout = InputLayout::default();
        let ways: HashMap<u64, _> = self.placed.ways.iter().copied().collect();
        let labels = self.labels.pressed().map(|(item, at)| (item, at, None));
        let items = self.placed.items.iter();
        let items = items.map(|item| (item, [0.0; 2], None));
        let over = self.placed.over.iter();
        let over = over.map(|item| (item, [0.0; 2], Some(MODAL)));
        let mut names: Vec<_> = Vec::new();
        for (item, by, scope) in labels.chain(items).chain(over) {
            let (Identity::Control(id, 0), Draw::Button { enabled, within }) =
                (item.key, &item.draw)
            else {
                continue;
            };
            let [x, y, width, height] = item.seen();
            let bounds = Box2 {
                origin: [x + by[0], y + by[1]],
                size: [width, height],
            };
            let within = within.map(|[x, y, width, height]| Box2 {
                origin: [x, y],
                size: [width, height],
            });
            names.push((id, bounds, *enabled, within, scope));
        }
        for (id, bounds, enabled, within, scope) in names {
            let mut name = |id| node(&mut self.identities, Identity::Control(id, 0));
            let neighbours = ways.get(&id).copied().unwrap_or_default();
            let button = Button {
                enabled,
                within,
                neighbours: neighbours.map(|way| way.map(&mut name)),
                settled: true,
            };
            layout.add(name(id), bounds, button, scope);
        }
        layout
    }

    /// Tell the game's maker about text a player cannot read, once for each.
    fn say_cut(&mut self, [width, height]: [u32; 2]) {
        for line in &self.placed.cut {
            // A clock or a score that counts is still the same text.
            let letters = line.text.chars().filter(|ch| !ch.is_ascii_digit());
            if !self.said.insert((line.key, letters.take(48).collect())) {
                continue;
            }
            let mut start: String = line.text.chars().take(48).collect();
            if start.len() < line.text.len() {
                start.push('…');
            }
            let how = if line.scrolls {
                "so its list scrolls under a wheel or a finger, and a pad cannot reach it there. \
                 Put it in a modal or a page, which keys and pads scroll, or say less at once."
            } else {
                "however small it is set: part of it is cut or covered. Say less at once, or \
                 divide it between pages."
            };
            crate::notice::say(&format!(
                "Ui: a {width}x{height} picture has no room for {start:?}, {how}"
            ));
        }
    }

    /// The texts of an interface that a player could not read in a picture of this size and
    /// density.
    pub(in crate::game) fn cut_text(
        theme: &Theme,
        output: ([u32; 2], f64),
        description: &[Group],
        touch: Option<&TouchOverlay>,
    ) -> crate::Result<Vec<String>> {
        let cut = Self::laid(theme, output, description, touch)?.cut;
        Ok(cut.into_iter().map(|line| line.text).collect())
    }

    /// Where the keys go from each control of an interface in a picture of this size: left, right,
    /// up and down.
    pub(in crate::game) fn ways(
        theme: &Theme,
        output: ([u32; 2], f64),
        description: &[Group],
    ) -> crate::Result<Vec<(u64, [Option<u64>; 4])>> {
        Ok(Self::laid(theme, output, description, None)?.ways)
    }

    fn laid(
        theme: &Theme,
        (extent, density): ([u32; 2], f64),
        description: &[Group],
        touch: Option<&TouchOverlay>,
    ) -> crate::Result<Placed> {
        let mut kind = Type::new(theme)
            .map_err(|(name, error)| crate::Error::invalid(name, error.to_string()))?;
        let held =
            vec![Held::of(State::Idle); description.iter().map(|group| group.elements.len()).sum()];
        let groups = description.iter();
        let groups: Vec<_> = groups.filter(|group| group.place != Place::Over).collect();
        let scene = layout::Scene {
            canvas: Canvas::new(
                extent,
                [0.0; 4],
                f64::from(whole_density(density)),
                theme.scale,
            ),
            theme,
            groups: &groups,
            touch,
            art: &art::Art::default(),
            held: &held,
            scrolled: &HashMap::new(),
        };
        Ok(layout::page::place(&mut kind, &scene))
    }

    /// The picture that was painted is on the screen. What it has in sight says what of its game's
    /// interface can have the focus, and the keys here work the same control.
    pub(in crate::game) fn submitted(&mut self, interface: &mut Interface, now: Duration) {
        let Some(draft) = self.draft.take() else {
            return;
        };
        self.router.advance(now);
        if self.open && !draft.has_modal {
            self.router.close(MODAL);
        }
        if let Some(layout) = draft.layout {
            self.router.submitted(layout);
        }
        if !self.open && draft.has_modal {
            self.router.open(MODAL, Scope::default(), now);
            self.reaching.follow = true;
        }
        self.open = draft.has_modal;
        self.submitted_keys = draft.keys;
        if self.open {
            let inside: HashSet<u64> = self.placed.ways.iter().map(|(id, _)| *id).collect();
            interface.laid_out(|id| inside.contains(&id));
        }
        let focus = interface.focus;
        if focus != self.focus || self.open && focus != self.focused() {
            self.focus = focus;
            let node = focus.and_then(|id| self.identities.get(&Identity::Control(id, 0)));
            self.router.focus_on(node.copied());
            self.reaching.follow |= node.is_some();
        }
        self.scale = draft.scale;
    }

    pub(in crate::game) fn witness(&self) -> serde_json::Value {
        self.layout_witness(1.0)
    }

    #[cfg(feature = "dev")]
    pub(in crate::game) fn trace_witness(&self) -> serde_json::Value {
        self.layout_witness(f64::from(self.scale))
    }

    fn layout_witness(&self, unit: f64) -> serde_json::Value {
        let point = |v: f32| f64::from(v) * unit;
        // The router works in output pixels.
        let pixel = unit / f64::from(self.scale);
        let focused = self.router.focus();
        let mut keys: Vec<_> = self
            .submitted_keys
            .iter()
            .filter_map(|(&node, &key)| {
                let at = self.router.bounds(node)?;
                Some((node, key, at))
            })
            .collect();
        keys.sort_by(|a, b| {
            a.2.origin[1]
                .total_cmp(&b.2.origin[1])
                .then(a.2.origin[0].total_cmp(&b.2.origin[0]))
        });
        serde_json::json!({
            "scope": self.open.then_some(MODAL),
            "scale": self.scale,
            "error": self.error,
            "focused": focused,
            "activation": self.activation,
            "viewport": self.last_viewport.map(|vp| {
                let safe = vp.safe();
                serde_json::json!({
                    "extent": vp.extent,
                    "insets": vp.insets,
                    "scale": vp.scale,
                    "safe_origin": safe.origin,
                    "safe_size": safe.size,
                })
            }),
            "touch": self.touch_overlay.as_ref().map(|overlay| {
                serde_json::json!({
                    "stick": overlay.stick.map(|s| serde_json::json!({
                        "center": s.center.map(point),
                        "knob": s.knob.map(point),
                        "radius": point(s.radius),
                        "vector": s.vector,
                    })),
                    "buttons": overlay.buttons.iter().map(|b| serde_json::json!({
                        "label": b.label,
                        "center": b.center.map(point),
                        "radius": point(b.radius),
                        "pressed": b.pressed,
                    })).collect::<Vec<_>>(),
                })
            }),
            "layout": keys.iter().map(|(node, key, at)| {
                serde_json::json!({"node": node, "key": key.to_string(), "origin": at.origin.map(|v| v * pixel), "size": at.size.map(|v| v * pixel)})
            }).collect::<Vec<_>>(),
            "texts": self.text_witness(),
            "cut": self.placed.cut.iter().map(|line| &line.text).collect::<Vec<_>>(),
            "labels": self.labels.stands().map(|(at, size)| [at, size].concat()).collect::<Vec<_>>(),
            "layouts_built": self.layouts,
            "labels_built": self.labels.laid,
            "paint_lists": self.lists,
        })
    }

    /// Each text's box and size in output pixels, in paint order.
    fn text_witness(&self) -> Vec<serde_json::Value> {
        self.placed
            .lines
            .iter()
            .map(|line| {
                let [x, y, width, height] = line.rect;
                serde_json::json!({
                    "text": line.text,
                    "place": format!("{:?}", line.place),
                    "pixels": line.pixels,
                    "origin": [x, y],
                    "size": [width, height],
                })
            })
            .collect()
    }
}

/// A display's density as the interface is laid out at it.
pub(in crate::game) fn whole_density(density: f64) -> u32 {
    if density < 1.5 {
        1
    } else if density < 2.5 {
        2
    } else {
        3
    }
}

fn typeface(theme: &Theme) -> Result<Type, GameError> {
    Type::new(theme).map_err(|(name, error)| GameError::Rejected(format!("{name}: {error}")))
}

#[cfg(feature = "dev")]
pub(in crate::game) fn choice_key(control: &crate::frame::ui::Control) -> Option<String> {
    let name = control.choice_key.as_ref()?;
    Some(serde_json::from_str::<String>(name).unwrap_or_else(|_| name.clone()))
}

#[cfg(all(test, feature = "dev"))]
pub(in crate::game) mod tests;
