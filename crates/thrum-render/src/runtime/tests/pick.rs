//! A pick asked of a prepared host.

use super::*;
use crate::{
    pick::{PickAsk, Picked, Thing},
    runtime::FrameError,
};

/// A world whose every picture is one tick on.
struct Ticking(StaticWorld);

impl FrameWorld for Ticking {
    type Page = SourceTick;

    fn source(&self) -> SourceTick {
        self.0.source()
    }
    fn has_current_page(&self) -> bool {
        true
    }
    fn is_threaded(&self) -> bool {
        false
    }
    fn advance(&mut self, now: Duration) -> Result<WorldAdvance, FrameError> {
        let advance = self.0.advance(now)?;
        Ok(WorldAdvance {
            completed_ticks: 1,
            ..advance
        })
    }
    fn publication(&mut self) -> Result<WorldPublication<SourceTick>, FrameError> {
        self.0.publication()
    }
    fn presentation_alpha_at(&self, _: Duration) -> f32 {
        1.0
    }
    fn display_phase_at(&self, _: Duration) -> f32 {
        1.0
    }
    fn is_interpolating(&self) -> bool {
        false
    }
    fn tick_due_time(&self) -> Option<Duration> {
        None
    }
}

fn draw(host: &mut RenderWorld<Ticking, impl SceneSource<SourceTick>>) {
    let report = host.drive(Duration::ZERO, None).expect("a picture");
    assert!(
        report.submitted,
        "submission {} ticks {} dropped {}",
        host.next_submission_order, report.completed_ticks, report.dropped_view
    );
}

fn ask(host: &mut RenderWorld<Ticking, impl SceneSource<SourceTick>>, pixel: [u32; 2]) -> Picked {
    host.ask_pick(PickAsk {
        id: 4,
        pixel,
        interface: None,
    });
    answer(host)
}

fn answer(host: &mut RenderWorld<Ticking, impl SceneSource<SourceTick>>) -> Picked {
    for _ in 0..8 {
        draw(host);
        host.device
            .poll(wgpu::PollType::wait_indefinitely())
            .expect("the picture's end");
        if let Some(answer) = host.take_pick() {
            return answer.expect("a pixel of the picture");
        }
    }
    panic!("no picture answered");
}

#[derive(Default)]
struct Split {
    count: u8,
    seat: u8,
    asked: Option<PickAsk>,
    drawn: Option<(u8, [u32; 2], [u32; 2])>,
    calls: usize,
}

impl SceneSource<SourceTick> for Split {
    fn local_views(&self) -> u8 {
        self.count
    }

    fn select_view(&mut self, seat: u8) {
        self.seat = seat;
    }

    fn pick_asked(&mut self) -> Option<PickAsk> {
        self.calls += 1;
        self.asked.take()
    }

    fn pick_view(&mut self, local: PickAsk, extent: [u32; 2]) -> Option<u32> {
        self.drawn = Some((self.seat, local.pixel, extent));
        Some(9)
    }

    fn extract(&self, into: &mut RenderExtractor, page: &SourceTick) -> ExtractReport {
        StaticScene::default().extract(into, page)
    }

    fn frame(
        &self,
        source: SourceTick,
        alpha: f32,
        extent: [u32; 2],
        lighting: Option<FrameLighting>,
    ) -> Result<SceneFrame, FrameError> {
        StaticScene::default().frame(source, alpha, extent, lighting)
    }

    fn sample_rows(&self, _: SourceTick, _: f32, rows: &mut crate::synthetic::PictureRows<'_>) {
        assert!(rows.dress(
            crate::abi::LogicalPartId::new(0),
            1 << (self.count - 1),
            &[]
        ));
    }
}

