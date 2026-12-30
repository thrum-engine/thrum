//! Reconstruct the air / liquid interface after first contact. The two
//! colliding stations bound a material loop. Its area can go continuously
//! to zero without removing panels from either side of the wave.
use super::super::{impact::Contact, mesh::Node};
use super::Bore;
use crate::GRAVITY as G;

pub(in super::super) struct Surface {
    strike: Vec<Node>,
    velocity: Vec<Node>,
    area: f64,
    left: usize,
    right: usize,
    pocket: Vec<Node>,
    air: f64,
    scale: f64,
    rate: f64,
    centre: f64,
    age: f64,
    handover: f64,
    released: f64,
    spread: f64,
}

// Recover the zeroth and first moments from the advected air. No
// per-cell cut-off. The last fraction of a column still counts.
fn moments(flow: &Bore) -> (f64, f64) {
    let mut volume = 0.;
    let mut first = 0.;
    for (i, c) in flow.cells.iter().enumerate() {
        volume += c.air;
        first += c.air * (i as f64 + 0.5) * flow.dx;
    }
    (volume, first)
}

fn ramp(s: f64) -> f64 {
    let q = s.clamp(0., 1.);
    q * q * (3. - 2. * q)
}

fn blend(a: Node, b: Node, t: f64) -> Node {
    a.add(b.add(a, -1.), t)
}

// A cut through the outer branch, measured down from the top of
// the water. Use the first intersection if the nose itself folds.
fn depth(outer: &[Node], p: Node) -> f64 {
    for pair in outer.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        if a.x <= p.x && b.x >= p.x && b.x > a.x {
            return (blend(a, b, (p.x - a.x) / (b.x - a.x)).y - p.y).max(0.);
        }
    }
    0.
}

impl Surface {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "contact stations were formed by multiplying nonnegative panel indices by dx"
    )]
    pub(in super::super) fn new(flow: &Bore, hit: Contact, top: &[Node], v: &[Node]) -> Self {
        let [left, right] = hit.stations.map(|s| (s / flow.dx).round() as usize);
        let (air, first) = moments(flow);
        let centre = if air > 0. { first / air } else { hit.x };
        // The last edge runs to the intersection within the receiving
        // panel. Reserve two nodes for a doubled cut to the outer skin.
        let mut pocket = Vec::with_capacity(right - left - 1);
        for i in 0..=right - left - 2 {
            let s = i as f64 * (right - left) as f64 / (right - left - 2) as f64;
            let k = (s as usize).min(right - left - 1);
            let next = if left + k + 1 == right {
                top[left]
            } else {
                top[left + k + 1]
            };
            let p = blend(top[left + k], next, s - k as f64);
            pocket.push(Node::new(p.x - centre, depth(&top[..=left], p), 0.));
        }
        // The receiving point is in the last panel, not at its far end.
        // Match it exactly. Carry the loop in the frame of the contact,
        // with the receiving surface's vertical speed. Continuing the
        // incoming and opposing velocities would cross the two branches.
        let mut strike = top.to_vec();
        strike[right] = top[left];
        let mut velocity = v.to_vec();
        let reach = top[right - 1].ds(top[right]).max(1.0e-12);
        let fraction = (top[right - 1].ds(top[left]) / reach).min(1.);
        let receiver = blend(v[right - 1], v[right], fraction);
        let contact = Node::new(f64::midpoint(hit.u, receiver.x), receiver.y, 0.);
        let mut start = left;
        while start > 0 && top[start - 1].x > hit.x {
            start -= 1;
        }
        velocity[start..=right].fill(contact);
        let radius = pocket
            .iter()
            .map(|q| q.x.hypot(q.y))
            .fold(flow.dx, f64::max);
        Self {
            rate: hit.u.hypot(hit.drop) / radius,
            strike,
            velocity,
            area: Node::area(top),
            left,
            right,
            pocket,
            air,
            scale: f64::from(air > 0.),
            centre,
            age: 0.,
            handover: (flow.dx / G).sqrt().min(hit.span / hit.u.hypot(hit.drop)),
            released: 0.,
            spread: 2. * (hit.span / G).sqrt(),
        }
    }
}

/// The outer envelope is single-valued in x. Keep both its horizontal
/// and arc-length coordinates so that the cut can move along the surface.
struct Envelope {
    points: Vec<(Node, f64)>,
}

