//! The game's own hand in its 3D pictures: the surface shader that a material wears, the function and the
//! grade over the finished picture, and the outlines. Each is there in a game that uses it alone.
use std::{cell::RefCell, collections::BTreeSet};

use thrum_asset_gpu::COPIES;
use thrum_render::{
    hook::{
        Function, HookError, HookValue, PictureChange, PictureShader, PictureShaders,
        SurfacePicture, SurfaceShader, SurfaceShaders, Worn,
    },
    pick::Thing,
    synthetic::{
        SyntheticScene,
        marks::{Mark, Marks},
    },
};

use super::{pieces::Layout, surfaces::glow};
use crate::Material;
use thrum_shader_check::field_key;

/// What a game may do to its own 3D pictures.
#[derive(Default)]
pub(in crate::game::play) struct Shades {
    pub(super) surfaces: Option<Surfaces>,
    pictures: Option<Pictures>,
    marks: Option<Marks>,
}

/// The surface shaders of a game whose catalog has some.
pub(in crate::game::play) struct Surfaces {
    /// Each shader's name, as the catalog has it, and the number that a material knows it by.
    names: Vec<(String, u32)>,
    pub(super) shared: SurfaceShaders,
    /// The shaders that a material asked for and the catalog has not.
    told: RefCell<BTreeSet<u32>>,
}

/// The picture shaders that the game's scenes name, and their grades.
struct Pictures {
    names: Vec<String>,
    shared: PictureShaders,
}

/// A 3D game's shader files, checked, each kind in the order of its names.
#[derive(Default)]
pub(super) struct Files {
    surfaces: Vec<(String, SurfaceShader)>,
    pictures: Vec<(String, PictureShader)>,
}

impl Files {
    pub(super) fn checked<'a>(
        files: impl IntoIterator<Item = (&'a String, &'a String)>,
    ) -> Result<Self, HookError> {
        let mut checked = Self::default();
        for (name, text) in files {
            let (file, name) = (format!("assets/{name}.wgsl"), name.clone());
            match Function::of(text) {
                Some(Function::Surface) => {
                    let limit = thrum_render::hook::MAX_SURFACE_SHADERS;
                    if checked.surfaces.len() == limit {
                        return Err(HookError {
                            file,
                            line: 1,
                            column: 1,
                            message: format!("a game can have at most {limit} surface shaders"),
                        });
                    }
                    let shader = SurfaceShader::new(&file, text)?;
                    checked.surfaces.push((name, shader));
                }
                Some(Function::Picture) => {
                    let shader = PictureShader::new(&file, text)?;
                    checked.pictures.push((name, shader));
                }
                _ => {}
            }
        }
        Ok(checked)
    }

    /// Have the device's own compiler judge them too.
    #[cfg(feature = "dev")]
    #[cfg(any(test, not(target_os = "ios")))]
    pub(super) fn judge(
        &self,
        device: &thrum_render::capabilities::DeviceContext,
    ) -> thrum_render::hook::Judged {
        let surfaces: Vec<_> = self.surfaces.iter().map(|(_, own)| own.clone()).collect();
        let pictures: Vec<_> = self.pictures.iter().map(|(_, own)| own.clone()).collect();
        thrum_render::hook::Judged::ask(device, &surfaces, &pictures)
    }
}

impl Shades {
    /// What a 3D game uses of all this.
    pub(in crate::game::play) fn new(
        shaders: &std::collections::BTreeMap<String, String>,
        game: crate::game::screen::published::PublishedView<'_>,
    ) -> Result<Self, HookError> {
        let files = Files::checked(shaders)?;
        let graded = game
            .definition
            .views()
            .iter()
            .any(|view| view.finish.grade.is_some());
        let outlined = game
            .definition
            .views()
            .iter()
            .any(|view| view.finish.outlined);
        let pictures = (graded || !files.pictures.is_empty()).then(|| {
            let (names, shaders) = files.pictures.into_iter().unzip();
            Pictures {
                names,
                shared: PictureShaders::new(shaders),
            }
        });
        Ok(Self {
            surfaces: Surfaces::new(files.surfaces),
            pictures,
            marks: outlined.then(Marks::default),
        })
    }

    /// A fast reload cannot install targets or passes missing from the old scene.
    #[cfg(all(feature = "dev", target_os = "macos"))]
    pub(in crate::game::play) fn supports(
        &self,
        game: crate::game::screen::published::PublishedView<'_>,
    ) -> bool {
        game.definition.views().iter().all(|view| {
            (!view.finish.outlined || self.marks.is_some())
                && (view.finish.grade.is_none() || self.pictures.is_some())
        })
    }

