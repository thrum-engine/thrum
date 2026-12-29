# Stone circle at dawn

Seven rocks stand on end around a fallen eighth. The camera starts in the west, facing the rising Sun.
Run `./dev scene examples/stones` from the checkout. Use F1 to change the Sun or orbit the scene.
For a windowless capture follow the [starter](../starter/README.md#run-it) with `./dev scene examples/stones`.

[The entry rule](src/rules.rs) uses `Angle` and `Num` to place the rocks on a six-metre radius.
[The camera](src/lib.rs) uses `f32` to orbit the centre on each frame. Its [test](tests/it.rs) turns the
camera and checks that the world digest stays the same.

The rock and texture are copies of the [starter assets](../starter/README.md#asset-provenance).
