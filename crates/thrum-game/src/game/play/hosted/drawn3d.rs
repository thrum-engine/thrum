//! What `Draw3d` drew, on its way to the graphics chip: each picture's particles, lines and decals
//! as records that [`thrum_render::drawn3d`] draws over the finished scene.
//!
//! Nothing here is named but by [`HOST_DRAWN3D`], which a frame function that takes `Draw3d` brings
//! with it. A game without one is built without this file and its shaders.
use glam::{Vec2, Vec3};
use std::{collections::HashMap, sync::Arc};
use thrum_asset::layout::SheetFrame;
use thrum_asset_gpu::{CookedAssets, ProductLease};
#[cfg(feature = "dev")]
pub(in crate::game::play) use thrum_render::drawn3d::DRAWN;
pub(in crate::game::play) use thrum_render::drawn3d::Source;
use thrum_render::drawn3d::{self, Drawing, Mark, Quad, Records, look};
use thrum_render::{
    contribution::SceneContribution,
    sprite::{SpriteSheetPublication, SpriteSheetSource},
};

use super::super::super::assets::{Assets, Frame};
use crate::frame::{
    ViewerScreen,
    camera3d::View,
    draw3d::{Drawings, Joint, ShownDecal, UsesDraw3d},
    light3d::LightLook3d,
    particle::{Look3d, ParticleArt, ScreenParticles, deep::Settled},
    sight::Shapes,
};

#[cfg(test)]
mod tests;

/// The joints of trails and the lines of a picture that have a place beside its particles.
const LINES: u32 = 3_072;
/// The most decals of a picture.
const DECALS: usize = crate::frame::draw3d::MOST_DECALS;

/// What the host needs to draw what `Draw3d` asks for.
#[derive(Clone, Copy)]
pub(crate) struct HostDrawn3d {
    make: fn(Option<ProductLease>, u32) -> Made,
}

pub(crate) const HOST_DRAWN3D: HostDrawn3d = HostDrawn3d { make: made };

fn made(lease: Option<ProductLease>, capacity: u32) -> Made {
    let (records, drawer) = drawn3d::pair(capacity, DECALS);
    (Box::new(Writer::new(records, lease, capacity)), drawer)
}

pub(super) type Made = (Box<dyn Write>, Box<dyn SceneContribution>);

/// Writes one picture's records.
pub(in crate::game::play) trait Write: wgpu::WasmNotSend {
    /// Take this picture's drawings.
    fn write(&self, screen: &ViewerScreen, catalog: &Assets);
    /// The part of the asked particles that new bursts and streams throw on this device.
    fn thrown(&self) -> f32;
}

impl HostDrawn3d {
    /// Build this view's pair only when a frame function requested one.
    pub(super) fn prepare(self, cooked: Option<&CookedAssets>, particles: u32) -> Made {
        (self.make)(
            cooked.map(CookedAssets::lease),
            particles.saturating_add(LINES),
        )
    }
}

/// One quad on its way to its place in the picture: how far ahead of the eye it is, the sheet it
/// reads and what it is a piece of.
type Ordered = (f32, Option<usize>, Source, Quad);

/// A frame as a record needs it.
#[derive(Clone, Copy)]
struct Art {
    /// The place of its sheet among those that are offered.
    sheet: usize,
    frame: SheetFrame,
}

struct Writer {
    records: Records,
    lease: Option<ProductLease>,
    capacity: usize,
    kept: std::cell::RefCell<Kept>,
}

/// What a writer keeps from picture to picture.
#[derive(Default)]
struct Kept {
    /// The frames of the sheets that were last offered, by the sheet's place in the catalog and the
    /// name that the cook gave them.
    frames: HashMap<(usize, String), Art>,
    offered: Option<Arc<SpriteSheetPublication>>,
    /// How tall the frames and clips are, for the picture's settling.
    shapes: Arc<Shapes>,
    order: Vec<Ordered>,
    /// Sprites with no frame, each told once.
    told: Vec<u128>,
}

impl Writer {
    fn new(records: Records, lease: Option<ProductLease>, capacity: u32) -> Self {
        Self {
            records,
            lease,
            capacity: capacity as usize,
            kept: std::cell::RefCell::default(),
        }
    }
}

