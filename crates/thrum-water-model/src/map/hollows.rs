//! Publish hollow levels and reconcile their local beds with the other bodies.
use super::{BodyKind, Map};
use crate::{Hollows, WaterError};
use std::sync::Arc;

impl Map {
    /// Connectivity and hollow-level revisions for a body-query snapshot.
    pub fn query_revision(&self) -> [u64; 2] {
        [self.spatial_revision(), self.hollow_revision]
    }

    /// Local bed inside a hollows rectangle, including cells with no water.
    pub fn hollow_bed_at(&self, point: [f64; 2]) -> Option<f64> {
        self.bodies.iter().find_map(|body| {
            let BodyKind::Hollows(hollows) = &body.kind else {
                return None;
            };
            hollows.cell(point).map(|cell| hollows.bed[cell])
        })
    }

    /// Set every level of a hollows body for this tick. The body's identity and generation
    /// do not change, whatever its puddles do. A table that stands two different levels in
    /// wet cells that share an edge is held at the last table and counted in
    /// `held_level_tables`; the result is then `false`.
    /// # Errors
    /// Refuses an unknown body, a body of another kind, a wrong count or a nonfinite level,
    /// without changing state.
    pub fn set_levels(&mut self, body: usize, levels: &[f64]) -> Result<bool, WaterError> {
        let b = self
            .bodies
            .get_mut(body)
            .ok_or_else(|| WaterError::new("levels", "unknown body"))?;
        let BodyKind::Hollows(h) = &b.kind else {
            return Err(WaterError::new(
                &b.name,
                "levels set on a body that is not hollows",
            ));
        };
        if levels.len() != h.levels.len() || levels.iter().any(|v| !v.is_finite()) {
            return Err(WaterError::new(&b.name, "invalid level table"));
        }
        if h.levels == levels {
            return Ok(true);
        }
        if h.splits_level(levels) {
            self.held_level_tables += 1;
            return Ok(false);
        }
        let BodyKind::Hollows(h) = &mut Arc::make_mut(b).kind else {
            unreachable!("validated hollows")
        };
        h.levels.copy_from_slice(levels);
        self.hollow_revision = self.hollow_revision.wrapping_add(1);
        Ok(true)
    }

    /// The body's generation: it changes only when the body's content is prepared again,
    /// never when a stage or a hollows level moves.
    pub fn generation(&self, body: usize) -> Option<u64> {
        self.generations.get(body).copied()
    }

    /// Hollows bodies within their limits, apart from each other and from every other
    /// body's water and shore margin at the stages the map was left at by preparation's
    /// highest-stage pass, which holds every stage in range.
    pub(super) fn validate_hollows(&self) -> Result<(), WaterError> {
        for (id, b) in self.bodies.iter().enumerate() {
            let BodyKind::Hollows(h) = &b.kind else {
                continue;
            };
            let fail = |reason| WaterError::new(&b.name, reason);
            if h.cell_count() > self.hollows_profile.max_cells {
                return Err(fail("hollows body over the profile's count of cells"));
            }
            if h.hollow_count() > self.hollows_profile.max_hollows {
                return Err(fail("hollows body over the profile's count of hollows"));
            }
            for (other, o) in self.bodies.iter().enumerate() {
                if other == id {
                    continue;
                }
                if let BodyKind::Hollows(g) = &o.kind
                    && overlaps(h, g)
                {
                    return Err(fail("same-kind bodies overlap"));
                }
                for i in 0..h.cell_count() {
                    if self.reaches_cell(other, h.centre(i), h.spacing) {
                        return Err(fail("hollows cell in another body's water or margin"));
                    }
                }
            }
        }
        Ok(())
    }

    /// Whether a body's water or margin, at its highest stage, touches a square cell.
    fn reaches_cell(&self, body: usize, centre: [f64; 2], spacing: f64) -> bool {
        let half = 0.5 * spacing;
        let corners = [
            [-half, -half],
            [half, -half],
            [-half, half],
            [half, half],
            [0.0, 0.0],
        ];
        corners.iter().any(|d| {
            let p = [centre[0] + d[0], centre[1] + d[1]];
            match self.bed.weights(p) {
                Some(w) => w
                    .iter()
                    .any(|&(i, _)| self.support_origins(body)[i].is_some()),
                None => matches!(self.bodies[body].kind, BodyKind::Sea),
            }
        })
    }
}

fn overlaps(a: &Hollows, b: &Hollows) -> bool {
    (0..2).all(|axis| {
        let (a0, a1) = (
            a.origin[axis],
            a.origin[axis] + a.size[axis] as f64 * a.spacing,
        );
        let (b0, b1) = (
            b.origin[axis],
            b.origin[axis] + b.size[axis] as f64 * b.spacing,
        );
        a0 < b1 && b0 < a1
    })
}
