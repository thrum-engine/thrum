//! The scene's own shapes that wear a game's shader.

use std::cell::Cell;
use std::collections::HashMap;
use std::ops::Range;

use glam::{Mat4, Vec3};
use thrum_render::contribution::{
    CasterChanges, ContributionFrame, ContributionPasses, FeatureEntry, SceneSurface,
    SecondaryShadowCascade, SecondaryViewFrame, SecondaryViewSlot, ShadowBounds,
};
use thrum_render::hook::Worn;
use thrum_render::memory::{MemoryHeld, MemoryTally};
use thrum_render::pick::{PickPass, Thing};
use thrum_render::runtime::{FrameError, RenderPipeline};
use thrum_render::synthetic::surfaces::ShadedRow;
use thrum_render::timing::{ContributedPass, PassOwners};

use super::programs::{Form, LABEL, Programs, Samples, ShadedBindings, Values};
use crate::draw::model::Finish;

const OWNER: &str = "surface shaders";
/// Rows of `live_rows` that one shape has.
const ROWS: u32 = 7;
/// How far a hole that grows moves a shadow's edge in a picture, at most, in metres.
const FRAYS: f32 = 0.05;

/// Draws the scene's own shapes that wear a surface shader: into the pictures that the scene lights, and
/// into its shadows where the shader has holes in them or moves their points. Attach one beside a scene that
/// is given [`SurfaceShaders`](thrum_render::hook::SurfaceShaders).
#[derive(Default)]
pub struct ShadedShapes {
    held: Option<Held>,
    asked: Vec<ShadedRow>,
    placed: Vec<Placed>,
    /// Where each slot's shape was in the last submitted picture.
    before: HashMap<u32, Was>,
    drew: Cell<bool>,
}

/// What it has on one device.
struct Held {
    generation: u64,
    programs: Programs,
    values: Values,
    rows: wgpu::Buffer,
    /// The first row of each shape in turn, for a draw to begin at any of them.
    firsts: wgpu::Buffer,
    bindings: ShadedBindings,
    data: Vec<[f32; 4]>,
}

/// One shape in this picture.
struct Placed {
    row: ShadedRow,
    bounds: ShadowBounds,
    finish: Finish,
    main: bool,
    secondary: [bool; SecondaryViewSlot::MAX_COUNT],
    casts: bool,
    /// How far its shadow changed since the last picture, if it stands where it stood.
    swayed: Option<f32>,
}

struct Was {
    life: u32,
    indices: u32,
    transform: [[f32; 4]; 4],
    worn: Worn,
    cast: Option<ShadowBounds>,
    /// A caster occupies this slot in the picture being prepared.
    casts_now: bool,
}

impl Placed {
    fn match_slot<'a>(&self, before: &'a mut HashMap<u32, Was>, reset: bool) -> Option<&'a Was> {
        let row = &self.row;
        let was = before.get_mut(&row.slot)?;
        // A replacement reports both boxes itself, even when it cannot reuse the old pose.
        was.casts_now |= self.casts;
        (was.life == row.life && was.indices == row.indices.start && !reset).then_some(was)
    }

    /// What two shapes have to share to be drawn as one.
    fn kind(&self) -> (usize, u32, usize) {
        (
            self.row.worn.shader,
            self.row.indices.start,
            self.finish.index(),
        )
    }
}

fn rows_buffer(programs: &Programs, shapes: usize) -> [wgpu::Buffer; 2] {
    let device = programs.device();
    let rows = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(LABEL),
        size: shapes as u64 * u64::from(ROWS) * 16,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let firsts = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(LABEL),
        size: shapes as u64 * 4,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    [rows, firsts]
}

impl Held {
    fn new(surface: &SceneSurface<'_>) -> Option<Self> {
        let mut programs = Programs::new(surface)?;
        programs.dress([(Form::Shape, Finish::WHOLE)]);
        let values = Values::new(surface.device, surface.queue);
        let [rows, firsts] = rows_buffer(&programs, 1);
        Some(Self {
            generation: surface.generation,
            bindings: programs.bind(&rows, &values),
            programs,
            values,
            rows,
            firsts,
            data: Vec::new(),
        })
    }

    fn bind(&self, pass: &mut wgpu::RenderPass<'_>, view: Option<usize>) {
        let stage = &self.programs.stage;
        pass.set_bind_group(2, &stage.materials.get(), &[]);
        self.bindings.bind(pass, view);
        pass.set_vertex_buffer(0, self.firsts.slice(..));
        self.bindings.bind_indices(pass);
    }
}