impl Kept {
    /// Read the frames of new sheets. The catalog names them, and the publication has their places.
    fn renew(&mut self, lease: Option<&ProductLease>, catalog: &Assets) {
        let offered = lease.and_then(SpriteSheetSource::sheet_publication);
        let same = match (&offered, &self.offered) {
            (Some(new), Some(old)) => Arc::ptr_eq(new, old),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self.frames.clear();
        let pages = offered.iter().flat_map(|offered| &offered.sheets);
        for (index, page) in pages.enumerate() {
            let Some(sheet) = catalog.sheets.iter().position(|name| *name == page.name) else {
                continue;
            };
            for (name, frame) in page.product.frames() {
                let art = Art {
                    sheet: index,
                    frame: *frame,
                };
                self.frames.insert((sheet, name.to_owned()), art);
            }
        }
        self.offered = offered;
        self.shapes = Arc::new(self.shapes(catalog));
    }

    /// How tall the catalog's frames and clips are in the sheets that are here.
    fn shapes(&self, catalog: &Assets) -> Shapes {
        let tall = |frame: &Frame| {
            let art = self.frames.get(&(frame.sheet, frame.cooked_name.clone()))?;
            let whole = texels(art.frame.source_size).max(Vec2::ONE);
            Some(whole.y / whole.x)
        };
        let frames = catalog.frames.iter();
        let frames = frames.filter_map(|(id, frame)| Some((*id, tall(frame)?)));
        let clips = catalog.clips.iter().filter_map(|(id, clip)| {
            let tallest = clip.frames.iter().filter_map(tall).reduce(f32::max)?;
            Some((*id, tallest))
        });
        Shapes(frames.chain(clips).collect())
    }

    fn art(&self, catalog: &Assets, art: ParticleArt, age: f32) -> Option<Art> {
        let frame = match art {
            ParticleArt::SoftDot => return None,
            ParticleArt::Frame(id) => catalog.frames.get(&id)?,
            ParticleArt::Clip(id) => catalog.clips.get(&id)?.frame(age)?,
        };
        let name = (frame.sheet, frame.cooked_name.clone());
        self.frames.get(&name).copied()
    }
}

impl Write for Writer {
    fn thrown(&self) -> f32 {
        self.records.thrown()
    }

    fn write(&self, screen: &ViewerScreen, catalog: &Assets) {
        let kept = &mut *self.kept.borrow_mut();
        kept.renew(self.lease.as_ref(), catalog);
        screen.with_value::<UsesDraw3d, _>(|uses| {
            if let Some(uses) = uses {
                *uses.shapes.borrow_mut() = Arc::clone(&kept.shapes);
            }
        });
        let mut picture = self.records.start(kept.offered.as_ref());
        let looks = screen.looks.borrow();
        let (Some(view), Some(drawn)) = (screen.view3d, looks.drawn3d.as_deref()) else {
            return;
        };
        let lamps = &looks.lamps.lights[..];
        let mut order = std::mem::take(&mut kept.order);
        order.clear();
        if let Some(particles) = looks.particles.as_deref() {
            kept.particles(particles, lamps, view, catalog, &mut order);
        }
        lines(drawn, view, &mut order);
        // What is far is drawn first, and what is near over it.
        order.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        let spare = order.len().saturating_sub(self.capacity);
        for (_, sheet, source, quad) in order.drain(..).skip(spare) {
            picture.quad(sheet, source, quad);
        }
        kept.order = order;
        kept.marks(&drawn.shown_decals, catalog, &mut picture);
    }
}

impl Kept {
    fn particles(
        &self,
        particles: &ScreenParticles,
        lamps: &[LightLook3d],
        view: View,
        catalog: &Assets,
        into: &mut Vec<Ordered>,
    ) {
        // Every lamp is asked once for a burst as a whole, and only the strongest two for each of
        // its particles.
        let mut lit = vec![None; particles.groups.len()];
        for settled in &particles.settled3d {
            let group = settled.group as usize;
            let around = lit[group].get_or_insert_with(|| {
                CloudLight::new(lamps, particles.groups[group].middle.into())
            });
            let light = around.on(lamps, settled.drawn.at.into(), settled.drawn.size);
            let art = self.art(catalog, settled.art, settled.drawn.age);
            let mut quad = particle(settled, art, light, view);
            quad.look |= look::sky(particles.groups[group].sky.open);
            into.push((
                ahead(view, settled.drawn.at.into()),
                art.map(|art| art.sheet),
                Source::of(Source::Thrown, group),
                quad,
            ));
        }
    }

