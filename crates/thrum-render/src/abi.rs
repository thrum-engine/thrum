//! CPU/WGSL revision 2: column-major matrices, typed storage-buffer records and D2 arrays.

pub(crate) mod light;

use glam::{Mat3, Quat, Vec3};

/// Shared material/instance ABI revision.
pub const ABI_REVISION: u32 = 2;
/// Packed material-table stride.
pub const MATERIAL_BYTES: usize = size_of::<MaterialRecord>();
/// Packed instance-table stride.
pub const INSTANCE_BYTES: usize = size_of::<InstanceRecord>();
/// Base colour, emissive, surface factors, semantic flags, texture-layer indices, transmission.
pub const MATERIAL_OFFSETS: [usize; 6] = [
    std::mem::offset_of!(MaterialRecord, base_rgba),
    std::mem::offset_of!(MaterialRecord, emissive_cutoff),
    std::mem::offset_of!(MaterialRecord, surface),
    std::mem::offset_of!(MaterialRecord, flags),
    std::mem::offset_of!(MaterialRecord, texture_layers),
    std::mem::offset_of!(MaterialRecord, transmission),
];

/// Column-major view data shared by every primary camera pass.
pub const VIEW_RECORD_WGSL: &str = include_str!("records/view.wgsl");
/// Inverse projection, active viewport, time and flags for this camera.
pub const VIEW_AUX_RECORD_WGSL: &str = include_str!("records/view_aux.wgsl");
/// Both camera records and their standard group-zero bindings.
pub const VIEW_BINDINGS_WGSL: &str = concat!(
    include_str!("records/view.wgsl"),
    include_str!("records/view_aux.wgsl"),
    "@group(0) @binding(0) var<uniform> view: ViewRecord;\n",
    "@group(0) @binding(1) var<uniform> view_aux: ViewAuxRecord;\n",
);
/// Direct and diffuse lighting records are separate. This declares sky and weather.
pub const ENVIRONMENT_LIGHT_WGSL: &str = include_str!("environment_light.wgsl");
/// The scene material table row shared with model, skin and surface pipelines.
pub const MATERIAL_RECORD_WGSL: &str = include_str!("records/material.wgsl");
/// Geometry, motion and visibility identity in a single scene row.
pub const INSTANCE_RECORD_WGSL: &str = include_str!("records/instance.wgsl");

/// Current/previous model, padded normal columns and instance/material/mesh/source IDs.
pub const INSTANCE_OFFSETS: [usize; 6] = {
    let normal = std::mem::offset_of!(InstanceRecord, normal);
    let column = size_of::<[f32; 4]>();
    [
        std::mem::offset_of!(InstanceRecord, current),
        std::mem::offset_of!(InstanceRecord, previous),
        normal,
        normal + column,
        normal + 2 * column,
        std::mem::offset_of!(InstanceRecord, ids),
    ]
};

/// The four fixed, separately typed sampled texture arrays. Array layers share
/// dimensions/format/mips within one class; this requires no binding-array feature.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TextureClass {
    /// sRGB RGB, linear coverage alpha.
    BaseColor,
    /// Linear tangent-space normals.
    Normal,
    /// Linear occlusion/roughness/metalness.
    Orm,
    /// sRGB emission multiplier.
    Emissive,
}
impl TextureClass {
    /// Fixed slot in CPU records and group 2 bindings 1 through 4.
    pub const fn index(self) -> usize {
        match self {
            Self::BaseColor => 0,
            Self::Normal => 1,
            Self::Orm => 2,
            Self::Emissive => 3,
        }
    }
    /// Portable uncompressed format for the first profile.
    pub const fn format(self) -> wgpu::TextureFormat {
        match self {
            Self::BaseColor | Self::Emissive => wgpu::TextureFormat::Rgba8UnormSrgb,
            Self::Normal | Self::Orm => wgpu::TextureFormat::Rgba8Unorm,
        }
    }
    /// Default identity texel, at reserved layer zero.
    pub const fn default_texel(self) -> [u8; 4] {
        match self {
            Self::Normal => [128, 128, 255, 255],
            _ => [255; 4],
        }
    }
}

