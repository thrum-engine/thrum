use std::path::{Path, PathBuf};

use thrum_test_support::Scratch;

use crate::{TestGame, prelude::*, save::Backend};

const RECORDS: Slot = Slot::new("records");
const RUN: Slot = Slot::new("run");

#[derive(Save, Default)]
struct Records(u32);

#[derive(Save)]
struct Checkpoint {
    wave: u32,
}

/// `Records` as a later build of the game keeps it.
#[derive(Save, Default)]
#[save(version = 7)]
struct LaterRecords(u32);

/// `Records` with another field, at the version `Records` still has.
#[derive(Save, Default)]
struct OtherRecords(u32, u32);

#[expect(
    clippy::needless_pass_by_value,
    reason = "rule parameters are value loans"
)]
fn capture(records: Res<'_, Records>) -> Checkpoint {
    Checkpoint { wave: records.0 }
}

fn bank(mut records: ResMut<'_, Records>, mut saving: Saving<'_>) {
    records.0 += 1;
    saving.request::<Checkpoint>(RUN);
}

fn game(folder: &Path) -> TestGame {
    let mut game = Game::new("Progress")
        .saved::<Records>(RECORDS)
        .save(capture)
        .scene(|scene: &mut Scene| scene.rules(bank));
    game.description.save_setup.backend = Backend::native(folder.to_owned());
    game.test().expect("test fixture")
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = std::fs::read_dir(folder)
        .expect("test fixture")
        .map(|entry| {
            entry
                .expect("test fixture")
                .file_name()
                .into_string()
                .expect("test fixture")
        })
        .collect();
    names.sort();
    names
}

fn file(folder: &Path, name: &str) -> PathBuf {
    folder.join(name)
}

fn bytes<T: SaveType>(value: &T) -> Vec<u8> {
    crate::save::SlotBytes::encode(value)
        .expect("test fixture")
        .0
}

#[test]
fn a_slot_the_game_cannot_read_is_kept_beside_the_new_one() {
    let mut damaged = bytes(&Records(40));
    *damaged.last_mut().unwrap() ^= 1;
    for (why, old) in [
        ("damaged", damaged),
        ("a newer version", bytes(&LaterRecords(40))),
        ("another layout", bytes(&OtherRecords(40, 2))),
    ] {
        let folder = Scratch::new("unreadable-slot");
        std::fs::write(file(folder.path(), "records.save"), &old).unwrap();
        std::fs::write(file(folder.path(), "run.save"), &old).unwrap();
        let mut game = game(folder.path());
        assert_eq!(game.saved::<Records>().unwrap().0, 0, "{why}");
        assert_eq!(
            std::fs::read(file(folder.path(), "records.save")).unwrap(),
            old
        );
        game.step().unwrap();
        game.step().unwrap();
        assert_eq!(game.slot::<Records>(RECORDS), Loaded::Ready(Records(2)));
        assert_eq!(
            game.slot::<Checkpoint>(RUN),
            Loaded::Ready(Checkpoint { wave: 2 })
        );
        drop(game);
        assert_eq!(
            names(folder.path()),
            [
                "records.save",
                "records.unreadable.save",
                "run.save",
                "run.unreadable.save"
            ],
            "{why}"
        );
        for kept in ["records.unreadable.save", "run.unreadable.save"] {
            assert_eq!(
                std::fs::read(file(folder.path(), kept)).unwrap(),
                old,
                "{why}"
            );
        }
    }
}

/// Whatever the game does with a slot it could not read, it says so once.
#[test]
fn an_unreadable_slot_is_told_once() {
    let folder = Scratch::new("told-slot");
    std::fs::write(file(folder.path(), "records.save"), "not a save").unwrap();
    std::fs::create_dir(file(folder.path(), "run.save")).unwrap();
    let mut game = game(folder.path());
    for _ in 0..3 {
        game.step().unwrap();
        game.screen().picture(true).unwrap();
    }
    let said = game.screen().diagnostics().join("\n");
    assert_eq!(said.matches("T0314").count(), 2, "{said}");
    for name in ["records.unreadable.save", "run.unreadable.save"] {
        assert!(said.contains(name), "{said}");
    }
    // One code and one remedy: this message's own.
    assert!(!said.contains("T0401") && !said.contains(".."), "{said}");
    drop(game);
    assert!(file(folder.path(), "run.unreadable.save").is_dir());
}