    fn marks(&mut self, decals: &[ShownDecal], catalog: &Assets, picture: &mut Drawing<'_>) {
        for decal in decals.iter().take(DECALS) {
            let sprite = decal.drawn.sprite;
            let art = self.art(catalog, ParticleArt::Frame(sprite.id), 0.0);
            // Sheets come a moment after the game starts, so only a name that the game does not
            // know is a mistake.
            if !catalog.frames.contains_key(&sprite.id) && !self.told.contains(&sprite.id) {
                self.told.push(sprite.id);
                crate::notice::say(&format!(
                    "Draw3d::decal: no sheet has a frame named {}, so a soft dark spot shows in its place. Add its picture under assets/ and name it by its constant in src/art.rs.",
                    sprite.label.unwrap_or("(unnamed)")
                ));
            }
            picture.decal(art.map(|art| art.sheet), mark(decal, art));
        }
    }
}

/// How far ahead of the eye a place is.
fn ahead(view: View, at: Vec3) -> f32 {
    Vec3::from_array(view.forward()).dot(at - Vec3::from_array(view.eye))
}

fn half(value: f32) -> u32 {
    let value = value.clamp(0.0, 65_504.0);
    if value < 6.2e-5 {
        return 0;
    }
    // A half float has ten bits of fraction for 23, and its exponent starts 112 later.
    ((value.to_bits() + 0x0fff) >> 13)
        .saturating_sub(112 << 10)
        .min(0x7bff)
}

fn halves([r, g, b, a]: [f32; 4]) -> [u32; 2] {
    [half(r) | half(g) << 16, half(b) | half(a) << 16]
}

fn parts([one, other]: [f32; 2]) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a part of one in sixteen bits"
    )]
    let part = |value: f32| (value.clamp(0.0, 1.0) * 65_535.0).round() as u32;
    part(one) | part(other) << 16
}

/// A way of length one in 30 bits.
fn way(way: Vec3) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a part of one in ten bits"
    )]
    let part = |value: f32| ((value.clamp(-1.0, 1.0) * 0.5 + 0.5) * 1_023.0).round() as u32;
    part(way.x) | part(way.y) << 10 | part(way.z) << 20
}

const fn pair([x, y]: [u32; 2]) -> u32 {
    (x & 0xffff) | (y & 0xffff) << 16
}

#[expect(clippy::cast_precision_loss, reason = "texels of a sheet")]
fn texels([x, y]: [u32; 2]) -> Vec2 {
    Vec2::new(x as f32, y as f32)
}

/// Two ways square to `normal`, as `drawn3d/quads.wgsl` finds them again.
fn across(normal: Vec3) -> [Vec3; 2] {
    let (one, two) = normal.any_orthonormal_pair();
    [one, two]
}

