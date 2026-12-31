//! Shared layers, components, resources and events for Night.

use thrum::prelude::*;

pub const PEOPLE: Layer = Layer::new("people");

#[derive(Phase)]
pub enum Hours {
    Walking,
    Caught,
    Leaving,
}

#[derive(Component)]
pub struct Sleeper {
    pub(super) fall: Num,
    /// How far they have come since the last step was heard.
    pub(super) stride: Num,
    /// Whether the lantern's shutter is open.
    pub lit: bool,
    /// What they could use from where they stand.
    pub sees: Option<Entity>,
}

/// Somebody has set a foot down.
#[derive(Event)]
pub struct Footfall {
    pub at: Vec3,
    pub running: bool,
}

/// What else can be heard or felt.
#[derive(Event)]
pub enum Happened {
    DoorOpened(Vec3),
    DoorClosed(Vec3),
    DoorPounded(Vec3),
    Locked(Vec3),
    Took(KeyKind),
    Unlocked(Vec3),
    Read,
    Shutter(bool),
    Noticed(Vec3),
    LostYou(Vec3),
    Caught,
}

#[derive(Component)]
pub enum Usable {
    Door,
    FrontDoor,
    Key(KeyKind),
    Letter,
}

#[derive(Data, Copy)]
pub enum KeyKind {
    Brass,
    Bone,
    Iron,
}

impl KeyKind {
    pub const ALL: [KeyKind; 3] = [KeyKind::Brass, KeyKind::Bone, KeyKind::Iron];

    pub fn name(self) -> &'static str {
        match self {
            KeyKind::Brass => "Brass key",
            KeyKind::Bone => "Bone key",
            KeyKind::Iron => "Iron key",
        }
    }

    pub fn colour(self) -> Color {
        match self {
            KeyKind::Brass => Color::hex(0xe0a63c),
            KeyKind::Bone => Color::hex(0xe9e0c8),
            KeyKind::Iron => Color::hex(0x8fa0b4),
        }
    }
}

/// The keys in your pocket.
#[derive(Resource, Default, Copy)]
pub struct Found {
    pub brass: bool,
    pub bone: bool,
    pub iron: bool,
}

impl Found {
    pub fn has(&self, kind: KeyKind) -> bool {
        match kind {
            KeyKind::Brass => self.brass,
            KeyKind::Bone => self.bone,
            KeyKind::Iron => self.iron,
        }
    }

    pub fn count(&self) -> i32 {
        KeyKind::ALL
            .into_iter()
            .filter(|&kind| self.has(kind))
            .count() as i32
    }

    pub(super) fn take(&mut self, kind: KeyKind) {
        match kind {
            KeyKind::Brass => self.brass = true,
            KeyKind::Bone => self.bone = true,
            KeyKind::Iron => self.iron = true,
        }
    }
}

/// A leaf on its hinge. Its `Transform3d` follows from this.
#[derive(Component)]
pub struct Door {
    hinge: Vec3,
    /// The way the leaf lies when it is shut.
    shut: Angle,
    /// The side it swings to: 1 or -1.
    pub(super) swing: Num,
    /// How far it is open, from 0 to 1.
    pub open: Num,
    /// Whether somebody wants it open.
    pub wanted: bool,
}

impl Door {
    pub fn new(hinge: Vec3, shut: Angle) -> Self {
        Door {
            hinge,
            shut,
            swing: Num::ONE,
            open: Num::ZERO,
            wanted: false,
        }
    }

    pub fn pose(&self) -> Transform3d {
        let eased = self.open * self.open * (3 - self.open * 2);
        let rotation = Rot3::about_y(self.shut + Angle::degrees(eased * self.swing * 98));
        Transform3d::from(self.hinge + rotation.rotate(vec3(0.5, 1.045, 0))).rotated(rotation)
    }

    /// The middle of the doorway, at the height of the handle.
    pub fn middle(&self) -> Vec3 {
        self.hinge + Rot3::about_y(self.shut).rotate(vec3(0.5, 1.05, 0))
    }

    /// The way one walks through it.
    pub fn through(&self) -> Vec3 {
        Rot3::about_y(self.shut).rotate(Vec3::Z)
    }

    /// Open it away from somebody.
    pub fn push_from(&mut self, from: Vec3) {
        if self.open < 0.05 {
            let side = self.through().dot(from - self.hinge);
            self.swing = if side > 0 { Num::ONE } else { -Num::ONE };
        }
        self.wanted = true;
    }
}
