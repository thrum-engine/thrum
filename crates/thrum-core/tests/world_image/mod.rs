//! A portable world crosses epochs without copying runtime-local history.

mod fixture;

use fixture::{IDENTITY, LIMIT, digest, image, runtime, source};
use thrum_core::StableId;

fn take<const N: usize>(bytes: &mut &[u8]) -> [u8; N] {
    let (value, remainder) = bytes.split_first_chunk().expect("fixed field");
    *bytes = remainder;
    *value
}

fn u64_field(bytes: &mut &[u8]) -> u64 {
    u64::from_le_bytes(take(bytes))
}

fn u32_field(bytes: &mut &[u8]) -> u32 {
    u32::from_le_bytes(take(bytes))
}

fn u128_field(bytes: &mut &[u8]) -> u128 {
    u128::from_le_bytes(take(bytes))
}

fn assert_metadata(bytes: &mut &[u8]) {
    assert_eq!(take::<8>(bytes), *b"THRWIMG1");
    assert_eq!(take::<32>(bytes), IDENTITY.0);
    assert_eq!(u64_field(bytes), bytes.len() as u64, "payload size");
    assert_eq!(u64_field(bytes), 1, "committed tick");
    assert_eq!(u64_field(bytes), 6, "slot capacity");
    let slots = [
        (1, 2, 45, 1),
        (0, 2, 0, 0),
        (1, 1, 30, 0),
        (1, 1, 40, 0),
        (0, 1, 0, 0),
        (0, 1, 0, 0),
    ];
    for (live, generation, identity, structure) in slots {
        assert_eq!(take::<1>(bytes)[0], live, "live flag");
        assert_eq!(u64_field(bytes), generation, "generation");
        assert_eq!(u128_field(bytes), identity, "stable identity");
        assert_eq!(u64_field(bytes), structure, "structural change tick");
    }
    assert_eq!(u64_field(bytes), 3, "free-list size");
    for free in [5, 4, 1] {
        assert_eq!(u32_field(bytes), free, "free-list order");
    }
    for (present, slot) in [(1, 0), (0, 0), (1, 2), (1, 3), (0, 0), (0, 0)] {
        assert_eq!(take::<1>(bytes)[0], present, "identity index presence");
        assert_eq!(u32_field(bytes), slot, "identity index lookup");
    }
    assert_eq!(take::<1>(bytes), [1], "row directory present");
    for map in [[0, 2, 1, 3, 4, 5]; 2] {
        assert_eq!(u64_field(bytes), 6, "row directory map size");
        let actual = std::array::from_fn(|_| u64_field(bytes));
        assert_eq!(actual, map, "row directory map");
    }
    assert_eq!(u64_field(bytes), 2, "active prefix length");
}

fn assert_columns(bytes: &mut &[u8]) {
    assert_eq!(
        u128_field(bytes),
        12,
        "schema order differs from registration order"
    );
    let change_ticks: [u64; 6] = std::array::from_fn(|_| u64_field(bytes));
    assert_eq!(change_ticks, [0; 6], "unchanged u8 change ticks");
    assert_eq!(
        take::<7>(bytes),
        [0, 0, 1, 7, 0, 0, 0],
        "u8 presence and value"
    );
    assert_eq!(u128_field(bytes), 104, "indexed schema");
    let change_ticks: [u64; 6] = std::array::from_fn(|_| u64_field(bytes));
    assert_eq!(
        change_ticks,
        [0, 0, 1, 0, 0, 0],
        "indexed component change ticks"
    );
    assert_eq!(take::<1>(bytes), [1], "spawned component presence");
    assert_eq!(
        i32::from_le_bytes(take(bytes)),
        12,
        "spawned component value"
    );
    assert_eq!(take::<2>(bytes), [0, 1], "surviving component presence");
    assert_eq!(
        i32::from_le_bytes(take(bytes)),
        19,
        "indexed component value"
    );
    assert_eq!(take::<3>(bytes), [0, 0, 0], "absent component slots");
    assert_eq!(u64_field(bytes), 18, "game resource");
    assert_eq!(*bytes, []);
}