/// One immutable texture class allocation, including its reserved default layer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextureArrayDescriptor {
    /// Semantics/transfer/format for this array.
    pub class: TextureClass,
    /// Shared base width.
    pub width: u32,
    /// Shared base height.
    pub height: u32,
    /// Nonzero layers, including multiplicative default layer zero.
    pub layers: u32,
    /// Complete authored/cooked mip count, at least one.
    pub mips: u32,
}

/// A prepared texture-class policy. Four arrays consume four sampled bindings,
/// irrespective of material count; no global unbounded texture heap is implied.
#[derive(Clone, Debug)]
pub struct TextureClasses {
    arrays: [TextureArrayDescriptor; 4],
}
impl TextureClasses {
    /// Check order, dimensions, mips and queried device limits before allocation.
    ///
    /// # Errors
    ///
    /// Returns an ABI error for an invalid class or insufficient device limits.
    pub fn new(
        arrays: [TextureArrayDescriptor; 4],
        limits: &wgpu::Limits,
    ) -> Result<Self, AbiError> {
        for (index, array) in arrays.iter().enumerate() {
            if array.class.index() != index
                || array.width == 0
                || array.height == 0
                || array.layers == 0
                || array.mips == 0
                || array.mips > 32 - array.width.max(array.height).leading_zeros()
                || array.width > limits.max_texture_dimension_2d
                || array.height > limits.max_texture_dimension_2d
                || array.layers > limits.max_texture_array_layers
            {
                return Err(AbiError::TextureClass);
            }
        }
        if limits.max_sampled_textures_per_shader_stage < 4
            || limits.max_bind_groups < 4
            || limits.max_storage_buffers_per_shader_stage < 2
        {
            return Err(AbiError::DeviceLimits);
        }
        Ok(Self { arrays })
    }
    /// Four 1×1 default-only arrays used by the synthetic diagnostic.
    ///
    /// # Errors
    ///
    /// Returns an ABI error if the device cannot support the default classes.
    pub fn defaults(limits: &wgpu::Limits) -> Result<Self, AbiError> {
        Self::new(
            [
                TextureClass::BaseColor,
                TextureClass::Normal,
                TextureClass::Orm,
                TextureClass::Emissive,
            ]
            .map(|class| TextureArrayDescriptor {
                class,
                width: 1,
                height: 1,
                layers: 1,
                mips: 1,
            }),
            limits,
        )
    }
    /// Fixed class order: base, normal, ORM, emissive.
    pub fn arrays(&self) -> &[TextureArrayDescriptor; 4] {
        &self.arrays
    }
    fn contains(&self, layers: [u32; 4]) -> bool {
        layers
            .iter()
            .zip(self.arrays)
            .all(|(layer, array)| *layer < array.layers)
    }
}

/// What rain lands on. The three bits survive the surface pass even when
/// a game paints over the colour or changes the normal of a material.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SurfaceWeatherClass {
    /// An ordinary solid.
    #[default]
    Solid,
    /// Bare ground with a soil map.
    Soil,
    /// A plant that catches rain above ground.
    Canopy,
    /// Boards or exposed timber.
    Wood,
    /// Woven or paper surfaces.
    Fibre,
    /// A wall of brick, stone or plaster.
    Masonry,
    /// A metal surface.
    Metal,
    /// A sealed surface such as glazed tiles.
    Sealed,
}

impl SurfaceWeatherClass {
    /// Bits carried in the first word of the material's flags.
    #[must_use]
    pub const fn flags(self) -> u32 {
        (self as u32) << 4
    }
}

