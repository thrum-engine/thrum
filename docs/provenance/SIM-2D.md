# SIM-2D provenance

`crates/thrum-sim2d/src/bodies/` follows [Box2D 3](https://github.com/erincatto/box2d) by Erin Catto, written again in Rust on the
portable profile's `Number` and altered. Box2D is distributed under the MIT licence, whose notice is
[beside the port](../../crates/thrum-sim2d/BOX2D-LICENSE):

- `collide.rs`: the closest points of two segments, the axis of least overlap, the corner against a corner and the clipping of
  the incident edge, with a contact's features named so that they survive a change of the reference face.
- `solver.rs`: the soft step, with its coefficients of a contact's spring, the relaxing pass and the bounce at the end.
- `shape.rs`: the inertia of a capsule.

`crates/thrum-dynamics3d/src/step/solver.rs` has the same soft step in 3D, and its notice is that one. The pairs' order, the
islands, sleep, contacts as world state, floors that carry a body and everything else in both packages are this repository's own.

The notice was written down on 26 December 2026 without a network. Compare it with the `LICENSE` in Box2D's repository once.