#[test]
fn progress_uses_the_original_filename_and_reports_the_authored_slot() -> Result {
    let folder = Scratch::new("slot-spelling");
    let path = file(folder.path(), "Records.SAVE");
    std::fs::write(&path, bytes(&Records(40))).unwrap();
    let mut game = game(folder.path());
    assert_eq!(game.saved::<Records>()?.0, 40);
    game.step()?;
    wait_for_disk(&game.session.saves().storage);
    game.session.saves_mut().storage.poll();
    assert_eq!(game.save_status(RECORDS), SaveStatus::Written { at: 1 });
    assert_eq!(game.slot::<Records>(RECORDS), Loaded::Ready(Records(41)));
    assert_eq!(std::fs::read(path).unwrap(), bytes(&Records(41)));
    assert_eq!(names(folder.path()), ["Records.SAVE", "run.save"]);
    Ok(())
}

#[test]
fn checkpoint_aliases_cannot_replace_the_first_spelling_or_prevent_its_retry() -> Result {
    const OTHER: Slot = Slot::new("RUN");
    fn keep(mut saves: Saving<'_>) {
        saves.request::<Checkpoint>(RUN);
        saves.request::<Checkpoint>(OTHER);
    }
    fn checkpoint() -> Checkpoint {
        Checkpoint { wave: 7 }
    }
    let folder = Scratch::new("slot-alias");
    let mut build = Game::new("Checkpoint")
        .save(checkpoint)
        .scene(|scene: &mut Scene| scene.rules(keep));
    build.description.save_setup.backend = Backend::native(folder.path().to_owned());
    let mut game = build.test()?;
    for tick in 1..=2 {
        game.step()?;
        wait_for_disk(&game.session.saves().storage);
        game.session.saves_mut().storage.poll();
        assert_eq!(game.save_status(RUN), SaveStatus::Written { at: tick });
        assert!(matches!(game.save_status(OTHER), SaveStatus::Failed(_)));
        assert_eq!(names(folder.path()), ["run.save"]);
    }
    Ok(())
}

#[test]
fn a_failed_checkpoint_retries_the_exact_discovered_filename() -> Result {
    let folder = Scratch::new("slot-filename-retry");
    let path = file(folder.path(), "Run.save");
    let old = bytes(&Checkpoint { wave: 40 });
    std::fs::write(&path, &old).unwrap();
    let mut game = game(folder.path());
    let temporary = folder
        .path()
        .join(format!(".Run.save-{}.tmp", std::process::id()));
    std::fs::create_dir(&temporary).unwrap();
    game.step()?;
    wait_for_disk(&game.session.saves().storage);
    game.session.saves_mut().storage.poll();
    assert!(matches!(game.save_status(RUN), SaveStatus::Failed(_)));
    assert_eq!(std::fs::read(&path).unwrap(), old);
    assert_eq!(
        game.slot::<Checkpoint>(RUN),
        Loaded::Ready(Checkpoint { wave: 40 })
    );
    std::fs::remove_dir(&temporary).unwrap();
    game.step()?;
    wait_for_disk(&game.session.saves().storage);
    game.session.saves_mut().storage.poll();
    assert_eq!(game.save_status(RUN), SaveStatus::Written { at: 2 });
    assert_eq!(std::fs::read(path).unwrap(), bytes(&Checkpoint { wave: 2 }));
    assert_eq!(names(folder.path()), ["Run.save", "records.save"]);
    Ok(())
}

#[test]
fn ambiguous_directory_entries_refuse_both_spellings_before_a_write() {
    // A case-sensitive volume and IndexedDB can both contain these two keys.
    // Supply the same discovery events on a case-insensitive test volume.
    let mut files = crate::save::SlotFiles::default();
    files.discover("run", "run").unwrap();
    assert!(files.discover("Run", "Run").is_err());
    for name in [RUN, Slot::new("Run")] {
        assert!(files.claim(name).is_err());
    }
    assert!(files.claim(RECORDS).is_ok());
}

