//! Verify the candidate's catalog against one published endpoint.
//! Records and the generated asset table do not depend on a running game.

#[cfg(not(thrum_flat))]
use crate::Car;
use {
    crate::data::Stored,
    crate::game::assets::Assets,
    crate::game::screen::published::PublishedView,
    crate::prefab::Prepared,
    crate::{Error, Model, Result, RulesModule, Sprite, TestGame},
};

impl Assets {
    pub(in crate::game) fn load(module: RulesModule) -> Result<Self> {
        Self::load_from(module.package(), module.store(), module.assets())
    }

    /// Keep the shaders that a scene names, and every surface shader of a 3D game, which its materials name.
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(in crate::game) fn keep_shaders(&mut self, game: &TestGame) {
        use thrum_shader_check::Function;
        let deep = game.is_3d();
        self.shaders.retain(|name, text| {
            let mut scenes = game
                .definition
                .views()
                .iter()
                .filter_map(|view| view.shader);
            deep && Function::of(text) == Some(Function::Surface)
                || scenes.any(|asset| asset.0 == name)
        });
    }

    pub(in crate::game) fn verify_shaders(&self, game: &TestGame) -> Result {
        for view in game.definition.views() {
            let Some(shader) = view.shader else { continue };
            let file = || format!("assets/{}.wgsl", shader.0);
            let Some(text) = self.shaders.get(shader.0) else {
                return Err(Error::refused(
                    "T0617",
                    file(),
                    "the scene's shader is missing from the asset catalog",
                    "Restore the WGSL asset or change Scene::shader and run thrum run.",
                ));
            };
            let (function, kind) = if game.is_3d() {
                ("shade_picture", "3D")
            } else {
                ("shade_sprite", "2D")
            };
            let found = thrum_shader_check::Function::of(text)
                .map(thrum_shader_check::Function::name)
                == Some(function);
            if !found {
                return Err(Error::refused(
                    "T0221",
                    file(),
                    format!(
                        "scene.shader(..) of a {kind} scene names a file with no fn {function}"
                    ),
                    "Name a file that has it. The things in a 3D scene wear a shade_surface file with Material::shaded(..).",
                ));
            }
        }
        Ok(())
    }

    pub(in crate::game) fn verify(&self, game: &TestGame) -> Result {
        self.verify_shaders(game)?;
        self.verify_publication(game.published_view())
    }

    fn verify_publication(&self, game: PublishedView<'_>) -> Result {
        for view in game.definition.views() {
            for model in &view.models {
                self.model(&Model::new(*model), || format!("scene {}", view.label))?;
            }
        }
        for prefab in game.definition.program().prefabs.prepared() {
            self.prefab(prefab)?;
        }
        // Read a single endpoint in slot order so the first refusal remains deterministic.
        let page = &game.presentation.published().current().page;
        let sprites = page.bind::<Stored<Sprite>>();
        let models = page.bind::<Stored<Model>>();
        let drawn = sprites.is_selected() || models.is_selected();
        #[cfg(not(thrum_flat))]
        let cars = page.bind::<Stored<Car>>();
        #[cfg(not(thrum_flat))]
        let drawn = drawn || cars.is_selected();
        if drawn {
            let mut result = Ok(());
            page.visit(|handle, identity| {
                if result.is_ok()
                    && let Some(sprite) = sprites.current(handle)
                {
                    result = self.sprite(&sprite.0, || format!("entity {}", identity.0));
                }
                if result.is_ok()
                    && let Some(model) = models.current(handle)
                {
                    result = self.model(&model.0, || format!("entity {}", identity.0));
                }
                #[cfg(not(thrum_flat))]
                if result.is_ok()
                    && let Some(wheel) = cars.current(handle).and_then(|car| car.0.wheel_model())
                {
                    result = self.model(&wheel, || format!("the wheels of entity {}", identity.0));
                }
            });
            result?;
        }
        #[cfg(not(thrum_flat))]
        for (_, drawn) in game.state().environment.level3d.drawn() {
            #[cfg(not(thrum_flat))]
            if let crate::level3d::Drawn::Model(model, _) = drawn {
                self.model(model, || "the level".into())?;
            }
        }
        #[cfg(not(thrum_flat))]
        for (_, wood) in game.state().environment.level3d.woods() {
            self.model(wood.model(), || "the level".into())?;
        }
        self.verify_store(
            #[cfg(not(target_arch = "wasm32"))]
            game.presentation.asset_cache(),
        )
    }

    fn prefab(&self, prefab: &Prepared) -> Result {
        if let Some(sprite) = prefab.field_ref::<Sprite>() {
            self.sprite(sprite, || format!("prefab {}", prefab.name()))?;
        }
        if let Some(model) = prefab.field_ref::<Model>() {
            self.model(model, || format!("prefab {}", prefab.name()))?;
        }
        #[cfg(not(thrum_flat))]
        if let Some(wheel) = prefab.field_ref::<Car>().and_then(Car::wheel_model) {
            self.model(&wheel, || format!("the wheels of prefab {}", prefab.name()))?;
        }
        Ok(())
    }
}
