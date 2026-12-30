//! The level asset and the object identities a world keeps. A saved
//! scene can name its file without retaining its plan or rule adapters.

use crate::{Data, Mark, Transform3d, data::schema_id, definition::clip::Name};

/// A level of the asset catalog, such as `art::VILLAGE` for `assets/village.level.glb`.
///
/// ```
/// use thrum::prelude::*;
/// const VILLAGE: LevelAsset = LevelAsset::new("village");
/// const WALLS: Layer = Layer::new("walls");
/// fn village(scene: &mut Scene) { scene.level(VILLAGE, WALLS); }
/// ```
#[derive(Data, Copy)]
#[thrum_spatial]
#[thrum_schema("thrum::LevelAsset", "level3d::file")]
pub struct LevelAsset {
    pub(crate) name: Name,
}

impl LevelAsset {
    /// Name a level of the asset catalog. The catalog writes this.
    ///
    /// ```
    /// const VILLAGE: thrum::LevelAsset = thrum::LevelAsset::new("village");
    /// ```
    pub const fn new(name: &'static str) -> Self {
        Self {
            name: Name {
                id: schema_id(name, &[]),
                label: Some(name),
            },
        }
    }
}

/// Which object of a level file a piece is, and one number for the piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FromFile {
    pub(super) object: u64,
    pub(super) print: u64,
}

/// An object as a world last took it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Taken {
    pub(super) object: u64,
    /// Whether it was spawned, and is no piece.
    pub(super) spawned: bool,
    pub(super) place: u64,
    pub(super) rest: u64,
}

/// What a world last took from a level file.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Known {
    pub(super) level: LevelAsset,
    /// One number for all of it.
    pub(super) print: u64,
    pub(super) marks: Vec<(Mark, Transform3d)>,
    /// By their numbers, in order.
    pub(super) objects: Vec<Taken>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ids::Epoch, rule::access::Column};

    #[test]
    fn both_epochs_keep_the_column_and_save_ids_of_a_level_file() {
        let column = Column::of::<LevelAsset>();
        assert_eq!(
            column.schema_id(Epoch::Original),
            319_449_392_692_035_123_899_580_158_351_554_208_936
        );
        assert_eq!(
            column.schema_id(Epoch::Canonical),
            180_689_056_699_358_003_102_200_503_145_398_951_391
        );
        assert_eq!(
            LevelAsset::FORMER_SCHEMA_ID,
            96_211_302_487_914_722_630_526_821_008_753_092_477
        );
        assert_eq!(
            LevelAsset::SAVED_ID,
            299_840_412_334_635_280_818_278_925_997_069_596_192
        );
    }
}
