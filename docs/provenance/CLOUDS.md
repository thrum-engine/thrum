# CLOUDS provenance

This is CLOUDS's record of what it copied or translated, from where and under what licence, and the one to
keep current. It was first copied from `PROVENANCE.md` in CLOUDS's working folder,
`.evidence/CLOUDS/`. The `design-proof/` and `M1-` files it names are kept in that working folder.

The [convective front](../plans/CLOUDS/DESIGN.md#a-storm-moving-across-the-valley)
uses original Rust and WGSL. Comments in `crates/thrum-cloud-model/src/front/` and
the design name the references used for the model. The two Thrum profiles reuse the engine's own
cloud detail and atmosphere products. No external shader, sky image or
simulation data was copied.

M2 translates the local CPU weather rules to WGSL and implements the approved
Weather/Shade design. It copies no Broadsides file and adds no third-party asset.

M1 copies or translates no file from Broadsides, and introduces no third-party
code or asset. Its specialised CPU authority follows the approved Thrum design
and the local design sketches in `design-proof/README.md`.

The point phase implements equations 2, 5 and 7–10 of Jendersie and d'Eon's
[2023 supplemental](https://research.nvidia.com/labs/rtr/approximate-mie/publications/approximate-mie-supplemental.pdf),
read directly during implementation. The disc average is quadrature of that
normalised phase. No Broadsides Sun-disc spread rule is used. Beer and later-order
expected values come from the retained Thrum oracle, invoked by
`M1-optical-reference.py`, with its printed
values (`M1-optical-reference.txt`). No GPL or share-alike material was introduced.

No file from Broadsides is left. The 50 baked cloud volumes that the proving ground once placed by hand were deleted on
26 December 2026, when every scene came under one sky. `plume-profiles.bin` is Thrum's own, baked by
`crates/thrum-cloud-model/tools/bake_plumes.py`.

## Check the inputs to a sky picture

The six-stop Metal run in [the retained record](../../tests/v1-game/tests/fixtures/atmosphere-route-cost.json)
used Thrum's own [measurement source](../../tests/v1-game/tests/fixtures/atmosphere-route-cost.rs.txt).
It is a byte-for-byte copy of `examples/v1-game/examples/atmosphere_cost.rs` at
`611693cf2521492958d250ffd729e60d348b3cbc`, made before the engine repository moved. It is
evidence for the run, including its hitch during a time change. The current program also reports
the view volume. Run `python3 scripts/atmosphere_cost.py check --scene route` to verify the four
arms, six preset hashes, timing samples and investigations. Add `--output PATH` to check a fresh
record against the current source. Keep its exact source when retaining a new measurement.

For the Beer slab and far-air checks, run the independent integrations from the repository root
with NumPy 2.5.5. The first line of the retained slab table records the generator. Compare the
remaining lines and the whole far-air file. The separate report describes lookup error on the
chosen air table. It gives no bound on arbitrary viewpoints.

```sh
mkdir -p tmp/sky-reference
python3 scripts/reference/cloud/transport_fixture.py > tmp/sky-reference/slab.txt
tail -n +2 crates/thrum-clouds/tests/data/transport.txt | cmp - tmp/sky-reference/slab.txt
python3 scripts/reference/cloud/far_air_fixture.py > tmp/sky-reference/far.txt
cmp crates/thrum-render/tests/data/far_air.txt tmp/sky-reference/far.txt
python3 scripts/reference/cloud/air_reference.py > tmp/sky-reference/air.json
```

The Earth night table can be regenerated independently of those tests. Keep the candidate in
the same temporary directory and compare its bytes before using it.

```sh
cc -std=c17 -O3 scripts/generate_earth_night.c -lm -o tmp/sky-reference/night
tmp/sky-reference/night tmp/sky-reference/earth.rg16f
cmp crates/thrum-render/src/atmosphere/night/earth.rg16f tmp/sky-reference/earth.rg16f
```