#[test]
fn a_first_write_and_its_receipt_keep_one_spelling_through_handoff() {
    let mut files = crate::save::SlotFiles::default();
    files.discover("RuN", "RuN.save").unwrap();
    files.claim(RUN).unwrap();
    let pending = [RUN.name().to_owned()];
    let mut next = files.pending(pending.iter());
    next.discover("RuN", "RuN.save").unwrap();
    assert_eq!(next.receipt("RuN".into()), RUN.name());
    assert!(next.claim(Slot::new("RuN")).is_err());
    assert!(next.claim(RUN).is_ok());
}

#[test]
fn a_former_header_does_not_replace_unreadable_progress() {
    let folder = Scratch::new("former-refused");
    let path = file(folder.path(), "best.save");
    let mut broken = crate::save::tests::former(&Records(40)).0;
    *broken.last_mut().unwrap() ^= 1;
    std::fs::write(&path, &broken).unwrap();
    let mut game = Game::new("Former")
        .saved::<Records>(Slot::new("best"))
        .scene(|_: &mut Scene| {});
    game.description.save_setup.backend = Backend::native(folder.path().to_owned());
    let mut game = game.test().unwrap();
    assert_eq!(game.saved::<Records>().unwrap().0, 0);
    game.step().unwrap();
    drop(game);
    assert_eq!(names(folder.path()), ["best.save"]);
    assert_eq!(std::fs::read(&path).unwrap(), broken);
}

#[test]
fn a_slot_in_the_former_layout_is_read_and_written_again() {
    let folder = Scratch::new("former-slot");
    let path = file(folder.path(), "best.save");
    std::fs::write(&path, crate::save::tests::former(&Records(40)).0).unwrap();
    let mut game = Game::new("Former")
        .saved::<Records>(Slot::new("best"))
        .scene(|_: &mut Scene| {});
    game.description.save_setup.backend = Backend::native(folder.path().to_owned());
    let mut game = game.test().unwrap();
    assert_eq!(game.saved::<Records>().unwrap().0, 40);
    game.step().unwrap();
    assert_eq!(game.screen().diagnostics(), <&[String]>::default());
    drop(game);
    assert_eq!(names(folder.path()), ["best.save"]);
    assert_eq!(std::fs::read(&path).unwrap(), bytes(&Records(40)));
}

/// A stuck disk: the write's own file is a pipe nobody reads yet.
#[cfg(unix)]
#[test]
fn a_tick_does_not_wait_for_the_disk() {
    let folder = Scratch::new("stuck-disk");
    let stuck = file(
        folder.path(),
        &format!(".records.save-{}.tmp", std::process::id()),
    );
    assert!(
        std::process::Command::new("/usr/bin/mkfifo")
            .arg(&stuck)
            .status()
            .unwrap()
            .success()
    );
    let place = folder.path().to_owned();
    let (sent, stepped) = std::sync::mpsc::channel();
    let playing = std::thread::spawn(move || {
        let mut game = game(&place);
        for _ in 0..3 {
            game.step().unwrap();
        }
        sent.send(game.save_status(RECORDS)).unwrap();
        game
    });
    let status = stepped.recv_timeout(std::time::Duration::from_secs(5));
    // Let the write go on whatever happened, so the thread can end.
    let written = std::fs::read(&stuck).unwrap();
    assert_eq!(status, Ok(SaveStatus::Writing));
    assert!((1..=3).any(|wave| written == bytes(&Records(wave))));
    // A pipe cannot be flushed to a disk, so that write fails and the next tick asks again.
    let mut game = playing.join().unwrap();
    game.step().unwrap();
    assert_eq!(game.slot::<Records>(RECORDS), Loaded::Ready(Records(4)));
    drop(game);
    assert_eq!(
        std::fs::read(file(folder.path(), "records.save")).unwrap(),
        bytes(&Records(4))
    );
}

