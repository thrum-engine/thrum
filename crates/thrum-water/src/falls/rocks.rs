//! Static triangles between a fall and its receiver. A rock overhang
//! can have several heights at one x/z, so sweep the actual chord.
//! Build the tree once, visit it only when a path changes.
use glam::Vec3;
use std::ops::Range;

pub(super) struct Rocks {
    faces: Vec<Face>,
    nodes: Vec<Node>,
}

struct Face {
    a: Vec3,
    ab: Vec3,
    ac: Vec3,
}

struct Node {
    lo: Vec3,
    hi: Vec3,
    faces: Range<usize>,
    skip: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Hit {
    pub fraction: f32,
    pub normal: Vec3,
}

impl Rocks {
    pub(super) fn new(
        triangles: impl IntoIterator<Item = [[f32; 3]; 3]>,
    ) -> Result<Self, crate::WaterError> {
        let mut faces = Vec::new();
        for triangle in triangles {
            let [a, b, c] = triangle.map(Vec3::from_array);
            let ab = b - a;
            let ac = c - a;
            let normal = ab.cross(ac);
            if !a.is_finite() || !normal.is_finite() {
                return Err(crate::WaterError::InvalidFalls);
            }
            if normal.length_squared() > 0.0 {
                faces.push(Face { a, ab, ac });
            }
        }
        let mut result = Self {
            faces,
            nodes: Vec::new(),
        };
        if !result.faces.is_empty() {
            result.partition(0..result.faces.len());
        }
        Ok(result)
    }

    pub(super) fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    fn partition(&mut self, range: Range<usize>) {
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = -lo;
        for face in &self.faces[range.clone()] {
            for p in [face.a, face.a + face.ab, face.a + face.ac] {
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
        let index = self.nodes.len();
        self.nodes.push(Node {
            lo,
            hi,
            faces: 0..0,
            skip: 0,
        });
        if range.len() <= 8 {
            self.nodes[index].faces = range;
        } else {
            let span = hi - lo;
            let axis = span.max_position();
            let middle = range.len() / 2;
            let centre = |f: &Face| 3.0 * f.a[axis] + f.ab[axis] + f.ac[axis];
            self.faces[range.clone()]
                .select_nth_unstable_by(middle, |a, b| centre(a).total_cmp(&centre(b)));
            self.partition(range.start..range.start + middle);
            self.partition(range.start + middle..range.end);
        }
        self.nodes[index].skip = self.nodes.len();
    }

    pub(super) fn sweep(&self, from: Vec3, to: Vec3) -> Option<Hit> {
        let lo = from.min(to);
        let hi = from.max(to);
        let delta = to - from;
        let mut first = None;
        let mut index = 0;
        while let Some(node) = self.nodes.get(index) {
            if node.hi.cmplt(lo).any() || node.lo.cmpgt(hi).any() {
                index = node.skip;
                continue;
            }
            index += 1;
            for face in &self.faces[node.faces.clone()] {
                if let Some(hit) = face.hit(from, delta)
                    && first.is_none_or(|old: Hit| hit.fraction < old.fraction)
                {
                    first = Some(hit);
                }
            }
        }
        first
    }
}

impl Face {
    // Möller–Trumbore. Accept either winding and point the contact
    // normal against the incoming velocity, including on an underside.
    fn hit(&self, from: Vec3, delta: Vec3) -> Option<Hit> {
        let p = delta.cross(self.ac);
        let det = self.ab.dot(p);
        if det.abs() < 1e-12 {
            return None;
        }
        let offset = from - self.a;
        let u = offset.dot(p) / det;
        if !(-1e-5..=1.00001).contains(&u) {
            return None;
        }
        let q = offset.cross(self.ab);
        let v = delta.dot(q) / det;
        if v < -1e-5 || u + v > 1.00001 {
            return None;
        }
        let fraction = self.ac.dot(q) / det;
        if !(0.0..=1.0).contains(&fraction) {
            return None;
        }
        Some(Hit {
            fraction,
            normal: self.ab.cross(self.ac).normalize() * det.signum(),
        })
    }
}
