//! The quality controls in a look and the order in which the game lets them give way.

/// A part of the picture that can give way.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GivesWay {
    /// How often visible in-world cameras take a turn.
    Views,
    /// The size the picture is drawn at, before it is rebuilt at the size it is shown.
    Size,
    /// How often the sky's light and the air are worked out again.
    Air,
    /// How many lamps have their shadows traced again for each picture.
    LampShadows,
    /// How soon light that bounces about the scene follows a change.
    BouncedLight,
    /// How finely contact shading and the light that bounces between near surfaces are gathered.
    Contact,
    /// Reflections of what the camera sees, and the second look at the scene that a lake's mirror
    /// takes: the controls whose names begin with [`MIRRORS`](Self::MIRRORS).
    Reflections,
    /// How finely water is worked out where nobody sees it: the scene's controls whose names begin
    /// with one of [`WATER`](Self::WATER).
    Water,
    /// What the scene's other effects name, such as how often clouds are worked out again.
    Effects,
    /// How many particles are thrown: the controls of the scene's effects whose names begin with
    /// [`PARTICLES`](Self::PARTICLES).
    Particles,
}

impl GivesWay {
    /// Every part, as [`Order::STANDARD`] has them.
    pub const ALL: [Self; 10] = [
        Self::Views,
        Self::Size,
        Self::Water,
        Self::Air,
        Self::LampShadows,
        Self::BouncedLight,
        Self::Contact,
        Self::Effects,
        Self::Particles,
        Self::Reflections,
    ];

    /// The parts offered by a scene without in-world cameras. Only a mounted screen
    /// can trade away the cadence of its auxiliary picture.
    pub const MAIN_PICTURE: &'static [Self] = Self::ALL.split_at(1).1;

    /// The part in a few words, for a person who reads a report.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Views => "views",
            Self::Size => "size",
            Self::Air => "air",
            Self::LampShadows => "lamp shadows",
            Self::BouncedLight => "bounced light",
            Self::Contact => "contact shading",
            Self::Reflections => "reflections",
            Self::Water => "water",
            Self::Effects => "effects",
            Self::Particles => "particles",
        }
    }

    /// What the name of a control begins with that belongs to [`Self::Particles`].
    pub const PARTICLES: &'static str = "particles.";

    /// What the name of a control begins with that belongs to [`Self::Water`].
    pub const WATER: [&'static str; 2] = ["water.", "river."];
    /// What the name of a control begins with that belongs to [`Self::Reflections`].
    pub const MIRRORS: &'static str = "water.mirror_view_";

    /// The part that a control of the scene's own effects belongs to.
    pub(crate) fn of_effect(control: &str) -> Self {
        // A list of effects puts the place of each before the names of its controls.
        let own = control.rsplit('/').next().unwrap_or(control);
        if own.starts_with(Self::PARTICLES) {
            Self::Particles
        } else if own.starts_with(Self::MIRRORS) {
            Self::Reflections
        } else if Self::WATER.iter().any(|water| own.starts_with(water)) {
            Self::Water
        } else {
            Self::Effects
        }
    }
}

/// Which parts of a picture give way, first to last. A part that is not named never does.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Order {
    parts: [Option<GivesWay>; GivesWay::ALL.len()],
}

impl Default for Order {
    fn default() -> Self {
        Self::STANDARD
    }
}

impl Order {
    /// What a player notices least goes first.
    pub const STANDARD: Self = Self::new(&GivesWay::ALL);

    /// Name the parts, first to last. A part named again is left where it was first.
    #[must_use]
    pub const fn new(parts: &[GivesWay]) -> Self {
        let mut order = Self {
            parts: [None; GivesWay::ALL.len()],
        };
        let mut held = 0;
        let mut at = 0;
        while at < parts.len() {
            let mut known = false;
            let mut before = 0;
            while before < at {
                known |= parts[before] as u8 == parts[at] as u8;
                before += 1;
            }
            if !known {
                order.parts[held] = Some(parts[at]);
                held += 1;
            }
            at += 1;
        }
        order
    }

    /// The parts, first to last.
    pub fn parts(self) -> impl Iterator<Item = GivesWay> {
        self.parts.into_iter().flatten()
    }

    pub(crate) fn holds(self, part: GivesWay) -> bool {
        self.parts().any(|held| held == part)
    }
}
