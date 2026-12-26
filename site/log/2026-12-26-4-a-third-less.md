# A picture over the whole screen takes a third less time

A Mac with a 120 Hz screen gives a game 8.3 milliseconds for each picture. None of our four test scenes managed that
over the whole screen on the evening of 25 December. By the next morning one did, and the other three had come closer.

![A street at dusk with lit windows and twelve lamps.](a-third-less.webp "The street, one of the four. Its lamps throw shadows, and its road mirrors them.")

| Scene | On 25 December | On 26 December |
|---|---|---|
| A yard by day | 12.6 ms | 7.7 ms |
| A small town of 5,000 things | 14.1 ms | 8.9 ms |
| A street with twelve lamps | 18.2 ms | 12.0 ms |
| A room with four lamps | 21.4 ms | 13.5 ms |

Milliseconds of the graphics chip for one picture, on an M3 Max, over its whole screen of 3456 by 2234. The scene is
worked out at 2304 by 1490 and made sharp from there. The three slower scenes run at 60 pictures a second, evenly.

Most of the gain has one source. Four pixels side by side nearly always see the same surface, so what is slow to look up
is looked up once for all four. Where they lie on different things, each does its own work as before. We also stopped
using Apple’s own upscaler where ours does the same work without making the chip wait.

**What went wrong.** The four had shared too much. A second agent watched brushed metal while the camera moved, and saw
it pulse with every fourth picture. Four pixels had been following one mirrored ray by turns. Now each follows its own.
We had thought that this would cost us some of the gain, and it turned out to be faster too.

The yard keeps its 120 when the Mac has nothing else to do, with 4 pictures of 2,400 late. While the Mac compiles
something beside it, 87 to 285 are late.
