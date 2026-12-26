# Two agents that had never seen Thrum each made a game

We gave an agent an empty folder, the tool and its book, and asked for a game in 3D. The first made
[Rollaway](https://thrum-engine.github.io/play/rollaway/) in 36 minutes on 24 December. The second made [The Long
Corridor](https://thrum-engine.github.io/play/long-corridor/) in 102 minutes on the day after.

![On the left a marble rolls into a wall of crates high above the clouds. On the right a tall figure with a white mask stands in a red corridor, seen past a hand with a lantern.](two-strangers.webp "Rollaway and The Long Corridor as they were when their makers stopped.")

Both were Claude Opus 5.6, run in Claude Code. Each got one message and no other: nobody answered a question, looked at a
picture or wrote a line for it. The message said what a newcomer may use, which leaves out the engine’s source, asked for a
list of everything that got in the way, and described the game. This is all it said about the second game:

“‘The Long Corridor’: first person, at night, in a dark house of five rooms and a corridor. You carry a lantern that
lights the room you are in and sways as you walk. Three keys lie in different rooms, and the front door opens when you
have all three. Something walks the corridor on a round. It has a light of its own and steps you can hear through the
dark; if it sees you, you hear it, it comes, and being caught returns you to the start of the night. Doors open when you
use them and stop its sight. It has sound for steps, doors, keys and the thing, a small HUD, an ending, and it plays
with mouse and keys and with a pad.”

Somebody who knows an engine walks round its holes without noticing. A newcomer falls in. So we asked both to write down
every place where the engine or its book got in their way.

| | Rollaway | The Long Corridor |
|---|---|---|
| First picture | 7 minutes | 11 minutes |
| First run that could be won | 14 minutes | 30 minutes |
| All of it | 36 minutes | 102 minutes |
| Lines of Rust | about 940 | about 2,300 |
| Places where they stumbled | 19 | 23 |

**What went wrong.** The worst of the 42 said nothing. A model that stood in the level was never drawn. A phase of the
game that nobody had declared never began. “In an engine this strict everywhere else, silence reads as ‘my code is
wrong’”, the first one wrote to us. The model is drawn now, and the phase is refused by its name before the game starts.
Much of the rest of the list is mended too.

The second newcomer lost 25 minutes to our own tidying. The tool keeps compiled engines below a certain size, and it
threw away the one that was running the game, three times. It now keeps [every engine that is in
use](../../book/manifest.md).

**What they could not do.** Neither could hear its game, and neither could say whether it is fun. We have since set the sound
of The Long Corridor again, and mended a wall that flickered beside its doors. The copies here run on a newer engine than
the one they were made with.

A third newcomer comes next. It should meet none of these.