#[test]
fn canonical_fields_and_fresh_runtime_round_trip() {
    let (mut authority, mut rules, undo) = source();
    let bytes = image(&authority, &rules);
    let mut fields = bytes.as_slice();
    assert_metadata(&mut fields);
    assert_columns(&mut fields);

    let (mut restored, mut game) = runtime(2, false);
    game.resource = 0;
    restored
        .restore_world_image(IDENTITY, &mut game.resource, &bytes, LIMIT)
        .expect("restore");
    assert_ne!(restored.epoch(), authority.epoch());
    assert!(
        restored.rewind_many(&mut [undo]).is_err(),
        "source history is foreign"
    );
    assert_eq!(digest(&authority, &rules), digest(&restored, &game));
    assert_eq!(image(&restored, &game), bytes);
    assert_eq!(game.resource, 18);
    assert_eq!(restored.tick(), 1);
    restored.publish_initial(&mut game, &mut ());

    authority
        .step(&mut rules, &mut ())
        .expect("source spawns again");
    restored
        .step(&mut game, &mut ())
        .expect("restored world spawns again");
    let view = restored.read();
    for (slot, id, generation) in [(1, 50, 2), (4, 60, 1)] {
        let live = view.live_at_slot(slot).expect("reused free slot");
        assert_eq!(live.stable_id(), StableId(id));
        assert_eq!(live.handle().generation, generation);
    }
    assert_eq!(digest(&authority, &rules), digest(&restored, &game));
    assert_eq!(image(&authority, &rules), image(&restored, &game));
}

#[test]
fn a_late_join_after_a_spike_keeps_retired_generations_and_the_spawn_stack() {
    const CAPACITY: usize = 1_025;
    const BUDGET: usize = 2 * 1_024 * 1_024;
    let (mut host, mut rules) = fixture::sized(10, true, CAPACITY);
    for slot in 4..CAPACITY {
        host.seed(StableId(1_000 + slot as u128), |writer| {
            writer.add(1_i32)?;
            Ok(())
        })
        .expect("temporary entity");
    }
    host.publish_initial(&mut rules, &mut ());
    let old = host.read().live_at_slot(1_024).expect("temporary").handle();
    host.step(&mut rules, &mut ()).expect("retire");
    let bytes = image(&host, &rules);
    println!("{} slots after retirement, {} bytes", CAPACITY, bytes.len());

    let (mut guest, mut replica) = fixture::sized(11, false, CAPACITY);
    guest
        .restore_world_image(IDENTITY, &mut replica.resource, &bytes, BUDGET)
        .expect("late join");
    assert_eq!(image(&guest, &replica), bytes);
    assert_eq!(digest(&guest, &replica), digest(&host, &rules));
    guest.publish_initial(&mut replica, &mut ());
    guest.step(&mut replica, &mut ()).expect("guest reuses");
    host.step(&mut rules, &mut ()).expect("host reuses");
    assert_eq!(digest(&guest, &replica), digest(&host, &rules));
    for world in [&host, &guest] {
        let read = world.read();
        let new = read.live_at_slot(old.slot).expect("highest slot next");
        assert_eq!(new.stable_id(), StableId(60));
        assert_eq!(new.handle().generation, old.generation + 1);
    }
    assert!(
        bytes.len() < CAPACITY * 33,
        "a run of retired metadata still costs a full slot array"
    );
}

#[test]
fn the_next_world_image_can_reuse_a_destination_after_overflow() {
    use thrum_core::profile::StateBytes;
    let (host, rules, _) = source();
    let expected = image(&host, &rules);
    let mut buffer = StateBytes::new(expected.len());
    assert!(
        host.write_world_image_with(IDENTITY, &mut buffer, |sink| {
            use thrum_core::profile::StateEncode;
            rules.resource.encode(sink);
            10_u64.encode(sink);
        })
        .is_err()
    );
    host.write_bounded_world_image(IDENTITY, &rules.resource, &mut buffer)
        .expect("retry");
    assert_eq!(buffer.into_bytes().expect("fits"), expected);
}