/// Native metallic-roughness factors. Values remain linear; display conversion
/// belongs to V4. Factor validation does not certify a BRDF implementation.
#[repr(C)]
#[derive(Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable, Copy)]
pub struct MaterialRecord {
    /// RGBA factors, finite in `[0,1]`.
    pub base_rgba: [f32; 4],
    /// Nonnegative RGB radiance and alpha cutoff in `[0,1]`.
    pub emissive_cutoff: [f32; 4],
    /// Occlusion strength, roughness, metallic and normal scale.
    pub surface: [f32; 4],
    /// The first word carries the lamp bit, the pattern bit and the weather class.
    /// Pattern parameters occupy the remaining words.
    pub flags: [u32; 4],
    /// Base, normal, ORM and emissive layer, all validated against their class.
    pub texture_layers: [u32; 4],
    /// Thin translucent transmission colour (RGB) and amount (W), finite in `[0,1]`.
    pub transmission: [f32; 4],
}
impl Default for MaterialRecord {
    fn default() -> Self {
        Self {
            base_rgba: [1.0; 4],
            emissive_cutoff: [0.0; 4],
            surface: [1.0, 1.0, 0.0, 1.0],
            flags: [0; 4],
            texture_layers: [0; 4],
            transmission: [1.0, 1.0, 1.0, 0.0],
        }
    }
}
impl MaterialRecord {
    /// In the first of the flags: the surface is a lamp's own body, and what it gives off is the
    /// light of that lamp. Light that bounces then comes from what the lamp lights and not a second
    /// time from here.
    pub const LAMP: u32 = 2;
    /// In the first of the flags: [`laid`](crate::synthetic::laid) says what lies on the surface, and
    /// the other flags, the texture layers and the transmission hold its numbers.
    pub const LAID: u32 = 8;
    /// Read one in-world camera. The other words are slot, optical mode and packed size.
    pub const VIEW: u32 = 128;
    /// The bits in the first flag word reserved for a surface's weather class.
    pub const WEATHER: u32 = 0x70;

    /// Validate semantics and encode the exact shared 96-byte record.
    ///
    /// # Errors
    ///
    /// Returns an ABI error if a factor or texture layer is invalid.
    pub fn pack(&self, textures: &TextureClasses) -> Result<[u8; MATERIAL_BYTES], AbiError> {
        if !self.base_rgba.iter().all(|x| unit(*x))
            || !self.emissive_cutoff[..3]
                .iter()
                .all(|x| x.is_finite() && *x >= 0.0)
            || !unit(self.emissive_cutoff[3])
            || !self.surface[..3].iter().all(|x| unit(*x))
            || !self.surface[3].is_finite()
            || self.surface[3] < 0.0
            || !self.transmission.iter().all(|x| unit(*x))
        {
            return Err(AbiError::InvalidFactor);
        }
        if !textures.contains(self.texture_layers) {
            return Err(AbiError::TextureLayer);
        }
        Ok(bytemuck::cast(*self))
    }
}

/// Object-to-world columns: orientation and scale, without translation.
pub type Basis = [[f32; 3]; 3];

/// Lifetime address of one drawable part. Dense GPU row numbers can change
/// on every upload. The slot is unique across canonical and dressed parts.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Hash)]
pub struct LogicalPartId(u32);

impl LogicalPartId {
    /// Reserve an address within a scene's instance capacity.
    pub const fn new(slot: u32) -> Self {
        Self(slot)
    }

    /// The history index and owner lookup key placed in C06 lane x.
    pub const fn slot(self) -> u32 {
        self.0
    }
}

const GENERATION_MASK: u32 = 0x007f_ffff;
const AUDIENCE_SHIFT: u32 = 23;
const CANONICAL: u32 = 1 << 31;
const ALL_EYES: u32 = 0xff << AUDIENCE_SHIFT;

