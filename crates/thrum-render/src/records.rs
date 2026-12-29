//! Host records for the renderer's WGSL buffers.

pub(crate) mod secondary;

use bytemuck::{Pod, Zeroable};

type Matrix = [[f32; 4]; 4];

/// Every submitted colour readback reserves one exposure sample beside its pixels.
pub(crate) const EXPOSURE_SAMPLE_BYTES: u64 = size_of::<ExposureSample>() as u64;
/// The complete observer uniform, including the ground response at its tail.
pub(crate) const ATMOSPHERE_BYTES: u64 = size_of::<Atmosphere>() as u64;

macro_rules! records {
    ($($record:ident { $($field:ident: $ty:ty),+ $(,)? })+) => {
        $(
            #[repr(C)]
            #[derive(Clone, Copy, Debug, Pod, Zeroable)]
            pub(crate) struct $record {
                $(pub(crate) $field: $ty,)+
            }
        )+

        pub(crate) fn internal_layouts() -> Vec<RecordLayout> {
            vec![$(layout!($record, stringify!($record), $($field),+)),+]
        }
    };
}

/// A renderer buffer record as reflected from the Rust type.
#[derive(Debug)]
pub struct RecordLayout {
    /// WGSL type name.
    pub name: &'static str,
    /// Total size in bytes.
    pub size: usize,
    /// WGSL members in declaration order.
    pub members: Vec<RecordMember>,
}

/// A Rust member's location and scalar representation.
#[derive(Debug)]
pub struct RecordMember {
    /// WGSL member name.
    pub name: &'static str,
    /// Byte offset from the start of the record.
    pub offset: usize,
    /// Size in bytes.
    pub size: usize,
    /// Scalar kind, or `None` for members reflecting a nested record.
    pub kind: Option<RecordScalar>,
}

/// A primitive scalar in a host buffer record.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RecordScalar {
    /// Unsigned integer.
    Uint,
    /// Signed integer.
    Sint,
    /// Floating point.
    Float,
}

pub(crate) trait RecordField {
    const KIND: Option<RecordScalar>;
}

macro_rules! scalar {
    ($type:ty, $kind:ident) => {
        impl RecordField for $type {
            const KIND: Option<RecordScalar> = Some(RecordScalar::$kind);
        }
    };
}
scalar!(u32, Uint);
scalar!(i32, Sint);
scalar!(f32, Float);

impl RecordField for crate::abi::light::WeatherFrame {
    const KIND: Option<RecordScalar> = None;
}
impl RecordField for Segment {
    const KIND: Option<RecordScalar> = None;
}
impl RecordField for RayBranch {
    const KIND: Option<RecordScalar> = None;
}
impl<T: RecordField, const N: usize> RecordField for [T; N] {
    const KIND: Option<RecordScalar> = T::KIND;
}

pub(crate) fn member<T, F: RecordField>(
    name: &'static str,
    offset: usize,
    _: fn(&T) -> &F,
) -> RecordMember {
    RecordMember {
        name,
        offset,
        size: size_of::<F>(),
        kind: F::KIND,
    }
}

pub(crate) fn pod_layout<T: Pod>(name: &'static str, members: Vec<RecordMember>) -> RecordLayout {
    RecordLayout {
        name,
        size: size_of::<T>(),
        members,
    }
}

macro_rules! layout {
    ($ty:ty, $name:expr, $($field:ident $(as $alias:literal)?),+ $(,)?) => {
        pod_layout::<$ty>($name, vec![$(
            member(layout!(@name $field $($alias)?), std::mem::offset_of!($ty, $field), |r: &$ty| &r.$field)
        ),+])
    };
    (@name $field:ident $alias:literal) => { $alias };
    (@name $field:ident) => { stringify!($field) };
}

pub(crate) use layout;

