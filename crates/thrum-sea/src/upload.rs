//! Staging and queue writes for the fixed spectrum and live publications.
use crate::AmbientError;
use crate::{
    forcing::ForcingPublication,
    layout::{
        CASCADES, CacheLevel, LEVELS, LONG_WAVE_CONTRACTION_LIMIT, MAX_QUERIES, PIXELS,
        TRANSFORM_SIZE,
    },
    records,
    spec::{BufferKey, MAX_LONG},
};
use bytemuck::Zeroable as _;
use std::{
    f64::consts::{PI, TAU},
    sync::Arc,
};
use thrum_sea_model::{Component, LOOP_SECONDS, Spectrum, loop_cycles};

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "loop time is reduced to an unsigned fixed-point fraction"
)]
pub(super) fn loop_fraction(time: f64) -> u32 {
    (time.rem_euclid(LOOP_SECONDS) / LOOP_SECONDS * 4_294_967_296.0) as u32
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "validated modes have bounded lattice indices"
)]
fn lattice_index(component: Component, length: f64) -> usize {
    let lattice = component.wave_vector.map(|k| {
        ((k * length / TAU).round() as i32).rem_euclid(TRANSFORM_SIZE.cast_signed()) as usize
    });
    lattice[1] * TRANSFORM_SIZE as usize + lattice[0]
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "validated modes round to binary32 on the GPU"
)]
pub(super) fn lattice_mode(
    component: Component,
    length: f64,
    cycles: u32,
) -> (usize, records::Bin) {
    let index = lattice_index(component, length);
    let record = records::Bin {
        physical: [
            component.wave_vector[0] as f32,
            component.wave_vector[1] as f32,
            component.amplitude as f32,
            component.phase as f32,
        ],
        clock: [cycles, 0, 0, 0],
    };
    (index, record)
}

#[derive(Clone, Copy)]
pub(super) enum Waves<'a> {
    Fixed(&'a Spectrum),
    Live(&'a Arc<ForcingPublication>),
}

#[derive(Default)]
struct ForcingUpload {
    publication: Option<Arc<ForcingPublication>>,
    powers: Vec<[f32; 2]>,
}

impl ForcingUpload {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "finite representable Fourier powers are staged in shader precision"
    )]
    fn write(
        &mut self,
        publication: &Arc<ForcingPublication>,
        queue: &wgpu::Queue,
        buffer: &wgpu::Buffer,
    ) -> u64 {
        if self
            .publication
            .as_ref()
            .is_some_and(|current| Arc::ptr_eq(current, publication))
        {
            return 0;
        }
        self.powers.resize((CASCADES * PIXELS) as usize, [0.0; 2]);
        let transition = publication.transition();
        for (band, (start, target)) in transition
            .start()
            .cascades
            .iter()
            .zip(&transition.target().cascades)
            .enumerate()
        {
            for (start_wave, target_wave) in start.components().iter().zip(target.components()) {
                let index = band * PIXELS as usize + lattice_index(*start_wave, start.length());
                self.powers[index] = [start_wave.amplitude, target_wave.amplitude]
                    .map(|amplitude| amplitude.powi(2) as f32);
            }
        }
        let bytes = bytemuck::cast_slice(&self.powers);
        queue.write_buffer(buffer, 0, bytes);
        self.publication = Some(Arc::clone(publication));
        bytes.len() as u64
    }
}

/// Bytes handed to the queue by the last successful upload, before encoder submission.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UploadBytes {
    /// Sum of payload lengths passed to `Queue::write_buffer`.
    pub total: u64,
    /// Complete parameter record.
    pub parameters: u64,
    /// Static Fourier modes; zero unless the cascade spectrum changed.
    pub modes: u64,
    /// Revised Fourier powers; zero when sampling the uploaded publication again.
    pub powers: u64,
    /// Time/anchor dependent long-wave records.
    pub long: u64,
    /// Active relative query points.
    pub queries: u64,
}

/// The one frame's destinations and cache policy. The queue and encoder are never retained.
pub(super) struct Target<'a> {
    pub(super) queue: &'a wgpu::Queue,
    pub(super) encoder: &'a mut wgpu::CommandEncoder,
    pub(super) buffers: &'a std::collections::BTreeMap<BufferKey, wgpu::Buffer>,
    pub(super) choppiness: f64,
    pub(super) dispatch_bands: (u32, u32),
    pub(super) rebuild_cache: bool,
    pub(super) submitted_levels: Option<&'a [CacheLevel; LEVELS as usize]>,
    pub(super) levels: &'a mut [CacheLevel; LEVELS as usize],
}