#[test]
fn runs_cannot_overflow_the_capacity_or_escape_the_decode_budget() {
    const CAPACITY: usize = 260;
    const BUDGET: usize = 256 * 1_024;
    const VACANT: usize = 48 + 8 + 8;
    const LENGTH: usize = VACANT + 1 + 8;
    const FREE: usize = LENGTH + 4 + 8;
    const TICKS: usize = FREE + 8 + 4 + 1 + 2 * (8 + 8 * CAPACITY) + 8 + 16;
    const GAP: usize = TICKS + 4 + 8;
    let (host, rules) = fixture::sized(2, false, CAPACITY);
    let valid = image(&host, &rules);
    assert_eq!(&valid[..8], b"THRWIMR1");
    assert_eq!(valid[GAP], u8::MAX);
    let (mut guest, mut replica) = fixture::sized(3, false, CAPACITY);
    let before = digest(&guest, &replica);
    let mut refuse = |bytes: &[u8], limit| {
        let (result, work) = thrum_test_support::allocations::count(|| {
            guest.restore_world_image(IDENTITY, &mut replica.resource, bytes, limit)
        });
        assert!(result.is_err());
        assert!(usize::try_from(work.bytes).unwrap() <= limit);
        assert_eq!(digest(&guest, &replica), before);
    };
    refuse(&valid, valid.len());
    for (offset, number) in [
        (LENGTH, 0),
        (LENGTH, u32::MAX),
        (FREE + 8, u32::MAX),
        (TICKS, 0),
        (TICKS, u32::MAX),
        (GAP + 1, 0),
        (GAP + 1, 254),
        (GAP + 1, 261),
    ] {
        let mut corrupt = valid.clone();
        corrupt[offset..offset + 4].copy_from_slice(&number.to_le_bytes());
        refuse(&corrupt, BUDGET);
    }
    for end in (48..valid.len()).step_by(13).chain([valid.len() - 1]) {
        let mut cut = valid[..end].to_vec();
        cut[40..48].copy_from_slice(&((end - 48) as u64).to_le_bytes());
        refuse(&cut, BUDGET);
    }
    guest
        .restore_world_image(IDENTITY, &mut replica.resource, &valid, BUDGET)
        .expect("still fresh");
    assert_eq!(digest(&guest, &replica), digest(&host, &rules));
}

#[test]
fn checking_a_directory_uses_only_the_readers_catalogs_and_can_refuse_before_install() {
    use std::sync::Arc;
    use thrum_core::profile::{StateDecode, StateDecodeError, StateReader};

    let (authority, rules, _) = source();
    let bytes = image(&authority, &rules);
    let (mut restored, mut game) = runtime(2, false);
    let mut reader = StateReader::new(&bytes, LIMIT).expect("input");
    reader.give(Arc::new(1_u8));
    reader.give(Arc::new(19_u32));
    reader.give(Arc::new(2_u8));
    let mut checked = false;
    let refused =
        restored.restore_world_image_checked(IDENTITY, reader, |tick, input, directory| {
            assert_eq!(tick, 1);
            assert_eq!(input.given::<u8>(), Some(&2));
            assert_eq!(input.given::<u32>(), Some(&19));
            assert!(directory.contains(StableId(45)));
            assert!(!directory.contains(StableId(20)));
            assert_eq!(
                directory.identities().collect::<Vec<_>>(),
                [StableId(45), StableId(30), StableId(40)]
            );
            assert_eq!(u64::decode(input)?, 18);
            checked = true;
            Err::<(), _>(StateDecodeError::Invalid)
        });
    assert!(refused.is_err());
    assert!(checked);
    assert_eq!(restored.tick(), 0);
    assert!(restored.is_empty());
    restored
        .restore_world_image(IDENTITY, &mut game.resource, &bytes, LIMIT)
        .expect("new attempt");
    assert_eq!(digest(&authority, &rules), digest(&restored, &game));
}