impl ShadedShapes {
    fn clear_placed(&mut self) {
        self.placed.clear();
        for was in self.before.values_mut() {
            was.casts_now = false;
        }
    }

    fn lost_casters(&self) -> impl Iterator<Item = ShadowBounds> {
        self.before
            .values()
            .filter(|was| !was.casts_now)
            .filter_map(|was| was.cast)
    }

    /// Lay out what this picture shows.
    fn place(&mut self, frame: &ContributionFrame) {
        self.clear_placed();
        let Some(held) = &mut self.held else { return };
        held.programs.follow();
        let shaders = held.programs.stage.shaders.clone();
        held.values.begin(&shaders);
        held.data.clear();
        for row in self.asked.drain(..) {
            let transform = Mat4::from_cols_array_2d(&row.transform);
            let reach = held.programs.reach(row.worn.shader);
            let [low, high] = row.mesh_box.map(Vec3::from_array);
            let filled =
                crate::draw::shadow::world_box(transform, low, high).and_then(|(low, high)| {
                    ShadowBounds::new((low - reach).to_array(), (high + reach).to_array())
                });
            let Some(bounds) = filled else { continue };
            self.placed.push(Placed {
                bounds,
                finish: Finish::WHOLE.seen_from_behind(row.two_sided),
                secondary: [false; SecondaryViewSlot::MAX_COUNT],
                main: row.audience & frame.view_id.audience() != 0
                    && bounds.overlaps_clip(frame.view_proj),
                casts: row.casts_shadow && held.programs.casts_its_own(row.worn.shader),
                swayed: None,
                row,
            });
        }
        self.placed.sort_by_key(Placed::kind);
        for placed in &mut self.placed {
            let row = &placed.row;
            let before = placed.match_slot(&mut self.before, frame.history_reset);
            let values = held
                .values
                .row(&shaders, &row.worn, before.map(|was| &was.worn));
            if let Some(was) = before.filter(|was| was.transform == row.transform) {
                let changed = held.values.changes(&held.programs, &row.worn, &was.worn);
                let reach = held.programs.reach(row.worn.shader).max(FRAYS);
                placed.swayed = Some(if changed { reach } else { 0.0 });
            }
            let turned = |by: [[f32; 4]; 4]| {
                let by = Mat4::from_cols_array_2d(&by);
                [0, 1, 2].map(|row| by.row(row).to_array())
            };
            held.data.extend(turned(row.transform));
            held.data
                .extend(turned(before.map_or(row.transform, |was| was.transform)));
            let options = [
                row.material & 0xffff | values << 16,
                u32::from(row.audience) << 1 | u32::from(before.is_some()),
                u32::from(row.worn.ground),
                0,
            ];
            held.data.push(options.map(f32::from_bits));
        }
    }

    /// Draw whatever `admits` with the pipeline that `with` finds for it, and count the draws.
    fn run<'a>(
        &'a self,
        pass: &mut wgpu::RenderPass<'_>,
        view: Option<usize>,
        admits: impl Fn(&Placed) -> bool,
        with: impl Fn(&'a Programs, &Placed) -> Option<&'a RenderPipeline>,
    ) -> usize {
        let Some(held) = &self.held else { return 0 };
        let mut draws = 0;
        let mut last = None;
        let mut next = 0;
        while let Some(from) = (next..self.placed.len()).find(|&at| admits(&self.placed[at])) {
            let kind = self.placed[from].kind();
            let alike = self.placed[from..].iter();
            let count = alike
                .take_while(|placed| placed.kind() == kind && admits(placed))
                .count();
            next = from + count;
            let Some(pipeline) = with(&held.programs, &self.placed[from]) else {
                continue;
            };
            if draws == 0 {
                held.bind(pass, view);
            }
            if last != Some((kind.0, kind.2)) {
                pass.set_pipeline(pipeline);
                last = Some((kind.0, kind.2));
            }
            let ShadedRow {
                indices,
                base_vertex,
                ..
            } = &self.placed[from].row;
            pass.draw_indexed(indices.clone(), *base_vertex, places(from..next));
            draws += 1;
        }
        draws
    }

    fn keep(&self, view: Option<usize>, pass: &mut wgpu::RenderPass<'_>) {
        self.run(
            pass,
            view,
            |placed| view.map_or(placed.main, |index| placed.secondary[index]),
            |programs, placed| {
                Some(programs.kept(placed.row.worn.shader, Form::Shape, placed.finish))
            },
        );
    }