/// A take marks a tick, plays from it and may go back, in a game with progress too.
#[cfg(feature = "dev")]
#[test]
fn a_game_with_slots_can_be_marked_and_sent_back() {
    let folder = Scratch::new("marked-slot");
    let mut game = Game::new("Marked")
        .add(crate::RulesModule::declared(
            module_path!(),
            "crate::game::save::tests",
            Some("marked"),
            None,
            (None, None, "thrum", None),
        ))
        .saved::<Records>(RECORDS)
        .save(capture)
        .scene(|scene: &mut Scene| scene.rules(bank));
    game.description.save_setup.backend = Backend::native(folder.path().to_owned());
    let mut game = game.test().unwrap();
    game.retain_inputs().unwrap();
    game.step().unwrap();
    game.pause();
    game.step().unwrap();
    let start = game.digest();
    let mark = game.dev_mark().unwrap();
    assert_eq!(mark["writes_slots"], true);
    game.unpause();
    game.step_ticks(3).unwrap();
    let after = game.digest();
    let waves = game.saved::<Records>().unwrap().0;
    game.pause();
    game.step().unwrap();
    // The disk is not waited for, and only what it holds can be kept beside the new.
    let writing = |game: &TestGame| {
        let mut slots = [RECORDS, RUN].into_iter();
        slots.any(|slot| game.save_status(slot) == SaveStatus::Writing)
    };
    for _ in 0..60 {
        if !writing(&game) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
        game.step().unwrap();
    }
    game.dev_rewind(mark["mark"].as_str()).unwrap();
    assert_eq!(game.digest(), start);
    // The slot keeps the later progress beside the new.
    game.unpause();
    game.step_ticks(3).unwrap();
    assert_eq!(
        (game.digest(), waves),
        (after, game.saved::<Records>().unwrap().0)
    );
    drop(game);
    assert_eq!(
        names(folder.path()),
        [
            "records.later.save",
            "records.save",
            "run.later.save",
            "run.save"
        ]
    );
}

#[cfg(feature = "sound")]
#[test]
fn a_write_seen_by_the_hearing_picture_waits_for_the_tick_report() -> Result {
    let folder = Scratch::new("heard-save-failure");
    let mut game = game(folder.path());
    game.__listen_to(Vec::new())?;
    let tmp = folder
        .path()
        .join(format!(".run.save-{}.tmp", std::process::id()));
    std::fs::create_dir(&tmp).unwrap();
    let store = &mut game.session.saves_mut().storage;
    assert!(store.write(
        RUN,
        crate::save::SlotBytes::encode(&Checkpoint { wave: 7 }),
        0
    ));
    let Backend::Native(_, disk) = &store.backend else {
        unreachable!()
    };
    disk.wait();
    std::fs::remove_dir(&tmp).unwrap();

    // Put the first observation of this failure inside the hearing picture,
    // without relying on the disk worker winning a race between two polls.
    game.hear_tick()?;
    assert!(matches!(game.save_status(RUN), SaveStatus::Failed(_)));
    assert!(
        !game
            .screen()
            .diagnostics()
            .iter()
            .any(|line| line.contains("run.save"))
    );
    let report = game.step_report()?;
    assert_eq!(report.committed, 1);
    let ours = |line: &&String| line.contains("run.save");
    assert_eq!(report.output_warnings.iter().filter(ours).count(), 1);
    assert_eq!(game.screen().diagnostics().iter().filter(ours).count(), 1);
    assert!(
        !game
            .step_report()?
            .output_warnings
            .iter()
            .any(|line| line.contains("run.save"))
    );
    Ok(())
}

