//! Old checkpoints charge for material fields even when their option is
//! empty. A full table of matte surfaces also fits without shader slots.
use super::{KeptRow, Rows};
use crate::{__derive::Declaration, definition::save::SlotBytes, prelude::*};

#[derive(Component)]
struct Tiles([Material; 2]);
#[derive(Component)]
struct Stock(Option<[(Material, u128); 40]>);
#[derive(Component)]
struct Large(Option<[Material; 60]>);

#[derive(Save)]
#[save(max_kib = 1)]
struct Floor(Kept<Tiles>);
#[derive(Save)]
#[save(max_kib = 1)]
struct Spare(Kept<Stock>);
#[derive(Save)]
#[save(max_kib = 1)]
struct Excess(Kept<Large>);

fn rows<N: Copy>(count: u32, value: N) -> Kept<N> {
    Kept {
        names: vec!["pack".to_owned()],
        rows: Rows::Values(
            (0..count)
                .map(|key| KeptRow {
                    name: 0,
                    key,
                    parent: None,
                    disabled: false,
                    position: None,
                    value,
                })
                .collect(),
        ),
        error: None,
    }
}

#[test]
fn saved_materials_fit_before_and_after_the_row_gains_shader_fields() -> Result {
    static PACK: Declaration = Declaration::new(
        "pack",
        module_path!(),
        "PACK",
        Prefab::<()>::__requirement(),
    );
    crate::__library_load_scope(|| {
        PACK.__register();
        let tile = Tiles([Material::matte(Color::RED), Material::matte(Color::BLUE)]);
        let floor = Floor(rows(14, tile));
        let original = SlotBytes::encode(&floor)?.0;
        assert_eq!(original.len(), 934);
        let stock = Spare(rows(1, Stock(None)));
        let overflow = Excess(rows(1, Large(None)));
        let spare = Slot::new("spare");
        let extra = Slot::new("extra");
        let game = Game::new("Tile storage")
            .prefab(Prefab::<()>::__declared(&PACK), ())
            .scene(|_: &mut Scene| {})
            .test_setup()
            .with_save_bytes(Slot::AUTO, original.clone())
            .with_save(spare, stock.clone())
            .with_save(extra, overflow)
            .start()?;
        let loaded = game.slot::<Floor>(Slot::AUTO);
        assert_eq!(game.slot::<Spare>(spare), Loaded::Ready(stock));
        let denied = game.slot::<Excess>(extra);
        assert!(
            matches!(&denied,Loaded::Failed(message) if message.contains("too many kept entities")),
            "{denied:?}"
        );
        drop(game);
        let Loaded::Ready(read) = loaded else {
            panic!("the original floor must load")
        };
        assert_eq!(read, floor);
        assert_eq!(SlotBytes::encode(&read)?.0, original);
        let mut count = 0;
        let copy = read.0.map(|tiles| {
            assert_eq!(tiles, tile);
            count += 1;
            tiles
        });
        assert_eq!(count, 14);
        assert_eq!(copy, floor.0);
        Ok(())
    })
}

#[test]
#[cfg(not(thrum_flat))]
fn surface_rows_keep_the_old_element_stride_and_the_largest_variant() {
    #[derive(Data)]
    struct Pair(Material, u128);
    #[derive(Data)]
    enum Choice {
        Other([u8; 4400]),
        Paint([Material; 37]),
    }
    fn packed<T: Data>() -> usize {
        size_of::<T>().saturating_sub(T::__SURFACE_STORAGE)
    }
    // A 76-byte legacy material beside a full integer took at most 96 bytes.
    assert!(packed::<[Pair; 40]>() <= 40 * 96);
    assert!(packed::<[(Material, u128); 40]>() <= 40 * 96);
    assert!(packed::<Choice>() >= 4400);
}
