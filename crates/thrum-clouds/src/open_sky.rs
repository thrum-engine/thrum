//! The one sky that every scene outdoors stands under.
//!
//! A game made with the SDK, the valley and the water scene all draw this sky, so a better cloud is
//! better in all of them. The weather that a scene publishes says which clouds there are; what is
//! here says how they look and what they cost.

use thrum_cloud_model::{HeapedForm, Profile, Type};

use crate::{
    CoarseLevel, Error, GroundConfig, Shade, ShadeConfig, SkyProfile, SunLevel, SunProfile,
    WeatherProfile, WeatherVolumeProfile,
};

/// The light cache refreshes this many of its columns and bricks a frame, and all of them within
/// this many seconds. The clouds' own light changes over minutes, and a view that sees them turn
/// asks for its own part sooner.
const LIGHT_FILL: u32 = 64;
const LIGHT_SECONDS: u32 = 16;

/// A ray's step has doubled after this many samples. The few rays that pass many distant clouds
/// set the time of all of them.
const STEPS_TO_DOUBLE: u32 = 8;

/// The percentage of the usual sunlight that lit clouds return, so that a heap with the Sun behind
/// the viewer is white beside sunlit ground.
const SUNLIGHT: u32 = 250;

/// The optical depth of the thickest cirrus: enough for its fibres to show white, and the blue
/// through them.
const HIGH_ICE: f64 = 0.45;

/// The sky of every outdoor scene. Its heaps and banks are drawn from the weather that the scene
/// publishes, over a flat condensation level and under a sheet of high ice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OpenSky {
    /// Which clouds there are and where.
    pub seed: u32,
    /// How far every cloud base is raised, in metres, for land that is itself high.
    pub raised: f64,
}

impl Default for OpenSky {
    fn default() -> Self {
        Self {
            seed: 39,
            raised: 0.0,
        }
    }
}

impl OpenSky {
    /// The part of a thunderhead's shade on a deck that the camera does not open for, in stops.
    const KEPT_DARK: f64 = 0.4;

    /// How many stops darker than the light at this eye a picture is, for the shade of a thunderhead.
    ///
    /// The camera reads the light where it stands. It would open for the shade until the deck further off,
    /// which has more light, was white.
    #[must_use]
    pub fn exposure_reduction(
        tower: Option<thrum_cloud_model::Tower>,
        travel: [f64; 2],
        kind: f64,
        coverage: f64,
        eye: [f32; 3],
    ) -> f32 {
        let Some(tower) = tower else {
            return 0.0;
        };
        let [x, y, z] = eye.map(f64::from);
        let [east, south] = [0, 1].map(|axis| tower.centre[axis] + travel[axis]);
        let left = tower
            .shade(y - OpenSky::LOWEST_BASE)
            .leaves((east - x).hypot(south - z));
        // Separate heaps are no deck to shade, and below this coverage there is none.
        let deck = (OpenSky::BANKS - kind) / (OpenSky::BANKS - OpenSky::OVERCAST);
        let closed = (coverage - 0.55) / 0.35;
        let stops = -left.log2() * deck.clamp(0.0, 1.0) * closed.clamp(0.0, 1.0);
        #[expect(clippy::cast_possible_truncation, reason = "a stop or two")]
        let kept = (Self::KEPT_DARK * stops) as f32;
        kept
    }

    /// The kind of weather whose deck brings a storm.
    pub const STORM: f64 = 0.0;
    /// The kind of weather that is one closed deck.
    pub const OVERCAST: f64 = 0.333;
    /// The kind of weather whose heaps meet in banks.
    pub const BANKS: f64 = 0.667;
    /// The kind of weather of separate heaps.
    pub const HEAPS: f64 = 1.0;

    /// The height of the lowest base of any kind over land that is not raised, in metres.
    pub const LOWEST_BASE: f64 = 750.0;

