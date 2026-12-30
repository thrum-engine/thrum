//! Keep the WebGPU event loop free while the fixtures wait for actual GPU work.
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
pub(super) use std::time::Instant;
#[cfg(target_arch = "wasm32")]
pub(super) use web_time::Instant;

#[cfg(target_arch = "wasm32")]
mod browser {
    use wasm_bindgen::prelude::*;

    #[wasm_bindgen]
    extern "C" {
        #[wasm_bindgen(js_name = setTimeout)]
        pub(super) fn timeout(callback: &js_sys::Function, ms: u32) -> i32;
    }
}

#[cfg_attr(
    not(target_arch = "wasm32"),
    expect(
        clippy::unused_async,
        reason = "native uses the same fixture suspension points"
    )
)]
pub(crate) async fn pause() {
    #[cfg(target_arch = "wasm32")]
    {
        let promise = js_sys::Promise::new(&mut |resolve, _| {
            browser::timeout(&resolve, 1);
        });
        wasm_bindgen_futures::JsFuture::from(promise)
            .await
            .expect("browser timer");
    }
    #[cfg(not(target_arch = "wasm32"))]
    std::thread::sleep(Duration::from_millis(1));
}

#[cfg(target_arch = "wasm32")]
pub(crate) async fn copy_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    source: &wgpu::Buffer,
) -> Vec<u8> {
    use thrum_test_support::readback::Readback;
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    let copy = Readback::buffer(device, &mut encoder, source, ..);
    queue.submit([encoder.finish()]);
    copy.wait_async(device, Duration::from_secs(15), Instant::now, pause)
        .await
}