#[test]
fn the_picture_and_the_next_picture_read_the_published_slot_without_opening_it() -> Result {
    let folder = Scratch::new("cached-slot");
    let path = file(folder.path(), "run.save");
    std::fs::write(&path, bytes(&Checkpoint { wave: 7 })).unwrap();
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let out = std::sync::Arc::clone(&seen);
    let mut game =
        Game::new("Peek")
            .save(|| Checkpoint { wave: 11 })
            .scene(move |scene: &mut Scene| {
                let out = std::sync::Arc::clone(&out);
                scene.each_frame(move |saves: Saves<'_>| {
                    let value = saves.peek::<Checkpoint>(RUN);
                    out.lock().unwrap().push(value);
                });
                scene.rules(|mut saving: Saving<'_>| {
                    saving.request::<Checkpoint>(RUN);
                });
            });
    game.description.save_setup.backend = Backend::native(folder.path().to_owned());
    let mut game = game.test()?;
    // The path disappears between boot and drawing the first frame.
    std::fs::rename(&path, folder.join("moved")).unwrap();
    game.draw_sample(0.01, Some(0.5), None)?;
    game.draw_sample(0.01, Some(0.75), None)?;
    game.step()?;
    game.draw_sample(0.01, Some(0.5), None)?;
    let observed = seen.lock().unwrap();
    assert_eq!(
        observed.as_slice(),
        [
            Loaded::Ready(Checkpoint { wave: 7 }),
            Loaded::Ready(Checkpoint { wave: 7 }),
            Loaded::Ready(Checkpoint { wave: 11 })
        ]
    );
    Ok(())
}

fn wait_for_disk(storage: &super::Storage) {
    let Backend::Native(_, disk) = &storage.backend else {
        unreachable!()
    };
    disk.wait();
}

