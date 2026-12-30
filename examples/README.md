# Examples

Games and scenes to read and to change. Each is one folder. `cargo play` in it opens the example, `cargo play --web` opens it
in Chrome, and `cargo play --offscreen` draws it with no window. You need [the tools for work on the
engine](../README.md#work-on-the-engine). To make a game of your own, start from [a template](../book/new.md) instead.

## On the public SDK

- **[rockfall](rockfall)** A whole game in one file: steer, dodge the falling rocks, and see what a rule and a frame function
  are.
- **[skylark](skylark)** A precision platformer with levels, sound, a menu, saves and tests, laid out as a finished 2D game
  is.
- **[horde-sweep](horde-sweep)** A figure swings through a horde, and shows how sprites, motes and a squash make a blow feel
  heavy.
- **[night-street](night-street)** A side-on street at night: lamps, an ember in the hand, a beam that sweeps and a strike of
  lightning in 2D.
- **[lamplight](lamplight)** Four places with nothing set but a sky and lamps, to see what the standard look does by itself.
- **[gunsmoke](gunsmoke)** A gun in a dim room and a rocket over a track: every burst, stream, tracer, trail and decal in
  motion.
- **[dale](dale)** A kilometre of hills from one function of heights, with four soils laid over them.
- **[meadow](meadow)** Grass, hay and flowers in the wind, seen on foot, on the run and from the air.
- **[woods](woods)** A wood by one call, with a river, a cabin and a kite, still and in a gale.
- **[valley](valley)** A lake to wade into and a river that carries leaves to it, from two calls to `pour`.
- **[storm](storm)** A yard beside a lake as a storm comes up and goes over: what is wet, what stays dry, and which fire
  lives.
- **[weather-battery](weather-battery)** Comprehensive weather test battery across clear, overcast, wind/sand, fog/mist,
  rain, thunderstorm, snow, freeze/melt, and continuous state transitions.
- **[town](town)** Two hundred houses with a lamp at every gate, and what a scene costs when most of it is out of sight.

## Small 3D scenes on the SDK

From the repository root, `./dev scene examples/<name>` also runs these SDK games. To exercise a renderer or platform
contract directly, start from an [engine scene](../docs/ENGINE-SCENES.md).

- **[starter](starter)** A courtyard in afternoon sun. Change the elevation and watch the shadow of the doorway.
- **[lighthouse](lighthouse)** An engine scene with a lamp of its own, sliders for the Sun and a camera that circles.
- **[stones](stones)** An engine scene of cooked meshes: a stone circle at dawn.

The programs that prove the engine are in [tests](../tests/README.md): they are written to be compared, not to be read.
