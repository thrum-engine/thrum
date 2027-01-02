//! The test harness owns a game borrow so it can submit and step.
//! A picture itself runs in the presenter with the installed endpoints.

mod models;
use crate::{
    Key, PointerCapture, Result, Seconds,
    frame::ui::{TestActivation, TestTarget},
};
use {
    crate::TestScreen,
    crate::game::observation::{Contact, ScreenEvent as Raw},
};

impl TestScreen<'_> {
    /// Offer a physical key transition to the screen.
    ///
    /// ```
    /// use thrum::{Game, Key, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().key(Key::D, true);
    /// ```
    pub fn key(&mut self, key: Key, pressed: bool) {
        self.0.screen_key(key, pressed);
    }

    /// Press and release a pad button, as one press, for example to work a modal by pad.
    ///
    /// ```
    /// use thrum::{Game, Pad, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().pad(Pad::SOUTH);
    /// ```
    pub fn pad(&mut self, button: crate::Pad) {
        self.pad_hold(button, true);
        self.pad_hold(button, false);
    }

    /// Hold or release a pad button. A trigger held reads as fully pressed.
    ///
    /// ```
    /// use thrum::{Game, Pad, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().pad_hold(Pad::NORTH, true);
    /// ```
    pub fn pad_hold(&mut self, button: crate::Pad, held: bool) {
        let mut reading = self.connected_pad();
        if let Some(axis) = button.axis().filter(|axis| *axis >= 4) {
            reading.axes[axis] = if held { 1.0 } else { 0.0 };
        }
        if let Some(index) = button.button() {
            reading.set(index, held);
        }
        self.0.screen_pad(reading);
    }

    /// Push a pad stick, `Pad::LEFT_STICK` or `Pad::RIGHT_STICK`, to `x` and `y` from −1 to 1, up positive.
    ///
    /// ```
    /// use thrum::{Game, Pad, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().pad_stick(Pad::LEFT_STICK, 0.0, -1.0);
    /// ```
    pub fn pad_stick(&mut self, stick: crate::Pad, x: f32, y: f32) {
        let mut reading = self.connected_pad();
        let first = match stick.name() {
            "LEFT_STICK" => 0,
            "RIGHT_STICK" => 2,
            _ => return,
        };
        reading.axes[first] = x;
        reading.axes[first + 1] = y;
        self.0.screen_pad(reading);
    }

    /// Move one pad axis: a stick's axis from −1 to 1, or a trigger's travel from 0 to 1.
    ///
    /// ```
    /// use thrum::{Game, Pad, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().pad_axis(Pad::RIGHT_TRIGGER, 0.75);
    /// ```
    pub fn pad_axis(&mut self, axis: crate::Pad, value: f32) {
        let mut reading = self.connected_pad();
        if let Some(axis) = axis.axis() {
            reading.axes[axis] = value;
        }
        self.0.screen_pad(reading);
    }

    /// Connect or disconnect this screen's pad.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().pad_connected(true);
    /// ```
    pub fn pad_connected(&mut self, connected: bool) {
        let reading = crate::__derive::PadReading {
            connected,
            ..self.0.screens.active().primary().input.pad.raw
        };
        self.0.screen_pad(if connected {
            reading
        } else {
            crate::__derive::PadReading::default()
        });
    }

    fn connected_pad(&self) -> crate::__derive::PadReading {
        crate::__derive::PadReading {
            connected: true,
            ..self.0.screens.active().primary().input.pad.raw
        }
    }

    /// Take the rumble pulses this screen's pad received since the last call.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.screen().rumbles().is_empty());
    /// ```
    pub fn rumbles(&mut self) -> Vec<crate::RumblePulse> {
        crate::frame::pad::take_rumble(&self.0.screens.active().primary().input.remap)
    }

    /// The prompts in the current picture, each with the device whose glyph it shows.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.screen().prompts().is_empty());
    /// ```
    pub fn prompts(&mut self) -> Vec<(crate::Device, String)> {
        use crate::frame::ui::Element;
        if self.observe_interface().is_err() {
            return Vec::new();
        }
        self.0
            .screens
            .active()
            .primary()
            .interface
            .borrow()
            .submitted
            .iter()
            .flat_map(|group| &group.elements)
            .filter_map(|element| match element {
                Element::Prompt(prompt) => Some((prompt.device, prompt.label.clone())),
                _ => None,
            })
            .collect()
    }

    /// Make this screen one to touch, as a phone's is: it shows the touch controls, and its prompts
    /// say how to touch until the player uses something else.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().touch_screen();
    /// ```
    pub fn touch_screen(&mut self) {
        self.0.screens.active_mut().primary_mut().input.show_touch();
    }

    /// Set the virtual touch viewport size and safe-area insets `[left, top, right, bottom]` in points.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().touch_viewport([393.0, 852.0], [0.0, 59.0, 0.0, 34.0]);
    /// ```
    pub fn touch_viewport(&mut self, size: [f32; 2], insets: [f32; 4]) {
        self.0.sync_touch_bindings();
        self.0.observe_input(|| Raw::Viewport(size, insets));
        self.0
            .screens
            .active_mut()
            .primary_mut()
            .input
            .touch
            .set_viewport(size, insets);
    }

    /// Begin a touch contact at `(x, y)` in screen points.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().touch_down(1, 100.0, 500.0);
    /// ```
    pub fn touch_down(&mut self, id: u64, x: f32, y: f32) {
        self.0.sync_touch_bindings();
        self.0
            .observe_input(|| Raw::Down(Contact::Touch(id), [x, y].map(f64::from)));
        self.0
            .screens
            .active_mut()
            .primary_mut()
            .input
            .touch_down(id, [x, y]);
    }

    /// Move an active touch contact to `(x, y)` in screen points.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().touch_down(1, 100.0, 500.0);
    /// game.screen().touch_move(1, 140.0, 500.0);
    /// ```
    pub fn touch_move(&mut self, id: u64, x: f32, y: f32) {
        self.0
            .observe_input(|| Raw::Move(Contact::Touch(id), [x, y].map(f64::from)));
        self.0
            .screens
            .active_mut()
            .primary_mut()
            .input
            .touch_move(id, [x, y]);
    }

    /// End an active touch contact at `(x, y)` in screen points.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().touch_down(1, 100.0, 500.0);
    /// game.screen().touch_up(1, 100.0, 500.0);
    /// ```
    pub fn touch_up(&mut self, id: u64, x: f32, y: f32) {
        self.0
            .observe_input(|| Raw::Up(Contact::Touch(id), Some([x, y].map(f64::from))));
        self.0.screens.active_mut().primary_mut().input.touch_up(id);
    }

    /// Cancel an active touch contact.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().touch_down(1, 100.0, 500.0);
    /// game.screen().touch_cancel(1);
    /// ```
    pub fn touch_cancel(&mut self, id: u64) {
        self.0.observe_input(|| Raw::Cancel(Contact::Touch(id)));
        self.0
            .screens
            .active_mut()
            .primary_mut()
            .input
            .touch_cancel(id);
    }

    /// Read the active virtual stick's center in screen points, or `None` when hidden.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert_eq!(game.screen().touch_stick_position(), None);
    /// ```
    pub fn touch_stick_position(&self) -> Option<[f32; 2]> {
        self.0
            .screens
            .active()
            .primary()
            .input
            .touch
            .stick
            .map(|stick| stick.center)
    }

    /// Read the virtual stick's outer radius in screen points.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.screen().touch_stick_radius() > 0.0);
    /// ```
    pub fn touch_stick_radius(&self) -> f32 {
        self.0.screens.active().primary().input.touch.stick_radius()
    }

    /// Read the center of a drawn touch button in screen points.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert_eq!(game.screen().touch_button_center("Jump"), None);
    /// ```
    pub fn touch_button_center(&mut self, label: &str) -> Option<[f32; 2]> {
        self.0.sync_touch_bindings();
        self.0
            .screens
            .active()
            .primary()
            .input
            .touch
            .button_center(label)
    }

    /// Sample relative pointer motion.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().move_pointer(5.0, 0.0);
    /// ```
    pub fn move_pointer(&mut self, dx: f32, dy: f32) {
        self.0.observe_input(|| Raw::Motion([dx, dy]));
        self.0
            .screens
            .active_mut()
            .primary_mut()
            .input
            .pointer([dx, dy], 0.0);
        self.0
            .screens
            .active_mut()
            .primary_mut()
            .input
            .movement([dx, dy]);
    }

    /// Read where a heading or aim looks on this screen now, ahead of the tick that will admit it.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Actions)] struct Walk { #[bind(Mouse::look())] look: Aim }
    /// fn read(_: Inputs<'_, Walk>) {}
    /// let mut game = Game::new("Room").scene(|scene: &mut Scene| scene.rules(read)).test().unwrap();
    /// game.screen().pointer_captured(true);
    /// game.screen().move_pointer(0.0, -100.0);
    /// assert!(game.screen().look(Walk::LOOK).direction().y > 0);
    /// ```
    pub fn look<A: crate::__derive::ScreenActions, T: crate::__derive::Look>(
        &self,
        action: crate::Action<A, T>,
    ) -> crate::Aim {
        self.0.live_look(&crate::frame::aim::LiveLook::of(action))
    }

    /// Turn the wheel of this screen's mouse by so many notches, away from the player for a positive number, or
    /// move two fingers over its trackpad as far.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(LocalActions)] struct View { #[bind(Mouse::wheel())] zoom: Zoom }
    /// fn read(_: MyInput<'_, View>) {}
    /// let mut game = Game::new("Room").scene(|scene: &mut Scene| scene.each_frame(read)).test().unwrap();
    /// game.screen().wheel(3.0);
    /// assert!(game.screen().zoom(View::ZOOM).times() > num(1.3));
    /// ```
    pub fn wheel(&mut self, notches: f32) {
        let up = f64::from(notches) * crate::frame::zoom::NOTCH;
        self.0.observe_input(|| Raw::Scroll([0.0; 2], [0.0, up]));
        self.0.screens.active_mut().primary_mut().input.wheel(up);
    }

    /// Move two fingers on this screen's trackpad apart to so many times as far, or together below 1. For the
    /// fingers on a touch screen, move two with [`Self::touch_move`].
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(LocalActions)] struct View { #[bind(Mouse::wheel())] zoom: Zoom }
    /// fn read(_: MyInput<'_, View>) {}
    /// let mut game = Game::new("Room").scene(|scene: &mut Scene| scene.each_frame(read)).test().unwrap();
    /// game.screen().pinch(0.5);
    /// assert_eq!(game.screen().zoom(View::ZOOM).times(), num(0.5));
    /// ```
    pub fn pinch(&mut self, times: f32) {
        self.0
            .observe_input(|| Raw::Pinch([0.0; 2], f64::from(times)));
        self.0
            .screens
            .active_mut()
            .primary_mut()
            .input
            .pinch(f64::from(times));
    }

    /// Read how far in this screen's player has gone, ahead of the tick that will admit it.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(LocalActions)] struct View { #[bind(Mouse::wheel())] zoom: Zoom }
    /// fn read(_: MyInput<'_, View>) {}
    /// let mut game = Game::new("Room").scene(|scene: &mut Scene| scene.each_frame(read)).test().unwrap();
    /// assert_eq!(game.screen().zoom(View::ZOOM), Zoom::default());
    /// ```
    pub fn zoom<A: crate::__derive::ScreenActions>(
        &self,
        action: crate::Action<A, crate::Zoom>,
    ) -> crate::Zoom {
        crate::frame::pad::field_of(action)
            .and_then(|field| {
                let map = crate::names::registered::<A>();
                self.0
                    .screens
                    .active()
                    .primary()
                    .input
                    .zooms
                    .value(map, field.name)
            })
            .unwrap_or_default()
    }

    /// Inspect the requested capture transition.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert_eq!(game.screen().pointer_capture(), None);
    /// ```
    pub fn pointer_capture(&mut self) -> Option<PointerCapture> {
        self.0.capture_request()
    }

    /// Report a platform capture transition to the screen.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().pointer_captured(true);
    /// ```
    pub fn pointer_captured(&mut self, captured: bool) {
        self.0.observe_input(|| Raw::Captured(captured));
        self.0.pointer_captured(captured);
    }

    /// Offer a pointer click, with the option for the platform to capture on that gesture.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().pointer_click(true);
    /// ```
    pub fn pointer_click(&mut self, gesture_capture: bool) {
        if gesture_capture && self.0.capture_request() == Some(PointerCapture::Acquire) {
            self.pointer_captured(true);
        } else {
            self.key(Key::MouseLeft, true);
            self.key(Key::MouseLeft, false);
        }
    }

    /// Read the sounds this screen's pictures started since the last read, in the order said.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.screen().sounds().is_empty());
    /// ```
    pub fn sounds(&mut self) -> Vec<crate::PlayedSound> {
        self.0
            .screens
            .active_mut()
            .primary_mut()
            .speaker
            .get_mut()
            .take_played()
    }

    /// Read the sounds this screen's pictures played that were not heard since the last read, and
    /// why. A test without a mix knows which were out of range, past a limit of zero or on
    /// an entity with no place.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const HORN: SoundAsset = SoundAsset::new("sounds/horn");
    /// let mut game = Game::new("Sea")
    ///     .scene(|scene: &mut Scene| {
    ///         scene.each_frame(|mut audio: Audio| { audio.play(HORN).at(vec2(900, 0)); });
    ///     })
    ///     .test().unwrap();
    /// game.screen().advance(seconds(0.1)).unwrap();
    /// assert!(game.screen().sounds().is_empty());
    /// assert_eq!(game.screen().unheard()[0].why, Unheard::OutOfRange);
    /// ```
    pub fn unheard(&mut self) -> Vec<crate::UnheardSound> {
        self.0
            .screens
            .active_mut()
            .primary_mut()
            .speaker
            .get_mut()
            .take_unheard()
    }

    /// Read each entity's sound as this screen heard it in its last picture.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.screen().sounding().is_empty());
    /// ```
    pub fn sounding(&mut self) -> Vec<crate::SoundingEntity> {
        self.0
            .screens
            .active_mut()
            .primary_mut()
            .speaker
            .get_mut()
            .sounding()
    }

    /// The last picture's requested loops for this name and source, in bank order, before
    /// attenuation or voice limits. Use `game.heard()` to check what reached the listener.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.screen().sound_layer("wind", 0).is_empty());
    /// ```
    pub fn sound_layer(&mut self, name: &str, source: u64) -> Vec<crate::PlayedSound> {
        self.0
            .screens
            .active_mut()
            .primary_mut()
            .speaker
            .get_mut()
            .sound_layer(name, source)
    }

    /// Read the music this screen said in its last picture, with each layer's volume.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert_eq!(game.screen().music().track, MusicAsset::SILENCE);
    /// ```
    pub fn music(&mut self) -> crate::PlayingMusic {
        self.0
            .screens
            .active_mut()
            .primary_mut()
            .speaker
            .get_mut()
            .music()
    }

    /// Give this screen a mix with no device, holding these cooked products by catalog name.
    /// Products whose name ends in `.music` are tracks; the suffix is not part of the name.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().__mix(Vec::new());
    /// ```
    #[doc(hidden)]
    #[cfg(feature = "sound")]
    pub fn __mix(&mut self, products: Vec<(String, Vec<u8>)>) {
        use crate::sound::output::{Given, Mixer, Output};
        let mixer = Mixer::buffer(products.len()).expect("a test mix");
        let deep = self.0.is_3d();
        self.0
            .screens
            .active_mut()
            .primary_mut()
            .speaker
            .get_mut()
            .output = Some(Output::new(
            Box::new(mixer),
            Box::new(Given::named(products)),
            &[],
            &[],
            deep,
        ));
    }

    /// Give this screen's mix more cooked products, as a saved file would.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().__mix(Vec::new());
    /// game.screen().__save_products(Vec::new());
    /// ```
    #[doc(hidden)]
    #[cfg(feature = "sound")]
    pub fn __save_products(&mut self, products: Vec<(String, Vec<u8>)>) {
        if let Some(output) = &mut self
            .0
            .screens
            .active_mut()
            .primary_mut()
            .speaker
            .get_mut()
            .output
        {
            output.give(crate::sound::output::Given::named(products).0);
        }
    }

    /// Pull this many 48 kHz frames from the screen's mix and read its record.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().__mix(Vec::new());
    /// assert_eq!(game.screen().__listen(480).samples.len(), 480);
    /// ```
    #[doc(hidden)]
    #[cfg(feature = "sound")]
    pub fn __listen(&mut self, frames: usize) -> crate::sound::output::Heard {
        let Some(output) = &mut self
            .0
            .screens
            .active_mut()
            .primary_mut()
            .speaker
            .get_mut()
            .output
        else {
            return crate::sound::output::Heard::default();
        };
        let samples = output.pull(frames).unwrap_or_default();
        let mut heard = output.heard();
        heard.samples = samples;
        self.0
            .screens
            .active_mut()
            .primary_mut()
            .speaker
            .get_mut()
            .settle();
        heard
    }

    /// Read the places where a burst is visible in this picture.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.screen().bursts().is_empty());
    /// ```
    pub fn bursts(&self) -> Vec<crate::Vec2> {
        self.0
            .screens
            .active()
            .primary()
            .looks
            .borrow()
            .bursts
            .iter()
            .map(|burst| burst.position)
            .collect()
    }

    /// Read how an entity's sprite looks in the last picture: what the frame functions
    /// dressed it with for that picture, over the entity's own colour and layer. `None`
    /// when the entity has no sprite.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room")
    ///     .component::<Sprite>()
    ///     .scene(|_: &mut Scene| {})
    ///     .test()
    ///     .unwrap();
    /// let hero = game
    ///     .spawn((Transform2d::ORIGIN, Sprite::named("hero/idle")))
    ///     .unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().sprite_look(hero).unwrap().alpha, 1.0);
    /// ```
    pub fn sprite_look(&self, entity: crate::Entity) -> Option<crate::SpriteLook> {
        let sprite = self.0.get::<crate::Sprite>(entity).ok()?;
        Some(
            self.0
                .screens
                .active()
                .primary()
                .looks
                .borrow()
                .sprite_look(entity, &sprite),
        )
    }

    /// Read the world place, turn and scale an entity's sprite or 2D shape was drawn at in
    /// the last picture, after prediction and any turn or offset added by a frame function.
    /// `None` before a picture is drawn, or when the entity has no visible sprite or shape.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room")
    ///     .scene(|scene: &mut Scene| {
    ///         scene.camera(Camera2d::exactly(20.0, 10.0));
    ///     })
    ///     .test()
    ///     .unwrap();
    /// let hero = game
    ///     .spawn((Transform2d::at(2, 3), Sprite::named("hero/idle")))
    ///     .unwrap();
    /// game.step().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().sprite_pose(hero).unwrap().position, [2.0, 3.0]);
    /// ```
    pub fn sprite_pose(&self, entity: crate::Entity) -> Option<crate::Pose2d> {
        self.0
            .screens
            .active()
            .primary()
            .looks
            .borrow()
            .entity_poses
            .get(&entity)
            .copied()
    }

    /// Read the sprites drawn with no entity that the last picture shows, in the order
    /// they were drawn.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// assert!(game.screen().drawn_sprites().is_empty());
    /// ```
    pub fn drawn_sprites(&self) -> Vec<crate::DrawnSprite> {
        self.0
            .screens
            .active()
            .primary()
            .looks
            .borrow()
            .sprites
            .iter()
            .map(crate::frame::look::Drawn::reading)
            .collect()
    }

    /// Read the shapes drawn in the last picture, in the order they were drawn.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn mark(mut draw: Draw2d) {
    ///     let _ = draw.circle(Vec2::ZERO, 1.0);
    /// }
    /// let mut game = Game::new("Room")
    ///     .scene(|scene: &mut Scene| scene.each_frame(mark))
    ///     .test()
    ///     .unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().drawn_shapes().len(), 1);
    /// ```
    pub fn drawn_shapes(&self) -> Vec<crate::DrawnShape> {
        self.0
            .screens
            .active()
            .primary()
            .looks
            .borrow()
            .shapes
            .settled
            .clone()
    }

    /// Read the live particles settled for the last picture, with their closed-form
    /// positions, turns, sizes, colours, layers and ages.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert!(game.screen().particles().is_empty());
    /// ```
    pub fn particles(&self) -> Vec<crate::DrawnParticle> {
        self.0
            .screens
            .active()
            .primary()
            .looks
            .borrow()
            .particles
            .as_ref()
            .map_or_else(Vec::new, |p| p.settled.clone())
    }

    /// Read the live particles of the last 3D picture, all of them, whether the camera sees them or
    /// not.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const DUST: EffectAsset = EffectAsset::new("effects/dust");
    /// let mut game = Game::new("Yard").scene(|scene: &mut Scene| {
    ///     scene.camera(Camera3d::default());
    ///     scene.each_frame(|mut draw: Draw3d| { draw.burst(DUST, vec3(0, 1, 0)); });
    /// }).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().particles3d()[0].at, [0.0, 1.0, 0.0]);
    /// ```
    pub fn particles3d(&self) -> Vec<crate::DrawnParticle3d> {
        let looks = self.0.screens.active().primary().looks.borrow();
        let settled = looks.particles.iter().flat_map(|all| &all.settled3d);
        settled.map(|settled| settled.drawn.clone()).collect()
    }

    /// Read the bursts of the last 3D picture that still have a particle alive.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const DUST: EffectAsset = EffectAsset::new("effects/dust");
    /// let mut game = Game::new("Yard").scene(|scene: &mut Scene| {
    ///     scene.camera(Camera3d::default());
    ///     scene.each_frame(|mut draw: Draw3d| { draw.burst(DUST, vec3(0, 1, 0)); });
    /// }).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().bursts3d()[0].effect, DUST);
    /// ```
    pub fn bursts3d(&self) -> Vec<crate::DrawnBurst3d> {
        let looks = self.0.screens.active().primary().looks.borrow();
        let groups = looks.particles.iter().flat_map(|all| &all.groups);
        groups
            .filter(|group| group.burst)
            .map(|group| crate::DrawnBurst3d {
                effect: group.effect,
                at: group.place.at,
            })
            .collect()
    }

    /// Read the tracers, trails and lines of the last 3D picture.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Lab").scene(|scene: &mut Scene| {
    ///     scene.camera(Camera3d::default());
    ///     scene.each_frame(|mut draw: Draw3d| { draw.line([0.0; 3], [0.0, 2.0, 0.0]); });
    /// }).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().lines3d()[0].points, [[0.0; 3], [0.0, 2.0, 0.0]]);
    /// ```
    pub fn lines3d(&self) -> Vec<crate::DrawnLine3d> {
        let looks = self.0.screens.active().primary().looks.borrow();
        let drawn = looks.drawn3d.iter();
        drawn
            .flat_map(|drawn| drawn.ribbons.iter().map(|line| line.read(&drawn.joints)))
            .collect()
    }

    /// Read the decals of the last 3D picture, the oldest first.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// const HOLE: SpriteAsset = SpriteAsset::new("marks/hole");
    /// let mut game = Game::new("Range").scene(|scene: &mut Scene| {
    ///     scene.camera(Camera3d::default());
    ///     scene.each_frame(|mut draw: Draw3d| { draw.decal(HOLE, [0.0; 3], Vec3::UP); });
    /// }).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().decals()[0].normal, [0.0, 1.0, 0.0]);
    /// ```
    pub fn decals(&self) -> Vec<crate::DrawnDecal> {
        let looks = self.0.screens.active().primary().looks.borrow();
        let shown = looks.drawn3d.iter().flat_map(|drawn| &drawn.shown_decals);
        shown.map(|decal| decal.drawn).collect()
    }

    /// Count of particle births skipped because the scene's `max_particles` limit was full.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().skipped_particles(), 0);
    /// ```
    pub fn skipped_particles(&self) -> u64 {
        self.0
            .screens
            .active()
            .primary()
            .looks
            .borrow()
            .particles
            .as_ref()
            .map_or(0, |p| p.skipped_births)
    }

    /// Whether the screen has allocated particle storage (false for scenes that play no effect).
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert!(!game.screen().__has_particle_storage());
    /// ```
    #[doc(hidden)]
    pub fn __has_particle_storage(&self) -> bool {
        self.0
            .screens
            .active()
            .primary()
            .looks
            .borrow()
            .particles
            .is_some()
    }

    /// CPU time in nanoseconds spent settling particles in the latest picture.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().__particles_cpu_ns(), 0);
    /// ```
    #[doc(hidden)]
    pub fn __particles_cpu_ns(&self) -> u64 {
        self.0
            .screens
            .active()
            .primary()
            .looks
            .borrow()
            .particles
            .as_ref()
            .map_or(0, |p| p.last_settle_ns)
    }

    /// Read the last picture's ambient colour: the scene's own, or the one a frame function
    /// set through `Screen<Lighting2d>`. `None` when the scene is not lit.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room")
    ///     .scene(|scene: &mut Scene| scene.lighting(Lighting2d::ambient(Color::NIGHT)))
    ///     .test()
    ///     .unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().ambient(), Some(Color::NIGHT));
    /// ```
    pub fn ambient(&self) -> Option<crate::Color> {
        self.0
            .screens
            .active()
            .primary()
            .looks
            .borrow()
            .lights
            .ambient
    }

    /// Read the value the last picture gives a field of its sprite shader's `Inputs`: the
    /// last one a frame function set through `Screen<ShaderInputs>`, or zero when none was set
    /// since the scene was entered.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// # mod art { pub mod dusk { pub const LEVEL: thrum::ShaderInput<f32> = thrum::__derive::shader_input("dusk", "level"); } }
    /// use art::dusk::LEVEL;
    /// fn dim(mut inputs: Screen<ShaderInputs>) {
    ///     inputs.set(LEVEL, 0.5);
    /// }
    /// let mut game = Game::new("Room").scene(|scene: &mut Scene| scene.each_frame(dim)).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// assert_eq!(game.screen().shader_input(LEVEL), 0.5);
    /// ```
    pub fn shader_input<T: crate::ShaderValue>(&self, input: crate::ShaderInput<T>) -> T {
        self.0
            .screens
            .active()
            .primary()
            .with_value::<crate::ShaderInputs, _>(|inputs| {
                inputs.map_or_else(|| T::from_components([0.0; 4]), |inputs| inputs.get(input))
            })
    }

    /// Read the last picture's two clocks as its sprite shader reads them: `thrum.time`, this
    /// screen's seconds, which run through a pause, then `thrum.scene_time`, the scene's
    /// seconds at the picture's moment, which stand in a pause. They are
    /// [`Frame::seconds`](crate::Frame::seconds) and [`Frame::in_scene`](crate::Frame::in_scene).
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn still(_: Frame) {}
    /// let mut game = Game::new("Room").scene(|scene: &mut Scene| scene.each_frame(still)).test().unwrap();
    /// game.screen().picture(true).unwrap();
    /// let [time, scene_time] = game.screen().shader_clocks();
    /// assert!(time >= 0.0 && scene_time >= 0.0);
    /// ```
    pub fn shader_clocks(&self) -> [f32; 2] {
        self.0.screens.active().primary().shader_clocks
    }

    /// Read every light the last picture shows, where it shows it: each entity's
    /// [`Light2d`](crate::Light2d) at its pose between ticks, as a frame function dressed it,
    /// then the lights drawn with no entity, up to the scene's count. Empty when the scene is
    /// not lit.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room")
    ///     .scene(|scene: &mut Scene| {
    ///         scene.lighting(Lighting2d::ambient(Color::NIGHT));
    ///         scene.camera(Camera2d::exactly(16.0, 9.0));
    ///     })
    ///     .test()
    ///     .unwrap();
    /// let lamp = game
    ///     .spawn((Transform2d::at(2, 1), Light2d::point(Color::WHITE, 4)))
    ///     .unwrap();
    /// game.screen().picture(true).unwrap();
    /// let lights = game.screen().lights();
    /// assert_eq!((lights[0].entity, lights[0].at), (Some(lamp), [2.0, 1.0]));
    /// ```
    pub fn lights(&self) -> Vec<crate::LightLook> {
        self.0
            .screens
            .active()
            .primary()
            .looks
            .borrow()
            .lights
            .lights
            .clone()
    }

    /// Read every lamp the last 3D picture shows, where it shows it: each entity's
    /// [`Light3d`](crate::Light3d) at its pose between ticks, as a frame function dressed it, up to
    /// the count of the game's [`Look`](crate::Look), and the lights that
    /// [`Draw3d::light`](crate::Draw3d::light) drew.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Street")
    ///     .scene(|scene: &mut Scene| scene.camera(Camera3d::default()))
    ///     .test()
    ///     .unwrap();
    /// let lamp = game
    ///     .spawn((Transform3d::at(2, 4, 0), Light3d::point(Color::WHITE, 12).lumens(3000)))
    ///     .unwrap();
    /// game.screen().picture(true).unwrap();
    /// let lamps = game.screen().lights3d();
    /// assert_eq!((lamps[0].entity, lamps[0].at), (Some(lamp), [2.0, 4.0, 0.0]));
    /// ```
    pub fn lights3d(&self) -> Vec<crate::LightLook3d> {
        self.0
            .screens
            .active()
            .primary()
            .looks
            .borrow()
            .lamps
            .lights
            .clone()
    }

    /// Read the picture-only tint and elapsed clip time for this entity.
    ///
    /// ```
    /// fn shown(screen: &thrum::TestScreen<'_>, entity: thrum::Entity) {
    ///     let _ = screen.__sprite_dressing(entity);
    /// }
    /// ```
    #[doc(hidden)]
    pub fn __sprite_dressing(&self, entity: crate::Entity) -> (Option<crate::Color>, Option<f32>) {
        let looks = self.0.screens.active().primary().looks.borrow();
        let dressing = looks.poses.dressing.get(&entity);
        (
            dressing.and_then(|value| value.tint),
            dressing
                .and_then(|value| value.playing)
                .map(|playing| self.0.screens.active().primary().seconds - playing.since),
        )
    }

    /// Record that the picture was submitted.
    ///
    /// ```
    /// use thrum::{Game, Scene};
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().__picture_submitted();
    /// ```
    #[doc(hidden)]
    pub fn __picture_submitted(&mut self) {
        self.0.submit_screen_picture();
    }

    /// Draw a picture at the given interval on the screen's own clock and update the
    /// available controls. Picture effects still wait for an explicit submission.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut game = Game::new("Room").scene(|_: &mut Scene| {}).test().unwrap();
    /// game.screen().advance(seconds(0.1)).unwrap();
    /// ```
    ///
    /// # Errors
    /// A frame parameter could not be read.
    pub fn advance(&mut self, time: Seconds) -> Result {
        self.0.draw(time.num().float())?;
        self.0.submit_screen_interface();
        self.0.screens.active_mut().discard_test_picture(false);
        Ok(())
    }

    /// Draw and submit a picture, or draw and discard it.
    ///
    /// ```
    /// let mut game = thrum::Game::new("Room").scene(|_: &mut thrum::Scene| {}).test().unwrap();
    /// game.screen().picture(false).unwrap();
    /// ```
    /// # Errors
    /// A frame parameter could not be read.
    pub fn picture(&mut self, submitted: bool) -> Result {
        self.0.draw(0.0)?;
        if submitted {
            self.0.submit_screen_picture();
        }
        // An explicitly discarded observation must keep the previous submitted controls.
        self.0.screens.active_mut().discard_test_picture(!submitted);
        Ok(())
    }

    fn observe_interface(&mut self) -> Result {
        if !self.0.screens.active().test_picture_discarded() {
            // Frame-local values can change while a picture is being described. The
            // last description is not necessarily current even at the same tick.
            self.0.draw(0.0)?;
            self.0.submit_screen_interface();
        }
        Ok(())
    }

    /// Activate an enabled control by its label.
    ///
    /// ```
    /// fn resume(screen: &mut thrum::TestScreen) -> thrum::Result { screen.click("Resume") }
    /// ```
    /// # Errors
    /// The control is absent, blocked by a modal, ambiguous, or disabled, or the picture could not be drawn.
    pub fn click(&mut self, label: &str) -> Result {
        self.activate(TestTarget::Label(label.to_owned()))
    }

    /// Activate an enabled card by its key.
    ///
    /// ```
    /// fn select(screen: &mut thrum::TestScreen) -> thrum::Result { screen.choose("heal") }
    /// ```
    /// # Errors
    /// The keyed control is absent, blocked by a modal, ambiguous, or disabled, or the picture could not be drawn.
    pub fn choose(&mut self, key: impl std::fmt::Debug) -> Result {
        let key = format!("{key:?}");
        let id = crate::frame::ui::key_id(&key);
        self.activate(TestTarget::Key(key, id))
    }

    /// Work a card by the text of its key.
    #[cfg(feature = "dev")]
    pub(in crate::game) fn choose_named(&mut self, key: &str) -> Result {
        self.activate(TestTarget::Key(
            key.to_owned(),
            crate::frame::ui::key_id(key),
        ))
    }

    /// Give a slider, a toggle or a choice a value by the words a player reads: `"40%"`, `"Off"`,
    /// `"Very hard"`. A slider also takes its number, `"0.4"`.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn menu(mut ui: Ui, mut mix: Screen<Mix>) { ui.slider("Music", &mut mix.music, 0.0..=1.0); }
    /// let mut game = Game::new("Room").scene(|scene: &mut Scene| scene.each_frame(menu)).test().unwrap();
    /// game.screen().set("Music", "40%").unwrap();
    /// assert_eq!(game.screen().shown("Music").as_deref(), Some("40%"));
    /// ```
    /// # Errors
    /// The control is absent, blocked by a modal, ambiguous, or disabled, it cannot have that value,
    /// or the picture could not be drawn.
    pub fn set(&mut self, label: &str, value: &str) -> Result {
        self.work(TestTarget::Label(label.to_owned()), Some(value))
    }

    /// The value a slider, a toggle or a choice shows, as a player reads it.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn menu(mut ui: Ui, mut on: Screen<bool>) { ui.toggle("Subtitles", &mut on); }
    /// let mut game = Game::new("Room").scene(|scene: &mut Scene| scene.each_frame(menu)).test().unwrap();
    /// assert_eq!(game.screen().shown("Subtitles").as_deref(), Some("Off"));
    /// ```
    pub fn shown(&mut self, label: &str) -> Option<String> {
        self.observe_interface().ok()?;
        let interface = self.0.screens.active().primary().interface.borrow();
        let mut controls = interface.controls();
        controls
            .find(|control| control.label == label)?
            .works
            .shown()
    }

    fn activate(&mut self, target: TestTarget) -> Result {
        self.work(target, None)
    }

    fn work(&mut self, target: TestTarget, value: Option<&str>) -> Result {
        self.observe_interface()?;
        let game = &mut *self.0;
        let interface = game.screens.active_mut().primary_mut().interface.get_mut();
        let (id, edit) = target.resolve(interface, value)?;
        // The layout id is a hash of numbers that a page has smaller, so it cannot travel
        // between a native recording and a browser replay.
        game.observe_input(|| match (&target, value) {
            (TestTarget::Label(text), Some(value)) => Raw::SetValue(text.clone(), value.to_owned()),
            (TestTarget::Label(text), None) => Raw::ClickLabel(text.clone()),
            (TestTarget::Key(text, _), _) => Raw::ChooseKey(text.clone()),
        });
        game.screens
            .active_mut()
            .primary_mut()
            .interface
            .get_mut()
            .test_activation = Some(TestActivation {
            target,
            id,
            edit,
            consumed: false,
        });

        let drawn = game.draw(0.0);
        let interface = game.screens.active_mut().primary_mut().interface.get_mut();
        let action = interface.test_activation.take().expect("named action");
        if !action.consumed {
            drawn?;
            return Err(crate::Error::invalid(
                action.target.label(),
                "the control did not take the action in this picture",
            ));
        }

        // A later frame function can fail after the press has already run.
        // Keep the last complete picture and report that separate failure.
        match drawn {
            Ok(()) => {
                game.submit_screen_picture();
                game.screens.active_mut().discard_test_picture(false);
            }
            Err(error) => game
                .screens
                .active_mut()
                .primary_mut()
                .diagnostics
                .push(error.to_string()),
        }
        Ok(())
    }

    /// Whether the current picture shows the text. After an explicit discard, this still reads
    /// the last submitted interface.
    ///
    /// ```
    /// fn ready(screen: &mut thrum::TestScreen) -> bool { screen.has_text("Ready") }
    /// ```
    pub fn has_text(&mut self, text: &str) -> bool {
        if self.observe_interface().is_err() {
            return false;
        }
        self.0
            .screens
            .active()
            .primary()
            .interface
            .borrow()
            .submitted
            .iter()
            .flat_map(|group| &group.elements)
            .any(|element| element.says(text))
    }

    /// The texts of the current interface that a player could not read in a picture of `size`
    /// output pixels on a display with `density` pixels to a point: with a part outside the
    /// picture or under something else. A line wraps, a group moves and a crowded screen is set
    /// smaller first, so a text is only here when the screen says far too much at once. A game
    /// with touch buttons is held to a screen that shows them. Hold every screen of a game to this
    /// on the displays it is played on.
    ///
    /// ```
    /// use thrum::{Game, Scene, Ui};
    /// fn hint(mut ui: Ui) {
    ///     ui.bottom_center(|ui| { ui.text("Roll with WASD to the chequered flag"); });
    /// }
    /// let mut game = Game::new("Room")
    ///     .scene(|scene: &mut Scene| { scene.each_frame(hint); })
    ///     .test()?;
    /// for (size, density) in [([960, 540], 1.0), ([3840, 2160], 2.0), ([1170, 2532], 3.0)] {
    ///     assert!(game.screen().cut_text(size, density)?.is_empty());
    /// }
    /// # thrum::Result::Ok(())
    /// ```
    ///
    /// # Errors
    /// Reports a density that is not a positive number, a frame function that fails, or a theme
    /// whose font cannot be read.
    #[cfg(all(
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub fn cut_text(&mut self, size: [u32; 2], density: f64) -> Result<Vec<String>> {
        use super::interface::{Display, whole_density};
        if !(density.is_finite() && density > 0.0) {
            return Err(crate::Error::invalid(
                "density",
                "expected a positive number",
            ));
        }
        self.observe_interface()?;
        self.0.sync_touch_bindings();
        let interface = self.0.screens.active().primary().interface.borrow();
        let groups = &interface.submitted;
        let modal = interface.modal();
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a picture's points fit the touch controls' f32"
        )]
        let points = size.map(|side| (f64::from(side) / f64::from(whole_density(density))) as f32);
        let touch = (!modal)
            .then(|| {
                self.0
                    .screens
                    .active()
                    .primary()
                    .input
                    .touch
                    .buttons_on(points)
            })
            .flatten();
        let larger = self
            .0
            .screens
            .active()
            .primary()
            .comfort()
            .text_size
            .times();
        let theme = self
            .0
            .definition
            .theme()
            .scale(self.0.definition.theme().scale * larger);
        Display::cut_text(&theme, (size, density), groups, touch.as_ref())
    }

    /// Each text, title and control's label in the current picture, with the look it is drawn in,
    /// in the order they are painted: what is described later is painted over what is described
    /// earlier, and a modal over everything else. After an explicit discard, this reads the last
    /// submitted interface.
    ///
    /// ```
    /// fn faded(screen: &mut thrum::TestScreen) -> bool { screen.texts().iter().any(|text| text.alpha < 1.0) }
    /// ```
    pub fn texts(&mut self) -> Vec<crate::ShownText> {
        use crate::frame::ui::{Element, Look, Works};
        if self.observe_interface().is_err() {
            return Vec::new();
        }
        let theme = &self.0.definition.theme();
        let interface = self.0.screens.active().primary().interface.borrow();
        let groups = interface.submitted.iter();
        let painted = groups
            .clone()
            .filter(|group| !group.exclusive())
            .chain(groups.filter(|group| group.exclusive()));
        let faded = |mut look: Look, alpha: f32| {
            look.alpha *= alpha;
            look
        };
        painted
            .flat_map(|group| group.within(theme))
            .filter_map(|(element, setting, alpha)| match element {
                Element::Text(words, rank, style) => Some(crate::ShownText::new(
                    &words.text,
                    rank.heading(),
                    false,
                    &faded(Look::of(style.as_ref(), *rank, setting), alpha),
                )),
                // A cell and a tile are drawn without the words they are called by.
                Element::Control(control)
                    if !matches!(control.works, Works::Slot(_) | Works::Tile) =>
                {
                    Some(crate::ShownText::new(
                        &control.label,
                        false,
                        true,
                        &faded(Look::label(theme), alpha),
                    ))
                }
                _ => None,
            })
            .collect()
    }

    /// Each element of the submitted interface, with any text's style left out, for tests that
    /// prove a style changes nothing but its texts.
    ///
    /// ```
    /// fn elements(screen: &mut thrum::TestScreen) -> usize { screen.__interface_elements().len() }
    /// ```
    #[doc(hidden)]
    pub fn __interface_elements(&mut self) -> Vec<String> {
        use crate::frame::ui::Element;
        if self.observe_interface().is_err() {
            return Vec::new();
        }
        let interface = self.0.screens.active().primary().interface.borrow();
        interface
            .submitted
            .iter()
            .flat_map(|group| {
                group.elements.iter().map(move |element| match element {
                    Element::Text(words, rank, _) => {
                        format!("{:?} text {:?} {rank:?}", group.place, words.text)
                    }
                    other => format!("{:?} {other:?}", group.place),
                })
            })
            .collect()
    }

    /// Read diagnostics emitted by this screen.
    ///
    /// ```
    /// fn waiting(screen: &thrum::TestScreen) -> bool { !screen.diagnostics().is_empty() }
    /// ```
    pub fn diagnostics(&self) -> &[String] {
        &self.0.screens.active().primary().diagnostics
    }

    /// Select the player whose offer and other local data the test picture reads.
    ///
    /// ```
    /// let mut game = thrum::Game::new("Room").scene(|_: &mut thrum::Scene| {}).test().unwrap();
    /// game.screen().__view_as(thrum::Player::FIRST);
    /// ```
    #[doc(hidden)]
    pub fn __view_as(&mut self, player: crate::Player) {
        self.0.screens.active_mut().primary_mut().player = Some(player);
        self.0.screens.active_mut().discard_test_picture(false);
    }

    /// Offer an explicit reply through the same admission path as MyOffer.
    ///
    /// ```
    /// fn choose(screen: &mut thrum::TestScreen, id: thrum::OfferId) { screen.reply(id, 1_u32); }
    /// ```
    pub fn reply<T: crate::Data>(&mut self, id: crate::OfferId, choice: T) {
        let screen = self.0.screens.active_mut().primary_mut();
        let player = screen.player.unwrap_or(crate::Player::FIRST);
        self.reply_for(player, id, choice);
    }

    /// Offer a reply on another seated player's behalf in a windowless test.
    ///
    /// ```
    /// fn choose(screen: &mut thrum::TestScreen, player: thrum::Player, id: thrum::OfferId) {
    ///     screen.reply_for(player, id, 1_u32);
    /// }
    /// ```
    pub fn reply_for<T: crate::Data>(
        &mut self,
        player: crate::Player,
        id: crate::OfferId,
        choice: T,
    ) {
        let offers = &self.0.published_view().state().offers;
        if let Some(reply) = offers.chosen(player, Some(id), choice) {
            self.0
                .screens
                .active()
                .primary()
                .submission
                .replies
                .borrow_mut()
                .push(reply);
        }
    }

    /// Draw this screen's next pictures for a window of this many pixels across and down,
    /// which sets how much of the world a `fit` or `fit_height` camera shows.
    ///
    /// ```
    /// let mut game = thrum::Game::new("Room").scene(|_: &mut thrum::Scene| {}).test().unwrap();
    /// game.screen().window(1080.0, 1920.0);
    /// ```
    pub fn window(&mut self, width: f32, height: f32) {
        self.0.screens.active_mut().primary_mut().test_window = Some([width, height]);
    }

    /// The running screen's current 2D camera.
    ///
    /// ```
    /// fn camera(screen: &thrum::TestScreen) -> thrum::Camera2d { screen.camera2d() }
    /// ```
    pub fn camera2d(&self) -> crate::Camera2d {
        self.0
            .screens
            .active()
            .primary()
            .value()
            .unwrap_or(self.0.definition.views()[self.0.session.world().state().stage.scene].camera)
    }
}
