//! The declarations and candidate contents of one art.world file.
//! Loading code records sources. Only description building opens a file.
//! Running worlds and image readers have the compiled, immutable generation.

use crate::{
    Error, ModelAsset, Result, Vec3,
    ids::scenery::{SceneryCatalog, ScenerySource, Solid},
    vec3,
};
use std::sync::Arc;

pub(crate) const FILE: &str = "src/art.world";

impl Solid {
    /// Whether its one hull is the box around the model.
    pub(crate) fn is_box(&self, asset: ModelAsset) -> bool {
        let [hull] = &self.from.hulls[..] else {
            return false;
        };
        let near = |at: crate::Num, end: crate::Num| (at - end).abs() < crate::num(0.001);
        hull.corners.len() == 8
            && hull.corners.iter().all(|&corner| {
                let (at, low, high) = (place(corner), asset.low, asset.high);
                [
                    (at.x, low.x, high.x),
                    (at.y, low.y, high.y),
                    (at.z, low.z, high.z),
                ]
                .iter()
                .all(|&(at, low, high)| near(at, low) || near(at, high))
            })
    }
}
pub(crate) fn solid(asset: ModelAsset) -> Option<&'static Solid> {
    asset.name.solid()
}

impl SceneryCatalog {
    pub(crate) fn linked(set: usize) -> Result<Arc<Self>> {
        let files = crate::library::scenery(set);
        #[cfg(feature = "dev")]
        let bytes = (!files.is_empty()).then(saved).flatten();
        #[cfg(not(feature = "dev"))]
        let bytes: Option<Vec<u8>> = None;
        SceneryCatalog::compile(files, bytes.as_deref())
            .map(Arc::new)
            .map_err(|why| {
                Error::refused(
                    "T0612",
                    FILE,
                    why,
                    "Run thrum check --cook to cook assets/ again, which writes the file.",
                )
            })
    }
}

pub(crate) fn place([x, y, z]: [f32; 3]) -> Vec3 {
    vec3(x, y, z)
}

/// Carry the bytes of `src/art.world` in the program. The generated asset catalog says this.
///
/// ```standalone_crate
/// thrum::__scenery!(&thrum::__derive::NO_SCENERY);
/// ```
#[doc(hidden)]
#[macro_export]
macro_rules! __scenery {
    ($bytes:expr) => {
        static __THRUM_SCENERY: $crate::__derive::ScenerySource =
            $crate::__derive::ScenerySource::new(|| {
                let bytes: &'static [u8] = $bytes;
                bytes.into()
            });
        const _: () = {
            #[cfg_attr(
                                target_family = "wasm",
                                unsafe(export_name = concat!("thrum scenery of ", module_path!()))
                            )]
            extern "C" fn register() {
                $crate::__derive::carry_scenery(&__THRUM_SCENERY);
            }
            $crate::__at_startup!(register);
        };
    };
}

/// A file of no models, for an example.
///
/// ```
/// assert!(!thrum::__derive::NO_SCENERY.is_empty());
/// ```
#[doc(hidden)]
pub static NO_SCENERY: [u8; 16] = *b"THRW\x01\0\0\0\0\0\0\0\0\0\0\0";

/// Record a declaration, without opening it.
/// ```
/// use thrum::__derive::{NO_SCENERY, ScenerySource,carry_scenery};
/// static SOURCE: ScenerySource = ScenerySource::new(|| NO_SCENERY.as_slice().into());
/// carry_scenery(&SOURCE);
/// ```
#[doc(hidden)]
pub fn carry_scenery(source: &'static ScenerySource) {
    crate::library::register_scenery(source);
}

/// The bytes of `src/art.world` in a development run, which may be newer than the program. A page
/// of a browser has them beside the game's content.
#[cfg(feature = "dev")]
fn saved() -> Option<Vec<u8>> {
    #[cfg(target_arch = "wasm32")]
    let bytes = {
        #[cfg(thrum_play)]
        let files = crate::game::dev_string("thrumContent");
        #[cfg(not(thrum_play))]
        let files = None::<String>;
        let files = files.and_then(|text| {
            serde_json::from_str::<std::collections::BTreeMap<String, String>>(&text).ok()
        });
        files.and_then(|files| unpacked(files.get(FILE)?))
    };
    #[cfg(not(target_arch = "wasm32"))]
    let bytes = std::fs::read(FILE).ok();
    bytes
}

/// The bytes that hexadecimal digits write.
#[cfg(all(feature = "dev", target_arch = "wasm32"))]
fn unpacked(text: &str) -> Option<Vec<u8>> {
    let pairs = text.as_bytes().as_chunks::<2>().0.iter();
    pairs
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::schema_id;
    use thrum_scenery::{Level, Scenery};

    #[test]
    fn a_page_can_repeat_its_constructors_without_reregistering_a_file() {
        static SOURCE: ScenerySource = ScenerySource::new(|| NO_SCENERY.as_slice().into());
        crate::__library_load_scope(|| {
            for _ in 0..5 {
                carry_scenery(&SOURCE);
            }
            assert_eq!(crate::library::scenery(crate::library::current()).len(), 1);
        });
    }

    #[test]
    fn refusing_a_library_cannot_give_its_level_to_the_live_game() {
        static SOURCE: ScenerySource = ScenerySource::new(|| {
            Scenery {
                models: vec![],
                levels: vec![Level {
                    name: "left-by-refusal".into(),
                    source: 89,
                    ..Level::default()
                }],
            }
            .to_bytes()
            .into()
        });
        let id = schema_id("left-by-refusal", &[]);
        let live = SceneryCatalog::linked(0).unwrap();
        let candidate = crate::__library_load_scope(|| {
            carry_scenery(&SOURCE);
            SceneryCatalog::linked(crate::library::current()).unwrap()
        });
        let saved = std::thread::spawn(move || candidate.level(id).unwrap())
            .join()
            .unwrap();
        assert_eq!(saved.source, 89);
        assert!(live.level(id).is_none());
        assert!(
            SceneryCatalog::linked(0).unwrap().level(id).is_none(),
            "a refused library changed the installed scenery"
        );
    }
}
