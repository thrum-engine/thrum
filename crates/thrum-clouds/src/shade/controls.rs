//! Commit the governor's settings to the resident weather, lighting and sky.
use super::{
    Shade,
    quality::{
        ALTERNATE_TICKS, ATTRIBUTION, BILLOW_DETAIL, CAP, GROUND_BAND, LENGTHEN, LIGHT,
        LOCAL_LIGHT, LOCAL_LIGHT_AGE, LOCAL_LIGHT_FILL, MEDIUM, OVERLAY, PLACED, READER, REFRESH,
        SCALE, STEP, SUN, SUNLIGHT, WEATHER,
    },
};
use thrum_render::contribution::{QualityError, QualityInvalidation, QualityKnob};

impl Shade {
    /// Select the distant heaped density reader from its knob.
    pub(super) fn apply_reader(&mut self) {
        let Some(gpu) = &mut self.gpu else {
            return;
        };
        let reader = self
            .quality
            .knobs()
            .iter()
            .find(|knob| knob.name == READER)
            .map(|knob| knob.value);
        gpu.weather.volume.set_reader(match reader {
            None | Some(0) => crate::HeapedReader::CoarseLevels,
            Some(1) => crate::HeapedReader::FormationWalk,
            Some(_) => crate::HeapedReader::Alternate(ALTERNATE_TICKS),
        });
    }

    /// Select the valley's local light and its refresh age from their knobs.
    pub(super) fn apply_local_light(&mut self) {
        let value = |name| {
            self.quality
                .knobs()
                .iter()
                .find(|knob| knob.name == name)
                .map(|knob| knob.value)
        };
        let (selection, age) = (value(LOCAL_LIGHT), value(LOCAL_LIGHT_AGE));
        let fill = value(LOCAL_LIGHT_FILL).unwrap_or(crate::layer::light_cache::DEFAULT_FILL);
        if let Some(layer) = self.gpu.as_mut().and_then(|gpu| gpu.sky.as_mut()) {
            layer.set_local_light(
                match selection {
                    None | Some(0) => crate::LocalLight::Cache,
                    Some(1) => crate::LocalLight::Taps,
                    Some(_) => {
                        crate::LocalLight::Alternate(crate::layer::light_cache::ALTERNATE_TICKS)
                    }
                },
                f64::from(age.unwrap_or(4)),
                fill,
            );
        }
    }

    /// Select the multi-scale relief in the light of billows.
    pub(super) fn apply_billow_detail(&mut self) {
        let detail = self
            .quality
            .knobs()
            .iter()
            .find(|knob| knob.name == BILLOW_DETAIL)
            .map(|knob| knob.value);
        if let Some((layer, enabled)) = self
            .gpu
            .as_mut()
            .and_then(|gpu| gpu.sky.as_mut())
            .zip(detail)
        {
            layer.set_billow_detail(if enabled != 0 {
                crate::layer::BillowDetail::Enabled
            } else {
                crate::layer::BillowDetail::Disabled
            });
        }
    }

    pub(super) fn apply_quality(&mut self) {
        let diagnosed = self.quality.knobs().iter().any(|knob| {
            knob.value != 0 && [LIGHT, READER, LOCAL_LIGHT, ATTRIBUTION].contains(&&*knob.name)
        });
        if let Some(layer) = self.gpu.as_mut().and_then(|gpu| gpu.sky.as_mut())
            && diagnosed
        {
            layer.allow_choices();
        }
        self.apply_reader();
        self.apply_local_light();
        self.apply_billow_detail();
        let Some(gpu) = &mut self.gpu else {
            return;
        };
        let value = |name| {
            self.quality
                .knobs()
                .iter()
                .find(|knob| knob.name == name)
                .map(|knob| knob.value)
        };
        let required = |name| value(name).expect("prepared capability declares this knob");
        let fraction = |name| f64::from(required(name)) / 100.0;
        gpu.weather
            .set_maximum_age(self.config.weather.maximum_age * fraction(WEATHER));
        gpu.sun.set_maximum_ages(std::array::from_fn(|i| {
            self.config.sun.levels[i].maximum_age * fraction(SUN[i])
        }));
        if let Some((gpu_shapes, profile)) = gpu.shapes.as_mut().zip(self.shapes.as_ref()) {
            let range = profile.range.map(|distance| distance * fraction(PLACED));
            if gpu_shapes.set_range(range) {
                gpu.sun.invalidate();
                if let Some(layer) = &mut gpu.sky {
                    layer.invalidate();
                }
            }
        }
        if let Some(ground) = &mut gpu.ground {
            ground.band_cadence.set_period(required(GROUND_BAND));
            ground.medium_cadence.set_period(required(MEDIUM));
        }
        if let Some((layer, profile)) = gpu.sky.as_mut().zip(self.sky) {
            layer.set_quality(crate::layer::Quality {
                stride: 1 << required(REFRESH),
                light_samples: required(LIGHT),
                layer_percent: required(SCALE),
                step: profile.step
                    * f32::from(u16::try_from(required(STEP)).expect("bounded percentage"))
                    / 100.0,
                cap: required(CAP),
                lengthen: required(LENGTHEN),
                sunlight: required(SUNLIGHT),
            });
            layer.set_overlay_cadence(required(OVERLAY));
        }
    }
}

impl thrum_render::contribution::FeatureQuality for Shade {
    fn quality_knobs(&self) -> Vec<QualityKnob> {
        self.quality
            .knobs()
            .iter()
            .filter(|knob| knob.name != OVERLAY || self.has_sky_overlay())
            .cloned()
            .collect()
    }
    fn set_quality_knob(&mut self, name: &str, value: u32) -> Result<(), QualityError> {
        if name == OVERLAY && !self.has_sky_overlay() {
            return Err(QualityError::UnknownKnob { name: name.into() });
        }
        self.quality.set(name, value)
    }
    fn commit_quality_knobs(&mut self) -> QualityInvalidation {
        let invalidation = self.quality.commit();
        if invalidation == QualityInvalidation::None {
            // A knob that invalidates nothing, such as the heaped reader
            // selection, still takes effect from the next recording.
            self.apply_reader();
            self.apply_local_light();
            self.apply_billow_detail();
        } else {
            self.apply_quality();
        }
        invalidation
    }
}
