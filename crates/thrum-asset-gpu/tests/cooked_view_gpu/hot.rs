//! A contribution may change its light and transforms without changing its pipelines.
use super::support::{Fixture, Scene, Witness, camera};
use thrum_asset_gpu::MeshPlacement;
use thrum_render::synthetic::FrameLighting;

#[test]
fn the_same_cooked_draw_reuses_its_pipelines_across_scenes() {
    let Some((device, queue, caps)) = super::open() else {
        return;
    };
    super::model_instances::late_cutout(&queue, &caps);
    let direct = caps.clone().without_indirect_execution();
    for (caps, cold) in [(&caps, 4), (&direct, 3)] {
        caps.pool().trim(0);
        let fixture = Fixture {
            caps,
            device: &device,
            queue: &queue,
        };
        let eye = camera([0.4, 1.7, 5.0], [0.0, 0.75, 0.0]);
        let draw = |lux, placement| {
            let FrameLighting::Photometric(mut light) = super::support::LIGHT else {
                unreachable!()
            };
            light.sun_lux = lux;
            fixture.draw_with(
                &eye,
                32,
                Witness::Main,
                Scene {
                    placements: vec![placement],
                    configure: &|_| {},
                    light: FrameLighting::Photometric(light),
                    settle: 0,
                },
            )
        };
        let rock = || MeshPlacement::new("meshes/rock", "textures/white");
        let [title, night, morning] = [50_000., 50., 50_000.].map(|lux| draw(lux, rock()));
        let creates = [&title, &night, &morning].map(|scene| scene.attachment_pipelines);
        eprintln!("attachment pipelines on title, night, morning {creates:?}");
        assert!(title.pixels.iter().any(|pixel| pixel[4] > 0.0));
        assert_ne!(title.pixels, night.pixels);
        assert_eq!(title.pixels, morning.pixels);
        if cfg!(feature = "draw-probe") {
            // Only the uncached readback witness should create a new pipeline.
            assert_eq!(creates, [Some(cold), Some(1), Some(1)]);
        }

        // Transmission changes the forward shader, leaving the caster and culling intact.
        let [changed, repeat] =
            [0.5, 0.5].map(|amount| draw(50_000., rock().transmission(amount, [0.4, 0.2, 0.8])));
        let restored = draw(50_000., rock());
        let variants = [&changed, &repeat, &restored].map(|scene| scene.attachment_pipelines);
        eprintln!("transmission, repeat, restore {variants:?}");
        assert_eq!(changed.pixels, repeat.pixels);
        assert_eq!(restored.pixels, title.pixels);
        if cfg!(feature = "draw-probe") {
            assert_eq!(variants, [Some(2), Some(1), Some(1)]);
        }

        // A glTF model learns its finish only when the resident mesh first binds.
        let model = || draw(50_000., MeshPlacement::model("meshes/rock"));
        let first = model();
        let next = model();
        let finishes = [&first, &next].map(|scene| scene.first_draw_pipelines);
        eprintln!("glTF model through first resident draw {finishes:?}");
        assert_eq!(first.pixels, next.pixels);
        assert!(first.pixels.iter().any(|pixel| pixel[4] > 0.0));
        if cfg!(feature = "draw-probe") {
            assert_eq!(first.attachment_pipelines, Some(1));
            assert_eq!(finishes, [Some(2), Some(1)]);
        }
    }
}
