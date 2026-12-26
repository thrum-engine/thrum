# A frame over the whole screen takes a third less time

At 120 frames a second a game has 8.3 milliseconds for each. None of our four test scenes was that quick over the whole
screen of our Mac on the evening of 25 December. By the next morning one was, and the other three had come closer.

![A street at dusk with lit windows and twelve lamps.](a-third-less.webp "The street, one of the four. Its lamps throw shadows, and its road mirrors them.")

| Scene | On 25 December | On 26 December |
|---|---|---|
| A yard by day | 12.6 ms | 7.7 ms |
| A small town of 5,000 things | 14.1 ms | 8.9 ms |
| A street with twelve lamps | 18.2 ms | 12.0 ms |
| A room with four lamps | 21.4 ms | 13.5 ms |

Milliseconds of the graphics chip for one frame, on an M3 Max, over its whole screen of 3456 by 2234. The scene is
worked out at 2304 by 1490 and stretched over the screen. We timed it off-screen, with nothing else drawing.

Most of the gain has one source. Four pixels side by side nearly always see the same surface, so what is slow to look up
is looked up once for all four. Where they lie on different things, each does its own work as before. We also stopped
using Apple’s own upscaler where ours does the same work without making the chip wait.

**What went wrong.** The four had shared too much. A second agent watched brushed metal while the camera moved, and saw
it pulse with every fourth frame. Four pixels had been following one mirrored ray by turns. Now each follows its own.
We had thought that this would cost us some of the gain, and it turned out to be faster too.

**What it does not show yet.** We also let the yard run at 120 for 20 seconds, off-screen and with the costly parts of the
picture turned down. 4 frames of 2,400 were late, and 87 to 285 while the Mac compiled something beside it. Nobody has
timed it on the screen itself. The other three scenes are too slow for 120, and are meant to settle at an even 60.

Later on 26 December the shadows of lamps came to cost less too. The street now takes 11.5 ms and the room 12.7.
