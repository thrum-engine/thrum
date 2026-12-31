//! Cooked valley, forest, vegetation and cloud scene bindings for [`BrowserGame`].

use super::*;

#[wasm_bindgen]
impl BrowserGame {
    /// Draw the authored valley from fetched cooked products, with its authored camera.
    /// The products survive device replacement: a new device stages the newest fetched
    /// generation again. Publications fetched later by [`CookedValley::next_publication`] swap
    /// in as they upload. While the device is lost the contribution is held, with no GPU call,
    /// and attaches right after the replacement device is published; a refusal then is
    /// reported in [`Self::cooked_status`] errors. A later attach replaces a held one.
    /// # Errors
    /// Returns an invalid embedded recipe or the scene's refusal of the contribution.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "wasm-bindgen receives optional strings as owned JS ABI values"
    )]
    pub fn attach_cooked_valley(
        &mut self,
        valley: &CookedValley,
        effect_slab: Option<bool>,
        content_preview: Option<bool>,
        chart_level_six: Option<bool>,
        vegetation_path: Option<String>,
        vegetation_wind: Option<String>,
    ) -> Result<(), JsValue> {
        let source = CookedSource::Remote(valley.feed.clone());
        #[cfg(not(feature = "proving"))]
        if effect_slab.is_some() || content_preview == Some(true) || chart_level_six == Some(true) {
            return Err(js_error(
                "qualification contributions require the proving build",
            ));
        }
        #[cfg(feature = "proving")]
        let preview = content_preview.unwrap_or(false);
        #[cfg(feature = "proving")]
        if preview && (effect_slab.is_some() || self.temporal_inputs) {
            return Err(js_error(
                "content preview needs the ordinary valley forward pass",
            ));
        }
        let mut wp2_water: Option<(thrum_water::Water, Arc<Mutex<thrum_water::WaterReport>>)> =
            None;
        let mut wp2_wind: Option<thrum_asset_gpu::FoliageWind> = None;
        let mut wp2_material: Option<MaterialReload> = None;
        #[cfg(feature = "proving")]
        let (camera, assets) = if let Some(path) = &vegetation_path {
            if crate::vegetation::ridge::is_wp2_mode(path) {
                let prepared = crate::vegetation::ridge::prepare(
                    source,
                    path,
                    vegetation_wind.as_deref().unwrap_or("crosswind"),
                )
                .map_err(js_error)?;
                wp2_water = prepared.water;
                wp2_wind = Some(prepared.wind);
                wp2_material = prepared.material;
                Ok((prepared.camera, prepared.assets))
            } else {
                crate::vegetation::prepare(
                    source,
                    path,
                    vegetation_wind.as_deref().unwrap_or("crosswind"),
                )
            }
        } else if self.page.shell.host().source().has_rain() {
            crate::rain::prepare_rain_cooked_valley(source, thrum_asset_gpu::CookedDrawPath::Auto)
                .map_err(|error| error.to_string())
        } else if preview {
            crate::showcase::prepare_content_preview(source)
        } else if chart_level_six == Some(true) {
            crate::showcase::prepare_chart_showcase(source)
        } else if self.temporal_inputs {
            crate::showcase::prepare_temporal_showcase(source)
        } else {
            crate::showcase::prepare_showcase(source)
        }
        .map_err(js_error)?;
        #[cfg(not(feature = "proving"))]
        let (camera, assets) = if let Some(path) = &vegetation_path {
            if crate::vegetation::ridge::is_wp2_mode(path) {
                let prepared = crate::vegetation::ridge::prepare(
                    source,
                    path,
                    vegetation_wind.as_deref().unwrap_or("crosswind"),
                )
                .map_err(js_error)?;
                wp2_water = prepared.water;
                wp2_wind = Some(prepared.wind);
                wp2_material = prepared.material;
                Ok((prepared.camera, prepared.assets))
            } else {
                crate::vegetation::prepare(
                    source,
                    path,
                    vegetation_wind.as_deref().unwrap_or("crosswind"),
                )
            }
        } else if self.page.shell.host().source().has_rain() {
            crate::rain::prepare_rain_cooked_valley(source, thrum_asset_gpu::CookedDrawPath::Auto)
                .map_err(|error| error.to_string())
        } else {
            crate::showcase::prepare_showcase(source)
        }
        .map_err(js_error)?;
        let assets = if let Some(reader) = self.page.shell.host().mesh_rows() {
            let generation = valley
                .feed
                .generation()
                .ok_or_else(|| js_error("missing fetched generation"))?;
            let rows = thrum_asset_gpu::rows::CookedRows::from_generation(
                &generation,
                crate::showcase::entity_mesh_names(self.content),
                self.page.shell.host().mesh_row_binding_limit(),
            )
            .map_err(js_error)?;
            let rows = crate::showcase::bind_entity_base_colours(self.content, rows)
                .map_err(js_error)?
                .with_reader(reader);
            assets.with_rows(rows).map_err(js_error)?
        } else {
            assets
        };
        let stats = assets.stats();
        #[cfg(feature = "dev-material")]
        let material = assets.material();
        #[cfg(feature = "proving")]
        let mut observation = None;
        let mut wp2_water_report = None;
        #[cfg(feature = "proving")]
        let contribution: Box<dyn thrum_render::contribution::FeatureEntry> = if preview {
            let rows = self
                .page
                .shell
                .host()
                .mesh_rows()
                .ok_or_else(|| js_error("content preview needs cooked mesh rows"))?;
            let (contribution, record) = crate::content_preview::attach(
                assets,
                rows,
                self.page.shell.host().reconstruction(),
            );
            observation = Some(record);
            contribution
        } else if let Some(refraction) = effect_slab {
            let (effect, witness) = crate::effect::DiagnosticEffect::new();
            witness.lock().map_err(js_error)?.controls.slab_origin_scale = [0., 240., -6., 2.];
            Box::new(thrum_render::contribution::FeatureTable::new(vec![
                Box::new(assets),
                Box::new(effect.with_slab(refraction)),
            ]))
        } else if let Some((water, report)) = wp2_water {
            wp2_water_report = Some(report);
            Box::new(thrum_render::contribution::FeatureTable::new(vec![
                Box::new(assets),
                Box::new(water),
            ]))
        } else {
            Box::new(assets)
        };
        #[cfg(not(feature = "proving"))]
        let contribution: Box<dyn thrum_render::contribution::FeatureEntry> =
            if let Some((water, report)) = wp2_water {
                wp2_water_report = Some(report);
                Box::new(thrum_render::contribution::FeatureTable::new(vec![
                    Box::new(assets),
                    Box::new(water),
                ]))
            } else {
                Box::new(assets)
            };
        self.vegetation_water = wp2_water_report;
        self.vegetation_wind = wp2_wind;
        self.vegetation_material = wp2_material;
        *self.vegetation_material_preload.borrow_mut() = None;
        let contribution = crate::clouds::with_shade(
            contribution,
            game::cloud_input(&self.page.shell),
            self.cloud_sky,
            None,
            game::cloud_ground(&self.page.shell),
            game::cloud_selection(&self.page.shell),
        )
        .map_err(js_error)?;
        #[cfg(feature = "proving")]
        let contribution = if game::test_bank(&self.page.shell) {
            crate::host::scene_source::test_bank::alongside(contribution)
        } else {
            contribution
        };
        let contribution = self
            .page
            .shell
            .host()
            .source()
            .with_rain(contribution)
            .map_err(js_error)?;
        self.page
            .shell
            .set_scene_contribution(contribution)
            .map_err(js_error)?;
        game::set_scene_camera(&mut self.page.shell, camera).map_err(js_error)?;
        self.page
            .game
            .0
            .demo
            .observe_camera(game::camera_orientation(&self.page.shell));
        let stats_for_errors = Arc::clone(&stats);
        self.page.on_attachment_error(move |error| {
            if let Ok(mut stats) = stats_for_errors.lock() {
                stats.errors.push(format!(
                    "cooked valley attach on the replacement device: {error}"
                ));
            }
        });
        self.cooked = Some(stats);
        #[cfg(feature = "proving")]
        {
            self.content_preview = observation;
        }
        #[cfg(feature = "dev-material")]
        {
            self.material = Some(material);
            self.material_reported = 0;
        }
        Ok(())
    }

    /// Submitted placement, mesh-row and lease generations for the opt-in valley preview.
    #[must_use]
    #[cfg(feature = "proving")]
    pub fn content_preview_frame(&self) -> Option<String> {
        let mut row = self.content_preview.as_ref()?.frame()?;
        row["submissionId"] = serde_json::json!(self.page.shell.host().last_submission());
        row["presented"] = serde_json::json!(self.page.shell.presented());
        Some(row.to_string())
    }

    /// Attach the same immutable terrain, bank kit, river and collision binding the Mac uses.
    ///
    /// # Errors
    /// Refuses mismatched content, an unknown approach or a scene attachment failure.
    /// Attach the dressed forest valley, surface fields and solved river to the browser scene.
    ///
    /// # Errors
    /// Refuses an invalid manifest or missing river/surface packet.
    #[expect(
        clippy::needless_pass_by_value,
        reason = "wasm-bindgen requires owned Option<Vec<u8>>"
    )]
    pub fn attach_forest_valley(
        &mut self,
        store: &CookedValley,
        manifest: &str,
        ground: &[u8],
        approach: &str,
        surface: Option<Vec<u8>>,
        river: Option<Vec<u8>>,
    ) -> Result<(), JsValue> {
        self.attach_forest_valley_inner(
            store,
            manifest,
            ground,
            approach,
            surface.as_deref(),
            river.as_deref(),
            None,
            None,
            None,
        )
    }

    /// Attach the dressed forest valley together with remote cooked wildlife (deer and bird).
    ///
    /// # Errors
    /// Refuses an invalid manifest, missing river/surface packet, or invalid fauna store.
    #[expect(
        clippy::needless_pass_by_value,
        clippy::too_many_arguments,
        reason = "wasm-bindgen requires owned Option<Vec<u8>> and Option<String>"
    )]
    pub fn attach_forest_valley_with_fauna(
        &mut self,
        store: &CookedValley,
        manifest: &str,
        ground: &[u8],
        approach: &str,
        surface: Option<Vec<u8>>,
        river: Option<Vec<u8>>,
        fauna_store: &CookedValley,
        fauna_scenario: Option<String>,
        fauna_seed: Option<u64>,
    ) -> Result<(), JsValue> {
        self.attach_forest_valley_inner(
            store,
            manifest,
            ground,
            approach,
            surface.as_deref(),
            river.as_deref(),
            Some(fauna_store),
            fauna_scenario.as_deref(),
            fauna_seed,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "shared implementation for forest valley with optional fauna"
    )]
    fn attach_forest_valley_inner(
        &mut self,
        store: &CookedValley,
        manifest: &str,
        ground: &[u8],
        approach: &str,
        surface: Option<&[u8]>,
        river: Option<&[u8]>,
        fauna_store: Option<&CookedValley>,
        fauna_scenario: Option<&str>,
        fauna_seed: Option<u64>,
    ) -> Result<(), JsValue> {
        let valley = Arc::new(
            crate::ForestValley::open_with_extras(manifest, ground, surface, river)
                .map_err(js_error)?,
        );
        let camera = valley.camera(approach).map_err(js_error)?;
        let assets = valley
            .prepare(CookedSource::Remote(store.feed.clone()))
            .map_err(js_error)?;
        let river_map = valley.prepare_river_map().map_err(js_error)?;
        let mut forest = crate::forest_terrain::LoadedForest::new(Arc::clone(&valley), &assets);
        let stats = Arc::clone(&forest.stats);
        let mut contributions: Vec<Box<dyn thrum_render::contribution::FeatureEntry>> =
            vec![Box::new(assets)];
        if let Some(map) = river_map {
            let water = crate::ForestValley::prepare_river_water(Arc::new(Mutex::new(map)))
                .map_err(js_error)?;
            contributions.push(Box::new(water));
        }
        if let Some(from) = self.navigation {
            let store = self
                .nav_store
                .as_ref()
                .and_then(RemoteFeed::generation)
                .map(crate::navigation::CookedTiles::fetched);
            let (walk, overlay, probe) =
                crate::navigation::prepare_with_store(&valley, u64::from(from), store)
                    .map_err(js_error)?;
            self.nav_probe = Some(probe);
            self.page
                .shell
                .world_mut()
                .attach_nav_walk(walk)
                .map_err(js_error)?;
            contributions.push(Box::new(overlay));
            forest.walked = false;
        }
        if let Some(from) = self.wildlife {
            let (wildlife, overlay) =
                crate::wildlife::prepare(&valley, u64::from(from)).map_err(js_error)?;
            self.page
                .shell
                .world_mut()
                .attach_wildlife(wildlife)
                .map_err(js_error)?;
            contributions.push(Box::new(overlay));
            forest.walked = false;
        }
        if let Some(fauna_remote) = fauna_store {
            let seed = fauna_seed.unwrap_or(20_261_209);
            let scenario = fauna_scenario.and_then(crate::fauna::FaunaScenario::parse);
            let feed = crate::fauna::FaunaFeed::new();
            let fauna_ground = Arc::new(crate::fauna::ValleyFaunaGround::new(
                Arc::clone(&valley),
                7.086,
            ));
            let fauna_state = crate::fauna::FaunaState::new(seed, fauna_ground);
            self.page
                .shell
                .world_mut()
                .attach_fauna(fauna_state, feed.clone(), scenario)
                .map_err(js_error)?;
            let fauna_assets = crate::fauna::prepare_fauna_assets(
                CookedSource::Remote(fauna_remote.feed.clone()),
                feed,
                false,
            )
            .map_err(js_error)?;
            forest.fauna_stats = Some(fauna_assets.stats());
            contributions.push(Box::new(fauna_assets));
        }
        let contribution: Box<dyn thrum_render::contribution::FeatureEntry> =
            if contributions.len() == 1 {
                contributions.pop().expect("one contribution")
            } else {
                Box::new(thrum_render::contribution::FeatureTable::new(contributions))
            };
        self.page
            .shell
            .set_scene_contribution(contribution)
            .map_err(js_error)?;
        game::set_scene_camera(&mut self.page.shell, camera).map_err(js_error)?;
        game::set_time_of_day(&mut self.page.shell, 17.36 / 24.0).map_err(js_error)?;
        self.page.shell.source_mut().forest = Some(forest);
        self.cooked = Some(stats);
        Ok(())
    }

    /// Whether the forest's authored material has drawn, or the compiler rejected it.
    ///
    /// # Errors
    /// Reports an invalid terrain surface program.
    #[cfg(feature = "proving")]
    pub fn forest_material_ready(&self) -> Result<bool, JsValue> {
        self.page
            .shell
            .host()
            .source()
            .forest
            .as_ref()
            .and_then(|forest| forest.detail.as_ref())
            .map_or(Ok(true), crate::forest_terrain::LoadedForest::detail_ready)
            .map_err(js_error)
    }

    /// Retained terrain selection and residency for the most recent submitted forest view.
    #[cfg(feature = "proving")]
    pub fn forest_draw(&self) -> Option<String> {
        let host = self.page.shell.host();
        let mut record = host.source().forest.as_ref()?.draw()?;
        record["submission_id"] = serde_json::json!(host.last_submission());
        Some(record.to_string())
    }

    /// Drawn cooked publication, swaps and loader errors, or `None` without cooked content.
    pub fn cooked_status(&self) -> Option<String> {
        let stats = self.cooked.as_ref()?.lock().ok()?;
        Some(
            serde_json::json!({
                "drawn": stats.drawn,
                "cooked_root": stats.drawn_manifest_hash.map(|hash| hash.to_string()),
                "rowGeneration": self.page.shell.host().mesh_rows().and_then(|rows| rows.report().generation),
                "rowWrittenBytes": self.page.shell.host().mesh_rows().map(|rows| rows.report().submitted_bytes),
                "drawPath": format!("{:?}", stats.draw_path),
                "initialDownlevel": self.page.game.0.initial_downlevel,
                "visibleMeshlets": stats.visible_meshlets,
                "swaps": stats.swaps.len(),
                "uploadedBytes": stats.swaps.last().map_or(0, |swap| swap.uploaded_bytes),
                "submittedFrames": stats.submitted_frames,
                "meshBufferBytes": stats.mesh_buffer_bytes,
                "stagingPeakBytes": stats.staging_peak_bytes,
                "lastFrameCopyBytes": stats.last_frame_copy_bytes,
                "errors": stats.errors,
            })
            .to_string(),
        )
    }

    /// Last submitted draw counts and the optional diagnostic raster witness.
    #[must_use]
    #[cfg(feature = "proving")]
    pub fn vegetation_report(&self) -> Option<String> {
        let stats = self.cooked.as_ref()?.lock().ok()?;
        let shell = &self.page.shell;
        let source = shell.host().source();
        if let Some(reload) = &self.vegetation_material {
            for outcome in reload.take_outcomes() {
                match outcome {
                    MaterialOutcome::Promoted { name, timing, .. } => {
                        *self.vegetation_material_preload.borrow_mut() = Some(serde_json::json!({
                            "accepted": name,
                            "call_ms": timing.call.as_secs_f64() * 1e3,
                            "prepare_ms": timing.prepare.as_secs_f64() * 1e3,
                            "eligible_ms": timing.eligible.as_secs_f64() * 1e3,
                            "drawn_ms": timing.drawn.as_secs_f64() * 1e3,
                        }));
                    }
                    MaterialOutcome::Rejected { diagnostics, .. }
                    | MaterialOutcome::Dropped { diagnostics, .. } => {
                        let msg = diagnostics
                            .into_iter()
                            .map(|d| d.to_string())
                            .collect::<Vec<_>>()
                            .join("; ");
                        *self.vegetation_material_preload.borrow_mut() = Some(serde_json::json!({
                            "error": msg,
                        }));
                    }
                    _ => {}
                }
            }
        }
        let mut report = crate::vegetation::report_with_extras(
            &stats,
            source.authored_camera().map(crate::SceneCamera::eye),
            game::camera_orientation(shell),
            self.vegetation_water.as_ref(),
            self.vegetation_wind.as_ref(),
        );
        if let Some(preload) = self.vegetation_material_preload.borrow().clone() {
            report["material_preload"] = preload;
        }
        Some(report.to_string())
    }

    /// Select the solar time without changing the authoritative world clock.
    /// Zero/one is midnight, one quarter sunrise and three quarters sunset.
    /// # Errors
    /// Refuses a nonfinite time or one outside the normalized day.
    pub fn set_time_of_day(&mut self, fraction: f32) -> Result<(), JsValue> {
        game::set_time_of_day(&mut self.page.shell, fraction).map_err(js_error)?;
        self.page
            .game
            .0
            .demo
            .observe_time(game::time_of_day(&self.page.shell));
        Ok(())
    }

    /// Observe the solar time of the latest committed world endpoint.
    pub fn time_of_day(&self) -> f32 {
        game::time_of_day(&self.page.shell)
    }

    /// Look up/down within the scene's supported camera range.
    /// # Errors
    /// Refuses a nonfinite pitch or one outside plus/minus 0.6 radians.
    pub fn set_camera_pitch(&mut self, radians: f32) -> Result<(), JsValue> {
        game::set_camera_pitch(&mut self.page.shell, radians).map_err(js_error)?;
        self.page
            .game
            .0
            .demo
            .observe_camera(game::camera_orientation(&self.page.shell));
        Ok(())
    }

    /// Turn the camera within plus/minus pi radians.
    /// # Errors
    /// Refuses a nonfinite yaw or one outside that range.
    pub fn set_camera_yaw(&mut self, radians: f32) -> Result<(), JsValue> {
        game::set_camera_yaw(&mut self.page.shell, radians).map_err(js_error)?;
        self.page
            .game
            .0
            .demo
            .observe_camera(game::camera_orientation(&self.page.shell));
        Ok(())
    }

    /// Sample the walking-height vegetation take with the regular camera.
    ///
    /// # Errors
    /// Refuses a missing authored camera or a conflicting route.
    #[cfg(feature = "proving")]
    pub fn vegetation_orbit(&mut self, seconds: f64) -> Result<(), JsValue> {
        let (eye, pitch, yaw) = crate::vegetation::orbit(seconds);
        game::set_haze_eye(&mut self.page.shell, eye, false).map_err(js_error)?;
        self.set_camera_pitch(pitch)?;
        self.set_camera_yaw(yaw)
    }

    /// Sample a VEGETATION WP9 two-sided route, such as `turn-left` or `white-orbit`, with the
    /// regular camera.
    ///
    /// # Errors
    /// Refuses an unknown route, a missing authored camera or a conflicting route.
    #[cfg(feature = "proving")]
    pub fn vegetation_two_sided(&mut self, route: &str, seconds: f64) -> Result<(), JsValue> {
        let (eye, pitch, yaw) = crate::vegetation::two_sided::route(route, seconds)
            .ok_or_else(|| js_error("unknown two-sided vegetation route"))?;
        game::set_haze_eye(&mut self.page.shell, eye, false).map_err(js_error)?;
        self.set_camera_pitch(pitch)?;
        self.set_camera_yaw(yaw)
    }

    /// Sample a VEGETATION WP21 canopy route, `nudge`, `walk` or `look`, with the regular camera.
    ///
    /// # Errors
    /// Refuses an unknown route, a missing authored camera or a conflicting route.
    #[cfg(feature = "proving")]
    pub fn vegetation_canopy(&mut self, route: &str, seconds: f64) -> Result<(), JsValue> {
        let (eye, pitch, yaw) = crate::vegetation::canopy::route(route, seconds)
            .ok_or_else(|| js_error("unknown canopy vegetation route"))?;
        game::set_haze_eye(&mut self.page.shell, eye, false).map_err(js_error)?;
        self.set_camera_pitch(pitch)?;
        self.set_camera_yaw(yaw)
    }

    /// Sample the VEGETATION WP20 bank walk with the regular camera and apply its render-scale
    /// arm (`native`, `half` or `step`) at `seconds`, returning the scale's percentage.
    ///
    /// # Errors
    /// Refuses an unknown arm, a missing authored camera, a conflicting route or a refused scale.
    #[cfg(feature = "proving")]
    pub fn vegetation_walk(&mut self, scale: &str, seconds: f64) -> Result<u32, JsValue> {
        let (eye, pitch, yaw) = crate::vegetation::walk::route(seconds);
        let render_scale = crate::vegetation::walk::render_scale(scale, seconds)
            .ok_or_else(|| js_error("the walk's render scale arm must be native, half or step"))?;
        game::set_haze_eye(&mut self.page.shell, eye, false).map_err(js_error)?;
        self.set_camera_pitch(pitch)?;
        self.set_camera_yaw(yaw)?;
        self.page
            .shell
            .set_render_scale(render_scale)
            .map_err(|error| js_error(error.to_string()))?;
        Ok(render_scale.percent())
    }

    /// Hold a fixed internal render scale of 100, 67 or 50 percent for a VEGETATION WP20 view.
    ///
    /// # Errors
    /// Refuses another percentage or a scale the shell refuses.
    #[cfg(feature = "proving")]
    pub fn set_vegetation_render_scale(&mut self, percent: u32) -> Result<(), JsValue> {
        use thrum_render::synthetic::RenderScale;
        let scale = match percent {
            100 => RenderScale::Native,
            67 => RenderScale::Percent67,
            50 => RenderScale::Half,
            _ => {
                return Err(js_error(
                    "the vegetation render scale must be 100, 67 or 50",
                ));
            }
        };
        self.page
            .shell
            .set_render_scale(scale)
            .map_err(|error| js_error(error.to_string()))
    }

    /// Sample the WP2 bank-to-ridge walk with the regular camera.
    ///
    /// # Errors
    /// Refuses a missing authored camera or a conflicting route.
    #[cfg(feature = "proving")]
    pub fn vegetation_ridge_walk(&mut self, seconds: f64) -> Result<(), JsValue> {
        let (eye, pitch, yaw) = crate::vegetation::ridge::ridge_walk(seconds);
        game::set_haze_eye(&mut self.page.shell, eye, false).map_err(js_error)?;
        self.set_camera_pitch(pitch)?;
        self.set_camera_yaw(yaw)
    }

    /// Sample the WP5 generated forest staging route (held, travelling, off-trail, return).
    ///
    /// # Errors
    /// Refuses a missing authored camera or a conflicting route.
    #[cfg(feature = "proving")]
    pub fn vegetation_staging_forest(&mut self, seconds: f64) -> Result<String, JsValue> {
        let (eye, pitch, yaw) = crate::vegetation::staging_forest::route(seconds);
        game::set_haze_eye(&mut self.page.shell, eye, false).map_err(js_error)?;
        self.set_camera_pitch(pitch)?;
        self.set_camera_yaw(yaw)?;
        Ok(crate::vegetation::staging_forest::phase_name(seconds).into())
    }

    /// Sample the FOREST-ASSETS WP7 walk across the ground-kit patch with the regular camera.
    ///
    /// # Errors
    /// Refuses a missing authored camera or a conflicting route.
    #[cfg(feature = "proving")]
    pub fn vegetation_ground_walk(&mut self, seconds: f64) -> Result<(), JsValue> {
        let (eye, pitch, yaw) = crate::vegetation::ground_kit::walk(seconds);
        game::set_haze_eye(&mut self.page.shell, eye, false).map_err(js_error)?;
        self.set_camera_pitch(pitch)?;
        self.set_camera_yaw(yaw)
    }

    /// Update the live committed vegetation wind vector in world m/s.
    #[cfg(feature = "proving")]
    pub fn set_vegetation_wind(&mut self, x: f32, z: f32) {
        if let Some(handle) = &self.vegetation_wind {
            handle.set([x, z]);
        }
    }

    /// Set the authored camera position for a cloud capture.
    ///
    /// # Errors
    /// Refuses an invalid eye, missing cooked camera or active route.
    #[cfg(feature = "proving")]
    pub fn set_cloud_capture_eye(&mut self, x: f32, y: f32, z: f32) -> Result<(), JsValue> {
        if game::cloud_input(&self.page.shell).is_none() {
            return Err(js_error("cloud capture requires Shade or Sky"));
        }
        game::set_capture_eye(&mut self.page.shell, [x, y, z]).map_err(js_error)
    }

    /// Move the cloud inspection camera, optionally cutting both histories.
    /// # Errors
    /// Refuses an invalid eye or a missing authored camera.
    #[cfg(feature = "proving")]
    pub fn move_cloud_capture_eye(
        &mut self,
        x: f32,
        y: f32,
        z: f32,
        cut: bool,
    ) -> Result<(), JsValue> {
        game::set_haze_eye(&mut self.page.shell, [x, y, z], cut).map_err(js_error)
    }

    /// Stage a layer profile change for the cloud inspection.
    /// # Errors
    /// Refuses an unavailable cloud layer or an out-of-range scale.
    #[cfg(feature = "proving")]
    pub fn cloud_capture_scale(&mut self, percent: u32) -> Result<(), JsValue> {
        let shell = &mut self.page.shell;
        let knob = shell
            .host()
            .quality_knobs()
            .into_iter()
            .find(|knob| knob.name.ends_with("cloud layer scale"))
            .ok_or_else(|| js_error("cloud layer scale is unavailable"))?;
        shell
            .set_quality_knob(&knob.name, percent)
            .map_err(js_error)
    }

    /// Stage a cloud refresh stride (1, 2 or 4) for the cloud inspection.
    /// # Errors
    /// Refuses an unavailable cloud layer or an unsupported stride.
    #[cfg(feature = "proving")]
    pub fn cloud_capture_refresh_stride(&mut self, stride: u32) -> Result<(), JsValue> {
        if !matches!(stride, 1 | 2 | 4) {
            return Err(js_error("cloud refresh stride must be 1, 2 or 4"));
        }
        let shell = &mut self.page.shell;
        let knob = shell
            .host()
            .quality_knobs()
            .into_iter()
            .find(|knob| knob.name.ends_with("cloud refresh exponent"))
            .ok_or_else(|| js_error("cloud refresh exponent is unavailable"))?;
        shell
            .set_quality_knob(&knob.name, stride.trailing_zeros())
            .map_err(js_error)
    }

    /// Stage the front profile for a moving or held cloud capture.
    /// # Errors
    /// Refuses a scene without a front or a setting above two.
    #[cfg(feature = "proving")]
    pub fn cloud_capture_front_quality(&mut self, value: u32) -> Result<(), JsValue> {
        let shell = &mut self.page.shell;
        let knob = shell
            .host()
            .quality_knobs()
            .into_iter()
            .find(|knob| knob.name.ends_with("cloud front quality"))
            .ok_or_else(|| js_error("cloud front quality is unavailable"))?;
        shell.set_quality_knob(&knob.name, value).map_err(js_error)
    }

    /// Stage the local light selection for the cloud inspection: 0 the cache,
    /// 1 the taps, 2 alternating.
    /// # Errors
    /// Refuses a sky without the local light cache or an unknown selection.
    #[cfg(feature = "proving")]
    pub fn cloud_capture_local_light(&mut self, value: u32) -> Result<(), JsValue> {
        let shell = &mut self.page.shell;
        let knob = shell
            .host()
            .quality_knobs()
            .into_iter()
            .find(|knob| knob.name.ends_with("cloud local light"))
            .ok_or_else(|| js_error("cloud local light is unavailable"))?;
        shell.set_quality_knob(&knob.name, value).map_err(js_error)
    }

    /// Cloud GPU resource residency breakdown in bytes for a submitted capture.
    #[cfg(feature = "proving")]
    pub fn cloud_capture_resource_bytes(&self) -> Option<String> {
        let resources = game::cloud_input(&self.page.shell)?.resource_bytes();
        Some(serde_json::json!(resources).to_string())
    }

    /// Resolved cloud layer and form identity for a submitted capture.
    #[cfg(feature = "proving")]
    pub fn cloud_capture_settings(&self) -> Option<String> {
        let input = game::cloud_input(&self.page.shell)?;
        if let Some(report) = input.front_report() {
            return Some(
                serde_json::json!({
                    "cloud_front_quality": report.quality,
                    "cloud_layer_extent": report.extent,
                    "cloud_front_parcels": report.parcels,
                    "cloud_front_upload_bytes": report.upload_bytes,
                    "cloud_front_rain": report.rain,
                    "cloud_front_streaks": report.streaks,
                    "world_light": game::cloud_selection(&self.page.shell).world_light(),
                })
                .to_string(),
            );
        }
        let layer = input.sky_products()?;
        let heaped = crate::clouds::heaped_report(input);
        let form =
            (layer.local_volumes && layer.submitted_frames > 0).then(crate::clouds::form_digest);
        Some(
            serde_json::json!({
                "form_digest": form,
                "far_form": form.map(|_| thrum_clouds::far_form()),
                "cloud_layer_extent": layer.active_extent,
                "cloud_trace_stride": layer.trace_stride,
                "cloud_refresh_stride": layer.refresh_stride,
                "world_light": game::cloud_selection(&self.page.shell).world_light(),
                "heaped": heaped,
            })
            .to_string(),
        )
    }

    /// Whether the latest submitted cloud layer carried its history.
    #[cfg(feature = "proving")]
    pub fn cloud_capture_history(&self) -> Option<bool> {
        Some(
            game::cloud_input(&self.page.shell)?
                .sky_products()?
                .history_valid,
        )
    }

    /// Queue bytes uploaded by the cloud effect for the latest submission.
    #[cfg(feature = "proving")]
    pub fn cloud_capture_upload_bytes(&self) -> Option<u64> {
        let input = game::cloud_input(&self.page.shell)?;
        if let Some(report) = input.front_report() {
            return Some(report.upload_bytes);
        }
        Some(input.sky_products()?.upload_bytes)
    }

    /// Trace stride actually used by the latest submitted cloud layer.
    #[cfg(feature = "proving")]
    pub fn cloud_capture_trace_stride(&self) -> Option<u32> {
        Some(
            game::cloud_input(&self.page.shell)?
                .sky_products()?
                .trace_stride,
        )
    }

    /// Hold solar lighting at the current tick while weather continues to evolve.
    #[cfg(feature = "proving")]
    pub fn hold_cloud_capture_sun(&mut self) {
        game::hold_capture_sun(&mut self.page.shell);
    }

    /// Load the camera and Sun trajectory for the opt-in haze inspection.
    ///
    /// # Errors
    /// Refuses a malformed take.
    #[cfg(feature = "proving")]
    pub fn configure_haze_take(&mut self, take: &str) -> Result<(), JsValue> {
        self.haze_take = Some(HazeTake::parse(take).map_err(js_error)?);
        Ok(())
    }

    /// Move the camera and Sun for the configured elapsed-time sample.
    ///
    /// # Errors
    /// Refuses a missing take, missing valley camera or invalid elapsed time.
    #[cfg(feature = "proving")]
    pub fn sample_haze_take(&mut self, elapsed_seconds: f32) -> Result<String, JsValue> {
        if !elapsed_seconds.is_finite() || elapsed_seconds < 0.0 {
            return Err(js_error("invalid haze take time"));
        }
        let pose = self
            .haze_take
            .ok_or_else(|| js_error("haze take is not configured"))?
            .at(elapsed_seconds);
        game::set_haze_eye(&mut self.page.shell, pose.eye, pose.cut).map_err(js_error)?;
        game::scrub_haze_sun(&mut self.page.shell, pose.solar_hours / 24.0).map_err(js_error)?;
        game::set_camera_yaw(&mut self.page.shell, pose.yaw_degrees.to_radians())
            .map_err(js_error)?;
        serde_json::to_string(&pose).map_err(js_error)
    }

    /// Prepared 3D shader and graph identity for fixed submitted-frame comparisons.
    #[cfg(feature = "proving")]
    #[must_use]
    pub fn renderer_signature(&self) -> String {
        let host = self.page.shell.host();
        serde_json::json!({
            "shader":host.scene_shader_source(),
            "graph":host.scene_graph().map(|graph| format!("{graph:?}")).ok(),
        })
        .to_string()
    }

}
