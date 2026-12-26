### A picture

Milliseconds of the graphics chip for one picture at 1920 by 1080, with everything on. At 8.3 the screen gets 120 a second, and at 16.7 it gets 60.

| Scene | On the Mac | In Chrome | Measured |
|---|---|---|---|
| A yard by day | 6.4 | 5.6 | 26 Dec 2026 |
| A street with twelve lamps | 9.3 | 9.0 | 26 Dec 2026 |
| A room with four lamps | 10.3 | 11.8 | 26 Dec 2026 |

The whole of that Mac's own screen has more points. Drawn at two thirds of its size there, the yard takes 7.7 ms and holds 120 on a Mac that does nothing else. The street takes 12.0 and the room 13.5, so they settle at an even 60 (26 Dec 2026). A game that can't keep up gives way in small steps and holds its rate.

### A change

From saving a file to seeing it, as the middle of many tries.

| What you change | You see it after | Measured |
|---|---|---|
| A rule of the game | 0.5 s | 24 Dec 2026 |
| A colour or a light | 0.1 s | 24 Dec 2026 |
| A rule, in Chrome | 2 to 6 s | 24 Dec 2026 |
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
