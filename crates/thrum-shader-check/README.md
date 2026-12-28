# thrum-shader-check

The cooker, game and command line read the same WGSL declarations. Native checks validate the function and
its entry stage with Naga. Browser builds keep the input layout and map compiler messages back to the file.
The renderer checks the reserved names against its composed shaders.
