//! WATERS' secondary view requests through the actual water contribution on Metal.
#[cfg(target_os = "macos")]
use crate::support;
#[cfg(target_os = "macos")]
use crate::support::mirrors;

thrum_test_support::macos_gpu_test! {
fn two_viewports_draw_and_keep_level_identity() {
    let Some(gpu) = thrum_test_support::gpu("water mirror view selection", Some(wgpu::Backend::Metal)) else { return };
    let (mut rig, report, _) = mirrors::fixture(&gpu, true);
    for extent in [50, 25] {
        rig.host.set_quality_knob("water.mirror_view_extent", extent).expect("mirror extent");
        rig.frame();
        let draws = report.lock().expect("water report").submitted_mirrors.expect("prepared mirrors");
        let size = if extent == 50 { [80, 45] } else { [40, 23] };
        let levels = draws.map(|view| {
            let view = view.expect("two levels in view");
            assert_eq!(view.extent, size);
            view.level
        });
        assert!(levels.contains(&0.0) && levels.contains(&4.0), "{levels:?}");
    }
    let view = support::optics::camera([19.0, 21.0, -6.0], [20.0, 5.0, 1.0], 0.8, 1.0 / 2048.0);
    rig.host.continuous_source_mut().view = view;
    rig.frame();
    let draws = report.lock().expect("water report").submitted_mirrors.expect("prepared mirrors");
    assert!(draws.iter().flatten().any(|draw| draw.level.to_bits() == 8.0_f32.to_bits()), "{draws:?}");
}
}

thrum_test_support::macos_gpu_test! {
fn two_players_keep_their_own_mirror_levels_and_previous_eyes() {
    let Some(gpu)=thrum_test_support::gpu("water cameras",Some(wgpu::Backend::Metal)) else{return;};
    let (mut rig,report,_) = mirrors::fixture(&gpu,true);
    let far=support::optics::camera([19.0,21.0,-6.0],[20.0,5.0,1.0],0.8,1.0/2048.0);
    rig.host.continuous_source_mut().other=Some(far);
    for draw in 0..4 {
        rig.frame();
        let eyes=report.lock().expect("water").players;
        let [Some(a),Some(b),None,None]=eyes else {panic!("{eyes:?}")};
        assert!((a.eye[0]-1.0).abs()<0.01 && (b.eye[0]-19.0).abs()<0.01,"{eyes:?}");
        for view in [a,b] {
            let previous=(draw!=0).then_some(view.eye.map(f32::to_bits));
            assert_eq!(view.previous_eye.map(|eye|eye.map(f32::to_bits)), previous,"{view:?}");
        }
        let has=|eye:thrum_water::WaterCameraReport,level:f32|eye.mirrors.into_iter().flatten().any(|m|m.level.to_bits()==level.to_bits());
        assert!(has(a,0.) && has(b,8.),"{eyes:?}");
    }
    rig.host.continuous_source_mut().other=None;
    rig.frame();
    rig.host.continuous_source_mut().other=Some(far);
    rig.frame();
    let eyes=report.lock().expect("water").players;
    assert_eq!(eyes[1].expect("returned camera").previous_eye,None);
}
}
