//! A layout survives independently of the callbacks of its scene.

use super::*;

#[test]
fn the_layout_does_not_keep_the_callback_or_its_captures_alive() {
    let capture = Arc::new(37);
    let held = Arc::downgrade(&capture);
    let tiles = Tileset::new("winter").spawns('雪', move || assert_eq!(*capture, 37));
    let layout = Arc::clone(tiles.layout());
    assert!(held.upgrade().is_some());
    drop(tiles);
    assert!(held.upgrade().is_none());
    assert!(layout.glyphs[&'雪'].spawn.is_some());
}

#[test]
fn callback_slots_replace_in_place_and_register_in_glyph_order() {
    fn first() {}
    fn discarded() {}
    fn last() {}
    let tiles = Tileset::new("winter")
        .spawns('雪', discarded)
        .spawns('a', first)
        .draws('m', "mountain")
        .spawns('雪', last);
    assert_eq!(tiles.callbacks.len(), 2);
    let names = tiles
        .callbacks()
        .map(|callback| callback.invoke.name)
        .collect::<Vec<_>>();
    assert_eq!(names.len(), 2);
    assert!(names[0].ends_with("::first"));
    assert!(names[1].ends_with("::last"));
    assert_eq!(tiles.callback('雪').invoke.name, names[1]);

    #[cfg(feature = "multiplayer")]
    {
        let registered = tiles
            .match_glyphs()
            .map(|(glyph, name)| (glyph.code, name))
            .collect::<Vec<_>>();
        assert_eq!(
            registered,
            [
                (u32::from('a'), Some(names[0])),
                (u32::from('m'), None),
                (u32::from('雪'), Some(names[1])),
            ]
        );
    }
}
