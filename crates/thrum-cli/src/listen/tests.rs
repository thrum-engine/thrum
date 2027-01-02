use std::path::Path;

use thrum_hearing::{Fact, Kind, RATE, Recorder, wav};

use super::{Own, asked, of_its_own, picture, tell};

fn tone(gain: f32, seconds: u32) -> Vec<[f32; 2]> {
    (0..RATE * seconds)
        .map(|at| [(gain * (at as f32 * 0.06).sin()).clamp(-1.0, 1.0); 2])
        .collect()
}

#[test]
fn the_command_plays_a_game_or_tells_of_a_file_and_never_both() {
    let words = |line: &str| {
        line.split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let read = |line: &str| asked(&words(line));
    assert!(read("").is_ok_and(|own| own.file.is_none()));
    assert!(read("--for 30 --scene Cellar --out a.wav --all").is_ok());
    assert!(read("idle.standin.ron --no-picture --out new.wav").is_ok());
    assert!(read("--no-picture").is_err());
    assert!(read("night.wav --all").is_ok_and(|own| own.all));
    for refused in [
        "--for 90",
        "--for 5 --plan a.json",
        "night.wav --for 5",
        "a.wav b.wav",
        "--loud",
    ] {
        assert!(read(refused).is_err(), "{refused}");
    }
}

#[test]
fn a_recording_is_told_of_with_what_is_wrong_with_it() {
    let clips = wav::write(&tone(4.0, 1), None);
    let told = tell(Path::new("shot.wav"), &clips, false, None).expect("a WAV file");
    assert!(
        told.text.contains("the recording itself clips"),
        "{}",
        told.text
    );
    assert!(
        told.document["recording"]["levels"]["flat"]
            .as_f64()
            .unwrap()
            > 0.0
    );
    assert!(told.document["recording"]["join"]["click"].is_number());
    assert_ne!(told.document["recording"]["faults"], serde_json::json!([]));
    let answer = told.answer().expect("a picture");
    assert!(
        answer["images"][0]
            .as_str()
            .is_some_and(|png| png.len() > 1000)
    );
    assert!(answer["mix"]["peak_dbtp"].is_number());
    assert!(answer["mix"]["lufs"].is_number());
    let fine = wav::write(&tone(0.3, 1), None);
    let told = tell(Path::new("shot.wav"), &fine, false, None).expect("a WAV file");
    assert!(!told.text.contains("clips"), "{}", told.text);
    let quiet = wav::write(&tone(0.003, 1), None);
    let told = tell(Path::new("shot.wav"), &quiet, false, None).expect("a WAV file");
    assert!(told.text.contains("too quiet"), "{}", told.text);
    let nothing = tell(Path::new("shot.wav"), b"RIFF", false, None);
    assert!(nothing.is_err());
}

#[test]
fn a_picture_never_takes_the_place_of_one_beside_the_recording() {
    let folder = Path::new("music");
    let picture = of_its_own(folder, &folder.join("cover.wav"));
    assert_eq!(picture, folder.join("cover.listen.png"));
}

/// Two runs at once have files of their own, and the name is free again when a run has ended.
#[test]
fn a_run_shares_its_files_with_no_other() {
    let scratch = thrum_test_support::Scratch::new("listen-own");
    let take = || Own::take(scratch.path(), "heard").expect("a name");
    let (first, second) = (take(), take());
    let folder = scratch.path().join("target/listen");
    assert_eq!(first.file("wav"), folder.join("heard.wav"));
    assert_eq!(second.file("plan.json"), folder.join("heard-2.plan.json"));
    drop(first);
    assert_eq!(take().file("wav"), folder.join("heard.wav"));
}

/// A name that is wider than the page, and a stretch from the end of a longer run.
#[test]
fn a_page_has_room_for_any_name_and_any_stretch() {
    let mut recorder = Recorder::new(1);
    let fact = Fact {
        kind: Kind::Loop,
        name: format!("sounds/{}", "w".repeat(300)),
        line: None,
        on: None,
        layer: None,
        cue: None,
        at: None,
        tick: None,
        volume: 1.0,
        muffle: 0.0,
        held: false,
    };
    recorder.tell(0, fact);
    for (at, frame) in tone(0.3, 3).into_iter().enumerate() {
        // It sounds in the last half second of three.
        let own = if at < RATE as usize * 5 / 2 {
            [0.0; 2]
        } else {
            frame
        };
        recorder.source(0, own);
        recorder.whole(own);
        recorder.output(&[own]);
    }
    let report = recorder.report(1.0);
    assert!((report.from - 2.0).abs() < 0.001, "{report}");
    let page = picture::draw("heard.wav", &picture::measure(&recorder.last(1.0)), &report);
    // Its bar begins in the middle of the plots, which are from 260 to 1220.
    let [before, after] = [500, 1000].map(|x| *page.get_pixel(x, 450));
    assert!(before != after, "{before:?}");
}

#[test]
fn a_stand_in_can_be_heard_before_there_is_a_game() {
    let scratch = thrum_test_support::Scratch::new("motor-preview");
    let file = scratch.path().join("idle.standin.ron");
    let out = scratch.path().join("review/idle.wav");
    let render = |text| super::inspect(&file, text, false, super::Picture::Skip, Some(&out), false);
    let heard = render(b"Motor(hz: 80.0)").expect("a motor");
    let cooked = &heard.document["recording"]["cooked"];
    assert_eq!(cooked["channels"], 1);
    assert_eq!(cooked["frames"], 192_000);
    assert_eq!(cooked["rate_hz"], 48_000);
    assert_eq!(cooked["bytes"], 384_032);
    assert_eq!(
        heard.document["recording"]["loop_faults"],
        serde_json::json!([])
    );
    let bytes = crate::fs::read(&out).unwrap();
    assert!(bytes.starts_with(b"RIFF") && bytes.len() == 4 * 48_000 * 4 + 44);
    assert!(render(b"Friction()").is_err());
    assert_eq!(crate::fs::read(out).unwrap(), bytes);
}

#[test]
fn the_agent_peaks_and_the_studio_cells_agree_in_pitch_time_and_level() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let mut frames = vec![[0.0; 2]; RATE as usize];
    for (i, frame) in frames[12_000..24_000].iter_mut().enumerate() {
        let v = 0.25 * (std::f32::consts::TAU * 3000.0 * i as f32 / RATE as f32).sin();
        *frame = [v, -v];
    }
    let bytes = wav::write(&frames, None);
    let path = Path::new("bell.wav");
    let small = tell(path, &bytes, false, None).unwrap().answer().unwrap();
    let mut large = super::inspect(path, &bytes, false, super::Picture::Skip, None, true).unwrap();
    assert!(large.paper.is_none());
    let grid = &mut large.document["spectrogram"];
    let cells = STANDARD
        .decode(grid["columns_base64"].take().as_str().unwrap())
        .unwrap();
    let step = grid["step_db"].take().as_f64().unwrap();
    let object = grid.as_object_mut().unwrap();
    object.remove("columns_base64");
    object.remove("step_db");
    assert_eq!(small["spectrogram"], *grid);
    assert_eq!(cells.len(), 960 * 300);
    let floor = grid["floor_db"].as_f64().unwrap();
    let peak = grid["peak_db"].as_f64().unwrap();
    assert!((peak + 13.80).abs() < 0.1, "{peak}");
    let best = grid["bands"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["peak_db"] == peak)
        .unwrap();
    let time = best["at_second"].as_f64().unwrap();
    let hz = best["near_hz"].as_f64().unwrap();
    assert!(
        (0.25..0.5).contains(&time) && (2940.0..3060.0).contains(&hz),
        "{best}"
    );
    let in_tone = cells[360 * 300..361 * 300].iter().copied().max().unwrap();
    assert!((floor + step * f64::from(in_tone) - peak).abs() <= step * 0.5);
    assert!(cells[600 * 300..].iter().all(|cell| *cell == 0));
}

#[test]
fn silence_stays_dark_and_requests_without_a_picture_skip_the_transform() {
    let frames = vec![[0.0; 2]; 800];
    let bytes = wav::write(&frames, None);
    let doc = super::inspect(
        Path::new("quiet.wav"),
        &bytes,
        false,
        super::Picture::Skip,
        None,
        false,
    )
    .unwrap();
    assert!(doc.document.get("spectrogram").is_none());
    let grid = picture::measure(&frames);
    assert_eq!(grid.intensity(grid.peak), 0.0);
    assert_eq!(grid.describe(0.0, false)["bands"], serde_json::json!([]));
}