#[test]
fn a_pixel_names_the_row_that_drew_it_and_an_unasked_picture_makes_nothing() {
    pollster::block_on(async {
        let Some(crate::test_device::Opened {
            queue,
            capabilities,
            ..
        }) = crate::test_device::open(
            "a_pixel_names_the_row_that_drew_it_and_an_unasked_picture_makes_nothing",
            None,
            crate::capabilities::DeviceProfile::Portable,
            &crate::capabilities::DeviceRestriction::default(),
        )
        else {
            return;
        };
        let source = SourceTick {
            epoch: 2,
            tick: 0,
            timeline: 1,
        };
        let world = Ticking(StaticWorld {
            authority: source,
            publication: source,
        });
        let config = FrameConfig {
            surface: None,
            render_extent: [160, 90],
        };
        let scene = SyntheticScene::grid(1).expect("one row");
        let mut host = RenderWorld::new(
            &capabilities,
            &queue,
            config,
            world,
            StaticScene::default(),
            scene,
            1.0,
        )
        .await
        .expect("prepared host");
        for _ in 0..3 {
            draw(&mut host);
            host.device
                .poll(wgpu::PollType::wait_indefinitely())
                .expect("the picture's end");
        }
        assert!(
            !host.pick.busy() && host.pick.retained_targets() == 0,
            "nobody asked"
        );
        let middle = ask(&mut host, [80, 45]);
        assert_eq!(middle.things[0].thing, Thing::Instance(0), "{middle:?}");
        assert_eq!(middle.extent, [160, 90]);
        assert!(middle.at.is_some());
        let [left, top, right, bottom] = middle.things[0].bounds.expect("a box");
        assert!(left < 80.0 && right > 80.0 && top < 45.0 && bottom > 45.0);
        let corner = ask(&mut host, [1, 1]);
        assert_eq!(corner.things[0].thing, Thing::Sky, "{corner:?}");
        assert!(corner.at.is_none());
        host.ask_pick(PickAsk {
            id: 5,
            pixel: [160, 0],
            interface: None,
        });
        draw(&mut host);
        assert!(host.take_pick().expect("a refusal").is_err());

        split_views(&capabilities, &queue, source).await;
    });
}

async fn split_views(capabilities: &DeviceContext, queue: &wgpu::Queue, source: SourceTick) {
    let world = Ticking(StaticWorld {
        authority: source,
        publication: source,
    });
    let mut split = RenderWorld::new(
        capabilities,
        queue,
        FrameConfig::offscreen([160, 90]),
        world,
        Split {
            count: 2,
            ..Split::default()
        },
        SyntheticScene::grid(1).expect("one row"),
        1.0,
    )
    .await
    .expect("split picture");
    draw(&mut split);
    split
        .device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("first pair");
    assert_eq!(split.source().calls, 1);
    let right = ask(&mut split, [120, 45]);
    assert_eq!(right.ask.pixel, [120, 45]);
    assert_eq!(right.extent, [160, 90]);
    assert_eq!(right.things[0].thing, Thing::Instance(0), "{right:?}");
    let [left, top, end, bottom] = right.things[0].bounds.expect("right box");
    assert!((80.0..120.0).contains(&left) && end > 120. && top < 45. && bottom > 45.);
    let other = ask(&mut split, [40, 45]);
    assert_eq!(other.extent, [160, 90]);
    assert_eq!(other.things[0].thing, Thing::Sky, "{other:?}");

    // A source request takes the next window, leaving the tool in
    // the queue. The camera that drew the source pixel names its rows.
    split.source_mut().count = 4;
    split.source_mut().asked = Some(PickAsk {
        id: 8,
        pixel: [120, 67],
        interface: None,
    });
    let priority = ask(&mut split, [40, 22]);
    assert_eq!(
        priority.ask,
        PickAsk {
            id: 8,
            pixel: [120, 67],
            interface: Some(9)
        }
    );
    assert_eq!(priority.things[0].thing, Thing::Instance(0), "{priority:?}");
    assert_eq!(priority.extent, [160, 90]);
    assert_eq!(split.source().drawn, Some((3, [40, 22], [80, 45])));
    let tool = answer(&mut split);
    assert_eq!(tool.ask.id, 4);
    assert_eq!(tool.things[0].thing, Thing::Sky, "{tool:?}");
    split.ask_pick(PickAsk {
        id: 9,
        pixel: [160, 0],
        interface: None,
    });
    draw(&mut split);
    assert!(matches!(
        split.take_pick(),
        Some(Err(crate::error::RenderError::NoSuchPixel {
            pixel: [160, 0],
            extent: [160, 90]
        }))
    ));
}
