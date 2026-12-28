//! Independent products, joined in cell order.

use thrum_core::sim::Executor;

/// Make `count` things with the engine's worker pool, in index order on return.
///
/// # Panics
/// A maker panicked. The other shares finish before the panic propagates.
pub fn spread<T: Send>(
    executor: Executor,
    count: usize,
    make: impl Fn(usize) -> T + Sync,
) -> Vec<T> {
    if count < 2 {
        return (0..count).map(make).collect();
    }
    let mut made: Vec<Option<T>> = std::iter::repeat_with(|| None).take(count).collect();
    executor.with_crew(|crew| {
        crew.each_mut(&mut made, 1, |at, slot| slot[0] = Some(make(at)));
    });
    made.into_iter()
        .map(|one| one.expect("every cell filled once"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completion_order_cannot_reorder_the_products() {
        for count in [0, 1, 2, 17, 100] {
            let actual = spread(Executor::shuffled(19), count, |at| (at, at * at));
            let expected: Vec<_> = (0..count).map(|at| (at, at * at)).collect();
            assert_eq!(actual, expected);
        }
    }
}