    /// The kinds of cloud, from a storm's deck to separate heaps.
    fn kinds(self) -> Vec<Type> {
        // A called-up thunderhead rises as far as the depth of banks and heaps, and they take seven
        // tenths of it at the most. A deeper sky would not fit in the 128 MiB that every device binds.
        const HEAPED: [f64; 2] = [600.0, 4350.0];
        [
            (
                Self::LOWEST_BASE,
                [2500.0, 3000.0],
                0.001_2,
                0.000_012,
                1.0,
                [0.65, 0.19],
            ),
            (
                950.0,
                [465.0, 680.0],
                0.000_35,
                0.000_010,
                1.0,
                [0.65, 0.19],
            ),
            (1150.0, HEAPED, 0.000_335, 0.000_011, 0.0, [0.45, 0.33]),
            (1200.0, HEAPED, 0.000_32, 0.000_012, 0.0, [0.25, 0.47]),
        ]
        .into_iter()
        .map(
            |(base, depth, liquid_water, droplet_radius, deck, profile)| Type {
                base: base + self.raised,
                depth,
                liquid_water,
                droplet_radius,
                deck,
                profile,
            },
        )
        .collect()
    }

    /// Everything that the clouds and their shade are made from.
    #[must_use]
    pub fn config(self) -> ShadeConfig {
        ShadeConfig {
            seed: self.seed,
            model: Profile {
                pitch: 3200.0,
                puff_fade: 300.0,
                puff_erosion: 0.78,
                period: 1800.0,
                detail_mean: 0.5,
                erosion: 0.61,
            },
            types: self.kinds(),
            weather: WeatherProfile {
                size: 128,
                texels: vec![160.0, 480.0, 1200.0, 3200.0],
                maximum_age: 4.0,
            },
            volume: WeatherVolumeProfile {
                size: 192,
                // Distant banks read coarse levels out to the horizon, finer in height than across
                // because the ground sees them edge-on.
                coarse: [
                    ([100.0, 50.0], 60),
                    ([200.0, 100.0], 60),
                    ([400.0, 200.0], 60),
                    ([800.0, 400.0], 60),
                    ([1600.0, 800.0], 38),
                ]
                .map(|(voxel, side)| CoarseLevel { voxel, side })
                .to_vec(),
                coarse_slots: 36_864,
                ..WeatherVolumeProfile::default()
            },
            sun: SunProfile {
                size: 96,
                levels: [(100.0, 96, 1.5), (300.0, 112, 3.0), (1200.0, 112, 6.0)].map(
                    |(texel, slices, maximum_age)| SunLevel {
                        texel,
                        slices,
                        maximum_age,
                    },
                ),
                ground_size: 1024,
                lowest_elevation: 2.0_f64.to_radians(),
                border_fraction: 0.1,
            },
        }
    }

    /// Cloud settings scaled for a weather detail tier while preserving full world coverage.
    /// High (`2`) and Ultra (`3`) use [`Self::config`] directly so existing tests stay bit-exact.
    fn config_for_detail(self, detail: u8) -> ShadeConfig {
        let mut config = self.config();
        match detail {
            0 => {
                // Keep `weather.size = 128` because `WeatherMap` sizes `puff_sources` from
                // `size^2 * 128`: shrinking `size` while keeping the 409.6 km level-3 span
                // overflows `puff_sources` on heaped/banked weather (e.g. mist and dust storms).
                // Relax `maximum_age` and `key_interval` instead, and keep `sun.size = 32` to
                // fill all 32 lanes of a single Sun-path compute workgroup without waste.
                config.weather.maximum_age = 16.0;
                config.volume = WeatherVolumeProfile {
                    size: 112,
                    key_interval: 90,
                    coarse: [
                        ([100.0, 50.0], 44),
                        ([200.0, 100.0], 44),
                        ([400.0, 200.0], 44),
                        ([800.0, 400.0], 44),
                        ([1600.0, 800.0], 30),
                    ]
                    .map(|(voxel, side)| CoarseLevel { voxel, side })
                    .to_vec(),
                    coarse_slots: 16_384,
                    ..WeatherVolumeProfile::default()
                };
                config.sun = SunProfile {
                    size: 32,
                    levels: [(300.0, 12, 8.0), (900.0, 16, 16.0), (3600.0, 16, 24.0)].map(
                        |(texel, slices, maximum_age)| SunLevel {
                            texel,
                            slices,
                            maximum_age,
                        },
                    ),
                    ground_size: 192,
                    lowest_elevation: 2.0_f64.to_radians(),
                    border_fraction: 0.1,
                };
            }
            1 => {
                // Keep `weather.size = 128` for the full 409.6 km heaped-plume buffer budget;
                // align `sun.size = 32` to a single 32-lane Sun-path workgroup (halving Sun-path
                // dispatches vs 64/48) while keeping 24/28/28 vertical height slices and 384 ground
                // field resolution for smooth 60+ FPS.
                config.weather.maximum_age = 10.0;
                config.volume = WeatherVolumeProfile {
                    size: 144,
                    key_interval: 60,
                    coarse: [
                        ([100.0, 50.0], 52),
                        ([200.0, 100.0], 52),
                        ([400.0, 200.0], 52),
                        ([800.0, 400.0], 52),
                        ([1600.0, 800.0], 34),
                    ]
                    .map(|(voxel, side)| CoarseLevel { voxel, side })
                    .to_vec(),
                    coarse_slots: 24_300,
                    ..WeatherVolumeProfile::default()
                };
                config.sun = SunProfile {
                    size: 32,
                    levels: [(300.0, 24, 4.0), (900.0, 28, 8.0), (3600.0, 28, 14.0)].map(
                        |(texel, slices, maximum_age)| SunLevel {
                            texel,
                            slices,
                            maximum_age,
                        },
                    ),
                    ground_size: 384,
                    lowest_elevation: 2.0_f64.to_radians(),
                    border_fraction: 0.1,
                };
            }
            _ => {}
        }
        config
    }

