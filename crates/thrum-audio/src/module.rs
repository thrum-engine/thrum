//! The import-free WebAssembly entry points. Samples are interleaved in module memory.
#![expect(
    unsafe_code,
    reason = "the documented WebAssembly exports have fixed symbol names"
)]

use crate::diagnostics::{ReferenceRun, TurningRun};

struct Module {
    reference: Option<ReferenceRun>,
    turning: Option<TurningRun>,
    echoing: Option<TurningRun>,
    output: Box<[f32]>,
    products: Box<[u8]>,
    lengths: [usize; 4],
}

// SAFETY: The import-free module gives its caller a unique, stable handle.
// The bound exports use it serially until that instance's memory is released.
#[unsafe(no_mangle)]
extern "C" fn audio_proof_context() -> Box<Module> {
    Box::new(Module {
        reference: None,
        turning: None,
        echoing: None,
        output: vec![0.0; 8192].into_boxed_slice(),
        products: vec![0; 16_384].into_boxed_slice(),
        lengths: [0; 4],
    })
}

impl Module {
    fn inputs(&self) -> [&[u8]; 4] {
        let mut bytes = self.products.as_ref();
        self.lengths.map(|len| {
            let (product, remaining) = bytes.split_at(len);
            bytes = remaining;
            product
        })
    }
}

// SAFETY: Each export has an audio-specific name unique to this module.
#[unsafe(no_mangle)]
extern "C" fn audio_product_buffer(m: &mut Module) -> *mut u8 {
    m.products.as_mut_ptr()
}

// SAFETY: Each export has an audio-specific name unique to this module.
#[unsafe(no_mangle)]
extern "C" fn audio_product_lengths(
    m: &mut Module,
    a: usize,
    b: usize,
    c: usize,
    d: usize,
) -> bool {
    let lengths = [a, b, c, d];
    if lengths.into_iter().fold(0_usize, usize::saturating_add) > m.products.len() {
        return false;
    }
    m.lengths = lengths;
    true
}

// SAFETY: Each export has an audio-specific name unique to this module.
#[unsafe(no_mangle)]
extern "C" fn audio_reference_prepare(m: &mut Module) {
    m.reference = Some(ReferenceRun::new(m.inputs()).expect("valid reference products"));
}

// SAFETY: Each export has an audio-specific name unique to this module.
#[unsafe(no_mangle)]
extern "C" fn audio_reference_pull(m: &mut Module, requested: usize) -> usize {
    let samples = requested.saturating_mul(2).min(m.output.len());
    m.reference
        .as_mut()
        .map_or(0, |reference| reference.pull(&mut m.output[..samples]))
}

// SAFETY: Each export has an audio-specific name unique to this module.
#[unsafe(no_mangle)]
extern "C" fn audio_turning_prepare(m: &mut Module) {
    m.turning = Some(TurningRun::new().expect("a valid run"));
}

// SAFETY: Each export has an audio-specific name unique to this module.
#[unsafe(no_mangle)]
extern "C" fn audio_turning_pull(m: &mut Module, requested: usize) -> usize {
    let samples = requested.saturating_mul(2).min(m.output.len());
    m.turning
        .as_mut()
        .map_or(0, |turning| turning.pull(&mut m.output[..samples]))
}

// SAFETY: Each export has an audio-specific name unique to this module.
#[unsafe(no_mangle)]
extern "C" fn audio_echoing_prepare(m: &mut Module) {
    m.echoing = Some(TurningRun::echoing().expect("a valid run"));
}

// SAFETY: Each export has an audio-specific name unique to this module.
#[unsafe(no_mangle)]
extern "C" fn audio_echoing_pull(m: &mut Module, requested: usize) -> usize {
    let samples = requested.saturating_mul(2).min(m.output.len());
    m.echoing
        .as_mut()
        .map_or(0, |echoing| echoing.pull(&mut m.output[..samples]))
}

// SAFETY: Each export has an audio-specific name unique to this module.
#[unsafe(no_mangle)]
extern "C" fn audio_output_samples(m: &Module) -> *const f32 {
    m.output.as_ptr()
}
