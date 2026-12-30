//! Place a whole interface after the columns have been measured. Try
//! smaller text, then scrolling, with the same limits for the test screen.

use super::super::nodes::{Identity, ROWS};
use super::{
    Block, Canvas, Draw, Item, MENU_REDUCED, Placed, REDUCED, Scene, Shown, Type, around, free,
    lanes, stack, touch,
};
use crate::frame::ui::{Place, linear};
use thrum_ui::Plate;

/// Place a whole interface.
pub(in super::super) fn place(kind: &mut Type, scene: &Scene<'_>) -> Placed {
    let mut canvas = scene.canvas;
    loop {
        let placed = place_on(kind, scene, canvas);
        if !kind.atlas.full() {
            kind.forget_unused();
            return placed;
        }
        // The page holds letters no longer on the screen. Start it again with only these.
        kind.atlas.restart();
        let placed = place_on(kind, scene, canvas);
        if !kind.atlas.full() || canvas.unit < 1.0 {
            kind.forget_unused();
            return placed;
        }
        // More different letters than a page holds this large. Smaller ones beat missing ones.
        canvas.unit = (canvas.unit * 12.0).round() / 16.0;
        kind.atlas.restart();
    }
}

fn place_on(kind: &mut Type, scene: &Scene<'_>, canvas: Canvas) -> Placed {
    let mut placed = Placed::default();
    let scene = &Scene { canvas, ..*scene };
    let [left, top, right, bottom] = canvas.safe();
    let room = [(right - left).max(1.0), (bottom - top).max(1.0)];
    let buttons = touch(kind, scene, &mut placed);
    // Groups that would cover each other are all set smaller, together, and at last have a part
    // of the picture each to scroll in.
    let mut play = (Block::default(), true);
    for from in 0..REDUCED.len() {
        if play.1 {
            play = around(kind, scene, &buttons, from);
        }
    }
    let play = if play.1 {
        lanes::share(kind, scene, &buttons)
    } else {
        vec![play.0]
    };
    for block in play {
        placed.take(block, false);
    }
    let has = |place| scene.groups.iter().any(|group| group.place == place);
    let (page, cover) = (has(Place::Page), has(Place::Cover));
    if page || cover || has(Place::Modal) {
        let [red, green, blue, _] = linear(scene.theme.panel);
        placed.over.push(Item {
            key: Identity::Scrim,
            rect: [0.0, 0.0, canvas.extent[0], canvas.extent[1]],
            draw: Draw::Plate(
                Plate {
                    fill: if cover {
                        [red, green, blue, 1.0]
                    } else {
                        [0.004, 0.008, 0.018, if page { 0.46 } else { 0.6 }]
                    },
                    ..Plate::default()
                },
                None,
            ),
            shown: Shown::default(),
        });
        for place in [Place::Page, Place::Modal, Place::Cover] {
            let sizes = &REDUCED[..MENU_REDUCED];
            let Some(block) = stack(kind, scene, place, room, sizes) else {
                continue;
            };
            let [wide, tall] = block.size;
            let mut set = Block::default();
            set.absorb(
                block,
                [
                    left + ((room[0] - wide) / 2.0).round(),
                    top + ((room[1] - tall) / 2.0).round(),
                ],
            );
            placed.take(set, true);
        }
    }
    free(kind, scene, &mut placed);
    placed.settle_ways(canvas.extent);
    let mut rows = 0;
    let past: Vec<_> = placed
        .items
        .iter()
        .chain(&placed.over)
        .filter(|item| {
            rows += item.draw.rows();
            rows > ROWS as usize
        })
        .map(|item| item.key)
        .collect();
    let [left, top, right, bottom] = canvas.insets;
    let clear = [
        left,
        top,
        canvas.extent[0] - right,
        canvas.extent[1] - bottom,
    ];
    placed.cut = placed
        .lines
        .iter()
        .filter(|line| {
            let [x, y, wide, tall] = line.rect;
            let outside =
                x < clear[0] || y < clear[1] || x + wide > clear[2] || y + tall > clear[3];
            // A menu follows its keys and its pad. Lists over play move for a pointer alone.
            if line.scrolls {
                let seen = placed.bands.iter().any(|band| {
                    let [_, from, _, high] = band.view;
                    band.key.0 == line.place && y >= from - 1.0 && y + tall <= from + high + 1.0
                });
                return !line.place.exclusive() && !seen;
            }
            outside || line.covered || past.contains(&line.key)
        })
        .cloned()
        .collect();
    placed
}