    /// How finely the clouds are drawn. The layer takes the size of the picture it is prepared for.
    #[must_use]
    pub fn sky() -> SkyProfile {
        SkyProfile {
            extent: [2, 2],
            step: 42.0,
            light_samples: 0,
            refresh_stride: 2,
        }
    }

    /// The clouds of this sky, with their light and the shade that they cast.
    /// # Errors
    /// Refuses a seed or a height that the cloud model does not take.
    pub fn shade(self) -> Result<Shade, Error> {
        self.shade_with_detail(2)
    }

    /// The clouds of this sky tuned for a quality tier: 0 = Low, 1 = Medium, 2 = High, 3 = Ultra.
    /// Lower tiers scale cloud volume, Sun-path, and ground-field resolutions alongside march
    /// steps, step doubling, refresh stride, and weather-map cadence while preserving the full
    /// `weather.size = 128` puff-source budget for heaped/banked weather.
    /// # Errors
    /// Refuses a seed or a height that the cloud model does not take.
    pub fn shade_with_detail(self, detail: u8) -> Result<Shade, Error> {
        // `LOCAL_LIGHT_FILL` enforces a minimum fill of 32 per frame (`32..=1024`), so Low/Medium use 32.
        // In sparse-volume marches, `steps_to_double` governs step lengthening past the near-cloud
        // clamping floor (`max(30 m, 0.004 * d)`), directly scaling ray-march iterations.
        let (step, refresh_stride, steps_to_double, light_fill) = match detail {
            0 => (116.0, 2, 1, 32),
            1 => (88.0, 2, 3, 32),
            2 => (44.0, 2, STEPS_TO_DOUBLE, LIGHT_FILL),
            _ => (34.0, 2, 12, 96),
        };
        let sky = SkyProfile {
            extent: [2, 2],
            step,
            light_samples: 0,
            refresh_stride,
        };
        let shade =
            Shade::new(self.config_for_detail(detail))?.with_heaped_form(HeapedForm::Plumes);
        Ok(shade
            .with_sky_following_extent(sky)?
            .with_local_light_refresh(light_fill, LIGHT_SECONDS)?
            .with_lengthening_steps(steps_to_double)?
            .with_sunlight(SUNLIGHT)?
            .with_governed_refresh()?
            .with_shared_light()
            .with_high_ice(HIGH_ICE))
    }

    /// The clouds of this sky over ground weather, such as mist or a fog bank.
    /// # Errors
    /// Refuses a seed or a height that the cloud model does not take.
    pub fn shade_over(self, ground: GroundConfig) -> Result<Shade, Error> {
        let sky = Self::sky_over_ground(Self::sky());
        Ok(Self::dressed(self.config(), Some(sky))?.with_ground(ground))
    }

