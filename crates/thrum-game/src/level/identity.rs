//! A piece keeps the same handle through a rebuild or a change of sheet.

use crate::Data;

/// The handle of one piece of a scene's level recipe.
///
/// ```
/// use thrum::prelude::*;
/// #[derive(Resource)] struct Gate(Option<LevelPiece>);
/// ```
#[derive(Data, Copy, Eq, PartialOrd, Ord)]
#[thrum_schema("thrum::LevelPiece", "level")]
pub struct LevelPiece(pub(crate) u64);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Mark, Placed, Tilemap, ids::Epoch, names::type_name, rule::access::Column};

    #[test]
    fn both_epochs_keep_the_column_and_save_ids_of_a_piece() {
        let column = Column::of::<LevelPiece>();
        assert_eq!(
            column.schema_id(Epoch::Original),
            233_063_738_882_387_370_505_216_638_352_929_386_231
        );
        assert_eq!(
            column.schema_id(Epoch::Canonical),
            316_936_752_348_829_907_269_147_787_530_060_256_236
        );
        assert_eq!(
            LevelPiece::FORMER_SCHEMA_ID,
            216_851_361_537_205_125_949_407_345_295_760_267_041
        );
        assert_eq!(
            LevelPiece::SAVED_ID,
            241_239_140_793_795_578_948_134_298_258_087_103_350
        );
        assert_eq!(
            type_name::<(LevelPiece, Placed, Mark, Tilemap)>(),
            "(thrum::level::LevelPiece, thrum::level::tiles::Placed, thrum::level::tiles::Mark, thrum::level::tiles::Tilemap)"
        );
    }
}