/// Spectral data retained across frames, including queue writes that outlive a discarded encoder.
pub(super) struct Upload {
    staging: Vec<u8>,
    modes: Vec<records::Bin>,
    cached_cascades: [Vec<Component>; CASCADES as usize],
    cached_lengths: [f64; CASCADES as usize],
    modes_initialized: bool,
    forcing: Option<ForcingUpload>,
    last: UploadBytes,
}

impl Upload {
    pub(super) fn new(dynamic_size: usize, live_forcing: bool) -> Self {
        Self {
            staging: Vec::with_capacity(dynamic_size),
            modes: vec![bytemuck::Zeroable::zeroed(); (CASCADES * PIXELS) as usize],
            cached_cascades: std::array::from_fn(|_| Vec::new()),
            cached_lengths: [0.0; CASCADES as usize],
            modes_initialized: false,
            forcing: live_forcing.then(ForcingUpload::default),
            last: UploadBytes::default(),
        }
    }

    pub(super) const fn live(&self) -> bool {
        self.forcing.is_some()
    }

    pub(super) const fn bytes(&self) -> UploadBytes {
        self.last
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "physical values reduce to GPU-relative f32; bounded loop/lattice values fit integers"
    )]
    pub(super) fn frame(
        &mut self,
        target: &mut Target<'_>,
        input: Waves<'_>,
        time: f64,
        anchor: [f64; 2],
        queries: &[[f64; 2]],
    ) -> Result<(), AmbientError> {
        if self.live() != matches!(input, Waves::Live(_)) {
            return Err(AmbientError::InvalidUpload);
        }
        let blended;
        let (spectrum, long, blend, changed) = match input {
            Waves::Fixed(spectrum) => {
                let changed = !self.modes_initialized
                    || spectrum
                        .cascades
                        .iter()
                        .zip(&self.cached_cascades)
                        .zip(self.cached_lengths)
                        .any(|((band, cached), length)| {
                            band.length().to_bits() != length.to_bits()
                                || band.components() != cached
                        });
                (spectrum, spectrum.long.as_slice(), 0.0, changed)
            }
            Waves::Live(publication) => {
                let upload = self.forcing.as_ref().expect("live forcing buffers");
                if upload
                    .publication
                    .as_ref()
                    .is_some_and(|previous| !previous.same_field(publication))
                {
                    return Err(AmbientError::InvalidUpload);
                }
                let transition = publication.transition();
                blended = transition.long_at(time).map_err(AmbientError::LongWaves)?;
                let weight = transition
                    .weight_at(time)
                    .map_err(AmbientError::LongWaves)?;
                (
                    transition.target(),
                    blended.as_slice(),
                    weight,
                    !self.modes_initialized,
                )
            }
        };
        validate(
            target.choppiness,
            spectrum,
            long,
            time,
            anchor,
            queries,
            changed,
        )?;
        if changed {
            self.modes.fill(records::Bin::zeroed());
            for (band, cascade) in spectrum.cascades.iter().enumerate() {
                for c in cascade.components() {
                    let (index, record) = lattice_mode(*c, cascade.length(), loop_cycles(*c));
                    self.modes[band * PIXELS as usize + index] = record;
                }
            }
        }
        let mut params = records::Params::zeroed();
        params.time = [
            loop_fraction(time),
            u32::try_from(long.len()).expect("validated count"),
            u32::try_from(queries.len()).expect("validated count"),
            target.dispatch_bands.0,
        ];
        params.physical[0] = target.choppiness as f32;
        params.physical[1] = target.dispatch_bands.1 as f32;
        params.physical[2] = f32::from(target.rebuild_cache);
        params.physical[3] = blend as f32;
        for (length, cascade) in params.lengths.iter_mut().zip(&spectrum.cascades) {
            *length = cascade.length() as f32;
        }
        if !target.rebuild_cache
            && let Some(levels) = target.submitted_levels
        {
            *target.levels = *levels;
        }
        for (i, level) in target
            .levels
            .iter_mut()
            .enumerate()
            .filter(|_| target.rebuild_cache)
        {
            level.texel = f64::from(1_u32 << i);
            level.max_wavenumber = PI / level.texel;
            level.origin =
                anchor.map(|v| (v / level.texel).floor() * level.texel - 64.0 * level.texel);
            params.levels[i] = [
                level.origin[0] - anchor[0],
                level.origin[1] - anchor[1],
                level.texel,
                level.max_wavenumber,
            ]
            .map(|v| v as f32);
        }
        let mut long_records = [records::Long::zeroed(); MAX_LONG];
        for (record, c) in long_records.iter_mut().zip(long) {
            *record = records::Long {
                physical: [
                    c.wave_vector[0],
                    c.wave_vector[1],
                    c.amplitude,
                    c.anchored_phase(anchor, time),
                ]
                .map(|v| v as f32),
                rate: [c.frequency() as f32, 0.0, 0.0, 0.0],
            };
        }
        self.staging.clear();
        self.staging.extend_from_slice(bytemuck::bytes_of(&params));
        self.staging
            .extend_from_slice(bytemuck::cast_slice(&long_records[..long.len()]));
        for point in queries {
            let relative = records::Query {
                point: [(point[0] - anchor[0]) as f32, (point[1] - anchor[1]) as f32],
            };
            self.staging
                .extend_from_slice(bytemuck::bytes_of(&relative));
        }
        // Modes have their own immutable-to-compute allocation. Queue writes survive a discarded
        // encoder, so caching one here cannot lose a needed upload when that frame is dropped.
        let mode_bytes = if changed {
            let bytes = bytemuck::cast_slice(&self.modes);
            target
                .queue
                .write_buffer(&target.buffers[&BufferKey::Modes], 0, bytes);
            if matches!(input, Waves::Fixed(_)) {
                for (cached, band) in self.cached_cascades.iter_mut().zip(&spectrum.cascades) {
                    cached.clear();
                    cached.extend_from_slice(band.components());
                }
                self.cached_lengths = spectrum
                    .cascades
                    .each_ref()
                    .map(thrum_sea_model::Cascade::length);
            }
            self.modes_initialized = true;
            bytes.len() as u64
        } else {
            0
        };
        let power_bytes = match input {
            Waves::Fixed(_) => 0,
            Waves::Live(publication) => self.forcing.as_mut().expect("live forcing buffers").write(
                publication,
                target.queue,
                &target.buffers[&BufferKey::Powers],
            ),
        };
        let stats = UploadBytes {
            total: mode_bytes + power_bytes + self.staging.len() as u64,
            parameters: size_of::<records::Params>() as u64,
            modes: mode_bytes,
            powers: power_bytes,
            long: (long.len() * size_of::<records::Long>()) as u64,
            queries: (queries.len() * size_of::<records::Query>()) as u64,
        };
        target
            .queue
            .write_buffer(&target.buffers[&BufferKey::UploadStaging], 0, &self.staging);
        let mut offset = 0;
        for (key, bytes) in [
            (BufferKey::Params, stats.parameters),
            (BufferKey::Long, stats.long),
            (BufferKey::Queries, stats.queries),
        ] {
            if bytes > 0 {
                target.encoder.copy_buffer_to_buffer(
                    &target.buffers[&BufferKey::UploadStaging],
                    offset,
                    &target.buffers[&key],
                    0,
                    bytes,
                );
            }
            offset += bytes;
        }
        self.last = stats;
        Ok(())
    }
}

