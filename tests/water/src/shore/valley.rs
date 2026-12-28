//! Two synthetic surveys. The land, mist support, renderer, walking path
//! and numerical probes all use the same half-metre bed. This is a fixed
//! survey fixture. Flood tests continue to use the routed Alder reach.
use thrum_water_model::{
    Bed, Body, BodyKind, Chart, ChartSamples, Chop, FlowBands, FlowBandsProfile, FlowSample, Gauge,
    Map, Profile, River, Stage, WaterError, survey_current,
};

mod channel;
mod replay;
use channel::Station;
pub use replay::{Arm, Replay, Surface, Weather};

/// Original reaches in the water example.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// A meander with two gravel riffles and a pool.
    Bend,
    /// A shaded channel incised into steep volcanic rock.
    Gorge,
}

impl Reach {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Bend => "River Bend",
            Self::Gorge => "Cinder Reach",
        }
    }

    pub(crate) fn bank(self, z: f64) -> f64 {
        let s = Station::at(self, z);
        s.x - s.width
    }
    pub(crate) fn radius(self, z: f64) -> f64 {
        Station::at(self, z).width
    }
    pub(crate) fn level(self, z: f64) -> f64 {
        Station::at(self, z).level
    }
    pub(super) fn height(self, x: f64, z: f64) -> f64 {
        Station::at(self, z).bed(x)
    }
    fn discharge(self) -> f64 {
        match self {
            Self::Bend => 10.5,
            Self::Gorge => 14.5,
        }
    }
}

/// A section integrates to the declared rate. Compare identical heights,
/// currents and geometry while changing only registration or flow gains.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Bands {
    /// An ordinary chart with currents and no registration.
    Current,
    /// The same flow registered with both gains set to zero.
    Zero,
    /// Register both the current and two local chop gains.
    #[default]
    Live,
}

const RISE: f64 = 0.16;

// Rate the second survey at the central transect with the same
// roughness and gradient. Supply one discharge for the whole reach.
fn discharge(bed: &Bed, reach: Reach, stage: f64) -> f64 {
    let (_, _, [width, height]) = bed.lattice();
    let a = (height / 2) * width;
    let datum = reach.level(bed.point(a)[1]);
    let conveyance = |h: f64| {
        bed.heights()[a..a + width]
            .iter()
            .map(|&ground| (datum + h - ground).max(0.).powf(5. / 3.))
            .sum::<f64>()
    };
    reach.discharge() * (conveyance(stage) / conveyance(0.))
}

fn profile(bed: &Bed, reach: Reach, live: bool, stage: f64) -> Result<FlowSample, WaterError> {
    let count = bed.heights().len();
    let (_, step, [width, height]) = bed.lattice();
    let mut sample = FlowSample {
        levels: Vec::with_capacity(count),
        currents: Vec::with_capacity(count),
        gains: Vec::with_capacity(count),
        loss: Vec::new(),
    };
    let mut depths = Vec::with_capacity(count);
    let mut spring = Vec::with_capacity(height);
    for (j, row) in bed.heights().chunks_exact(width).enumerate() {
        let z = bed.point(j * width)[1];
        let level = reach.level(z) + stage;
        sample.levels.extend(std::iter::repeat_n(level, width));
        depths.extend(row.iter().map(|&ground| (level - ground).max(0.)));
        spring.push(((104.0 - z.abs()) / 5.).clamp(0., 1.));
    }
    let first = spring.iter().position(|&s| s > 0.).expect("river inflow");
    let last = spring.iter().rposition(|&s| s > 0.).expect("river outflow") + 1;
    let rate = discharge(bed, reach, stage);
    let flow = survey_current(
        [width, last - first],
        step,
        &depths[first * width..last * width],
        rate,
    )?;
    for (j, &amount) in spring.iter().enumerate() {
        for i in j * width..(j + 1) * width {
            let current = if amount > 0. {
                flow[i - first * width].map(|u| amount * u)
            } else {
                [0.; 2]
            };
            sample.currents.push(current);
        }
    }
    sample.fit_pressure(bed)?;
    let manning = match reach {
        Reach::Bend => 0.040,
        Reach::Gorge => 0.050,
    };
    let chop = Chop::default();
    sample.estimate_loss(bed, manning, chop)?;
    for (i, &height) in bed.heights().iter().enumerate() {
        let d = sample.levels[i] - height;
        let [u, v] = sample.currents[i];
        let speed = u.hypot(v);
        let froude = speed / (9.81 * d.max(0.01)).sqrt();
        // Preserve the survey's background ripple spectrum. Add the
        // roller only where the current dissipates energy.
        let gains = [(1.26 * froude).min(1.), (1.70 * froude).min(1.)];
        sample.gains.push(if live {
            chop.with_breaking(gains, d, speed, sample.loss[i])
        } else {
            [0.; 2]
        });
    }
    Ok(sample)
}

pub(super) fn channel(
    reach: Reach,
    bed: Bed,
    mut body: Body,
    limits: Profile,
    bands: Bands,
    wide: bool,
) -> Result<Map, WaterError> {
    let s = profile(&bed, reach, bands == Bands::Live, 0.)?;
    let footprint = (0..bed.heights().len())
        .map(|i| {
            let [x, z] = bed.point(i);
            let row = Station::at(reach, z);
            z.abs() <= 109. && x.abs() <= 62. && (wide || (x - row.x).abs() <= row.width + 3.0)
        })
        .collect();
    body.kind = BodyKind::Chart(Chart {
        levels: s.levels.clone(),
        currents: s.currents.clone(),
        footprint,
        ends: Vec::new(),
    });
    let mut map = Map::prepare(bed, vec![body], limits)?;
    map.set_flow_bands(Some(FlowBands::new(FlowBandsProfile::default())?));
    if bands != Bands::Current {
        let raised = profile(map.bed(), reach, bands == Bands::Live, RISE)?;
        let wetting = map
            .bed()
            .heights()
            .iter()
            .enumerate()
            .map(|(i, &ground)| {
                (s.levels[i] <= ground && ground < raised.levels[i])
                    .then(|| (ground - s.levels[i]).clamp(0., RISE))
            })
            .collect();
        map.add_river(River {
            name: reach.name().into(),
            gauges: vec![0., RISE],
            gauge: Gauge::Stage(Stage {
                min: 0.,
                max: RISE,
                value: 0.,
            }),
            charts: vec![ChartSamples {
                body: 0,
                samples: vec![s, raised],
                wetting: vec![wetting],
            }],
        })?;
    }
    Ok(map)
}

#[cfg(test)]
mod tests;