    /// Have a scene prepare for it.
    pub(in crate::game::play) fn prepare(&self, scene: &mut SyntheticScene) {
        scene.surfaces = self.surfaces.as_ref().map(|own| own.shared.clone());
        scene.picture = self.pictures.as_ref().map(|own| own.shared.clone());
        scene.marks.clone_from(&self.marks);
    }

    /// Give the picture that the game's frame functions just drew its clocks, its values, its grade and its
    /// marks.
    pub(super) fn show(
        &self,
        game: crate::game::screen::published::PublishedView<'_>,
        layout: Layout,
    ) {
        let [time, scene_time] = game.presentation.eye().shader_clocks;
        if let Some(surfaces) = &self.surfaces {
            surfaces.shared.show(SurfacePicture {
                time,
                scene_time,
                glow: glow(
                    game.presentation
                        .eye()
                        .value::<crate::Sky>()
                        .unwrap_or_default(),
                ),
            });
            let names = surfaces.names.iter().map(|(name, _)| &**name);
            give(game, names, |shader, values| {
                surfaces.shared.give(shader, values);
            });
        }
        if let Some(pictures) = &self.pictures {
            let named = game.definition.views()[game.state().stage.scene].shader;
            let shader =
                named.and_then(|named| pictures.names.iter().position(|name| name == named.0));
            let grade = game
                .presentation
                .eye()
                .value::<crate::Grade>()
                .unwrap_or_default();
            pictures.shared.show(PictureChange {
                time,
                scene_time,
                shader,
                grade: grade.picture(),
            });
            let names = pictures.names.iter().map(|name| &**name);
            give(game, names, |shader, values| {
                pictures.shared.give(shader, values);
            });
        }
        if let Some(marks) = &self.marks {
            mark(marks, game, layout);
        }
    }

    /// Whether a file of the game's own draws its 3D pictures.
    #[cfg(feature = "dev")]
    #[cfg(any(test, not(target_os = "ios")))]
    pub(super) fn has_files(&self) -> bool {
        let pictures = self.pictures.as_ref();
        self.surfaces.is_some() || pictures.is_some_and(|own| !own.names.is_empty())
    }

    /// Those of these files that the game was prepared with, in the same places. One that is gone, or that
    /// draws something else now, waits for the next start.
    #[cfg(feature = "dev")]
    #[cfg(any(test, not(target_os = "ios")))]
    pub(super) fn keep(&self, files: Files) -> Result<Files, String> {
        fn placed<'a, T>(
            names: impl Iterator<Item = &'a String>,
            files: Vec<(String, T)>,
            function: Function,
        ) -> Result<Vec<(String, T)>, String> {
            let mut files: std::collections::BTreeMap<String, T> = files.into_iter().collect();
            let one = |name: &String| {
                files.remove_entry(name).ok_or_else(|| {
                    let function = function.name();
                    format!(
                        "assets/{name}.wgsl:1:1: the running game was prepared with fn {function} in this file; put it back, or start the game again"
                    )
                })
            };
            names.map(one).collect()
        }
        let surfaces = self.surfaces.iter().flat_map(|own| &own.names);
        let pictures = self.pictures.iter().flat_map(|own| &own.names);
        Ok(Files {
            surfaces: placed(
                surfaces.map(|(name, _)| name),
                files.surfaces,
                Function::Surface,
            )?,
            pictures: placed(pictures, files.pictures, Function::Picture)?,
        })
    }

    /// Draw with the files that a maker just saved from the next picture on.
    #[cfg(feature = "dev")]
    #[cfg(any(test, not(target_os = "ios")))]
    pub(super) fn install(&self, files: Files) {
        if let Some(surfaces) = &self.surfaces {
            let shaders = files.surfaces.into_iter().map(|(_, shader)| shader);
            surfaces.shared.install(shaders.collect());
        }
        if let Some(pictures) = &self.pictures {
            let shaders = files.pictures.into_iter().map(|(_, shader)| shader);
            pictures.shared.install(shaders.collect());
        }
    }
}

/// Name the things that the picture's outlines go round.
fn mark(marks: &Marks, game: crate::game::screen::published::PublishedView<'_>, layout: Layout) {
    let looks = game.presentation.eye().looks.borrow();
    let marked = looks.marked.iter().filter_map(|(entity, marked)| {
        let slot = game
            .presentation
            .published()
            .slots()
            .handle(entity.stable())?
            .slot;
        let mark = Mark {
            outline: marked.outline.map(|color| {
                let [r, g, b, _] = color.0.map(crate::Num::float);
                [r, g, b]
            }),
            number: marked.tag,
        };
        let copy = Thing::Piece {
            system: COPIES,
            key: u64::from(slot),
            part: 0,
        };
        let rows = layout.rows_of(slot).map(Thing::Instance);
        Some(rows.chain([copy]).map(move |thing| (mark, thing)))
    });
    marks.show(marked.flatten());
}

