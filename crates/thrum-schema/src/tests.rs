use super::{
    effect::{EffectRecord, Look3d, Names},
    sheet::{self, SheetRecord},
};
use std::path::Path;

#[test]
fn the_cooked_sheet_retains_metrics_tiles_and_gaps_in_the_cell_numbers() {
    let source = r#"Sheet(grid:(8,12), origin:BottomCenter, unit:6.0,
        frames:["spark"], clips:{"flash":Clip(frames:["spark"],fps:4.0)},
        tiles:{"floor":Tile(fill:3), "hill":Tile(fill:5,top:7)})"#;
    let sheet = sheet::load(Path::new("fx/white.sheet.ron"), source).unwrap();
    let record = sheet.catalog("fx".into(), "atlases/1".into());
    let saved = serde_json::to_value(record).unwrap();
    assert!(saved["tiles"]["floor"]["top"].is_null());
    let record: SheetRecord = serde_json::from_value(saved).unwrap();
    assert_eq!(record.metrics, Some(([8.0, 12.0], [4.0, 12.0], 6.0)));
    assert_eq!(record.tiles["floor"].top, None);
    assert_eq!(record.tiles["hill"].top, Some(7));
    assert_eq!(record.cells[&7], "tile.7");
    assert_eq!(record.clips["flash"].frames, ["spark"]);
    assert_eq!(record.product.as_deref(), Some("atlases/1"));
}

#[test]
fn a_catalog_written_before_packing_still_decodes() {
    let json = r#"{"sheet":"images","frames":["a"],"clips":{},"tiles":{},"cells":{"0":"a"}}"#;
    let sheet: SheetRecord = serde_json::from_str(json).unwrap();
    assert_eq!(sheet.metrics, None);
    assert_eq!(sheet.product, None);
    assert_eq!(sheet.cells[&0], "a");
}

#[test]
fn the_same_source_and_catalog_have_the_same_lifetime_and_interpolation() {
    let source = Path::new("effects/haze.effect.ron");
    for (text, deep) in [
        ("Effect(life: 2, size: [(1.0, 0.0), (0.0, 1.0)])", false),
        (
            "Effect3d(look: Flame, life: (2.0, 2.0), size: [(1.0, 0.0), (0.0, 1.0)])",
            true,
        ),
    ] {
        let spec = Names::default().load(source, text).unwrap();
        let entry = EffectRecord {
            effect: "effects/haze".into(),
            spec,
        };
        let json = serde_json::to_value(&entry).unwrap();
        assert_eq!(
            json["spec"]["life"],
            serde_json::json!({"min":2.0,"max":2.0})
        );
        assert_eq!(json["spec"].get("deep").is_some(), deep);
        let decoded: EffectRecord = serde_json::from_value(json).unwrap();
        for effect in [entry, decoded] {
            assert_eq!(effect.spec.size, [(0.0, 1.0), (1.0, 0.0)]);
            assert_eq!(effect.spec.sample_size(0.25), 0.75);
            assert_eq!(effect.spec.sample_color(0.33), [1.0; 4]);
            if deep {
                let glow = effect.spec.deep.unwrap();
                assert_eq!(glow.look, Look3d::Flame);
                assert_eq!(glow.glow(), 3.0);
            }
        }
    }
}
