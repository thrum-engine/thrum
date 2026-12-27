//! The spring's surveyed rock shoulders. The cooked island already draws
//! the land, so add only outcrops and the woodland rooted on its banks.
use super::{Bed, Mesh, Seed, Vec3, base, stand::Plant};

impl Mesh {
    // The survey jumps from the shallow headwater into a deep pool in
    // one cell. Describe the exposed bedding inside that drop. The top
    // stays under the surveyed lip. Its broken edge and the undercut lie
    // upstream of the jets, including the lowest running sample.
    fn ledge(&mut self, bed: &Bed) {
        const STEPS: usize = 180;
        let section = [
            (-28.0, 14.56),
            (-27.4, 14.60),
            (-26.69, 14.52),
            (-26.55, 14.37),
            (-26.48, 14.02),
            (-26.54, 13.91),
            (-26.43, 13.86),
            (-26.39, 13.43),
            (-26.31, 13.30),
            (-26.34, 13.16),
            (-26.25, 13.11),
            (-26.19, 12.62),
            (-26.23, 12.58),
            (-26.07, 12.49),
            (-25.90, 12.04),
            (-25.54, 11.57),
        ];
        let mut seed = Seed(8416);
        let sample = |u: f32, row: usize| {
            let (z, y) = section[row];
            let x = 172.8 + 14.8 * u;
            let v = (14.52_f32 - y).max(0.0);
            let block = x + 0.21 * v + 0.17 * (1.58 * x - 0.53 * v).sin();
            let joint = (3.15 * block + 0.81 * (block * 2.45).cos()).sin().abs();
            let fissure = (1.0 - 4.0 * joint).max(0.0);
            let heave = 0.069 * (block * 4.3 + v * 3.27).sin()
                + 0.033 * (x * 11.71 - v * 6.2).cos()
                + 0.075 * (block * 1.28 - 3.2 * v).cos()
                + 0.039 * (x * 6.78 + (v * 8.44 - x).cos()).cos();
            let slope = -26.96 + v * 0.39;
            let erosion = (z - slope + heave - 0.13 * fissure).max(0.0);
            let chips = 0.014 * (1.0 + (x * 23.8 - v * 16.3).sin());
            // The crest across the weir rises at the two shoulders.
            // Keep the broken shelf below the surveyed flowing bed,
            // including the centimetre-deep summer approach.
            let sill = bed
                .height([f64::from(x), -27.5])
                .expect("lip inside the spring bed") as f32;
            let crown = sill.min(14.65);
            // Resistant blocks stand proud while joints are scoured.
            // Carry each joint around the edge into the wet wall.
            let ledges = (0.50
                + 0.30 * (block * 1.76 + 0.71 * v).cos()
                + 0.19 * (block * 4.1 + (v * 1.02).sin()).cos())
                * (1.0 - 0.87 * fissure);
            let wall = 0.60 * ledges * (1.0 - (v / 2.45).min(1.0));
            // The lip is halfway from the last high survey row
            // (-27.5) to the next. The shelf must support the stream
            // that far. Run the first two rings back into the bed.
            // Sample the grade on the last span of terrain triangles.
            // The rock comes through the gravel a few millimetres
            // below the water, along a broken line across the shelf.
            let upstream = bed
                .height([f64::from(x), -30.0])
                .expect("grade inside the spring bed") as f32;
            let grade = (sill - upstream) / 2.5;
            let offset = 0.035 - 0.22 * ledges + 0.61 * heave;
            let (z, y) = match row {
                0 => (-28.08 + 0.6 * heave, crown - 0.063),
                1 => (-27.50 + offset, crown + grade * offset + 0.002),
                2 => (
                    -26.28 - 0.30 * (1.0 - ledges) + 0.22 * heave - 0.19 * fissure,
                    crown - 0.032 + 0.089 * heave - 0.033 * fissure,
                ),
                3 => (
                    -26.59 + 0.34 * ledges + 0.56 * heave - 0.13 * fissure,
                    crown - 0.115 + 0.25 * heave - 0.13 * ledges,
                ),
                _ => (
                    // Below the undercut the rock must stay outside
                    // the coarser slope into the receiving pool.
                    slope
                        + chips
                        + wall
                        + (0.25 - 0.21 * (v / 2.5).clamp(0.0, 1.0))
                            * (1.0 - (-erosion * 6.0).exp()),
                    y - 0.22 * wall
                        + (0.03 + 0.08 * v.min(1.0)) * (x * 1.35 - v * 0.6).cos()
                        + heave * 0.12,
                ),
            };
            let tip = Vec3::new(x, y, z);
            let colour = Vec3::new(0.094, -0.084, 0.081)
                * (0.81 + heave - 0.48 * fissure + 0.16 * (block * 6.1 - v).sin());
            (tip, colour)
        };
        let first = self.vertices.len();
        for row in 0..section.len() {
            for i in 0..=STEPS {
                let (point, colour) = sample(i as f32 / STEPS as f32, row);
                let shade = seed.between(0.86, 1.14);
                let here = self.point(point, Vec3::Y, colour * shade);
                if row > 0 && i > 0 {
                    let top = here - (STEPS as u32 + 1);
                    self.quad(top - 1, here - 1, here, top);
                }
            }
        }
        let skin = &mut self.vertices[first..];
        for row in 0..section.len() {
            for i in 0..=STEPS {
                let at = |u: usize, v: usize| Vec3::from_array(skin[v * (STEPS + 1) + u].position);
                let along = at((i + 1).min(STEPS), row) - at(i.saturating_sub(1), row);
                let down = at(i, (row + 1).min(section.len() - 1)) - at(i, row.saturating_sub(1));
                skin[row * (STEPS + 1) + i].normal =
                    down.cross(along).normalize_or(Vec3::Y).to_array();
            }
        }
    }