impl Envelope {
    fn new(flow: &Bore) -> Self {
        let n = flow.cells.len();
        let at = |i: usize, x: f64| {
            let c = flow.cells[i];
            Node::new(x, c.h + c.bed + c.air, c.u())
        };
        let mut points = Vec::with_capacity(n + 2);
        let mut previous = at(0, 0.);
        let mut length = 0.;
        points.push((previous, 0.));
        for i in 0..=n {
            let x = (i as f64 + 0.5).min(n as f64) * flow.dx;
            let p = at(i.min(n - 1), x);
            length += previous.ds(p);
            points.push((p, length));
            previous = p;
        }
        Self { points }
    }
    fn length(&self) -> f64 {
        self.points[self.points.len() - 1].1
    }
    fn cut(&self, x: f64) -> (Node, f64) {
        let j = self
            .points
            .partition_point(|(p, _)| p.x < x)
            .clamp(1, self.points.len() - 1);
        let (a, s) = self.points[j - 1];
        let (b, t) = self.points[j];
        let w = ((x - a.x) / (b.x - a.x)).clamp(0., 1.);
        (blend(a, b, w), s + w * (t - s))
    }
    fn along(&self, length: f64, cursor: &mut usize) -> Node {
        while *cursor + 1 < self.points.len() && self.points[*cursor].1 < length {
            *cursor += 1;
        }
        let (a, s) = self.points[*cursor - 1];
        let (b, t) = self.points[*cursor];
        blend(a, b, ((length - s) / (t - s)).clamp(0., 1.))
    }
}

impl Surface {
    pub(in super::super) fn profile(&mut self, flow: &Bore, dt: f64) -> Vec<Node> {
        self.age += dt;
        let outer = Envelope::new(flow);
        let (air, first) = moments(flow);
        let mut scale = 0.;
        if air > 1.0e-12 && self.air > 0. {
            self.centre = first / air;
            scale = (air / self.air).min(1.).sqrt();
        }
        // The last air can vent within a single step. A material span
        // cannot collapse faster than the incident flow can cross it.
        // This constrains only the interface, never the gas or flux.
        scale = scale.max(self.scale - dt * self.rate);
        self.scale = scale;
        if scale == 0. {
            self.released += dt;
        }
        // Scaling both x and depth below the moving roof by the same
        // factor tracks void area up to the speed bound. The sides of the
        // cut have opposite orientation and carry no volume of their own.
        let (_, cut) = outer.cut(self.centre + scale * self.pocket[0].x);
        let n = flow.cells.len();
        let mut nodes = Vec::with_capacity(n + 1);
        let uniform = ramp(self.released / self.spread);
        let progress = self.age / self.handover;
        let transfer = ramp(progress);
        let drift = self.age * (-3. * progress).exp();
        let mut cursor = 1;
        for i in 0..=n {
            let mut p = if scale > 0. && self.left < i && i < self.right {
                let q = self.pocket[i - self.left - 1];
                let (mut roof, _) = outer.cut(self.centre + scale * q.x);
                roof.y -= scale * q.y;
                roof
            } else {
                // Redistribute the former pocket panels progressively
                // after closure. A uniform remesh at the last vent can
                // otherwise shift the entire crest by several metres.
                let at = if i <= self.left {
                    cut * i as f64 / self.left as f64
                } else if i >= self.right && self.right < n {
                    cut + (outer.length() - cut) * (i - self.right) as f64 / (n - self.right) as f64
                } else {
                    cut
                };
                let even = outer.length() * i as f64 / n as f64;
                outer.along(at + uniform * (even - at), &mut cursor)
            };
            // Carry position and velocity through the change of equations
            // over at most a gravity time of one cell. The depth-integrated
            // solution owns the flux throughout.
            if progress < 1. {
                let arriving = self.strike[i].add(self.velocity[i], drift);
                let u = p.p;
                p = blend(arriving, p, transfer);
                p.p = u;
            }
            nodes.push(p);
        }
        if scale > 0. {
            nodes[self.right] = nodes[self.left];
            if progress >= 1. {
                nodes[self.right - 1] = nodes[self.left + 1];
            }
        }
        // The rigid walls are fixed even at a fractional last step.
        nodes[0].x = 0.;
        nodes[n].x = n as f64 * flow.dx;
        let correction = (self.area - Node::area(&nodes)) / (nodes[n].x - nodes[0].x);
        for p in &mut nodes {
            p.y += correction;
        }
        nodes
    }
}