/// Hand each of these shaders the values that this screen set for it.
fn give<'a>(
    game: crate::game::screen::published::PublishedView<'_>,
    names: impl Iterator<Item = &'a str>,
    mut into: impl FnMut(usize, &[HookValue<'_>]),
) {
    game.presentation
        .eye()
        .with_value::<crate::ShaderInputs, _>(|inputs| {
            for (shader, name) in names.enumerate() {
                let set = inputs.into_iter().flat_map(|inputs| inputs.of(name));
                let values: Vec<_> = set.map(HookValue::from).collect();
                into(shader, &values);
            }
        });
}

impl Surfaces {
    fn new(files: Vec<(String, SurfaceShader)>) -> Option<Self> {
        if files.is_empty() {
            return None;
        }
        let (names, shaders): (Vec<_>, Vec<_>) = files.into_iter().unzip();
        let names = names.into_iter().map(|name| {
            let key = field_key(&name);
            (name, key)
        });
        Some(Self {
            names: names.collect(),
            shared: SurfaceShaders::new(shaders),
            told: RefCell::default(),
        })
    }

    /// The shaders that move the points of whatever wears them, by the number that a material knows them by.
    pub(super) fn moving(&self) -> Vec<u32> {
        let (_, shaders) = self.shared.shaders();
        let all = self.names.iter().zip(&shaders);
        all.filter(|(_, shader)| shader.reach().is_some())
            .map(|((_, key), _)| *key)
            .collect()
    }

    /// What a thing of this material wears. `ground` is laid under the camera again and again, so that its
    /// places are the world's.
    pub(super) fn worn(&self, material: &Material, ground: bool) -> Option<Worn> {
        let shade = material.cover.shade?;
        let shader = self.names.iter().position(|(_, key)| *key == shade.shader);
        if shader.is_none() {
            tell(&mut self.told.borrow_mut(), shade.shader);
        }
        Some(Worn {
            shader: shader?,
            own: shade.own.map(|own| (own.field, own.value.float())),
            ground,
        })
    }
}

/// Say once that a material wears a shader that the game has no file for.
pub(super) fn tell(told: &mut BTreeSet<u32>, shader: u32) {
    if told.insert(shader) {
        let error = crate::Error::refused(
            "T0617",
            "a material",
            "wears a surface shader that is missing from the asset catalog",
            "Use a constant of the generated asset catalog, or restore the .wgsl file and run thrum run.",
        );
        crate::notice::say(&error.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::{Files, Surfaces};

    #[test]
    fn a_material_value_reaches_the_named_surface_and_field() {
        let plain = "fn shade_surface(sample: SurfaceSample) -> Surface { return sample.surface; }";
        let tinted = "struct Inputs { gain: f32, gone: f32 }
fn shade_surface(sample: SurfaceSample) -> Surface {
    var surface = sample.surface;
    surface.color = surface.color * inputs.gone;
    return surface;
}";
        let names = ["plain".to_owned(), "effects/lava".to_owned()];
        let text = [plain.to_owned(), tinted.to_owned()];
        let files = Files::checked(names.iter().zip(&text)).unwrap();
        let surfaces = Surfaces::new(files.surfaces).unwrap();
        let gone = crate::__derive::shader_input::<f32>("effects/lava", "gone");
        let material = crate::Material::matte(crate::Color::RED).with(gone, 0.75);
        let worn = surfaces.worn(&material, false).unwrap();
        assert_eq!(worn.shader, 1);
        let block = surfaces.shared.block(&worn);
        assert_eq!(block[..4], [0; 4]);
        assert_eq!(block[4..8], 0.75_f32.to_le_bytes());
    }

    #[test]
    fn one_more_surface_than_the_material_byte_holds_refuses_the_catalog() {
        let text = "fn shade_surface(sample: SurfaceSample) -> Surface { return sample.surface; }"
            .to_owned();
        let names = (0..256).map(|id| format!("coat{id}")).collect::<Vec<_>>();
        let mut files = names.iter().map(|name| (name, &text));
        assert_eq!(
            Files::checked(files.clone().take(255))
                .unwrap()
                .surfaces
                .len(),
            255
        );
        let Err(error) = Files::checked(&mut files) else {
            panic!("too many shaders")
        };
        assert_eq!(error.file, "assets/coat255.wgsl");
        assert!(error.message.contains("255"));
    }
}