#[test]
fn a_new_checkpoint_reports_the_completed_failure_it_supersedes_once() -> Result {
    let folder = Scratch::new("checkpoint-report");
    let mut game = game(folder.path());
    let tmp = folder
        .path()
        .join(format!(".run.save-{}.tmp", std::process::id()));
    std::fs::create_dir(&tmp).unwrap();
    let store = &mut game.session.saves_mut().storage;
    assert!(store.write(
        RUN,
        crate::save::SlotBytes::encode(&Checkpoint { wave: 7 }),
        0
    ));
    wait_for_disk(store);
    std::fs::remove_dir(&tmp).unwrap();

    // The first tick requests another checkpoint in the same slot.
    let report = game.step_report()?;
    assert_eq!(report.committed, 1);
    assert_eq!(report.output_warnings.len(), 1);
    let warning = &report.output_warnings[0];
    assert!(warning.contains("run.save"), "{warning}");
    assert_eq!(
        game.screen()
            .diagnostics()
            .iter()
            .filter(|line| *line == warning)
            .count(),
        1
    );
    wait_for_disk(&game.session.saves().storage);
    assert_eq!(
        std::fs::read(folder.join("run.save")).unwrap(),
        bytes(&Checkpoint { wave: 1 })
    );
    assert_eq!(game.step_report()?.output_warnings, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_failed_progress_write_is_reported_once_and_retried_without_another_change() -> Result {
    let folder = Scratch::new("progress-report");
    let mut description = Game::new("Progress")
        .saved::<Records>(RECORDS)
        .scene(|scene: &mut Scene| scene.rules(|mut records: ResMut<'_, Records>| records.0 = 7));
    description.description.save_setup.backend = Backend::native(folder.path().to_owned());
    let mut game = description.test()?;
    let tmp = folder
        .path()
        .join(format!(".records.save-{}.tmp", std::process::id()));
    std::fs::create_dir(&tmp).unwrap();
    let path = folder.join("records.save");

    assert_eq!(game.step_report()?.output_warnings, Vec::<String>::new());
    wait_for_disk(&game.session.saves().storage);
    assert!(!path.exists());
    std::fs::remove_dir(&tmp).unwrap();
    let report = game.step_report()?;
    assert_eq!(report.committed, 2);
    assert_eq!(report.output_warnings.len(), 1);
    let warning = &report.output_warnings[0];
    let SaveStatus::Failed(why) = game.save_status(RECORDS) else {
        panic!("failure stays visible while retrying");
    };
    assert!(
        warning.contains("records.save") && warning.contains(&why),
        "{warning}"
    );
    wait_for_disk(&game.session.saves().storage);
    assert_eq!(std::fs::read(path).unwrap(), bytes(&Records(7)));
    assert_eq!(game.step_report()?.output_warnings, Vec::<String>::new());
    assert_eq!(game.save_status(RECORDS), SaveStatus::Written { at: 2 });
    Ok(())
}

#[test]
fn failed_successor_keeps_the_last_durable_checkpoint_even_before_poll() {
    use crate::save::SlotBytes;

    let folder = Scratch::new("durable-before-poll");
    let mut game = game(folder.path());
    let store = &mut game.session.saves_mut().storage;
    let path = folder.path().join("run.save");
    let tmp = folder
        .path()
        .join(format!(".run.save-{}.tmp", std::process::id()));
    let write = |storage: &mut super::Storage, wave: u32| {
        assert!(storage.write(
            RUN,
            SlotBytes::encode(&Checkpoint { wave }),
            u64::from(wave)
        ));
        wait_for_disk(storage);
    };
    write(store, 1);
    store.poll();
    write(store, 2);
    // Disk finished, but the game has not yet polled this success.
    let durable = bytes(&Checkpoint { wave: 2 });
    assert_eq!(std::fs::read(&path).unwrap(), durable);
    std::fs::create_dir(&tmp).unwrap();
    write(store, 3);
    store.poll();
    assert!(matches!(store.status(RUN), SaveStatus::Failed(_)));
    assert_eq!(std::fs::read(&path).unwrap(), durable);
    assert_eq!(
        store.slot_bytes(RUN).unwrap().unwrap().0,
        durable,
        "memory must agree with reopening the save"
    );
    std::fs::remove_dir(&tmp).unwrap();
    write(store, 4);
    store.poll();
    assert!(matches!(store.status(RUN), SaveStatus::Written { at: 4 }));
    assert_eq!(
        store.slot_bytes(RUN).unwrap().unwrap().0,
        bytes(&Checkpoint { wave: 4 })
    );
}

#[test]
fn a_typed_restore_cannot_choose_a_different_save_with_the_same_name() -> Result {
    #[derive(Scene, Default)]
    struct Gate;
    #[derive(Resource, Default)]
    struct Tally(u32);
    let (first, show_first, first_name) = {
        #[derive(Save)]
        struct Pair(u32);
        fn save_first() -> Pair {
            Pair(1)
        }
        #[expect(
            clippy::needless_pass_by_value,
            reason = "rule inputs are passed by value"
        )]
        fn read_first(value: Restored<'_, Pair>, mut tally: ResMut<'_, Tally>) {
            if let Some(point) = value.get() {
                tally.0 += point.0;
            }
        }
        (save_first, read_first, crate::names::type_name::<Pair>())
    };
    let (second, show_second, issued) = {
        #[derive(Save)]
        struct Pair(u32);
        fn save_second() -> Pair {
            Pair(2)
        }
        #[expect(
            clippy::needless_pass_by_value,
            reason = "rule inputs are passed by value"
        )]
        fn read_second(value: Restored<'_, Pair>, mut tally: ResMut<'_, Tally>) {
            if let Some(point) = value.get() {
                tally.0 += point.0 * 10;
            }
        }
        assert_eq!(first_name, crate::names::type_name::<Pair>());
        (save_second, read_second, Pair)
    };
    let base = || Game::new("Snapshots").resource(Tally::default());
    let enter = move |scene: &mut Scene<Gate>| {
        scene.accepts::<Gate>();
        scene.on_enter((show_first, show_second));
    };
    let Err(error) = base().save(first).save(second).scene(enter).test() else {
        panic!("one checkpoint name resolved to two save types");
    };
    assert!(error.to_string().contains("Pair"), "{error}");

    let mut other = base().save(first).scene(enter).test()?;
    other.restore(Gate, issued(7))?;
    assert_eq!(other.resource::<Tally>()?.0, 0);
    assert!(
        matches!(other.save_status(Slot::AUTO), SaveStatus::Failed(reason) if reason.contains("Pair"))
    );

    let mut game = base().save(second).scene(enter).test()?;
    game.restore(Gate, issued(7))?;
    assert_eq!(game.resource::<Tally>()?.0, 70);
    Ok(())
}