    fn cast(
        &self,
        view: Option<usize>,
        map: &SecondaryShadowCascade,
        pass: &mut wgpu::RenderPass<'_>,
    ) -> usize {
        self.run(
            pass,
            view,
            |placed| placed.casts && map.overlaps(placed.bounds),
            |programs, placed| {
                let kind = (placed.row.worn.shader, Form::Shape, placed.finish);
                programs.cast(Some(map), kind)
            },
        )
    }

    fn casting(&self) -> impl Iterator<Item = &Placed> {
        self.placed.iter().filter(|placed| placed.casts)
    }
}

fn places(range: Range<usize>) -> Range<u32> {
    let place = |at| u32::try_from(at).unwrap_or(u32::MAX);
    place(range.start)..place(range.end)
}

/// Logical rows, transforms and shader samples for one camera's surface pass.
#[derive(Default)]
pub struct ShapeView {
    samples: Samples,
    asked: Vec<ShadedRow>,
    placed: Vec<Placed>,
    before: HashMap<u32, Was>,
    drew: Cell<bool>,
}
impl thrum_render::contribution::RenderFeature for ShadedShapes {
    type ViewState = ShapeView;
    fn capabilities(&self) -> thrum_render::contribution::FeatureCapabilities {
        use thrum_render::contribution::{
            FeatureCapabilities, FeatureSlot, LampShadow, ShadowCapability, ViewSupport,
        };
        FeatureCapabilities {
            slot: FeatureSlot::Surfaces,
            shadows: ShadowCapability::Cast {
                sun: true,
                lamp: LampShadow::Draw,
            },
            views: ViewSupport::Secondary,
            ray_instances: false,
        }
    }

    fn exchange_view(&mut self, view: &mut Self::ViewState) {
        use std::mem::swap;
        if let Some(held) = &mut self.held {
            held.values.exchange(&mut view.samples);
        }
        swap(&mut self.asked, &mut view.asked);
        swap(&mut self.placed, &mut view.placed);
        swap(&mut self.before, &mut view.before);
        swap(&mut self.drew, &mut view.drew);
    }
}

impl thrum_render::contribution::FeatureDraw for ShadedShapes {
    fn pass_owners(&self, _: ContributedPass) -> PassOwners {
        PassOwners::system(OWNER)
    }

    fn place_shaded(&mut self, rows: &[ShadedRow]) {
        self.asked.clear();
        self.asked.extend_from_slice(rows);
    }

    fn shades(&self) -> bool {
        self.placed.iter().any(|placed| placed.main)
    }

    fn draw_shaded(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.keep(None, pass);
    }
}
impl thrum_render::contribution::FeatureLate for ShadedShapes {}
impl thrum_render::contribution::FeaturePicking for ShadedShapes {
    fn draw_picked(&self, picked: &mut PickPass<'_, '_>) {
        let Some(held) = &self.held else { return };
        let near = |placed: &Placed| placed.main && picked.view().reaches(placed.bounds);
        let near: Vec<_> = (0..self.placed.len())
            .filter(|at| near(&self.placed[*at]))
            .collect();
        if near.is_empty() {
            return;
        }
        held.bind(picked.pass(), None);
        for at in near {
            let Placed { row, finish, .. } = &self.placed[at];
            let pipeline = held.programs.picked(row.worn.shader, Form::Shape, *finish);
            picked.pass().set_pipeline(pipeline);
            picked.thing(Thing::Instance(row.slot), |pass| {
                pass.draw_indexed(row.indices.clone(), row.base_vertex, places(at..at + 1));
            });
        }
    }
}
impl thrum_render::contribution::FeatureShadows for ShadedShapes {
    fn shadow_bounds(&self) -> Option<ShadowBounds> {
        let bounds = self.casting().map(|placed| placed.bounds);
        bounds.reduce(ShadowBounds::union)
    }

    fn caster_changes(&self, changes: &mut CasterChanges) {
        for placed in self.casting() {
            let was = self.before.get(&placed.row.slot);
            match (was.and_then(|was| was.cast), placed.swayed) {
                (Some(_), Some(metres)) if metres > 0.0 => changes.swayed(placed.bounds, metres),
                (Some(_), Some(_)) => {}
                (was, _) => {
                    if let Some(was) = was {
                        changes.replaced(was);
                    }
                    changes.replaced(placed.bounds);
                }
            }
        }
        for bounds in self.lost_casters() {
            changes.replaced(bounds);
        }
    }

    fn draw_main_shadow(&self, cascade: &SecondaryShadowCascade, pass: &mut wgpu::RenderPass<'_>) {
        self.drew.set(self.cast(None, cascade, pass) > 0);
    }