/// Static/instanced geometry record. Prior transforms are supplied by the actual
/// history sample owner; copying the current matrix does not certify history.
#[repr(C)]
#[derive(Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable, Copy)]
pub struct InstanceRecord {
    /// Column-major current object-to-view-origin-relative-world matrix.
    pub current: [[f32; 4]; 4],
    /// Previous simulation endpoint for presentation interpolation. Its
    /// translation is a position. Its other columns are read only for a row
    /// whose basis blends, and [`Self::blend_basis`] writes them.
    /// Submitted motion history is retained separately by the renderer.
    pub previous: [[f32; 4]; 4],
    /// Inverse-transpose normal matrix columns. The renderer keeps caster widths
    /// in the first two padding lanes, the first below zero for a row that casts
    /// none; the third marks a basis that blends.
    pub normal: [[f32; 4]; 3],
    /// Logical GPU slot (never a StableId value), material row, chosen mesh,
    /// canonical bit, eight audience bits and 23 generation bits.
    pub ids: [u32; 4],
}
impl InstanceRecord {
    /// Identity instance referencing an existing material row. Source generation
    /// is diagnostic revision 1; history validity remains a separate contract.
    pub fn identity(instance: u32, material: u32) -> Self {
        let matrix = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        Self {
            current: matrix,
            previous: matrix,
            normal: [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
            ],
            ids: [instance, material, 0, CANONICAL | ALL_EYES | 1],
        }
    }

    /// Logical GPU slot (`ids` lane 0). Never a `StableId` value.
    #[must_use]
    pub fn logical_slot(&self) -> u32 {
        self.ids[0]
    }

    /// Set the logical GPU slot (`ids` lane 0).
    pub fn set_logical_slot(&mut self, slot: u32) {
        self.ids[0] = slot;
    }

    /// Material row (`ids` lane 1).
    #[must_use]
    pub fn material(&self) -> u32 {
        self.ids[1]
    }

    /// Set the material row (`ids` lane 1).
    pub fn set_material(&mut self, material: u32) {
        self.ids[1] = material;
    }

    /// The authored mesh this row chose for itself (`ids` lane 2), or `None`
    /// while it draws the mesh its slot was prepared with.
    #[must_use]
    pub fn mesh(&self) -> Option<u32> {
        self.ids[2].checked_sub(1)
    }

    /// Choose an authored mesh by its index in the scene's selection, or `None`
    /// for the mesh the slot was prepared with. The last `u32` names no mesh.
    pub fn set_mesh(&mut self, mesh: Option<u32>) {
        self.ids[2] = mesh.map_or(0, |mesh| mesh.saturating_add(1));
    }

    /// Address shared by submitted motion history and the pick lookup.
    #[must_use]
    pub fn part(&self) -> LogicalPartId {
        LogicalPartId::new(self.logical_slot())
    }

    /// Fold a long-lived identity into the nonzero C06 motion token.
    /// This token never names a simulation handle.
    pub(crate) fn motion_token(generation: u64) -> u32 {
        generation.checked_sub(1).map_or(0, |before| {
            u32::try_from(before % u64::from(GENERATION_MASK) + 1)
                .expect("wrapped motion token fits in 23 bits")
        })
    }

    /// Source generation token. Zero marks an unused row.
    #[must_use]
    pub fn generation(&self) -> u32 {
        self.ids[3] & GENERATION_MASK
    }

    /// Change identity, preserving the audience of a live row. Reactivating
    /// starts with an ordinary canonical row visible to every player.
    pub fn set_generation(&mut self, generation: u32) {
        if generation == 0 {
            self.deactivate();
            return;
        }
        let flags = if self.is_active() {
            self.ids[3] & !GENERATION_MASK
        } else {
            CANONICAL | ALL_EYES
        };
        self.ids[3] = flags | Self::motion_token(u64::from(generation));
    }

    /// Set which eyes see this part. A canonical part can have no audience
    /// while still supplying its owner's shadow, rays and reflection geometry.
    pub fn set_audience(&mut self, mask: u8, canonical: bool) {
        if self.is_active() {
            self.ids[3] = self.generation()
                | (u32::from(mask) << AUDIENCE_SHIFT)
                | if canonical { CANONICAL } else { 0 };
        }
    }

    /// One bit per screen, independent of both identity and ray masks.
    #[must_use]
    pub fn audience(&self) -> u8 {
        ((self.ids[3] & ALL_EYES) >> AUDIENCE_SHIFT) as u8
    }

    /// Only canonical parts participate in shadow and ray acceleration.
    #[must_use]
    pub fn canonical(&self) -> bool {
        self.ids[3] & CANONICAL != 0
    }

