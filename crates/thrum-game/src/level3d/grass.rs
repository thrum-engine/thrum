//! The grass that stands on a soil.
use std::fmt;

use crate::{Color, Data, Num, num};

/// What was said of the grass on a soil. Whatever was not is as meadow grass has it.
#[derive(Data, Copy, Default)]
#[thrum_spatial]
#[thrum_schema("thrum::__internal::level3d::Grass", "level3d::grass")]
pub(crate) struct Grass {
    /// How tall it stands in metres, and zero for none.
    height: Option<Num>,
    thick: Option<Num>,
    dry: Option<Num>,
    flowers: Option<Flowers>,
}

#[derive(Data, Copy)]
#[thrum_spatial]
#[thrum_schema("thrum::__internal::level3d::Flowers", "level3d::grass")]
struct Flowers {
    colour: Color,
    /// How many there are on a square metre.
    many: Num,
}

impl Grass {
    /// How tall meadow grass stands, in metres.
    const TALL: Num = num(0.4);
    /// How much of it is dead.
    const DRY: Num = num(0.2);
    /// The tallest there can be, in metres.
    const TALLEST: f32 = 2.5;
    /// The most flowers on a square metre.
    const MOST: i32 = 60;
}

impl fmt::Display for Grass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut apart = "";
        for (name, number) in [
            ("grass", self.height),
            ("thick", self.thick),
            ("dry", self.dry),
        ] {
            if let Some(number) = number {
                write!(f, "{apart}{name}({})", number.float())?;
                apart = " ";
            }
        }
        if let Some(flowers) = &self.flowers {
            let colour = flowers.colour.0.map(Num::float);
            write!(f, "{apart}flowers({colour:?}, {})", flowers.many.float())?;
        }
        Ok(())
    }
}

/// Grass as it is drawn.
#[cfg(thrum_play)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Grown {
    pub(crate) height: f32,
    pub(crate) thick: f32,
    pub(crate) dry: f32,
    /// A flower's colour, and how many there are on a square metre.
    pub(crate) flowers: Option<([f32; 3], f32)>,
}

impl Grass {
    pub(super) fn set_height(&mut self, height: Num) {
        self.height = Some(height);
    }

    pub(super) fn set_thick(&mut self, share: Num) {
        self.thick = Some(share);
    }

    pub(super) fn set_dry(&mut self, share: Num) {
        self.dry = Some(share);
    }

    pub(super) fn set_flowers(&mut self, colour: Color, many: Num) {
        self.flowers = Some(Flowers { colour, many });
    }

    /// The height unless the cover is bare. A meadow grows even when
    /// the author has not supplied an explicit height.
    pub(super) fn height(&self, meadow: bool) -> Option<Num> {
        self.height
            .or(meadow.then_some(Self::TALL))
            .filter(|height| *height > 0)
    }

    pub(super) fn fault(&self, soil: impl fmt::Display, meadow: bool) -> Option<String> {
        let many = self.flowers.map(|flowers| flowers.many);
        let ranges = [
            ("grass", self.height, Grass::TALLEST),
            ("thick", self.thick, 1.0),
            ("dry", self.dry, 1.0),
            ("flowers", many, Grass::MOST as f32),
        ];
        for (name, number, most) in ranges {
            if let Some(number) = number.map(Num::float)
                && !(0.0..=most).contains(&number)
            {
                return Some(format!("{soil} has {name}({number}), from 0 to {most}"));
            }
        }
        let said = [
            ("thick", self.thick.is_some()),
            ("dry", self.dry.is_some()),
            ("flowers", self.flowers.is_some()),
        ];
        let (name, _) = said.into_iter().find(|(_, said)| *said)?;
        let bare = self.height.is_none() && self.height(meadow).is_none();
        bare.then(|| format!("{soil} says {name} of its grass and has none; add .grass(0.4)"))
    }

    /// The grass that stands on it.
    #[cfg(thrum_play)]
    pub(super) fn grown(&self, meadow: bool) -> Option<Grown> {
        let height = self.height(meadow)?;
        let or = |said: Option<Num>, own: Num| said.unwrap_or(own).float();
        let flowers = self.flowers.map(|flowers| {
            let [r, g, b, _] = flowers.colour.0.map(Num::float);
            ([r, g, b], flowers.many.float())
        });
        Some(Grown {
            height: height.float(),
            thick: or(self.thick, Num::ONE),
            dry: or(self.dry, Grass::DRY),
            flowers,
        })
    }
}