fn particle(settled: &Settled, art: Option<Art>, light: Vec3, view: View) -> Quad {
    let drawn = &settled.drawn;
    let streak = settled.streak;
    let kind = if settled.facing.is_some() {
        look::LYING
    } else if streak {
        look::STREAK
    } else {
        look::FACING
    };
    let mut quad = Quad {
        a: drawn.at,
        wide_a: drawn.size,
        colour: halves(drawn.color),
        light: halves([light.x, light.y, light.z, drawn.glow]),
        look: kind
            | match settled.look {
                Look3d::Dot => 0,
                Look3d::Puff => look::PUFF,
                Look3d::Flame => look::FLAME,
            }
            | if settled.held { look::HELD } else { 0 }
            | if settled.follows || streak {
                look::MOVES
            } else {
                0
            },
        seed: (settled.seed & 0xffff) | parts([0.0, drawn.age / drawn.life.max(1e-4)]),
        ..Quad::default()
    };
    if let Some(normal) = settled.facing {
        (quad.b, quad.wide_b) = (normal, drawn.turn);
    } else if streak {
        let long = Vec3::from_array(drawn.at).distance(drawn.tail.into());
        let flew = Vec3::from_array(drawn.at).distance(settled.before.into());
        (quad.b, quad.wide_b) = (drawn.tail, flew / long.max(1e-4));
    } else {
        (quad.b, quad.wide_b) = (settled.before, drawn.turn);
    }
    let Some(Art { frame, .. }) = art else {
        return quad;
    };
    quad.look |= look::FRAME | look::page(frame.page);
    quad.extra = [pair(frame.origin), pair(frame.size)];
    // Its size is the width of the whole picture, and the sheet keeps what is left of that once
    // the empty edges are cut away.
    let metre = drawn.size / texels(frame.source_size).x.max(1.0);
    quad.wide_a = texels(frame.size).x * metre;
    if !streak {
        let off = (texels(frame.trim) + texels(frame.size) * 0.5 - Vec2::from_array(frame.pivot))
            * metre
            * Vec2::new(1.0, -1.0);
        let off = Vec2::from_angle(drawn.turn).rotate(off);
        let [right, up] = settled.facing.map_or_else(
            || [view.right(), view.up()].map(Vec3::from_array),
            |normal| across(normal.into()),
        );
        let off = right * off.x + up * off.y;
        quad.a = (Vec3::from_array(quad.a) + off).to_array();
        if settled.facing.is_none() {
            quad.b = (Vec3::from_array(quad.b) + off).to_array();
        }
    }
    quad
}

/// The straight pieces of a picture's tracers, trails and lines.
fn lines(drawn: &Drawings, view: View, into: &mut Vec<Ordered>) {
    let eye = Vec3::from_array(view.eye);
    for (index, ribbon) in drawn.ribbons.iter().enumerate() {
        let joints = ribbon.joints(&drawn.joints);
        for (pair, ends) in joints.windows(2).zip(edges(joints, eye)) {
            let (a, b) = (Vec3::from_array(pair[0].at), Vec3::from_array(pair[1].at));
            into.push((
                ahead(view, a).midpoint(ahead(view, b)),
                None,
                Source::of(Source::Ribbon, index),
                Quad {
                    a: pair[0].at,
                    wide_a: ribbon.width * ends[0].wider,
                    b: pair[1].at,
                    wide_b: ribbon.width * ends[1].wider,
                    colour: halves(ribbon.color.0.map(crate::Num::float)),
                    light: if ribbon.flat {
                        [0, 1].map(|end| way(pair[end].up.map_or(Vec3::Y, Vec3::from_array)))
                    } else {
                        halves([0.0, 0.0, 0.0, ribbon.glow])
                    },
                    look: if ribbon.flat {
                        look::LYING_RIBBON
                    } else {
                        look::RIBBON
                    },
                    seed: parts([pair[0].fade, pair[1].fade]),
                    extra: ends.map(|end| way(end.side)),
                },
            ));
        }
    }
}

/// How a straight piece of a line ends.
#[derive(Clone, Copy, Debug)]
struct End {
    /// The way to one edge.
    side: Vec3,
    /// How much wider it is there, so that a slanted end leaves the line as wide all along.
    wider: f32,
}

/// The two ends of each straight piece. Where the line bends, the two pieces that meet share a slanted
/// edge. Where it turns back, that edge would lie along them, so each ends square.
fn edges(joints: &[Joint], eye: Vec3) -> Vec<[End; 2]> {
    /// How much of a piece's own way a slanted edge keeps at least: the cosine of half the turn.
    const SLANT: f32 = 0.6;
    let place = |index: usize| Vec3::from_array(joints[index].at);
    let ways: Vec<Vec3> = (1..joints.len())
        .map(|index| (place(index) - place(index - 1)).normalize_or_zero())
        .collect();
    let mut last = Vec3::ZERO;
    let mut end = |joint: usize, own: Vec3, next: Option<&Vec3>| {
        let slanted = next.map_or(own, |next| (own + *next).normalize_or_zero());
        let along = if own == Vec3::ZERO || slanted.dot(own) >= SLANT {
            slanted
        } else {
            own
        };
        let away = joints[joint].up;
        let away = away.map_or(eye - place(joint), Vec3::from_array);
        let mut side = along.cross(away).normalize_or_zero();
        if side == Vec3::ZERO {
            // It runs straight at the eye, where any side is as good, and the last is no jump.
            side = if last == Vec3::ZERO {
                across(along)[0]
            } else {
                last
            };
        }
        last = side;
        let wider = along.dot(own).max(SLANT).recip();
        End { side, wider }
    };
    let pieces = ways.iter().enumerate().map(|(index, &own)| {
        let before = index.checked_sub(1).map(|before| &ways[before]);
        [
            end(index, own, before),
            end(index + 1, own, ways.get(index + 1)),
        ]
    });
    pieces.collect()
}

