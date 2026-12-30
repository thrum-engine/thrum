//! Remove scrolling from a layout before choosing its focus.
use super::boxes::Band;

use crate::game::host::screen::focus::Stand;

/// Put each control where it would stand if nothing scrolled: a list shows a part of itself, and what
/// is under the list is under all of it.
pub(super) fn unscroll(stands: &mut [Stand], bands: &[Band]) {
    for band in bands {
        let [left, top, wide, high] = band.view;
        let inside = |id: u64| band.rows.iter().any(|(row, _)| *row == id);
        for (id, [x, y, width, _]) in stands.iter_mut() {
            if inside(*id) {
                *y += band.at;
            } else if *y >= top + high - 1.0 && *x < left + wide && left < *x + *width {
                *y += band.most;
            }
        }
    }
}