    /// Whether a row is allocated in either draw partition.
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.generation() != 0
    }

    /// Hide the row by zeroing its source generation (`ids` lane 3).
    pub fn deactivate(&mut self) {
        self.ids[3] = 0;
    }

    /// Set the orientation and scale outright, with the normals that match.
    /// The row holds this basis for every presentation alpha.
    pub fn set_basis(&mut self, basis: Basis) {
        for axis in 0..3 {
            self.current[axis][..3].copy_from_slice(&basis[axis]);
            self.previous[axis] = [basis[axis][0], basis[axis][1], basis[axis][2], 0.0];
        }
        self.normal[2][3] = 0.0;
        self.set_normals(basis);
    }

    /// Shade the row as if it had this basis and leave where it stands.
    pub fn set_normals(&mut self, basis: Basis) {
        let normal = Mat3::from_cols_array_2d(&basis)
            .inverse()
            .transpose()
            .to_cols_array_2d();
        for axis in 0..3 {
            self.normal[axis][..3].copy_from_slice(&normal[axis]);
        }
    }

    /// Whether the row casts a shadow and other surfaces' rays meet it.
    #[must_use]
    pub fn casts_shadow(&self) -> bool {
        self.normal[0][3] >= 0.0
    }

    /// Set whether the row casts a shadow. A width below zero is under every view's least one.
    pub fn set_casts_shadow(&mut self, casts: bool) {
        self.normal[0][3] = if casts { 0.0 } else { -1.0 };
    }

    /// Turn and scale from `previous` to `basis` as the presentation alpha goes
    /// from zero to one. The turn takes the shorter way round at a constant
    /// speed, and the shape changes linearly in the turning frame, so nothing
    /// shrinks on the way through a half turn. A change of handedness, or a
    /// basis with no volume at either end, cannot blend and is set outright.
    pub fn blend_basis(&mut self, previous: Basis, basis: Basis) {
        self.set_basis(basis);
        let (Some(from), Some(to)) = (frame(previous), frame(basis)) else {
            return;
        };
        let (was, now) = (
            Mat3::from_cols_array_2d(&previous),
            Mat3::from_cols_array_2d(&basis),
        );
        if (was.determinant() < 0.0) != (now.determinant() < 0.0) {
            return;
        }
        // `turn` takes the current orientation back to the previous one.
        let turn = Quat::from_mat3(&(from * to.transpose())).normalize();
        let turn = if turn.w < 0.0 { -turn } else { turn };
        let axis = Vec3::new(turn.x, turn.y, turn.z);
        let sine = axis.length();
        let half_turn = if sine > 0.0 {
            axis * (sine.atan2(turn.w) / sine)
        } else {
            Vec3::ZERO
        };
        let shape = (Mat3::from_quat(turn).transpose() * was).to_cols_array_2d();
        for axis in 0..3 {
            let [x, y, z] = shape[axis];
            self.previous[axis] = [x, y, z, half_turn[axis]];
        }
        self.normal[2][3] = 1.0;
    }

    /// Whether the orientation and scale change over this tick.
    #[must_use]
    pub fn basis_blends(&self) -> bool {
        self.normal[2][3] != 0.0
    }

    /// The model matrix every reader presents at `alpha`: raster, culling,
    /// shadows, motion history and ray tracing. The WGSL twin is
    /// `records/presented_instance.wgsl`.
    #[must_use]
    pub fn presented(&self, alpha: f32) -> [[f32; 4]; 4] {
        let mut model = self.current;
        let [_, _, _, translation] = &mut model;
        for (axis, value) in translation[..3].iter_mut().enumerate() {
            // Interpolating a stationary axis can move it by one ulp as alpha
            // changes. Even that motion needlessly invalidates its shadow.
            let previous = self.previous[3][axis];
            if previous.to_bits() != value.to_bits() {
                *value = previous * (1.0 - alpha) + *value * alpha;
            }
        }
        if self.basis_blends() {
            let back = 1.0 - alpha;
            let half_turn = Vec3::from_array(std::array::from_fn(|axis| self.previous[axis][3]));
            let turn = Quat::from_scaled_axis(half_turn * (2.0 * back));
            for (column, previous) in model[..3].iter_mut().zip(&self.previous) {
                let now = Vec3::from_slice(column);
                let was = Vec3::from_slice(previous);
                column[..3].copy_from_slice(&(turn * (now + (was - now) * back)).to_array());
            }
        }
        model
    }

    /// Check finite transforms and indexed material bounds before packing.
    ///
    /// # Errors
    ///
    /// Returns an ABI error for a nonfinite transform or invalid material index.
    pub fn pack(&self, materials: u32) -> Result<[u8; INSTANCE_BYTES], AbiError> {
        self.validate(materials)?;
        Ok(bytemuck::cast(*self))
    }

    pub(crate) fn validate(&self, materials: u32) -> Result<(), AbiError> {
        if self.material() >= materials {
            return Err(AbiError::MaterialIndex);
        }
        if !self
            .current
            .iter()
            .chain(&self.previous)
            .chain(&self.normal)
            .flatten()
            .all(|x| x.is_finite())
        {
            return Err(AbiError::InvalidTransform);
        }
        Ok(())
    }
}

