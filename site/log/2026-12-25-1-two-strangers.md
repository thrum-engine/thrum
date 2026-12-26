# Two agents that had never seen Thrum each made a game

We gave an agent an empty folder, the tool and its book, and asked for a game in 3D. The first one made
[Rollaway](https://thrum-engine.github.io/play/rollaway/) in 36 minutes on 24 December. The second made [The Long
Corridor](https://thrum-engine.github.io/play/long-corridor/) in 102 minutes on the day after.

![On the left a marble rolls into a wall of crates high above the clouds. On the right a tall figure with a white mask stands in a red corridor, seen past a hand with a lantern.](two-strangers.webp "Rollaway and The Long Corridor as they were when their makers stopped.")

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

A third newcomer comes next. It should meet none of these.