records! {
    MadePicture {
        clocks: [f32; 4],
        eye: [f32; 4],
        ahead: [f32; 4],
        across: [f32; 4],
        up: [f32; 4],
        drawn: [f32; 4],
        grade: [f32; 4],
        shadows: [f32; 4],
        highlights: [f32; 4],
    }
    MarkTold { outline: [f32; 4], shaken: [f32; 4] }
    ShadedLight { glow: [f32; 4] }
    SunPathMapping {
        window: [f32; 4],
        sun: [f32; 4],
        quality: [u32; 4],
        column_bounds: [f32; 4],
        outside_column: [f32; 4],
    }
    ViewRecord {
        view_proj: Matrix,
        previous_view_proj: Matrix,
        camera_xyz_time: [f32; 4],
        pre_exposure_inv_exposure_jitter: [f32; 4],
        unjittered_view_proj: Matrix,
        mip_bias: f32,
        jitter_phase: u32,
        hand: f32,
        audience: u32,
    }
    ViewAuxRecord {
        inverse_view_proj: Matrix,
        viewport_inv_viewport: [f32; 4],
        near_far: [f32; 4],
        time: [f32; 4],
        flags: [u32; 4],
        subrectangle: [f32; 4],
    }
    LocalSource {
        position_radius: [f32; 4],
        candela: [f32; 4],
        cone: [f32; 4],
        hand: [f32; 4],
    }
    ClusterHead { offset: u32, count: u32 }
    Bounds { lo: [u32; 4], hi: [u32; 4] }
    Serials {
        previous_lo: u32,
        previous_hi: u32,
        current_lo: u32,
        current_hi: u32,
        presentation_alpha: f32,
        audience: u32,
        canonical_count: u32,
        gap: u32,
    }
    HistoryRecord { current: Matrix, identity: [u32; 4] }
    MeshVertex { a: [f32; 4], b: [f32; 4], c: [f32; 4] }
    ShadowCascades {
        light_view_proj: [Matrix; crate::shader_constants::SUN_CASCADE_COUNT as usize],
        cascade_metrics: [[f32; 4]; crate::shader_constants::SUN_CASCADE_COUNT as usize],
        profile: [f32; 4],
        eye: [f32; 4],
        height_support: [f32; 4],
        height_view_proj: Matrix,
        horizon: [f32; 4],
        refracted_view_proj: Matrix,
        refracted_metrics: [f32; 4],
    }
    ShadowView {
        light_view_proj: Matrix,
        minimum_cast_width: [f32; 4],
        drawn_part: [f32; 4],
        standing: [u32; 4],
    }
    SoftSunFrame {
        inverse: Matrix,
        previous: Matrix,
        camera: [f32; 4],
        extent: [u32; 2],
        jitter_delta: [f32; 2],
        enabled: u32,
        valid: u32,
        phase: u32,
        settle: u32,
        dive_cosine: f32,
        radius: f32,
        rim_rays: u32,
        padding: u32,
        oldest_sun: [f32; 4],
    }
    AmbientFrame {
        inverse: Matrix,
        previous: Matrix,
        camera: [f32; 4],
        extent: [u32; 2],
        jitter_delta: [f32; 2],
        stride: u32,
        valid: u32,
        phase: u32,
        settle: u32,
        radius: f32,
        quality: u32,
        hand: f32,
        padding: u32,
        written_extent: [u32; 2],
        current_jitter: [f32; 2],
    }
    MeshRecord {
        first_index: u32,
        index_count: u32,
        base_vertex: i32,
        padding: u32,
        bounds_min: [f32; 4],
        bounds_max: [f32; 4],
    }
    VisibilityParams { active_count: u32, groups: u32, mesh: u32, phase: u32, viewport: [u32; 4] }
    Segment { first_group: u32, groups: u32, mesh: u32, padding: u32 }
    Buckets {
        count: u32,
        mask_base: u32,
        padding0: u32,
        padding1: u32,
        segments: [Segment; crate::shader_constants::MAX_BUCKETS],
    }
    Atmosphere {
        inverse_view_projection: Matrix,
        camera_altitude: [f32; 4],
        sun_lux: [f32; 4],
        colour_brightness: [f32; 4],
        sky_mapping: [f32; 4],
        ground: [f32; 4],
    }
    AerosolUniform {
        extinction: [[f32; 4]; 2],
        scattering: [[f32; 4]; 2],
        surface_extinction: [f32; 4],
        asymmetry: [f32; 4],
    }
    VolumeHistory {
        previous_view_projection: Matrix,
        previous_eye_valid: [f32; 4],
        current_view_forward_phase: [f32; 4],
    }
    SkyMotion { camera_delta: Matrix, current: Matrix, extent: [f32; 4], solar_delta: Matrix }
    StarView {
        clip_from_catalogue: Matrix,
        extent_and_tan_half_fov: [f32; 4],
        catalogue_zenith_and_strength: [f32; 4],
        delta_clip_from_catalogue: Matrix,
        jitter: [f32; 4],
    }
    CloudField { region: [f32; 4], plane_drift: [f32; 4], validity: [f32; 4] }
    Policy {
        inverse_compensation_min_max: [f32; 4],
        mode: u32,
        pre_exposure: f32,
        atmosphere: u32,
        display_selectors: u32,
        medium_factor: [f32; 3],
        meter_storage_floor: f32,
    }
    ExposureSample { values: [f32; 4], metadata: [u32; 4] }
    // Seconds since the last picture, whether the eye snaps at once, stops a bright sky lifts it,
    // and whether a transient flash holds adaptation.
    EyeStep { seconds: f32, snap: f32, lifted: f32, hold: f32 }
    Eye { seen: f32, settled: f32, lifted: f32, ground_lux: f32, covered: f32, asked: f32, padding: [f32; 2] }
    ReconstructionParams { inverse: Matrix, previous_view: Matrix, view: Matrix, state: [f32; 4], jitter: [f32; 4], previous_extent: [f32; 4], lamps_jumped: [f32; 4] }
    // One lane for each local light: where its map was traced from, and the map, or -1 for none.
    LampMaps { lamps: [[f32; 4]; 256] }
    // The same with the maps behind them, each texel the distance to what the lamp meets there.
    DrawnLampMaps { lamps: [[f32; 4]; 256], distances: [[f32; 262_144]; 32] }
    // `count.x` maps, each a place and reach, then the three axes of the lamp's own body, the first
    // with the map's layer beside it, the second with the near plane of the faces round it, and the
    // foot and radius of whoever carries it, whose height is beside the third axis.
    LampMapRefresh { count: [u32; 4], maps: [[[f32; 4]; 5]; 32] }
    // For each map the things of the ray scene that its lamp shines through, by their number there. The
    // rest of a row, or all of it, is `u32::MAX`.
    // Each cone holds the direction and minimum cosine that needs tracing in one map.
    LampCarriers { things: [[[u32; 4]; 16]; 32], cones: [[[f32; 4]; 4]; 32] }
    RayHitRecord { color: [f32; 3], normal_offset: u32, emission: [f32; 3], flags: u32 }
    // `flags.y` counts the lamps, each the three lanes of a `LocalSource` and the three axes of its
    // body. `weather_surface` holds `[snow_cover, wet, melt, 0.0]` for outdoor bounced hits.
    RayHitConfig { view_proj: Matrix, flags: [u32; 4], weather_surface: [f32; 4], lamps: [[f32; 4]; 96] }
    // One way on from a node of a tree that a shader takes rays down: a box, and what is in it.
    RayBranch { low: [f32; 3], leads_to: u32, high: [f32; 3], padding: u32 }
    RayNode { branches: [RayBranch; 2] }
    // One thing that such a ray may meet. The rows take a place in the world to the shape's own
    // space. `profile` is a turned solid's, `triangles` the first of a mesh's.
    RayThing {
        to_shape: [[f32; 4]; 3],
        color: [f32; 3],
        shape: u32,
        emission: [f32; 3],
        flags: u32,
        profile: [f32; 3],
        triangles: u32,
    }
    SpriteView {
        clip_per_world: [f32; 2],
        centre_high: [f32; 2],
        centre_low: [f32; 2],
        alpha: f32,
        pixels_per_unit: f32,
    }
    SpriteRow {
        current: [f32; 4],
        previous: [f32; 4],
        scales: [f32; 4],
        rotation: f32,
        rotation_delta: f32,
        frame: u32,
        sheet: u32,
        tint: [f32; 4],
        flash: [f32; 4],
        additive: f32,
        unlit: f32,
        trim_from_pivot: [f32; 2],
        picture_scale: [f32; 2],
        picture_offset: [f32; 2],
    }
    SpriteFrameRecord {
        origin: [u32; 2], size: [u32; 2], page: u32, kind: u32, tile: u32, padding: u32,
    }
    SpriteLight {
        colour: [f32; 4],
        centre: [f32; 2],
        direction: [f32; 2],
        radius: f32,
        inner: f32,
        cone: [f32; 2],
    }
}

/// Bits of a caster's entry that hold its row. The lamp's row has the rest.
pub(crate) const LAMP_CASTER_BITS: u32 = 27;