    // Only the triangles in reach of the falling stream. These are
    // the same crowns, shoulders and skirts drawn by the landscape.
    pub(in super::super) fn fall_triangles(&self) -> impl Iterator<Item = [[f32; 3]; 3]> + '_ {
        let low = Vec3::new(172.0, 11.6, -27.1);
        let high = Vec3::new(188.0, 15.5, -21.2);
        self.indices
            .as_chunks::<3>()
            .0
            .iter()
            .filter_map(move |face| {
                let points = face.map(|i| self.vertices[i as usize].position);
                let [a, b, c] = points.map(Vec3::from_array);
                (a.min(b).min(c).cmple(high).all() && a.max(b).max(c).cmpge(low).all())
                    .then_some(points)
            })
    }

    pub(in super::super) fn spring(bed: &Bed) -> Self {
        let mut mesh = Self::default();
        mesh.ledge(bed);
        let mut seed = Seed(1887);
        // Stack broken ledges into the side walls of the cut. Leave the
        // five surveyed outlets and the plunge pool open to the current.
        for [x, y, z, radius] in [
            [172.0, 13.3, -25.6, 2.45],
            [173.4, 12.2, -24.4, 1.15],
            [172.6, 14.5, -27.7, 2.04],
            [173.8, 14.3, -28.8, 0.95],
            [174.6, 14.43, -30.8, 0.84],
            [186.8, 12.6, -25.3, 1.75],
            [187.7, 13.9, -26.6, 2.18],
            [186.8, 14.35, -28.1, 1.21],
            [186.4, 14.6, -30.3, 1.07],
            [185.8, 14.9, -32.1, 0.88],
            [174.9, 14.39, -27.1, 0.61],
            [175.4, 14.32, -28.35, 0.46],
            [185.3, 14.18, -27.20, 0.81],
            [185.4, 14.55, -27.65, 1.15],
            [185.6, 14.53, -29.8, 0.84],
            [184.4, 12.03, -24.3, 0.64],
            [185.3, 11.93, -23.8, 0.62],
            [175.0, 15.5, -43.0, 1.2],
            [182.2, 15.5, -43.1, 1.4],
        ] {
            mesh.stone(bed, &mut seed, Vec3::new(x, y, z), radius);
        }
        let mut talus = Seed(77);
        // Scattered talus at the foot of the cut breaks up the
        // contact with the pool. Anchor it to the bank behind.
        for _ in 0..53 {
            let x = talus.between(174.2, 186.2);
            let r = talus.between(0.085, 0.61);
            let y = talus.between(11.57, 12.02);
            mesh.stone(bed, &mut talus, Vec3::new(x, y, -26.04), r);
        }
        let mut talus = Seed(77);
        for [x, y, z, radius] in [
            [174.33, 12.62, -25.72, 1.47],
            [174.12, 13.82, -26.25, 1.08],
            [174.55, 14.27, -26.34, 0.74],
            [175.05, 12.0, -25.1, 0.48],
            [186.05, 13.08, -26.22, 1.67],
            [184.82, 13.03, -26.1, 0.92],
            [185.44, 12.51, -25.46, 1.02],
            [184.72, 12.14, -25.27, 0.67],
            [175.54, 12.58, -26.04, 0.76],
            [185.88, 14.05, -26.45, 1.13],
            [185.70, 13.19, -25.54, 1.15],
            // Outcrops across the face take the first thin streams.
            // High discharge clears these and lands in the pool.
            [176.33, 13.34, -26.46, 0.75],
            [176.67, 13.01, -26.34, 0.79],
            [177.57, 12.12, -26.08, 0.55],
            [181.46, 12.98, -26.52, 0.63],
            [182.13, 12.58, -26.37, 0.71],
            [182.62, 12.29, -26.15, 0.62],
        ] {
            mesh.stone(bed, &mut talus, Vec3::new(x, y, z), radius);
        }
        for sign in [-1.0, 1.0] {
            for _ in 0..96 {
                let z = seed.between(-63.0, -26.7);
                let centre = 180.0 + 1.1 * ((z + 32.0) / 8.0).sin();
                let radius = seed.between(0.18, 1.83);
                let x = centre + sign * (seed.between(5.45, 10.1) + 0.85 * radius);
                if let Some(mut p) = base(bed, x, z) {
                    p.y -= 0.43 * radius + 0.22;
                    mesh.stone(bed, &mut seed, p, radius);
                }
            }
            for _ in 0..128 {
                let z = seed.between(-102.0, -26.8);
                let x = 180.0 + sign * seed.between(8.7, 23.0);
                if let Some(mut p) = base(bed, x, z) {
                    let height = seed.between(3.0, 12.5);
                    p.y -= 0.46;
                    mesh.plants
                        .push(Plant::pine(p, height, &mut seed, z > -51.0));
                }
            }
            for _ in 0..410 {
                let z = seed.between(-56.0, -27.6);
                let x = 180.0 + sign * seed.between(6.6, 11.0);
                if let Some(mut p) = base(bed, x, z) {
                    p.y -= 0.10;
                    let size = seed.between(0.54, 1.75);
                    mesh.plants.push(Plant::sedge(p, size, &mut seed));
                }
            }
        }
        // Follow the receiving banks round the bend. The view along
        // the toe of the fall looks straight down this cut.
        for sign in [-1.0, 1.0] {
            for _ in 0..58 {
                let z = seed.between(-25.0, -16.9);
                let radius = seed.between(0.20, 1.7);
                let x = 180.5 + sign * seed.between(5.15, 8.7);
                if let Some(p) = base(bed, x, z) {
                    mesh.stone(bed, &mut seed, p - (0.43 * radius + 0.24) * Vec3::Y, radius);
                }
            }
            for _ in 0..54 {
                let z = seed.between(-26.0, -15.0);
                let x = 180.5 + sign * seed.between(8.7, 17.0);
                if let Some(mut p) = base(bed, x, z) {
                    p.y -= 0.46;
                    let height = seed.between(3.0, 8.5);
                    mesh.plants.push(Plant::pine(p, height, &mut seed, true));
                }
            }
        }
        mesh
    }
}