/// The right-handed orthonormal frame of a basis, or `None` when it has no volume.
fn frame(basis: Basis) -> Option<Mat3> {
    let [x, y, _] = basis.map(Vec3::from_array);
    let x = x.try_normalize()?;
    let z = x.cross(y).try_normalize()?;
    Some(Mat3::from_cols(x, z.cross(x), z))
}

/// Admission failure before GPU resources/readiness are published.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AbiError {
    /// Invalid native finite factor domain.
    InvalidFactor,
    /// Nonfinite model or normal matrix.
    InvalidTransform,
    /// Material row outside the admitted table.
    MaterialIndex,
    /// Layer outside its typed texture class.
    TextureLayer,
    /// Class order, dimension, layer or mip policy violation.
    TextureClass,
    /// Insufficient queried binding/storage limits.
    DeviceLimits,
    /// Empty table or storage table exceeds queried binding/buffer limits.
    TableCapacity,
}

impl std::fmt::Display for AbiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidFactor => f.write_str("Material factor is outside its finite domain"),
            Self::InvalidTransform => f.write_str("Model or normal transform is nonfinite"),
            Self::MaterialIndex => f.write_str("Material index is outside the admitted table"),
            Self::TextureLayer => f.write_str("Texture layer is outside its declared class"),
            Self::TextureClass => f.write_str("Texture class violates its layout or mip policy"),
            Self::DeviceLimits => f.write_str("Device binding limits cannot support the scene ABI"),
            Self::TableCapacity => f.write_str("Scene table is empty or exceeds storage limits"),
        }
    }
}

impl std::error::Error for AbiError {}

/// Validate storage-table sizes before allocation, including the queried binding
/// size limit. No truncation, implicit chunking or per-object uniform fallback.
///
/// # Errors
///
/// Returns an ABI error if either table cannot fit the device limits.
pub fn table_bytes(
    materials: usize,
    instances: usize,
    limits: &wgpu::Limits,
) -> Result<(u64, u64), AbiError> {
    let material_bytes = materials
        .checked_mul(MATERIAL_BYTES)
        .and_then(|v| u64::try_from(v).ok())
        .ok_or(AbiError::TableCapacity)?;
    let instance_bytes = instances
        .checked_mul(INSTANCE_BYTES)
        .and_then(|v| u64::try_from(v).ok())
        .ok_or(AbiError::TableCapacity)?;
    if materials == 0
        || instances == 0
        || materials > u32::MAX as usize
        || instances > u32::MAX as usize
        || [material_bytes, instance_bytes].iter().any(|size| {
            *size > limits.max_buffer_size || *size > limits.max_storage_buffer_binding_size
        })
    {
        return Err(AbiError::TableCapacity);
    }
    Ok((material_bytes, instance_bytes))
}
fn unit(value: f32) -> bool {
    value.is_finite() && (0.0..=1.0).contains(&value)
}