    /// Ground weather leaves no room for the light cache, so the clouds above it are lit by samples.
    #[must_use]
    pub fn sky_over_ground(sky: SkyProfile) -> SkyProfile {
        SkyProfile {
            light_samples: 3,
            ..sky
        }
    }

    /// Clouds of these settings with the look of every open sky: their form, their light and the
    /// ice above them. With no `sky` they are not seen, and only shade the ground.
    /// # Errors
    /// Refuses settings that the cloud model does not take.
    pub fn dressed(config: ShadeConfig, sky: Option<SkyProfile>) -> Result<Shade, Error> {
        let shade = Shade::new(config)?.with_heaped_form(HeapedForm::Plumes);
        let Some(sky) = sky else {
            return Ok(shade);
        };
        Ok(shade
            .with_sky_following_extent(sky)?
            .with_local_light_refresh(LIGHT_FILL, LIGHT_SECONDS)?
            .with_lengthening_steps(STEPS_TO_DOUBLE)?
            .with_sunlight(SUNLIGHT)?
            .with_governed_refresh()?
            .with_shared_light()
            .with_high_ice(HIGH_ICE))
    }
}

#[cfg(test)]
mod tests {
    use super::OpenSky;

    #[test]
    fn every_weather_detail_tier_builds_valid_cloud_shade() {
        let sky = OpenSky::default();
        let baseline = sky.config();
        let bottom = baseline
            .types
            .iter()
            .map(|kind| kind.base)
            .fold(f64::INFINITY, f64::min);
        let depth = baseline
            .types
            .iter()
            .map(|kind| kind.base)
            .fold(f64::NEG_INFINITY, f64::max)
            + baseline.types[baseline.types.len() - 1].depth[1]
            - bottom;

        for detail in 0..=3 {
            let shade = sky
                .shade_with_detail(detail)
                .unwrap_or_else(|error| panic!("tier {detail} failed: {error}"));
            shade
                .provider()
                .unwrap_or_else(|error| panic!("tier {detail} provider failed: {error}"));

            let cfg = sky.config_for_detail(detail);
            assert_eq!(cfg.weather.texels.len(), 4);
            assert!(cfg.weather.size > 0 && cfg.weather.maximum_age > 0.0);
            assert!(cfg.sun.size > 0);
            assert!(cfg.sun.ground_size >= 4 && cfg.sun.ground_size.is_multiple_of(2));
            for (level_idx, level) in cfg.sun.levels.iter().enumerate() {
                assert!(level.slices >= 8 && level.slices.is_multiple_of(4));
                assert!(level.texel > 0.0 && level.maximum_age > 0.0);
                // Every tier keeps the exact same Sun-path world coverage as High.
                let expected_span =
                    baseline.sun.levels[level_idx].texel * f64::from(baseline.sun.size);
                let actual_span = level.texel * f64::from(cfg.sun.size);
                assert!(
                    (actual_span - expected_span).abs() < 1e-6,
                    "tier {detail} sun level {level_idx} span mismatch: {actual_span} vs {expected_span}"
                );
            }
            assert!(cfg.sun.levels.windows(2).all(|w| w[0].texel < w[1].texel));

            // Check weather volume + sparse brick pool invariants against portable 128 MiB / 2048 3D limits.
            let [across, down] = cfg.volume.parts;
            assert!(across > 0 && down > 0 && across <= cfg.volume.size && down <= cfg.volume.size);
            let extent = [cfg.volume.size + 2 * across, cfg.volume.size + 2 * down];
            let fine_layers: u32 = cfg
                .volume
                .voxels
                .iter()
                .map(|vertical| {
                    #[expect(
                        clippy::cast_possible_truncation,
                        clippy::cast_sign_loss,
                        reason = "bounded positive vertical cloud blocks"
                    )]
                    let blocks = (depth / (vertical * 4.0)).ceil().max(1.0) as u32;
                    blocks * 3
                })
                .sum();
            for coarse in &cfg.volume.coarse {
                assert!(coarse.side > 0 && coarse.side.is_multiple_of(2));
            }
            let columns = extent[0].min(extent[1]) / 9;
            assert!(columns > 0 && cfg.volume.coarse_slots > 0);
            let pool_layers = cfg.volume.coarse_slots.div_ceil(columns * columns) * 9;
            let total_layers = fine_layers + pool_layers;
            assert!(
                total_layers <= 2048,
                "tier {detail} packed layers {total_layers} exceed 2048"
            );
            let packed_bytes =
                u64::from(extent[0]) * u64::from(extent[1]) * u64::from(total_layers) * 4;
            assert!(
                packed_bytes <= 128 * 1024 * 1024,
                "tier {detail} packed volume {packed_bytes} bytes exceeds 128 MiB"
            );

