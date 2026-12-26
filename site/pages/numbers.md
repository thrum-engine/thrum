### A frame

Milliseconds of the graphics chip for one frame, which we also call a picture, at 1920 by 1080 and with everything on. At 8.3 the screen gets 120 a second (120 fps), and at 16.7 it gets 60.

| Scene | On the Mac | In Chrome | Measured |
|---|---|---|---|
| A yard by day | 6.4 | 5.2 | 26 Dec 2026 |
| A street with twelve lamps | 9.2 | 6.7 | 26 Dec 2026 |
| A room with four lamps | 9.8 | 7.6 | 26 Dec 2026 |

The whole of that Mac's own screen has more points. Drawn at two thirds of its size and stretched over it, the yard takes 7.7 ms, the street 11.5 and the room 12.7 (26 Dec 2026, off-screen). With the costly parts of the picture turned down the yard kept 120 a second for 20 seconds, with 4 frames of 2,400 late. The other two are too slow for that and are meant to settle at an even 60. Nobody has timed a minute of them on the screen itself yet.

A game that can't keep up gives way in small steps: first it is drawn a little smaller, and then its costly parts get plainer.

### A change

From saving a file to seeing it in the running game, as the middle of many tries.

| What you change | You see it after | Measured |
|---|---|---|
| A shader of your game | 0.1 s | 24 Dec 2026 |
| A house, moved in the level's file | 0.5 s | 26 Dec 2026 |
| A line of Rust in a small 2D game | 0.5 s | 24 Dec 2026 |
| A line of Rust in a 3D game, a colour or a light too | 1.1 s | 26 Dec 2026 |
| A line of Rust, in Chrome | 2 to 6 s | 24 Dec 2026 |
| Nothing: a new game's first picture | 1.7 s | 24 Dec 2026 |
| Nothing: the first game on a Mac, which builds the engine | 3 to 5 minutes | 24 Dec 2026 |

### A crowd

People who find their way through a town and notice one another, for one tick of the rules.

| How many | On the Mac | In Chrome | Measured |
|---|---|---|---|
| 200 | 0.4 ms | 0.5 ms | 24 Dec 2026 |
| 2,000 | 3 ms | 4 ms | 24 Dec 2026 |
| 10,000 | 15 ms | 20 ms | 24 Dec 2026 |

The scenes are `examples/lamplight` in the repository, and `docs/PAIRED-TIMING.md` there says how a picture is timed. The scripts that measured the rest are under `scripts/`.
