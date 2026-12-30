//! The keys that work the tools and never reach the game: one opens their page, and one keeps what
//! was just played.
use super::{
    DeviceEvent, SharedInput,
    keys::{key, mouse_key},
};
use crate::Key;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Work {
    OpenTools,
    KeepMoment,
}

/// Each key with what it does, and whether it is down. None in a game that no tool started.
pub(super) struct Keys {
    bindings: Vec<(Key, Work, bool)>,
    #[cfg(target_arch = "wasm32")]
    url: Option<String>,
}

impl Keys {
    pub(super) fn of(tools: Option<Key>, bound: impl FnOnce(&str) -> bool) -> Self {
        let bindings = tools.map_or_else(Vec::new, |tools| {
            // The key beside it, or the first when the tools have moved there. A key that the game
            // has an action on is the game's.
            let (keep, name) = if tools == Key::F2 {
                (Key::F1, "Key::F1")
            } else {
                (Key::F2, "Key::F2")
            };
            let mut keys = vec![(tools, Work::OpenTools, false)];
            if !bound(name) {
                keys.push((keep, Work::KeepMoment, false));
            }
            keys
        });
        Self {
            bindings,
            #[cfg(target_arch = "wasm32")]
            url: None,
        }
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn open_at(&mut self, url: Option<String>) {
        self.url = url;
    }

    pub(super) fn let_go(&mut self) {
        for (_, _, down) in &mut self.bindings {
            *down = false;
        }
    }

    pub(super) fn is_key(&self, code: thrum_app::KeyCode) -> bool {
        key(code).is_some_and(|key| self.bindings.iter().any(|(known, ..)| *known == key))
    }

    pub(super) fn key(
        &mut self,
        input: &SharedInput,
        code: thrum_app::KeyCode,
        pressed: bool,
    ) -> bool {
        key(code).is_some_and(|key| self.press(input, key, pressed))
    }

    pub(super) fn pointer(&mut self, input: &SharedInput, button: usize, pressed: bool) -> bool {
        mouse_key(button).is_some_and(|key| self.press(input, key, pressed))
    }

    fn press(&mut self, input: &SharedInput, key: Key, pressed: bool) -> bool {
        let known = self.bindings.iter_mut().find(|(known, ..)| *known == key);
        let Some((_, work, down)) = known else {
            return false;
        };
        let begins = pressed && !*down;
        *down = pressed;
        let work = *work;
        if begins {
            match work {
                Work::OpenTools => {
                    #[cfg(target_os = "macos")]
                    input.push(DeviceEvent::OpenTools);
                    #[cfg(target_arch = "wasm32")]
                    if let Some(window) = web_sys::window()
                        && let Some(url) = &self.url
                    {
                        drop(window.open_with_url_and_target_and_features(
                            url,
                            "_blank",
                            "popup,noopener,width=760,height=760",
                        ));
                    }
                }
                Work::KeepMoment => input.push(DeviceEvent::KeepMoment),
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{DeviceEvent, Key, Keys, SharedInput};

    #[test]
    fn a_held_tool_key_acts_once_until_released() {
        let mut tools = Keys::of(Some(Key::F1), |_| false);
        let queue = SharedInput::default();
        let mut inbox = queue.inbox();
        assert!(!tools.press(&queue, Key::W, true));
        assert!(tools.press(&queue, Key::F2, true));
        assert!(tools.press(&queue, Key::F2, true));
        let mut first = inbox.drain();
        assert!(matches!(first.next(), Some(DeviceEvent::KeepMoment)));
        assert!(first.next().is_none());
        drop(first);
        tools.let_go();
        assert!(tools.press(&queue, Key::F2, true));
        assert!(tools.press(&queue, Key::F2, false));
        assert_eq!(inbox.drain().count(), 1);
    }
}
