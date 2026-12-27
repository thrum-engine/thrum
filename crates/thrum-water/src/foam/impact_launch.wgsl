// The same water parcel can launch from the transported foam simulation
// or directly from a contact on still water.
fn impact_launch(r: f32, impulse: f32, work: f32) -> vec3f {
    // Estimate a speed from a hemisphere of affected water. A small,
    // fast impact can have a tall jet but cannot cover a broad area.
    let mass = 1000.0*2.0943951*r*r*r;
    // J²/(2E) recovers the delivered mass for a falling parcel.
    // Overlapping arrivals share the spray of one displaced volume.
    let fill = min(1.0, impulse*impulse / max(1.e-12, 2.0*work*mass));
    // Resolve the displaced volume even when the wave solver
    // spreads the impulse over a larger footprint. Let it share
    // its energy with an equal mass of the surrounding water.
    let scale = pow(fill, 1.0/3.0);
    let opening = r * scale;
    let kick = min(8.0, sqrt(work / max(0.0001, mass*fill)));
    // The crown already scales with its radius. Distribute the
    // projected area over the fixed population of spray parcels.
    let coverage = 1.0 - exp(-opening*opening / (0.14*0.14));
    let opacity = coverage * smoothstep(0.28, 1.8, kick);
    return vec3f(opening, kick, opacity);
}
