use super::*;

const PACE_60: Duration = Duration::from_millis(16);

/// A game that ran at a steady pace, and one picture of it that took longer.
struct Played {
    late: Late,
    now: Duration,
    tick: u64,
}

impl Played {
    fn steady() -> Self {
        let mut played = Self {
            late: Late::default(),
            now: Duration::ZERO,
            tick: 0,
        };
        for _ in 0..40 {
            played.picture(PACE_60, |_| {});
        }
        played
    }

    /// One picture, which stood for so long.
    fn picture(&mut self, stood: Duration, made: impl FnOnce(&mut Late)) {
        let name = |rule| format!("game::rules::{rule}");
        self.late.begin(self.now, true, name);
        self.tick += 1;
        self.late.advanced(self.tick, [], false);
        made(&mut self.late);
        self.late.submitted(Some(self.tick));
        self.now += stood;
    }

    fn told(mut self) -> Value {
        self.picture(PACE_60, |_| {});
        self.picture(PACE_60, |_| {});
        self.late.told(false, None)
    }
}

fn ran(index: usize, millis: u64, spawned: u32) -> Ran {
    Ran {
        index,
        nanos: millis * 1_000_000,
        runs: 1,
        spawned,
    }
}

fn worst(told: &Value) -> &str {
    assert_eq!(told["late"], 1, "{told}");
    told["worst"][0]["why"].as_str().unwrap()
}

#[test]
fn a_late_picture_names_the_rule_and_the_tick() {
    let mut played = Played::steady();
    played.picture(Duration::from_millis(100), |late| {
        late.ticked(41, Duration::from_millis(3));
        late.ticked(42, Duration::from_millis(85));
        late.ticked(43, Duration::from_millis(2));
        late.advanced(43, [ran(3, 2, 0), ran(7, 80, 5000)], false);
    });
    let told = played.told();
    assert_eq!(
        worst(&told),
        "the rule `game::rules::7` took 80 ms and spawned 5000 entities"
    );
    let row = &told["worst"][0];
    assert_eq!((&row["tick"], &row["ms"]), (&json!(42), &json!(100.0)));
    assert!(row.get("also").is_none(), "{row}");
    assert_eq!(told["usual_ms"], 16.0);
}

#[test]
fn a_late_picture_names_what_was_built_and_made_for_it() {
    for (work, name, told_as) in [
        (
            Work::Frame,
            "game::hud",
            "the frame function `game::hud` took 70 ms",
        ),
        (
            Work::Load,
            "the model `keep`",
            "making ready `the model `keep`` took 70 ms",
        ),
        (
            Work::Load,
            noted::LEVEL,
            "making ready `the solid shapes of the level` took 70 ms",
        ),
        (
            Work::Tool,
            "answer it",
            "a tool had the game `answer it`, which took 70 ms",
        ),
        (
            Work::Shader,
            "glass",
            "1 shader was built and used for the first time, in 84 ms: `glass`",
        ),
    ] {
        let mut played = Played::steady();
        played.picture(Duration::from_millis(100), |late| {
            // A browser says that a shader is built at once, and builds it while the next picture waits.
            let took = if work == Work::Shader { 1 } else { 70 };
            late.notes.say(work, name, Duration::from_millis(took));
        });
        assert_eq!(worst(&played.told()), told_as);
    }
}

#[test]
fn what_the_next_picture_waits_for_after_a_level_changed_names_the_level() {
    let mut played = Played::steady();
    played.picture(PACE_60, |late| {
        late.notes
            .say(Work::Load, noted::LEVEL, Duration::from_millis(1));
    });
    played.picture(Duration::from_millis(60), |_| {});
    played.late.measured(
        42,
        Stages {
            upload: 40_000,
            ..Stages::default()
        },
    );
    let told = played.told();
    assert!(
        worst(&told).starts_with("the level had just been changed, and sending"),
        "{told}"
    );
}

#[test]
fn a_page_that_stands_shortly_after_a_shader_was_new_names_it() {
    let mut played = Played::steady();
    played.picture(PACE_60, |late| {
        late.notes
            .say(Work::Shader, "glass", Duration::from_millis(1));
    });
    played.picture(PACE_60, |_| {});
    played.picture(Duration::from_millis(60), |_| {});
    let told = played.told();
    assert!(
        worst(&told).ends_with(
            "`glass`, may still have been building, or something else had the processor"
        ),
        "{told}"
    );
}

#[test]
fn a_picture_that_nobody_made_late_says_so() {
    let mut played = Played::steady();
    played.picture(Duration::from_millis(60), |_| {});
    let told = played.told();
    assert!(
        worst(&told).contains("was not called again for 44 ms"),
        "{told}"
    );

    let mut played = Played::steady();
    played.picture(Duration::from_millis(60), |_| {});
    played.late.measured(
        41,
        Stages {
            wait: 50_000,
            ..Stages::default()
        },
    );
    played
        .late
        .passes(vec![("shadows".into(), 1.0e6), ("clouds".into(), 9.0e6)]);
    let told = played.told();
    assert!(worst(&told).contains("the game waited 50 ms"), "{told}");
    assert!(
        worst(&told).contains("`clouds` 9.0 ms, `shadows` 1.0 ms"),
        "{told}"
    );
}

#[test]
fn a_game_that_was_put_away_or_stood_still_was_not_late() {
    let mut played = Played::steady();
    played.picture(Duration::from_secs(20), |_| {});
    played.late.forget_last();
    assert_eq!(played.told()["late"], 0);

    let mut played = Played::steady();
    played.picture(Duration::from_millis(100), |late| {
        late.advanced(41, [], true);
    });
    assert_eq!(played.told()["late"], 0);
}

#[test]
fn only_the_worst_of_many_and_the_last_minutes_are_kept() {
    let mut played = Played::steady();
    for late in 0..300 {
        played.picture(Duration::from_millis(60 + late % 200), |_| {});
        for _ in 0..3 {
            played.picture(PACE_60, |_| {});
        }
    }
    let told = played.late.told(true, Some(played.tick - 20));
    assert_eq!(told["late"], LATE);
    assert_eq!(told["worst"][0]["ms"], 259.0);
    assert_eq!(told["worst"].as_array().unwrap().len(), LATE);
    assert_eq!(told["about"].as_array().unwrap().len(), 11);
    // They all waited for the same.
    let told = played.late.told(false, None);
    assert_eq!(told["worst"].as_array().unwrap().len(), 1);
    assert_eq!(told["worst"][0]["pictures_late_for_this"], LATE);
}