            if detail >= 2 {
                assert_eq!(cfg.weather.size, baseline.weather.size);
                assert_eq!(cfg.volume.size, baseline.volume.size);
                assert_eq!(cfg.volume.coarse_slots, baseline.volume.coarse_slots);
                assert_eq!(cfg.sun.size, baseline.sun.size);
                assert_eq!(cfg.sun.ground_size, baseline.sun.ground_size);
            } else {
                assert!(cfg.sun.size < baseline.sun.size);
                assert!(cfg.volume.size < baseline.volume.size);
                assert!(cfg.sun.ground_size < baseline.sun.ground_size);
            }
        }
    }

    #[test]
    fn every_weather_detail_tier_fits_heaped_plume_sources_on_full_reset() {
        use crate::{
            RowStamp,
            weather_volume::{CellShapes, geometry},
        };
        use thrum_cloud_model::{Field, HeapedForm, Parameters};

        let sky = OpenSky::default();
        // Representative heaped/banked weather regimes including dust storm (0.72, 0.38),
        // mist (0.18, 0.52), fair heaps (0.42, 1.0), and dense banks (0.95, 0.667).
        let regimes = [
            ("dust_storm", 0.72, 0.38),
            ("misty", 0.18, 0.52),
            ("fair_heaps", 0.42, 1.0),
            ("dense_banks", 0.95, 0.667),
            ("full_heaps", 1.0, 1.0),
        ];

        for detail in 0..=3 {
            let cfg = sky.config_for_detail(detail);
            let field = Field::new(cfg.seed, cfg.model, cfg.types.clone())
                .expect("valid cloud field")
                .with_heaped_form(HeapedForm::Plumes);
            // Match `WeatherMap::new_with_heaped_form`'s puff-source buffer sizing formula.
            let source_bytes =
                (u64::from(cfg.weather.size).pow(2) * 128).clamp(512 * 1024, 8 * 1024 * 1024);
            let capacity = usize::try_from(source_bytes / size_of::<geometry::Word>() as u64)
                .expect("bounded word capacity");
            let texel = *cfg.weather.texels.last().expect("level 3 texel");
            let span = texel * f64::from(cfg.weather.size);
            let bin_width = texel * (cfg.model.pitch / (12.0 * texel)).ceil().max(1.0);
            let mut shapes = CellShapes::default();
            let mut words = Vec::new();

            for (label, coverage, kind) in regimes {
                words.clear();
                let stamp = RowStamp {
                    tick: 0,
                    time: 0.0,
                    parameters: Parameters {
                        coverage,
                        kind,
                        wind: [18.0, 4.0],
                        time_scale: 1.0,
                        tower: None,
                    },
                    procedural_share: 1.0,
                };
                geometry::append(
                    &mut words,
                    capacity,
                    &field,
                    &mut shapes,
                    &geometry::Region {
                        pitch: cfg.model.pitch,
                        spacing: texel,
                        size: [cfg.weather.size, cfg.weather.size],
                        origin: [-0.5 * span, -0.5 * span],
                        bin_width,
                        sampled_centres: false,
                        height_origin: 0.0,
                        apron: 0.0,
                    },
                    stamp,
                )
                .unwrap_or_else(|err| {
                    panic!(
                        "tier {detail} {label} overflowed level-3 puff_sources (size={}, capacity={capacity}): {err}",
                        cfg.weather.size
                    )
                });
            }
        }
    }
}
