use super::ShapeTexels;
use std::sync::atomic::{AtomicUsize, Ordering};

#[test]
fn one_field_reuses_all_four_bytes_across_threads_and_another_starts_empty() {
    let first = ShapeTexels::default();
    let second = ShapeTexels::default();
    let fills = AtomicUsize::new(0);
    let sample = |cache: &ShapeTexels, green| {
        cache
            .lookup([0; 3], || {
                fills.fetch_add(1, Ordering::Relaxed);
                [1.0, green, 0.0, 0.75]
            })
            .map(f64::to_bits)
    };
    let expected = [1.0, 128.0 / 255.0, 0.0, 191.0 / 255.0].map(f64::to_bits);
    assert_eq!(sample(&first, 0.5), expected);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| assert_eq!(sample(&first, 0.5), expected));
        }
    });
    assert_eq!(fills.load(Ordering::Relaxed), 1);
    assert_ne!(sample(&second, 0.0), expected);
    assert_eq!(fills.load(Ordering::Relaxed), 2);
}

#[test]
fn replacing_a_wrapped_texel_never_pairs_its_key_with_another_colour() {
    // These two wrapped texels share slot zero of the direct-mapped cache.
    let cache = ShapeTexels::default();
    let fills = AtomicUsize::new(0);
    for texel in [[0; 3], [98, 4, 0], [0; 3]] {
        cache.lookup(texel, || {
            fills.fetch_add(1, Ordering::Relaxed);
            [0.0; 4]
        });
    }
    assert_eq!(fills.load(Ordering::Relaxed), 3);
    std::thread::scope(|scope| {
        for (texel, value) in [([0; 3], 0.0_f64), ([98, 4, 0], 1.0_f64)] {
            let cache = &cache;
            scope.spawn(move || {
                for _ in 0..1024 {
                    let sample = cache.lookup(texel, || [value; 4]);
                    assert_eq!(sample.map(f64::to_bits), [value.to_bits(); 4]);
                }
            });
        }
    });
}
