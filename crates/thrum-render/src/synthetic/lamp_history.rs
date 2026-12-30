//! A camera stores the lamps from its last submitted picture. The cluster
//! projection decides which pixels a change in those sources can affect.
use super::cluster::{LOOKED_THROUGH, jumped};
use super::view::SyntheticView;
use crate::lighting::lamps::SyntheticPointLight;

/// Only a submission changes what this camera has seen. A retry replaces the
/// candidate even when its predecessor was fully encoded and then discarded.
#[derive(Default)]
pub(super) struct LampHistory {
    shown: Vec<SyntheticPointLight>,
    pending: Vec<SyntheticPointLight>,
}

impl LampHistory {
    pub(super) fn prepare(
        &mut self,
        lamps: &[SyntheticPointLight],
        view: &SyntheticView,
    ) -> [f32; 4] {
        // One over the comparison limit preserves the decision to skip a
        // crowded picture without retaining every source in it.
        lamps[..lamps.len().min(LOOKED_THROUGH + 1)].clone_into(&mut self.pending);
        jumped(&self.shown, &self.pending, view)
    }

    pub(super) fn skip(&mut self) {
        self.pending.clear();
    }

    pub(super) fn submitted(&mut self) {
        std::mem::swap(&mut self.shown, &mut self.pending);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_discarded_switch_leaves_the_same_change_for_the_retry() {
        let view = SyntheticView::default();
        let bright = [SyntheticPointLight {
            position: [0.0, 0.0, 0.5],
            candela: [8.0; 3],
            ..SyntheticPointLight::DARK
        }];
        let mut history = LampHistory::default();
        let area = history.prepare(&bright, &view);
        assert!(area[2] > area[0] && area[3] > area[1]);
        // Neither the first attempt nor its retry has reached the queue.
        assert_eq!(history.prepare(&bright, &view), area);
        assert_eq!(history.prepare(&[], &view), [0.0; 4]);
        assert_eq!(history.prepare(&bright, &view), area);
        history.submitted();
        assert_eq!(history.prepare(&bright, &view), [0.0; 4]);
        assert_eq!(history.prepare(&[], &view), area);
        assert_eq!(history.prepare(&[], &view), area);
        history.submitted();
        assert_eq!(history.prepare(&[], &view), [0.0; 4]);
    }

    #[test]
    fn a_crowded_picture_skips_only_the_comparisons_it_participates_in() {
        let view = SyntheticView::default();
        let mut history = LampHistory::default();
        let lamp = SyntheticPointLight {
            position: [0.0, 0.0, 0.5],
            candela: [8.0; 3],
            ..SyntheticPointLight::DARK
        };
        let crowd = vec![lamp; LOOKED_THROUGH * 2];
        assert_eq!(history.prepare(&crowd, &view), [0.0; 4]);
        assert!(history.pending.len() <= LOOKED_THROUGH + 1);
        history.submitted();
        assert_eq!(history.prepare(&[], &view), [0.0; 4]);
        history.submitted();
        assert!(history.prepare(&crowd[..LOOKED_THROUGH], &view)[2] > 0.0);
        history.skip();
        history.submitted();
        assert!(history.prepare(&[lamp], &view)[2] > 0.0);
    }

    #[test]
    fn a_lamp_jumps_when_it_is_switched_and_not_as_it_is_carried_or_sorted_anew() {
        let at = |x: f32, z: f32, light: f32| SyntheticPointLight {
            position: [x, 2.0, z],
            radius: 5.0,
            candela: [light; 3],
            cone: None,
            body: [[0.0; 3]; 3],
            carried: None,
        };
        let lamp = |x, light| at(x, 0.0, light);
        let view = SyntheticView::perspective(
            [4.5, 2.0, 20.0],
            [4.5, 2.0, 0.0],
            [0.0, 1.0, 0.0],
            1.0,
            1.0,
            0.1,
            100.0,
        )
        .unwrap();
        let mut history = LampHistory::default();
        let mut reached = |lamps: &[SyntheticPointLight]| {
            let area = history.prepare(lamps, &view);
            history.submitted();
            area
        };
        assert!(reached(&[lamp(0.0, 4.0), lamp(9.0, 4.0)])[2] > 0.0);
        let mut jumped = |lamps: &[SyntheticPointLight]| reached(lamps)[2] > 0.0;
        assert!(!jumped(&[lamp(9.0, 4.0), lamp(0.0, 4.0)]));
        assert!(
            !jumped(&[lamp(9.1, 3.0), lamp(0.0, 4.4)]),
            "carried, dimmed"
        );
        assert!(jumped(&[lamp(9.1, 0.0), lamp(0.0, 4.4)]), "off");
        assert!(!jumped(&[lamp(9.1, 0.0), lamp(0.0, 4.4)]), "it stays off");
        assert!(jumped(&[lamp(9.1, 3.0), lamp(0.0, 4.4)]), "on");
        assert!(jumped(&[lamp(0.0, 4.4)]), "gone");
        let behind = |light| at(4.5, 40.0, light);
        assert!(
            !jumped(&[lamp(0.0, 4.4), behind(9.0)]) && !jumped(&[behind(0.0), lamp(0.0, 4.4)]),
            "one behind the camera lights nothing in the picture"
        );
        // One 70 m away on the right, a little above the middle.
        let [left, top, right, bottom] = reached(&[at(24.5, -50.0, 4.0)]);
        assert!(left < 0.3 && right > 0.7, "the one near by goes too");
        assert!(top < 0.3 && bottom > 0.7);
        let [left, top, right, bottom] = reached(&[at(24.5, -50.0, 0.0)]);
        assert!(0.5 < left && left < 0.76 && 0.76 < right && right < 0.95);
        assert!(0.3 < top && top < 0.5 && 0.5 < bottom && bottom < 0.7);
    }
}
