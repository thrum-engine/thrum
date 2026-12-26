# NPC provenance

`crates/thrum-npc/src/avoidance.rs` follows the [RVO2 Library](https://github.com/snape/RVO2) of the University of North Carolina
at Chapel Hill, written again in Rust on the portable profile's `Number` and altered. RVO2 is distributed under the Apache Licence
2.0, whose text is [beside the port](../../crates/thrum-npc/RVO2-LICENSE) with what RVO2's files say:

- The half-planes of a neighbour and of an isolated segment, and the three linear programs, are RVO2's.
- What a body's priority and distance do to its share, the gap that holds for one tick whatever else gives way, the lean to the
  right and the contact band are this repository's own.

`crowd.rs`, `steering.rs` and the rest of the package follow papers that they name, and no code.

The words of the notice were written down on 26 December 2026 without a network. Compare them with a file of RVO2 once.