fn validate(
    choppiness: f64,
    spectrum: &Spectrum,
    long: &[Component],
    time: f64,
    anchor: [f64; 2],
    queries: &[[f64; 2]],
    changed: bool,
) -> Result<(), AmbientError> {
    if !time.is_finite()
        || anchor.iter().any(|v| !v.is_finite() || v.abs() > 1e12)
        || queries.len() > MAX_QUERIES as usize
        || queries.iter().flatten().any(|v| !v.is_finite())
        || long.len() > MAX_LONG
    {
        return Err(AmbientError::InvalidUpload);
    }
    let steepness =
        thrum_sea_model::contraction_bound(long, choppiness).map_err(AmbientError::LongWaves)?;
    if !steepness.is_finite() || steepness >= LONG_WAVE_CONTRACTION_LIMIT {
        return Err(AmbientError::NonContractive);
    }
    for band in spectrum.cascades.iter().filter(|_| changed) {
        if !band.length().is_finite()
            || band.length() <= 0.0
            || band.components().iter().any(|c| {
                !c.amplitude.is_finite()
                    || !c.phase.is_finite()
                    || c.wave_vector.iter().any(|v| !v.is_finite())
            })
        {
            return Err(AmbientError::InvalidCascade);
        }
        for c in band.components() {
            let lattice = c.wave_vector.map(|k| (k * band.length() / TAU).round());
            if lattice
                .iter()
                .any(|v| v.abs() >= f64::from(TRANSFORM_SIZE / 2))
                || lattice == [0.0, 0.0]
            {
                return Err(AmbientError::OutsideLattice);
            }
        }
    }
    if long.iter().any(|c| {
        !c.amplitude.is_finite()
            || c.amplitude < 0.0
            || !c.frequency().is_finite()
            || c.frequency() == 0.0
    }) {
        return Err(AmbientError::InvalidLongWave);
    }
    if queries
        .iter()
        .any(|p| (p[0] - anchor[0]).abs() > 8192.0 || (p[1] - anchor[1]).abs() > 8192.0)
    {
        return Err(AmbientError::QueryOutsideSupport);
    }
    Ok(())
}