fn mark(decal: &ShownDecal, art: Option<Art>) -> Mark {
    let normal = Vec3::from_array(decal.drawn.normal);
    let right = Vec3::from_array(decal.right);
    let mut mark = Mark {
        at: decal.drawn.at,
        alpha: decal.drawn.alpha,
        right: decal.right,
        half_width: decal.drawn.size * 0.5,
        up: normal.cross(right).to_array(),
        half_height: decal.drawn.size * 0.5,
        normal: decal.drawn.normal,
        ..Mark::default()
    };
    if let Some(Art { frame, .. }) = art {
        let whole = texels(frame.source_size).max(Vec2::ONE);
        mark.half_height *= whole.y / whole.x;
        mark.look |= look::FRAME | look::page(frame.page);
        mark.frame = [frame.origin, frame.size, frame.trim, frame.source_size].map(pair);
    }
    mark
}

/// What the lamps give a cloud: the strongest two for each of its particles, and the others as one.
#[derive(Clone, Copy)]
struct CloudLight {
    near: [Option<usize>; 2],
    rest: Vec3,
}

impl CloudLight {
    fn new(lamps: &[LightLook3d], middle: Vec3) -> Self {
        let mut near = [(0.0_f32, Vec3::ZERO, None); 2];
        let mut all = Vec3::ZERO;
        for (index, lamp) in lamps
            .iter()
            .enumerate()
            .filter(|(_, lamp)| lamp.lumens > 0.0)
        {
            let light = cloud_light(lamp, middle, 0.0);
            all += light;
            let this = (light.element_sum(), light, Some(index));
            if this.0 > near[0].0 {
                near = [this, near[0]];
            } else if this.0 > near[1].0 {
                near[1] = this;
            }
        }
        Self {
            near: near.map(|(_, _, lamp)| lamp),
            rest: (all - near[0].1 - near[1].1).max(Vec3::ZERO),
        }
    }

    fn on(&self, lamps: &[LightLook3d], at: Vec3, size: f32) -> Vec3 {
        let near = self.near.iter().flatten();
        near.map(|&lamp| cloud_light(&lamps[lamp], at, size))
            .fold(self.rest, |sum, light| sum + light)
    }
}

/// The light that a lamp leaves on a particle this wide, as the brightness of white paper there. It
/// enters from every side.
fn cloud_light(lamp: &LightLook3d, at: Vec3, size: f32) -> Vec3 {
    let to = Vec3::from_array(lamp.at) - at;
    let far = to.length_squared();
    if far >= lamp.reach * lamp.reach {
        return Vec3::ZERO;
    }
    let toward = to.normalize_or(Vec3::Y);
    // As the scene's own lamps fall off, but softer at the lamp itself: a cloud round one is as far
    // from it as the cloud is wide.
    let near = 1.0 - (far / (lamp.reach * lamp.reach)).powi(2);
    let beam = lamp
        .toward
        .zip(lamp.cone())
        .map_or(1.0, |(way, [inner, outer])| {
            let along = (-toward).dot(Vec3::from_array(way).normalize_or(Vec3::NEG_Z));
            ((along - outer.cos()) / (inner.cos() - outer.cos()).max(1e-4)).clamp(0.0, 1.0)
        });
    let [r, g, b, _] = lamp.color.0.map(crate::Num::float);
    // Half of it, for light that is thrown on in every direction.
    let light = 0.5 * lamp.candela() * (near * beam).powi(2) / (far + 0.25 + size * size);
    Vec3::new(r, g, b).max(Vec3::ZERO) * (light / std::f32::consts::PI)
}
