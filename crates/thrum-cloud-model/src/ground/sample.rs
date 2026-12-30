//! Project the committed weather through a ground table at a world point.
use super::{Affinity, Ground, Surface, rolling};
use crate::{Density, Field, State, smooth};

impl Ground {
    /// Row extinction; terrain, datum and shore are always evaluated in the world.
    pub fn density(
        &self,
        surface: &Surface,
        field: &Field,
        point: [f64; 3],
        state: &State,
        fidelity: Density,
    ) -> f64 {
        self.rows
            .iter()
            .enumerate()
            .map(|(i, _)| self.row_density(i, surface, field, point, state, fidelity))
            .sum()
    }

    pub(crate) fn row_density(
        &self,
        i: usize,
        surface: &Surface,
        field: &Field,
        point: [f64; 3],
        state: &State,
        fidelity: Density,
    ) -> f64 {
        let world = [point[0], point[2]];
        let [height, _, shore] = surface.sample(world);
        if point[1] < height {
            return 0.0;
        }
        let air = state.to_air(world);
        let r = &self.rows[i];
        let ([amount, peak], parcel) = state.ground().at(i, r.radiative, world);
        if amount == 0.0 {
            return 0.0;
        }
        let [_, mut top] = self.column(i, surface, world, amount);
        if top <= height || point[1] >= top {
            return 0.0;
        }
        let [x, z] =
            std::array::from_fn(|axis| air[axis] / r.noise_scale / self.noise_stretch[axis]);
        let time = self.noise_time(state.time()) / 1000.0;
        if self.top_variation > 0.0 {
            // Height noise uses a single horizontal slice so it describes
            // the same crest all the way down a vertical column.
            let crest = match fidelity {
                Density::Uneroded => 1.0,
                Density::Coarse => 0.5,
                Density::Full => field.noise([0.625 * x, 0.0, 0.625 * z + time], 70),
            };
            top -= self.top_variation * (1.0 - crest);
            if point[1] >= top {
                return 0.0;
            }
        }
        let affinity = match r.affinity {
            Affinity::Any => 1.0,
            Affinity::Water => {
                smooth((shore + self.profile.shore_margin) / self.profile.shore_margin)
            }
            Affinity::Land => smooth(-shore / self.profile.shore_margin),
        };
        let extent = if r.drifting {
            (1.0 - smooth(2.0 * ((air[0] - r.centre[0]).abs() / r.radius[0]) - 1.0))
                * (1.0 - smooth(2.0 * ((air[1] - r.centre[1]).abs() / r.radius[1]) - 1.0))
        } else {
            1.0
        };
        let noise = if matches!(fidelity, Density::Uneroded) || (r.noise == 0. && parcel.is_none())
        {
            1.0
        } else if let Some(turns) = self.turnover(i, state) {
            rolling::condensed(
                field,
                state,
                point,
                height,
                air,
                top - height,
                self.noise_stretch.map(|v| v * r.noise_scale),
                amount,
                turns,
                parcel,
                fidelity,
                r,
            )
        } else {
            let noise_value = if matches!(fidelity, Density::Coarse) {
                0.5
            } else {
                field.noise([x, point[1] / r.noise_scale, z + time], 70)
            };
            1.0 - r.noise + r.noise * smooth((noise_value - (1.0 - amount)) / 0.2)
        };
        // The uneroded profile bounds both eroded fidelities.
        r.extinction() * peak * affinity * extent * noise * smooth((top - point[1]) / r.softness)
    }
}