    fn main_shadow_drew(&self) -> bool {
        self.drew.get()
    }

    fn casters_beyond_rays(&self, boxes: &mut Vec<ShadowBounds>) {
        boxes.extend(self.casting().map(|placed| placed.bounds));
    }

    fn draw_lamp_shadow(&self, face: &SecondaryShadowCascade, pass: &mut wgpu::RenderPass<'_>) {
        self.cast(None, face, pass);
    }
}
impl thrum_render::contribution::FeatureCameras for ShadedShapes {
    fn secondary_views_enabled(&self) -> bool {
        true
    }

    fn encode_secondary_upload(
        &mut self,
        _: &mut wgpu::CommandEncoder,
        _: &ContributionFrame,
        views: &[SecondaryViewFrame],
    ) {
        let Some(held) = self
            .held
            .as_ref()
            .filter(|_| !self.placed.is_empty() && !views.is_empty())
        else {
            return;
        };
        let glow = held.programs.stage.shaders.picture().glow[0];
        held.values.write_views(views, glow);
        for view in views {
            let audience = view.record.audience();
            for placed in &mut self.placed {
                placed.secondary[view.index] = placed.row.audience & audience != 0
                    && placed.bounds.overlaps_clip(view.record.view_proj);
            }
        }
    }

    fn shades_secondary(&self, index: usize) -> bool {
        self.placed.iter().any(|placed| placed.secondary[index])
    }

    fn draw_secondary_shaded(&self, index: usize, pass: &mut wgpu::RenderPass<'_>) {
        self.keep(Some(index), pass);
    }

    fn draw_secondary_shadow(
        &self,
        index: usize,
        cascade: &SecondaryShadowCascade,
        pass: &mut wgpu::RenderPass<'_>,
    ) {
        self.cast(Some(index), cascade, pass);
    }
}
impl thrum_render::contribution::FeatureEffects for ShadedShapes {}
impl thrum_render::contribution::FeatureQuality for ShadedShapes {}
impl FeatureEntry for ShadedShapes {
    fn memory(&self) -> Vec<MemoryHeld> {
        let mut tally = MemoryTally::default();
        if let Some(held) = &self.held {
            tally.buffer("rows", &held.rows);
            tally.buffer("values", held.values.buffer());
        }
        vec![tally.finish(OWNER, None)]
    }

    fn passes(&self) -> ContributionPasses {
        ContributionPasses {
            upload: true,
            compute: false,
        }
    }

    fn rebuild(&mut self, surface: &SceneSurface<'_>) -> Result<(), FrameError> {
        self.held = Held::new(surface);
        Ok(())
    }

    fn encode_upload(&mut self, _: &mut wgpu::CommandEncoder, frame: &ContributionFrame) {
        let current = |held: &Held| held.generation == frame.generation;
        if !self.held.as_ref().is_some_and(current) {
            self.clear_placed();
            return;
        }
        self.place(frame);
        let Some(held) = &mut self.held else { return };
        if self.placed.is_empty() {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(&held.data);
        if bytes.len() as u64 > held.rows.size() {
            let shapes = self.placed.len().next_power_of_two();
            [held.rows, held.firsts] = rows_buffer(&held.programs, shapes);
            let firsts: Vec<u32> = (0..).step_by(ROWS as usize).take(shapes).collect();
            let queue = held.values.queue();
            queue.write_buffer(&held.firsts, 0, bytemuck::cast_slice(&firsts));
        }
        held.values.queue().write_buffer(&held.rows, 0, bytes);
        let glow = held.programs.stage.shaders.picture().glow[0];
        if held.values.write(frame.camera, glow)
            || !held.bindings.matches(&held.programs, &held.rows)
        {
            held.bindings = held.programs.bind(&held.rows, &held.values);
        }
    }

    fn submitted(&mut self, history_advanced: bool) {
        // A capture is no picture that the next one moves on from.
        if !history_advanced {
            return;
        }
        self.before.clear();
        self.before.extend(self.placed.iter().map(|placed| {
            let Placed { row, .. } = placed;
            let was = Was {
                life: row.life,
                indices: row.indices.start,
                transform: row.transform,
                worn: row.worn,
                cast: placed.casts.then_some(placed.bounds),
                casts_now: placed.casts,
            };
            (row.slot, was)
        }));
        if let Some(held) = &mut self.held {
            held.values.submitted();
        }
    }
}

#[cfg(test)]
mod tests;
