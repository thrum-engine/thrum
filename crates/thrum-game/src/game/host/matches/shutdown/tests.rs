use super::{DRAIN, Duration, Limits, Shutdown};

fn running() -> Shutdown {
    Shutdown::new(Some(Limits {
        empty: Duration::from_secs(4),
        longest: Duration::from_secs(90),
    }))
}

#[test]
fn an_unmanaged_match_waits_for_a_request_even_when_empty() {
    let mut watch = Shutdown::new(None);
    assert!(!watch.managed());
    assert!(!watch.stop(Duration::ZERO, true, false));
    assert!(!watch.stop(Duration::from_secs(3600), true, false));
    assert!(watch.stop(Duration::from_secs(3601), true, true));
    assert!(running().managed());
}

#[test]
fn a_seat_restarts_the_empty_timer_and_the_last_link_can_drain_at_once() {
    let mut watch = running();
    let at = Duration::from_secs;
    assert!(!watch.stop(at(9), false, false));
    assert!(!watch.stop(at(10), true, false));
    assert!(!watch.stop(at(13), false, false));
    assert!(!watch.stop(at(14), true, false));
    assert!(!watch.stop(at(17), true, false));
    assert!(!watch.drained(at(17), true));
    assert!(watch.stop(at(18), true, false));
    assert!(!watch.stop(at(19), true, true));
    assert!(!watch.drained(at(18), false));
    assert!(watch.drained(at(18), true));
}

#[test]
fn expiry_and_external_stop_each_start_one_bounded_drain() {
    for (elapsed, requested) in [(90, false), (2, true)] {
        let mut watch = running();
        let clock = Duration::from_secs(elapsed);
        assert!(watch.stop(clock, false, requested));
        assert!(!watch.stop(clock + Duration::from_secs(1), false, true));
        let until = (clock + DRAIN)
            .checked_sub(Duration::from_nanos(1))
            .expect("one nanosecond before the deadline");
        assert!(!watch.drained(until, false));
        assert!(watch.drained(clock + DRAIN, false));
    }
}
