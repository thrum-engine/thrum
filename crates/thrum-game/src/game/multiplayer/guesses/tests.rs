use super::{COSTS, Cost, Duration, VecDeque, middle, push};

#[test]
fn the_upper_middle_sample_is_stable_across_wraps_and_ties() {
    let mut costs = VecDeque::new();
    assert_eq!(middle(&costs).to_bits(), 0.0_f64.to_bits());
    for tick in 0..COSTS * 4 {
        let nanos = u64::try_from((tick * 13 + 7) % 29).unwrap();
        push(&mut costs, Duration::from_nanos(nanos));
        let mut ordered: Vec<_> = costs.iter().copied().collect();
        ordered.sort_unstable();
        let wanted = ordered[ordered.len() / 2].as_secs_f64() * 1e6;
        assert_eq!(middle(&costs).to_bits(), wanted.to_bits());
    }
}

#[test]
fn a_row_includes_the_rewind_and_replaces_the_single_tick_estimate() {
    let mut cost = Cost::default();
    cost.stepped(Duration::from_secs(2), true);
    assert_eq!(cost.micros().to_bits(), 1e6_f64.to_bits());
    cost.went_back(Duration::from_secs(1));
    cost.stepped(Duration::from_secs(2), false);
    assert_eq!(cost.micros().to_bits(), 1e6_f64.to_bits());
    cost.stepped(Duration::from_secs(3), true);
    assert_eq!(cost.micros().to_bits(), 3e6_f64.to_bits());
}

#[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
#[test]
fn repeated_cost_queries_allocate_nothing() {
    let mut cost = Cost::default();
    for nanos in 0..64 {
        cost.stepped(Duration::from_nanos(nanos), true);
    }
    let ((), work) = thrum_test_support::allocations::count(|| {
        for _ in 0..2048 {
            std::hint::black_box(std::hint::black_box(&cost).micros());
        }
    });
    assert_eq!(work.count, 0, "{work:?}");
}
