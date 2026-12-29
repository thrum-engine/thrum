# A lighthouse at sunset

Run `./dev scene examples/lighthouse` and use F1 to lower the Sun until you can see the lantern glow.
The other controls turn the Sun, orbit the tower and change the camera distance. For a windowless capture
follow the [starter](../starter/README.md#run-it) with `./dev scene examples/lighthouse`.

[The entry rule](src/rules.rs) sets the tower on the ground and scatters three rocks at its foot. Only the
tower takes [the painted material](assets/lantern.wgsl). The shader reads world height to choose a band,
the dark gallery, the glowing lantern or the roof. [The screen](src/lib.rs) owns the Sun and camera settings.
[The test](tests/it.rs) changes the view without changing the world digest.

[generate.py](generate.py) writes `assets/meshes/lighthouse.gltf` with the Python standard library. The tapered
tower rises twelve metres from its base to the gallery. The lantern room and conical cap sit above it.
The rock and white texture are copies of the [starter assets](../starter/README.md#asset-provenance).
