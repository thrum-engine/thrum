# Give a game sound

Sound is on by default. A game plays its sounds on the Mac, in Chrome and on the iPhone simulator. Put
recordings under `assets/` and the tool cooks them with the rest of the game's art. Nobody has to be there to hear
it: [`thrum listen`](#listen-to-the-game) says how loud it is, what clips, what was heard and what hid it.

To try a finished arrangement with no assets of your own, start with [a walk to a bell tower](#compose-a-soundscape).
To inspect an existing sound, [read the spectrogram](#read-the-spectrogram).

## Add sounds and music

Save a `.wav` or an `.ogg` anywhere under `assets/`. `thrum check --cook` cooks it and writes a constant into
`src/art.rs`, so `assets/sounds/hit.wav` becomes `art::sounds::HIT`. `thrum run` and `thrum shot frame.png` do so
too. Without `--cook`, `thrum check` only checks that `src/art.rs` is current, and refuses with T0612.

Music is streamed, and it may have up to four layers that play in step. Put the layers' recordings in one
folder and a small file beside them that names them in order:

```text
assets/music/calm.wav
assets/music/hunt.wav
assets/music/boss.wav
assets/music/night.music.ron
```

```ron
Music(loop_from: 8.0, layers: ["calm.wav", "hunt.wav", "boss.wav"])
```

`loop_from` is the second the track loops back to when it ends, and `loop_from: 0.0` loops the whole
track. Leave it out for a track that plays through once and is then silent, such as a sting at the end
of a level. A track goes round without a click if its last moment leads into the one it goes back to, so
cut the recording there. A track of one recording leaves out `layers` and names the recording after itself:
`assets/music/dusk.music.ron` plays `assets/music/dusk.wav`. The catalog gets `art::music::NIGHT`, and
one constant for each layer, `art::music::night::CALM`, `art::music::night::HUNT` and
`art::music::night::BOSS`, numbered in the file's order.

A layer that names a recording that is not there fails `thrum check` with the name it meant. Saving a new
recording while the game runs changes what plays next: the next hit plays the new hit, and the music changes
in place. A change to a track's list of layers changes the game's constants, so `thrum run` rebuilds the game
and starts it again, and the old game keeps its old music until then.

The examples in this chapter spell out what `src/art.rs` would hold, so each one stands alone.

## Start before you have recordings

A game without a single recording can still knock, step and creak. Save a small file that ends in `.standin.ron`
where the recording will be, and the tool computes the sound:

```ron
Knock(weight: 0.8, hardness: 0.3)
```

As `assets/sounds/knock.standin.ron` that is `art::sounds::KNOCK`, like any other sound. Every knob may be left out,
so `Knock()` is a file too.

| Stand-in | Knobs |
|---|---|
| `Knock(..)` | `weight`, from a tap on a box to a fist on a door, and `hardness`, from cloth to bare wood |
| `Step(..)` | `weight`, and `softness`, from stone to grass |
| `Creak(..)` | `seconds`, and `pitch`, from a floorboard to a small hinge |
| `Click(..)` | `pitch`, and `hardness`, from a rubber key to a steel latch |
| `Chime(..)` | `hz`, and how many `seconds` it rings |
| `Sweep(..)` | `from_hz` to `to_hz` (30 to 12000), `seconds` (0.05 to 8), `crest` for when it peaks, `noise` from pure tone to rushing air |
| `Motor(..)` | `hz` from 25 to 500, `load` for the strength of the pulses, and `whine` for the gears. Loops |
| `Friction(..)` | `roughness` for the surface and `slip` from rolling to sliding, zero by default. Loops |
| `Hum(..)` | `hz`, and `roughness`, from a transformer to an engine. It loops without a seam |
| `Gust(..)` | `gusts`, how much the wind swells, and `howl`, how much it whistles. It loops without a seam |

Frequency is in Hz and duration in seconds. Other knobs go from 0 to 1. `take` makes another of
the same kind, so four steps are `Step(take: 1)` to `Step(take: 4)` in four files, for `play_any`.

Try `Sweep(from_hz: 730.0, to_hz: 1650.0, seconds: 0.096, crest: 0.1, noise: 0.035)` for a drop.
Reverse the direction, lengthen it and raise the noise for a heavy cloth swinging past. The pitch changes
at a steady rate in octaves. The cooker makes a recording once, so a sweep costs the same to play as a clip.

A stand-in tells you that something is heard, where and when. It isn't what a finished game sounds like, and it doesn't
pretend to be: `thrum check` names every sound that is still one, and so does an export. Save `knock.wav` beside
`knock.standin.ron` and the recording takes its place, with no change to the code. Then delete the stand-in.

### Bring in a recording

[Get art and sound](art.md) names the places with free recordings, and their licences. A phone in a quiet room does for
doors, steps, cloth and switches. Any `.wav` or `.ogg` will do, at any rate, and the cook brings it to 48 kHz.

Before you save one into the game:

- Cut the silence before the sound. Fifty milliseconds of it make a shot feel late.
- Use one channel for anything with a place in the world. Two are for music and for a sound heard as it is.
- Keep three to six takes of whatever repeats, such as steps and hits, and play them with `play_any`.
- Record the licence and the page it came from beside your sources.

`thrum listen assets/sounds/knock.wav` then says what is wrong with the file by itself: that it clips, starts late, is on
one side alone, or is so quiet that no volume in the game will save it, with how much louder it can be made.

## Play a sound when something happens

A rule says what happened with an event, and a frame function plays its sound. A frame function runs for
this screen only, so a sound is never played twice for one event, even when a match confirms what this
machine predicted.

```rust
use thrum::prelude::*;

const HIT: SoundAsset = SoundAsset::new("sounds/hit");
const CLICK: SoundAsset = SoundAsset::new("sounds/click");

#[derive(Event)]
struct Hit {
    at: Vec2,
}

fn arena(scene: &mut Scene) {
    scene.each_frame(hits);
}

fn hits(hits: Events<'_, Hit>, mut audio: Audio<'_>) {
    for hit in hits.read() {
        // Placed sounds fall off with distance from the camera and pan to their side.
        audio.play(HIT).at(hit.at).radius(20.0).pitch_between(0.9, 1.1);
    }
}

fn menu_click(mut audio: Audio<'_>) {
    // A sound with no place is heard as it is.
    audio.play(CLICK).volume(0.6);
}
```

`audio.play` returns a `PlaySound`, and each of its methods refines the play already said: `at` places
it, `radius` says how far it carries, `volume` and `pitch` set it, and `pitch_between` picks a pitch
between two values on this screen so repeated hits differ. A placed sound with no `radius` carries
`HEARD_WITHIN`, 32 world units. `radius(f32::INFINITY)` carries everywhere at full volume and still comes from
its side.

A footstep or a shot sounds false when the same recording repeats. `audio.play_any(&TAKES)` picks one of several
recordings, and never the same one twice running.

For a walking figure, [read each foot as it lands](acting.md#hear-every-step). A `Footstep` gives
the speed, landing speed and position. Its `Underfoot` gives the layer, soil and supporting entity.
Use these to choose the takes and gain. A boot on metal can ring over a quiet cloth rustle on every step.

A sound played many times at once can be held to a number of voices. A play asked for while that many
are sounding is dropped, and one asked for after a voice ends plays. `limit(0)` turns a sound off.

```rust
use thrum::prelude::*;

const SPARK: SoundAsset = SoundAsset::new("sounds/spark");

fn sparks(mut audio: Audio<'_>) {
    for x in [-3, 0, 3] {
        audio.play(SPARK).at(vec2(x, 0)).limit(4);
    }
}
```

One bump can produce many contacts. Call `.cooldown(seconds(0.08))` on a play to let the first
request through and skip repeats from the same `play` or `play_any` call for 80 milliseconds.
Use `.cooldown_for(source, seconds(0.08))` to let two objects hit at once. The clock runs in
screen time and starts on request, even if a wall or distance makes the sound inaudible.
An omitted source means zero. A zero interval always lets a play through.

```rust
use thrum::prelude::*;

fn bump(audio: &mut Audio, source: u64, at: Vec3, takes: &[SoundAsset], strength: f32) {
    audio.play_any(takes).at(at).volume(strength.clamp(0.0, 1.0))
        .pitch_between(0.94, 1.06).cooldown_for(source, seconds(0.08)).limit(3);
}
```

All the takes at this call site share the timer for that source. A skipped request leaves the next
random choice alone. The voice limit still counts each recording separately. For a sustained
scrape, make the first impact a play and follow the rubbing with a continuous layer.

## Compose a soundscape

Start with what a player should hear and which facts the game already has. A rule says a door opened.
A frame function chooses a latch, a hinge and the new balance of the air on either side.

| What the game knows | What to use | What you might hear |
|---|---|---|
| An event happened | `SoundCue` and `Audio::cue` | A boot lands, a shield breaks, a menu accepts a choice |
| A sound continues | `SoundLayer` and `Audio::layer` | A lamp buzzes, a hearth crackles, a crowd murmurs |
| A value changes | `Audio::blend`, `Audio::pitched_blend` | A storm builds, magic charges, an engine speeds up |
| Something happens occasionally | `Audio::scatter` and `PlaySound::around` | Drops in a cave, calls in a forest, sparks in a workshop |
| Someone moves between places | `SoundZone::weight`, `Acoustics` | The street recedes and the hall rings |
| One thing needs attention | `SoundEnvelope::follow` | The crowd quiets under speech and returns gently |

Try all six without downloading any sounds.

```sh
thrum new bellhouse --template soundscape
cd bellhouse
thrum listen --for 14 --out target/walk.wav
thrum listen --for 14 --only cue:steps --out target/steps.wav
thrum listen --for 14 --only layer:air --out target/air.wav
```

Walk in from the meadow. Hear the latch near four seconds, the change underfoot and the bell near ten.
In `src/rules.rs` the walker gives a position, the surface and events. In `src/screen.rs` the room changes
around that position. Change a recipe in `assets/sounds/`, repeat the walk and compare the same moments.
The supplied `audio.json` lets Thrum Studio check the mix and render seven solos. The game runs without Studio.

### Name what happened

Use the same name for all the takes of one event. Give each actor a stable source number when
two actors can do it at once. The name survives a change of surface or recording.

```rust
use thrum::prelude::*;

const STEPS: SoundCue = SoundCue::any("steps", &[
    SoundAsset::new("sounds/gravel_a"), SoundAsset::new("sounds/gravel_b"),
]).pitch_between(0.93, 1.07).cooldown(Seconds::lit(0.06));

fn landed(audio: &mut Audio, actor: u64, foot: Vec3, weight: f32) {
    audio.cue(STEPS.source(actor)).at(foot).volume(weight).radius(15.);
}
```

The next choice avoids the last recording chosen under this name when another take is available.
A cue's cooldown spans the functions that ask for the same name and source. For a layered strike,
give the impact and ring the same name and leave the cooldown at zero so both play. Trigger the pair
from one event. Add `.limit(3)` to cap overlapping voices of a recording.

### Let a place change the sound

Here a game gives the listener's position to both the mix and the zone. Call `shelter` from the
frame function that knows the listener's position. Give the scene `scene.acoustics(Acoustics::open())`
before using `Screen<Acoustics>`.

```rust
use thrum::prelude::*;

const DROPS: SoundCue = SoundCue::new("drops", SoundAsset::new("sounds/drop"))
    .pitch_between(0.7, 1.25);

fn shelter(audio: &mut Audio, room: &mut Acoustics, ear: [f32; 3]) {
    let cave = SoundZone::from_corners([-5., 0., -9.], [5., 7., 0.]).fade(2.4);
    let inside = cave.weight(ear);
    audio.listen_from(ear, [1., 0., 0.]);
    *room = Acoustics::cave().echo(inside);
    audio.blend("air", inside, &[
        (0., SoundAsset::new("sounds/wind")), (1., SoundAsset::new("sounds/air")),
    ]);
    if inside > 0.0 {
        audio.scatter(DROPS, seconds(0.5), seconds(3.0))
            .around([0., 0.1, -4.], 3.7).volume(0.25 * inside).radius(17.);
    }
}
```

`SoundZone::around(centre, radius)` gives a disc or sphere. `from_corners` gives a rectangle or box.
Both are one inside. Outside, `fade(distance)` eases the weight to zero in world units. The default is
a hard edge. The zone only returns a number. For overlapping zones decide whether to take the stronger
one, blend the two, or use one for weather and another for echo.

Call `scatter` each picture for as long as that source is active. The first call per name and source
wins across split screens. The wait before the first sound and between sounds is repeatable. Both
intervals must be positive and ordered. Use equal intervals for a steady clock. Pausing holds it,
a hitch starts at most one play and a missing request ends it. `around` spreads each play over a
disc, in XY for 2D and XZ at fixed height for 3D. `at` fixes the position instead.

## Drive a soundscape from play

Use `Audio::layer` for one continuous recording, `Audio::blend` for a change of texture and
`Audio::pitched_blend` when you know the speed of each recording. Say them each picture. The mixer
keeps the cursor for the same name, source, band and clip. Stop saying a layer to release it.
A pause holds the loops. This needs no extra entities.

For a small motor, save these files under `assets/sounds/`. Change one number and hear the result
before the game runs with `thrum listen assets/sounds/idle.standin.ron --out target/idle.wav`.
Use a fresh output name each time. Keep previews out of assets so they never replace the stand-ins.

| File | Contents |
|---|---|
| `idle.standin.ron` | `Motor(hz: 80.0, load: 0.2, whine: 0.1)` |
| `pull.standin.ron` | `Motor(hz: 140.0, load: 0.75, whine: 0.3)` |
| `rush.standin.ron` | `Motor(hz: 240.0, load: 1.0, whine: 0.5)` |
| `roll.standin.ron` | `Friction(roughness: 0.35)` |
| `slide.standin.ron` | `Friction(roughness: 0.35, slip: 1.0)` |

Here is a six-second audition. Register `scene.each_frame(drive)` in a 2D scene with the camera at the origin and run
`thrum listen --for 6`. The motor rises, the tyres break away, then both settle. In play use the
vehicle's firing frequency for the motor, wheel slip for the squeal and ground contact for road volume.
A wheel in the air should stop making road noise even when the motor is racing. The audition
separates the two textures a little in stereo. For a passing car put both at the vehicle.

```rust
use thrum::prelude::*;

const MOTOR: [(f32, SoundAsset); 3] = [
    (80.0, SoundAsset::new("sounds/idle")),
    (140.0, SoundAsset::new("sounds/pull")),
    (240.0, SoundAsset::new("sounds/rush")),
];
const ROAD: [(f32, SoundAsset); 2] = [
    (0.0, SoundAsset::new("sounds/roll")),
    (1.0, SoundAsset::new("sounds/slide")),
];

fn drive(mut audio: Audio, frame: Frame, mut skid: Screen<SoundEnvelope>) {
    let t = frame.in_scene();
    let speed = (t / 4.0).min((6.0 - t) / 2.0).clamp(0.0, 1.0);
    let slip = if (3.4..4.2).contains(&t) { 1.0 } else { 0.0 };
    let scrape = skid.follow(slip, seconds(0.04), seconds(0.24), frame);
    let motor = SoundLayer::new("drive").volume(0.78)
        .at(vec2(-0.4, 0)).radius(f32::INFINITY);
    audio.pitched_blend(motor, 80.0 + 160.0 * speed, &MOTOR);
    let tyres = SoundLayer::new("tyres").volume(0.86 * speed.sqrt())
        .pitch(0.75 + 0.6 * speed).at(vec2(0.4, 0)).radius(f32::INFINITY);
    audio.blend(tyres, scrape, &ROAD);
}
```

- **Choose anchors.** Give the recordings in strictly increasing order with finite values.
  A blend holds the outer recordings beyond the ends. At most two neighbours play. Halfway between
  them each gets about 0.707 gain, so unrelated recordings keep their combined power. Similar tones
  can reinforce or cancel. Listen across the handover and leave headroom.
- **Match pitch.** A pitched blend needs positive anchors. At 120 Hz the 80 Hz loop runs at 1.5
  and the 140 Hz loop at about 0.86. Use the same units on both sides. Keep successive anchors
  within a factor of two. Thrum limits the final pitch to 0.5 through 2. A nonfinite control selects
  the first recording. For wind, crowd size or an open door, a plain blend keeps the recorded pitches.
- **Place each source.** Add `.source(2).at([3.0, 1.0, -6.0]).radius(20.0)` to the layer.
  A `Spot3d` follows a model. Walls muffle placed loops unless you override them with `.muffled(..)`.
  For a pass, `.doppler(20.0)` means closing by 20 metres per second. Use a negative speed going away.
  It is a pitch shift from the supplied speed, independent of camera motion.
- **Share a room.** A plain name such as `audio.layer("wind", WIND)` uses source zero.
  Each name and source plays once across split views. The first screen to say it wins, and within
  that screen the last call wins. Give two vehicles distinct stable source numbers even for the same clip.
- **Shape the mix.** A `SoundEnvelope` starts at zero and takes the given attack and release times to
  cover 90 percent of a rise or fall. Call `follow` once per picture for each signal. For dialogue,
  follow a speaking flag with fast attack and slow release and multiply a bed by `1.0 - 0.6 * speech`.
- **Check the result.** `game.screen().sound_layer("drive", 0)` returns the last requested bands
  in bank order. Check actual loudness and masking with [the recording](#listen-to-the-game).
  Solo a suspect clip with `thrum listen --for 6 --only sounds/pull` and repeat the same route.
  To hear the motor change between clips, use `thrum listen --for 6 --only layer:drive`.

### Give a place a changing bed

A sheltered courtyard can use the same controls. Here `open` is the fraction of a gate that stands
open. Put the busy crowd on the other side. The closed gate dulls the voices. This example
supplies that muffling itself because the moving gate belongs to the game. With a fixed wall and
a level that declares it, leave off `.muffled(..)` for the automatic wall test.

```rust
use thrum::prelude::*;

fn courtyard(audio: &mut Audio, gate: Vec3, open: f32, guests: u16) {
    let square = SoundLayer::new("market").at(gate).radius(30.0)
        .volume(0.35 + 0.4 * open).muffled(0.9 * (1.0 - open));
    audio.blend(square, f32::from(guests), &[
        (0.0, SoundAsset::new("air")),
        (6.0, SoundAsset::new("voices")),
        (25.0, SoundAsset::new("crowd")),
    ]);
}
```

## Give a thing its own sound

A `Sound` on an entity loops while the entity exists and is enabled, and follows it as it moves. It waits
while the game is paused. `Shown<Sound>` turns one entity's sound up, down or off on this screen. Say it
each frame, as the engine's speed does here. `of(entity)` returns a `ShownSound`, whose `volume`,
`pitch` and `off` take the place of the sound's own for this picture. Use `shown.of(entity).clip(GRAVEL).at(point)`
to replace the recording and move its origin for this picture. The radius stays the same.

```rust
use thrum::prelude::*;

const ENGINE: SoundAsset = SoundAsset::new("sounds/engine");

#[derive(Component)]
struct Car {
    speed: Num,
}

fn car() -> impl Spawn {
    (Transform2d::at(0, 0), Car { speed: num(0.0) }, Sound::looping(ENGINE).radius(14))
}

fn engines(cars: Query<'_, (Entity, &Car)>, mut shown: Shown<'_, Sound>) {
    for (entity, car) in &cars {
        let speed = car.speed.to_i32() as f32;
        shown.of(entity).volume(0.3 + speed * 0.05).pitch(0.8 + speed * 0.04);
    }
}
```

## Hear a 3D scene

```rust
use thrum::prelude::*;

const SHOT: SoundAsset = SoundAsset::new("sounds/shot");
const STEPS: [SoundAsset; 2] = [SoundAsset::new("sounds/step_1"), SoundAsset::new("sounds/step_2")];
const ROCK: Layer = Layer::new("rock");

#[derive(Event)]
struct Step {
    at: Vec3,
}

#[derive(Event)]
struct Bang {
    at: Vec3,
}

#[derive(Component)]
struct Engine {
    covered: bool,
}

fn quarry(scene: &mut Scene) {
    scene.acoustics(Acoustics::valley().walls(ROCK));
    scene.each_frame(noises);
}

fn noises(
    steps: Events<'_, Step>,
    bangs: Events<'_, Bang>,
    engines: Query<'_, (Entity, &Engine)>,
    mut shown: Shown<'_, Sound>,
    mut audio: Audio<'_>,
) {
    for step in steps.read() {
        audio.play_any(&STEPS).at(step.at).radius(15.0).pitch_between(0.95, 1.05);
    }
    // A shot across the valley arrives late, and the slopes answer it.
    for bang in bangs.read() {
        audio.play(SHOT).at(bang.at).radius(900.0).travels();
    }
    // Each engine has a `Sound`, and sometimes a hood over it.
    for (entity, engine) in &engines {
        shown.of(entity).muffled(if engine.covered { 0.7 } else { 0.0 });
    }
}
```

In a 3D scene `at` takes a `Vec3`, three numbers for a place only this screen knows, or a
`Spot3d::on(gun, MUZZLE)` for a point of a model, and a `Sound` on an entity follows its `Transform3d`.
By default the camera hears, and a shake or a kick does not move what is heard. Without a word from
you a sound falls off with distance, comes from its side, loses treble as it gets farther away, and is
muffled while the level stands in between. The 48 loudest loops within reach sound at once, where a 2D
scene has 16.

- Every layer of the level muffles. `.walls(ROCK)` names the ones that do, so glass and hedges let sound through.
  A shut [door](doors.md) takes 0.7 of what sounds behind it, and less as it opens.
- `.muffled(0.7)`, on a play or a `Shown<Sound>`, takes the place of what the level says; 0 is clear. Use it for a
  crate or anything else that is an entity, which the level does not know.
- `.travels()` makes a sound arrive late, as thunder does: 343 metres take a second. At most 128 wait at once, and
  they go with the scene. One played at more than twice its radius is out of range at once.
- A scene that does not say `scene.acoustics` is open, with every layer a wall and no echo. `Screen<Acoustics>` changes
  it while a scene that says it runs.

### Put the listener in the seat

An overhead race camera can follow the whole circuit while the player hears from the car.
Call `audio.listen_from` each picture with the listener's position and a vector pointing to its right.
In a flat scene use zero for both Z coordinates. The last valid call on each screen applies to its
whole picture, even sounds requested earlier. A zero direction or nonfinite coordinate returns
false and leaves the previous choice alone. Skip the call to return to the camera.

```rust
use thrum::prelude::*;

fn ride(mut audio: Audio) {
    // The cockpit is at the origin and looks along negative Z.
    audio.listen_from([0., 0., 0.], [1., 0., 0.]);
    audio.layer(SoundLayer::new("vent").at([0.6, 0., -0.5]), SoundAsset::new("sounds/air"));
}
```

With two views, let each one choose its own listener. For a shared dashboard mix, use the same
listener in both and put each motor a little to its own side. Walls, rain and distance use the
listener's position, so keep its coordinates in the same space as the sounds.

## Give a place its echo

```rust
use thrum::prelude::*;

#[derive(Resource)]
struct Ground {
    indoors: bool,
}

fn farm(scene: &mut Scene) {
    scene.acoustics(Acoustics::valley().size(150));
    scene.each_frame(indoors);
}

fn indoors(ground: Res<Ground>, mut place: Screen<Acoustics>) {
    *place = if ground.indoors { Acoustics::room() } else { Acoustics::valley().size(150) };
}
```

| Place | What comes back |
|---|---|
| `Acoustics::open()` | Nothing |
| `Acoustics::room()` | A furnished room of six metres: short and close, half a second |
| `Acoustics::hall()` | A hall or a church, two seconds |
| `Acoustics::cave()` | Loud, dull and long, three and a half seconds |
| `Acoustics::valley()` | The first slope after 0.7 seconds, then the others from their own sides, each duller |

- `.echo(0.5)` makes it half as loud, and `.echo(0.0)` silences it.
- `.size(150)` is how many metres off the nearest wall or slope is, up to 170. The first echo comes when a sound has
  gone there and back, 343 metres in a second, and a larger place rings for longer.
- Every sound with a place echoes, loops too. One without a place, such as a menu's click, stays dry. A far shot is
  mostly echo, as it is outdoors.
- A change takes half a second, so walking through a door needs no care.
- The place is yours to say. The engine does not measure the level.

## Make the music follow the fight

The music is this screen's: a frame function says the track and each layer's volume, every frame. A change
of track cross-fades over `fade` seconds, and saying the same track again does nothing. Every layer starts
at full volume, and a layer's change of volume takes the same fade.

```rust
use thrum::prelude::*;

const NIGHT: MusicAsset = MusicAsset::new("music/night", &["calm", "hunt", "boss"]);
const HUNT: MusicLayer = MusicLayer::new("music/night", 1);
const BOSS: MusicLayer = MusicLayer::new("music/night", 2);

#[derive(Resource, Default)]
struct Fight {
    enemies: u32,
    boss: bool,
}

fn score(fight: Res<'_, Fight>, mut music: Screen<'_, Music>) {
    music.track = NIGHT;
    music.fade = 1.5;
    music.layer(HUNT, if fight.enemies > 0 { 1.0 } else { 0.0 });
    music.layer(BOSS, if fight.boss { 1.0 } else { 0.0 });
}
```

Say `music.track = MusicAsset::SILENCE` to fade the music out.

## Let the player set the volume

The volumes are an option of the player's, `Mix`, kept on this machine across a restart and never part of the
world. It has `master`, `music` and `effects`, from 0 to 1, and starts at 1, 0.8 and 1.
[The options menu](menus.md#give-the-game-its-options-menu) has a page for it, and it is on the tools page.
A menu of your own draws the page with `options.sound(ui)` or sets a volume through `Screen<Mix>`. A change is
heard in the same picture.

```rust
use thrum::prelude::*;

fn quiet(mut ui: Ui<'_>, mut mix: Screen<'_, Mix>) {
    ui.modal("Radio", |ui| {
        ui.slider("Music", &mut mix.music, 0.0..=1.0).step(0.1);
        if ui.button("Silence").clicked() {
            mix.master = 0.0;
        }
    });
}
```

A rule can't take `Screen<Mix>`: the compiler refuses it, since the mix belongs to one screen.

## Listen to the game

```sh
thrum listen
thrum listen --for 30 --scene Cellar
thrum listen --plan walk.json
```

`thrum listen` plays the game without a window, a picture or a loudspeaker, much faster than it lasts, and says what a
player would have heard. `--plan` presses keys meanwhile, as it does for [a film](run.md#film-what-a-player-does), and `--take` or `--replay` plays
a turn that was kept, from its first tick to its last. It answers with a WAV file, a picture and this:

```text
20.0 s at -22.0 LUFS in all. The loudest moment is -17.6 LUFS at 16.2 s, and the true peak -5.2 dBTP.

Heard, the loudest first (LUFS):
  -17.3  music/night: calm all the time, in the middle: clear
  -25.4  sounds/heavy_2 x6 from 2.5 to 15.7 s, a little right: clear  [creature_sounds, src/view.rs:254]
  -35.2  sounds/breath for 4.7 s, in the middle (14 off, ahead) on thing: HIDDEN by music/night, 5 % comes through, 9 dB under it
         its recording is -20.1 LUFS, its latest volume is 0.500

Played and not heard:
  sounds/bell: it was out of range. It was 40 off, ahead, and it carries 12  [bells, src/view.rs:31]

Sent since the game started, and no frame function played a sound for them: Landed x6

Nothing has asked for these since the game started: sounds/growl, sounds/key
```

- **LUFS** is loudness as broadcasters measure it, the way an ear weighs it. A finished game is commonly near -24 on a
  television and -18 on a phone. 1 LUFS is 1 dB.
- **CLIPS** heads a line of its own when the mix went over the top, with how far, when, and what was loudest there. The
  limiter then squashes everything, so turn that sound down.
- **What comes through** is the share of a sound that an ear can still tell from the rest, pitch by pitch, each ear by
  itself. Under half is `mostly hidden`, and the sound that hides most of it is named. A sound may be under another and
  still be `clear`, if its pitch is one the other leaves free.
- **What takes it** is told of a sound that comes through badly: how loud its recording is, and what its volume, the
  player's own, its distance and the walls between take of that. Mend the part that takes the most.
- **An event no sound was played for** is one that the game sent and that no frame function played a sound for in the
  picture in which it read it. A step without a sound shows here first. A thing that sounds because a rule spawned it, or
  a change of the music, doesn't count.
- **A loop that clicks** or falls still each time it goes round is told of, music and a thing's own sound alike, however
  short the run was: the end of its recording doesn't lead to its beginning.
- **Where** is what the ears got, and in brackets where the thing was for the camera. A sound that is played at a place
  with nothing near it says so: often that place was worked out wrong.
- The line in brackets is the one that played it.
- The last lists are the sounds that were asked for and not heard, with the reason, and those that nothing asked for at
  all. Beside [the reasons a play has](#find-out-why-a-sound-was-not-heard) there are a silent recording, a volume of 0
  and, for a loop, that it was out of range all the time. A layer of the music at 0 is listed too.

The files are `heard.wav` and `heard.listen.png` in `target/listen`, or where `--out` says. A run beside another one has a
name of its own, such as `heard-2.wav`, so read the name it prints.

**One sound by itself:** `thrum listen --only sounds/step` writes that sound alone, as loud as it is in the game, and says
what each of these takes of it however well it comes through. How it comes through is still told as the whole mix has it.
A track's name is all its layers, and `"music/night: calm"` is one. The echo of the place isn't in it.

**One event, layer or source.** Use `--only cue:steps` for all the takes of one event, or
`--only 'cue[2]:steps'` for actor 2. A continuous layer takes `--only layer:wind` or
`--only 'layer[2]:wind'`. Include the quotes in the shell. The selection follows the name
even when its recordings change. A name that never plays yields silence. In `report.sounds[].plays[]`,
`cue` or `layer` gives the name and source, and `layer.band` tells which recording in a blend.

Look up `report.groups["cue:steps"]` or `report.groups["layer[2]:wind"]` in the JSON.
Each group gives the number of voices, `first_second`, the weighted share that came `through`
and the strongest masker in `hidden_by`. A strike with three ringing parts can start four voices
in one event. Group measurements use all the voices of the selection in the context of the mix.
Even another part of the same event can mask a voice. In a game test use `heard.group("cue:steps")`.

```text
sounds/step by itself, as loud as it is in the game.
...
  -49.2  sounds/step x8 from 0.5 to 9.1 s, on the left (5.0 off, to the left): HIDDEN by sounds/rain, 4 % comes through
         its recording is -31.2 LUFS: its volume takes 2 dB, its distance takes 5 dB, the walls between take 11 dB
```

`--all` tells of each play, with its place and its level. The picture has the loudness, what was in the sound at each
pitch with the names on it, and a line for each sound that is green where it comes through and red where it is hidden.

`thrum mcp` has the same for the game that is running. `listen` with `{"ticks":300}` plays a paused game on and tells of
those five seconds. `listen` with `{"seconds":20}` tells of the last twenty of a game that somebody is playing, and
`"all":true` is `--all`. `listen` with `{"ticks":300,"only":"sounds/step"}` plays on and hears that sound by itself. The
first line of an answer says which seconds of the run these are, and every other time is counted from the run's beginning
too. Of a running game the last two minutes are kept: ask for more, and that line says what is missing.

MCP accepts the same names. Call `listen` with `{"ticks":300,"only":"cue:steps"}` to isolate
the steps across surfaces. The MCP answer includes `mix.groups`, `mix.lufs`, `mix.peak_dbtp`, limiter activity and `mix.sounds` with
each recording's share heard, what hid it, stereo balance and loop join. The `layers` array
describes what the last picture asked for, including the name, source as a decimal string, band
index starting at zero, sound, whether it loaded, volume, pitch, position, muffle and pause state.
`loop_budget` counts all eligible and voiced loops against the limit, including entities and rain. A requested band
may be inaudible. For a file alone, `thrum listen sounds/step.wav --message-format json` gives
`recording.levels`, `recording.faults`, `recording.join` and `recording.loop_faults`.
`recording.cooked` gives the sample rate in `rate_hz`, `channels`, `frames` and `bytes` for the
48 kHz sound effect including its product header. A music stream uses a different format.
Add `--no-picture` when checking a batch of files to leave their folders untouched.

### Read the spectrogram

Time runs left to right across the picture. The scale goes from 60 Hz at the bottom to 16 kHz at the top.
Look for a narrow line that bends with pitch, a short vertical stroke at an impact, or the long trails of
a ringing object. In the bellhouse, compare the curves of the calls with the long, level lines after
the strike. Use the same stretch with `--only cue:bell` to check which lines the bell contributes.

The JSON and MCP answers include `spectrogram.bands`. Each band above the floor gives its range, the
strongest cell's approximate `near_hz`, `peak_db` and `at_second`. Subtract `spectrogram.from` to seek
within a retained stretch. The levels measure combined power from the two channels in a frequency bin.
Use the loudness and true peak meters for mix levels. A 1024-sample Hann window at 48 kHz spans
21.3 milliseconds. Bins are about 47 Hz apart, so nearby low notes can look like one broad line.

For a viewer of your own, request the cells explicitly.

```sh
thrum listen --for 14 --spectrogram --message-format json
thrum listen target/walk.wav --no-picture --spectrogram --message-format json
```

Decode `spectrogram.columns_base64` to unsigned bytes. For column `x` and row `y` from the bottom,
read byte `x * rows + y` and compute `floor_db + byte * step_db`. Each step is half a decibel. The
frequency axis is logarithmic between the two `hz` values. Without `--spectrogram` the cells stay
out of the answer. With `--no-picture` alone the transform is skipped too.

### Make a sound come through

Somebody says that the steps are too quiet under the rain. Listen, change a number, and listen again:

```text
  -24.6  sounds/rain all the time, in the middle: clear
  -41.0  sounds/step x8 from 0.5 to 9.1 s, in the middle: HIDDEN by sounds/rain, 9 % comes through, 14 dB under it
         its recording is -31.2 LUFS: its volume takes 10 dB
```

Its volume takes the most here, so the step's own `.volume(..)` is the number to try: doubling it adds 6 dB. A recording
that is quiet by itself is made louder in its file. When the step is loud enough and still hidden, both live at the same
pitch, and the rain is what to turn down while someone walks: `shown.of(rain).volume(0.5)`, or `music.layer(..)` for a
layer of the music.

## Find out why a sound was not heard

The first time a sound does not play for one of these reasons, the game says so in its output, or in the page's
console in a browser, once for each sound and reason:

| Reason | What to do |
|---|---|
| `NotLoaded` | The game had only just started, or the store has no such recording. A loop and the music start as soon as theirs is there, and say so when they have waited two seconds. |
| `TooMany` | The play is past its `limit`, or 48 louder sounds are playing. Play fewer, or give the sound a smaller radius. |
| `OutOfRange` | The camera is outside its radius. Usually that is what you want. |
| `NoDevice` | No device plays the mix: the Mac has none, the app is hidden, or a browser's page has not had its first press. |

The tools also count `CoolingDown` without a console warning. These are deliberate skips.
For a set of takes the first name identifies the set, since a skipped request never picks one.

`thrum mcp`'s `status` tool counts them under `sound`, with the output's state (`muted` in a run without a window,
which mixes for nobody), the music, and how many loops would be
heard if each had a voice and how many have one. A test reads them with `screen.unheard()`:

```rust
use thrum::prelude::*;

const HORN: SoundAsset = SoundAsset::new("sounds/horn");

#[test]
fn a_ship_900_metres_off_is_out_of_earshot() -> Result {
    let mut game = Game::new("Sea")
        .scene(|scene: &mut Scene| {
            scene.each_frame(|mut audio: Audio<'_>| {
                audio.play(HORN).at(vec2(900, 0));
            });
        })
        .test()?;
    game.screen().advance(seconds(0.1))?;
    assert_eq!(game.screen().unheard()[0].why, Unheard::OutOfRange);
    Ok(())
}
```

## Measure the mix in a test

`game.listen()` hears a test's game from there on, and `game.heard()` returns what was heard as a `Heard`. A picture
then follows every tick, since frame functions play the sounds. It needs the game's cooked recordings, which `thrum
check --cook` makes. All that follows `listen` is kept, some 25 MB for a minute.

```rust,no_run
use thrum::prelude::*;
use thrum::{Heard, HeardSound};

const VOICE: SoundAsset = SoundAsset::new("sounds/voice");
const NIGHT: MusicAsset = MusicAsset::new("music/night", &["calm"]);

fn night(scene: &mut Scene) {
    scene.each_frame(|mut music: Screen<'_, Music>| music.track = NIGHT);
    scene.on_enter(|mut entities: Entities<'_>| {
        entities.spawn((Transform2d::at(-3, 0), Sound::looping(VOICE)));
    });
}

#[test]
fn the_voice_is_heard_through_the_music() -> thrum::Result {
    let mut game = Game::new("Night").scene(night).test()?;
    game.listen()?;
    game.step_for(seconds(10))?;
    let heard: Heard = game.heard();
    let voice: HeardSound<'_> = heard.of(VOICE);
    assert!(voice.came_through() > 0.6, "{heard}");
    assert!(voice.side() < 0.0, "he stands on the left");
    assert_eq!(heard.clipped(), seconds(0));
    assert!(heard.of_music(NIGHT).loudness() < voice.loudness());
    Ok(())
}
```

A `Heard` prints as the report above, so a failed test says what was wrong. `heard.loudness()` and `heard.peak()` are of the
whole, `clipped()` is how long the mix went over the top, and `save("target/night.wav")` keeps the sound. Of one
sound, `times()`, `loudness()`, `side()` from -1 to 1, `came_through()` from 0 to 1, `over()` in dB over everything else,
and `hidden_by()`.

A [playtest](testing.md) asks the same with `test.listens()`, and a number such as `game.heard().of(VOICE).came_through()`
then shows whether a changed setting drowns the voice.

For the [walk to the bell tower](#compose-a-soundscape), test the action across all four footstep
recordings. A `HeardGroup` counts voices. Each step here starts one voice, while the bell starts four.
No group means the listener heard none of it. Pick a threshold for this particular walk.

```rust
fn check_walk(heard: &thrum::Heard) {
    let steps: thrum::HeardGroup<'_> = heard.group("cue:steps").expect("no footsteps");
    assert_eq!(steps.voices, 15);
    assert!(steps.through >= 0.75, "check what masked the steps: {:?}", steps.hidden_by);
}
```

## Hear sound in a test

Without its recordings a test still knows what was played. After a picture, the test screen reports what it said:

- `screen.sounds()` lists each `PlayedSound` the pictures started since the last read, in order, with
  its `sound`, its place `at` or, in a 3D scene, `at3d` (both `None` for a sound heard as it is), `radius`,
  `volume`, `pitch`, `limit`, and `muffle` for what a wall takes.
- `screen.unheard()` lists each `UnheardSound` since the last read: a play that was not heard, with its `sound` and
  `why`. A test has no recordings, so it knows of a play that was out of range, past a limit of
  zero or on an entity with no place.
- `screen.sounding()` lists each `SoundingEntity`: the `entity`, its `sound`, where it is heard `at` or `at3d`,
  the `volume`, `pitch` and `muffle` this screen hears after `Shown<Sound>`, and whether a pause `held` it.
- `screen.music()` returns the `PlayingMusic`: the `track` said and each layer's volume in `layers`.

```rust
use thrum::prelude::*;
use thrum::{HEARD_WITHIN, PlayedSound, PlayingMusic, SoundingEntity};

const HIT: SoundAsset = SoundAsset::new("sounds/hit");
const HUM: SoundAsset = SoundAsset::new("sounds/hum");
const NIGHT: MusicAsset = MusicAsset::new("music/night", &["calm", "boss"]);
const BOSS: MusicLayer = MusicLayer::new("music/night", 1);

#[derive(Event)]
struct Hit;

fn hit_once(mut hits: Emit<'_, Hit>, tick: Tick) {
    if tick.number() == Tick::test(2).number() {
        hits.send(Hit);
    }
}

fn hits(hits: Events<'_, Hit>, mut audio: Audio<'_>) {
    for _ in hits.read() {
        audio.play(HIT).at(vec2(4, 0));
    }
}

fn score(mut music: Screen<'_, Music>) {
    music.track = NIGHT;
    music.layer(BOSS, 0.0);
}

#[test]
fn heard_once() -> Result {
    let mut game = Game::new("Hit")
        .scene(|scene: &mut Scene| {
            scene.rules(hit_once);
            scene.each_frame(hits);
            scene.each_frame(score);
        })
        .test()?;
    let lamp = game.spawn((Transform2d::at(0, 0), Sound::looping(HUM)))?;
    game.step_ticks(3)?;
    let mut screen = game.screen();
    screen.advance(seconds(0.02))?;

    let played: Vec<PlayedSound> = screen.sounds();
    assert_eq!(played.len(), 1);
    assert_eq!(played[0].sound, HIT);
    assert_eq!(played[0].at, Some(vec2(4, 0)));
    assert_eq!(played[0].radius, HEARD_WITHIN);

    let sounding: Vec<SoundingEntity> = screen.sounding();
    assert!(sounding.iter().any(|sound| sound.entity == lamp && sound.sound == HUM));

    let music: PlayingMusic = screen.music();
    assert_eq!(music.track, NIGHT);
    assert_eq!(music.layers, [1.0, 0.0]);
    Ok(())
}
```

Notice that the sound is read after `advance`: a rule's event is heard only once a picture's frame
function plays it.

[Ship a game and host its matches](ship.md)
