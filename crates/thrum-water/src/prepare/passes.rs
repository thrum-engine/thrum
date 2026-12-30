//! Pass identities are assigned with the declaration. No callback infers one
//! producer's position from the presence of unrelated features.
use crate::{RAIN_STREAKS_PASS, optics};
use thrum_render::contribution::{AfterOpaqueKind, AfterOpaquePass, EffectCadence, EffectGraph};

/// The surface pass's timing name.
pub const SURFACE_PASS: &str = "water surface";

pub(super) fn declaration(gather: bool) -> AfterOpaquePass {
    AfterOpaquePass {
        name: SURFACE_PASS.into(),
        kind: AfterOpaqueKind::Render,
        cadence: EffectCadence::EveryFrame,
        accesses: Vec::new(),
        depth: false,
        write_depth: true,
        refraction: false,
        images: if gather {
            optics::sampled(0)
        } else {
            thrum_render::contribution::AfterOpaqueImages::None
        },
    }
}
pub(super) fn film_declaration(standing_water: bool) -> AfterOpaquePass {
    AfterOpaquePass {
        name: "shore film".into(),
        depth: true,
        write_depth: false,
        images: if standing_water {
            optics::sampled(0)
        } else {
            thrum_render::contribution::AfterOpaqueImages::None
        },
        ..declaration(false)
    }
}
pub(super) fn overlay_declaration() -> AfterOpaquePass {
    AfterOpaquePass {
        name: "water field overlay".into(),
        kind: AfterOpaqueKind::PreTone,
        write_depth: false,
        ..declaration(false)
    }
}
pub(super) fn rain_streaks_declaration() -> AfterOpaquePass {
    AfterOpaquePass {
        name: RAIN_STREAKS_PASS.into(),
        cadence: EffectCadence::Skippable,
        depth: true,
        write_depth: false,
        ..declaration(false)
    }
}
pub(super) fn spray_declaration() -> AfterOpaquePass {
    AfterOpaquePass {
        name: "water crest spray".into(),
        depth: true,
        write_depth: false,
        ..declaration(false)
    }
}
/// The simulate stages. Local indices belong to a single provider.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WaterPassKey {
    Ambient(usize),
    Flow(usize),
    Interaction,
    SurfCache,
    Foam,
    Rain(usize),
    Caustics(usize),
}

/// Stages consuming the opaque scene in order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WaterDrawKey {
    Mirror,
    Visibility,
    Sheet,
    TranslucentSheet,
    Gather,
    LensCut,
    Film,
    LensResolve,
    Shafts,
    LensCompare,
    Surface,
    Spray,
    Streaks,
    WetGlass,
    DrawGlass,
    OverlayDepth,
    Overlay,
}

#[derive(Default)]
pub(crate) struct Roster {
    pub(crate) graph: EffectGraph,
    pub(crate) effects: Vec<WaterPassKey>,
    pub(crate) after: Vec<WaterDrawKey>,
}

impl Roster {
    pub(super) fn extend(&mut self, count: usize, local: impl Fn(usize) -> WaterPassKey) {
        let start = self.effects.len();
        self.effects.extend(
            (0..count
                .checked_sub(start)
                .expect("a declaration only appends passes"))
                .map(local),
        );
    }

    pub(crate) fn effect(&self, index: usize) -> Option<WaterPassKey> {
        self.effects.get(index).copied()
    }

    pub(crate) fn draw(&self, index: usize) -> Option<WaterDrawKey> {
        self.after.get(index).copied()
    }

    pub(crate) fn position(&self, key: WaterDrawKey) -> Option<usize> {
        self.after.iter().position(|&slot| slot == key)
    }

    pub(crate) fn flow(&self) -> impl Iterator<Item = usize> + '_ {
        self.effects.iter().filter_map(|&key| {
            if let WaterPassKey::Flow(i) = key {
                Some(i)
            } else {
                None
            }
        })
    }

    pub(crate) fn caustic(&self, index: usize) -> Option<usize> {
        match self.effect(index)? {
            WaterPassKey::Caustics(local) => Some(local),
            WaterPassKey::Ambient(_)
            | WaterPassKey::Flow(_)
            | WaterPassKey::Interaction
            | WaterPassKey::SurfCache
            | WaterPassKey::Foam
            | WaterPassKey::Rain(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optional_neighbours_cannot_move_a_pass_into_another_producer() {
        for mask in 0..256_u32 {
            let mut keys = Roster::default();
            let ambient = if mask & 1 == 0 { 0 } else { 7 };
            keys.extend(ambient, |i| {
                if i < 5 {
                    WaterPassKey::Ambient(i)
                } else {
                    WaterPassKey::Flow(i)
                }
            });
            for (bit, key) in [
                (2, WaterPassKey::Interaction),
                (4, WaterPassKey::SurfCache),
                (8, WaterPassKey::Foam),
            ] {
                if mask & bit != 0 {
                    keys.effects.push(key);
                }
            }
            if mask & 16 != 0 {
                keys.extend(keys.effects.len() + 3, WaterPassKey::Rain);
            }
            let start = keys.effects.len();
            keys.extend(start + 9, WaterPassKey::Caustics);
            for i in 0..9 {
                assert_eq!(keys.caustic(start + i), Some(i));
            }
            assert_eq!(keys.flow().count(), ambient.saturating_sub(5));
            assert_eq!(keys.effect(start + 9), None);
            assert_eq!(keys.caustic(usize::MAX), None);
            for (bit, key) in [
                (32, WaterDrawKey::Mirror),
                (64, WaterDrawKey::Visibility),
                (128, WaterDrawKey::LensCut),
            ] {
                if mask & bit != 0 {
                    keys.after.push(key);
                }
            }
            keys.after.push(WaterDrawKey::Surface);
            for (index, &key) in keys.after.iter().enumerate() {
                assert_eq!(keys.draw(index), Some(key));
                assert_eq!(keys.position(key), Some(index));
            }
            assert_eq!(keys.draw(keys.after.len()), None);
        }
    }
}
