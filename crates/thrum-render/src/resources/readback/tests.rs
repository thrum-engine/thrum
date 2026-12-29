use super::{CaptureLayout, CaptureSource, EXPOSURE_SAMPLE_BYTES};
use crate::error::RenderError;

#[test]
fn aligned_capture_allocations_match_both_budgeted_buffers() {
    for source in [
        CaptureSource::Sdr,
        CaptureSource::Edr,
        CaptureSource::SceneLinear,
        CaptureSource::NativeOutput,
        CaptureSource::NativeHistory,
    ] {
        let pixels = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT / source.bytes_per_pixel();
        for (width, blocks) in [(1, 1u64), (pixels - 1, 1), (pixels, 1), (pixels + 1, 2)] {
            let extent = [width, 3];
            let stage =
                blocks * u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * 3 + EXPOSURE_SAMPLE_BYTES;
            let limits = wgpu::Limits {
                max_buffer_size: stage,
                ..Default::default()
            };
            let layout = CaptureLayout::new(extent, source, &limits).expect("exact fit");
            let cpu = u64::from(width) * 3 * u64::from(source.bytes_per_pixel());
            assert_eq!(source.buffer_bytes(extent), (stage, cpu));
            assert_eq!(layout.staging_bytes(), stage);
            let short = wgpu::Limits {
                max_buffer_size: stage - 1,
                ..limits
            };
            assert!(matches!(
                CaptureLayout::new(extent, source, &short),
                Err(RenderError::TargetExtent)
            ));
        }
    }
}

#[test]
fn oversized_copies_are_refused_before_allocating_or_wrapping_the_budget() {
    let source = CaptureSource::SceneLinear;
    let extent = [u32::MAX; 2];
    assert!(matches!(
        CaptureLayout::for_extent(extent, source),
        Err(RenderError::TargetExtent)
    ));
    assert_eq!(source.buffer_bytes(extent), (u64::MAX, u64::MAX));
    let limits = wgpu::Limits::default();
    for extent in [[0, 2], [2, 0], [1, limits.max_texture_dimension_2d + 1]] {
        assert!(matches!(
            CaptureLayout::new(extent, source, &limits),
            Err(RenderError::TargetExtent)
        ));
    }
}

#[test]
fn same_pitch_and_size_do_not_make_distinct_capture_sources_interchangeable() {
    let layout = |source| CaptureLayout::for_extent([5, 4], source).unwrap();
    let scene = layout(CaptureSource::SceneLinear);
    for other in [
        CaptureSource::Sdr,
        CaptureSource::Edr,
        CaptureSource::NativeOutput,
        CaptureSource::NativeHistory,
    ] {
        assert_eq!(scene.staging_bytes(), layout(other).staging_bytes());
        assert_ne!(scene, layout(other));
    }
}
