//! The value a control displays and the bounded changes it can accept.
use super::elements::{Cell, Prompt, Written};
use std::ops::RangeInclusive;
/// What a control does when it is worked.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) enum Works {
    /// It is pressed: a button or a card.
    #[default]
    Press,
    Slider(Track),
    Toggle(bool),
    /// One of several, by its place among their words.
    Choice(Vec<String>, usize),
    /// The pages of a menu, side by side.
    Tabs(Vec<String>, usize),
    /// An action with the key and the pad button that work it, and what is said of them.
    Binding(Vec<Prompt>, Option<String>),
    /// An action that waits for the key or the button it is to have, and what to press.
    Waits {
        asks: String,
        takes_mouse: bool,
    },
    /// A cell of a hotbar or an inventory, pressed like a button.
    Slot(Cell),
    /// What follows it in its box is pressed as one.
    Tile,
    /// Text the player writes.
    Field(Written),
}

/// A slider's value among those it can have.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Track {
    pub(crate) low: f32,
    pub(crate) high: f32,
    pub(crate) value: f32,
    pub(super) step: Option<f32>,
    pub(super) unit: &'static str,
}

/// One thing a player did to a control that holds a value.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Edit {
    /// Pressed, as a button is.
    Press,
    /// Pressed to write in it.
    Take,
    /// Letters written where the caret is, a backspace among them.
    #[cfg_attr(
        not(thrum_ui),
        expect(dead_code, reason = "only a laid-out interface has a keyboard")
    )]
    Typed(String),
    /// Set to a whole text, with the caret after so many of its letters.
    Write(String, usize),
    /// Moved so many steps, down below zero.
    Step(i16),
    /// Slid to a share of the way along.
    #[cfg_attr(
        not(thrum_ui),
        expect(dead_code, reason = "only a laid-out interface has places")
    )]
    Along(f32),
    /// Set to a slider's own value.
    Value(f32),
    /// Set to the one at this place.
    Pick(usize),
}

impl Track {
    pub(super) fn new(value: f32, range: &RangeInclusive<f32>) -> Self {
        let (low, high) = (*range.start(), *range.end());
        Self {
            low,
            high,
            value,
            step: None,
            unit: "",
        }
    }

    /// Whether it counts from nothing to all of something, which a player reads in hundredths.
    fn share(&self) -> bool {
        self.unit.is_empty() && self.low >= 0.0 && self.high.to_bits() == 1.0_f32.to_bits()
    }

    /// How far along its range the value is.
    #[cfg_attr(
        not(thrum_ui),
        expect(dead_code, reason = "only a laid-out interface has places")
    )]
    pub(crate) fn along(&self) -> f32 {
        let along = (self.value - self.low) / (self.high - self.low);
        if along.is_finite() {
            along.clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    pub(super) fn worked(&self, edit: &Edit) -> f32 {
        let across = self.high - self.low;
        // A press of a key is a step a player sees. A pointer goes where it is put.
        let to =
            |step: f32, value: f32| ((value - self.low) / step).round().mul_add(step, self.low);
        let value = match edit {
            Edit::Press | Edit::Pick(_) | Edit::Take | Edit::Typed(_) | Edit::Write(..) => {
                return self.value;
            }
            Edit::Step(steps) => {
                let step = self.step.unwrap_or(across / 20.0);
                to(step, f32::from(*steps).mul_add(step, self.value))
            }
            Edit::Along(share) => to(
                self.step.unwrap_or(across / 100.0),
                across.mul_add(*share, self.low),
            ),
            Edit::Value(value) => *value,
        };
        if value.is_finite() && self.low <= self.high {
            value.clamp(self.low, self.high)
        } else {
            self.value
        }
    }

    fn read(&self, value: f32) -> String {
        if self.share() {
            return format!("{:.0}%", value * 100.0);
        }
        let step = self.step.unwrap_or((self.high - self.low) / 100.0);
        let whole = |number: f32| (number - number.round()).abs() < 1e-4;
        let places = if whole(step) && whole(self.low) {
            0
        } else if whole(step * 10.0) || step > 0.1 {
            1
        } else {
            2
        };
        let space = if self.unit.is_empty() || self.unit == "°" || self.unit == "%" {
            ""
        } else {
            " "
        };
        format!("{value:.places$}{space}{}", self.unit)
    }

    /// The value as a player reads it.
    pub(crate) fn shown(&self) -> String {
        self.read(self.value)
    }
}

impl Works {
    /// Whether it holds a value that left and right change.
    pub(crate) fn holds_value(&self) -> bool {
        !matches!(
            self,
            Self::Press | Self::Binding(..) | Self::Waits { .. } | Self::Slot(_) | Self::Tile
        )
    }

    /// Whether it is pressed and that is all.
    #[cfg_attr(
        not(thrum_ui),
        expect(dead_code, reason = "only a laid-out interface has a pointer")
    )]
    pub(crate) const fn pressed(&self) -> bool {
        matches!(self, Self::Press | Self::Slot(_) | Self::Tile)
    }

    /// The value as a player reads it.
    pub(crate) fn shown(&self) -> Option<String> {
        match self {
            Self::Press | Self::Tile => None,
            Self::Slot(cell) => cell.count.map(|count| count.to_string()),
            Self::Field(written) => Some(written.text.clone()),
            Self::Slider(track) => Some(track.shown()),
            Self::Toggle(on) => Some(if *on { "On" } else { "Off" }.to_owned()),
            Self::Choice(words, at) | Self::Tabs(words, at) => words.get(*at).cloned(),
            Self::Waits { asks, .. } => Some(asks.clone()),
            Self::Binding(caps, _) => Some(
                caps.iter()
                    .map(|cap| cap.label.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
            ),
        }
    }

    /// Whether a player reads these words in it, beside its label.
    pub(crate) fn says(&self, text: &str) -> bool {
        let known = match self {
            Self::Tabs(names, _) => names.iter().any(|name| name.contains(text)),
            Self::Binding(_, Some(note)) => note.contains(text),
            _ => false,
        };
        known || self.shown().is_some_and(|shown| shown.contains(text))
    }

    /// What to do to have the value these words name, or why there is no such value.
    pub(crate) fn set_to(&self, words: &str) -> Result<Edit, String> {
        let words = words.trim();
        match self {
            Self::Press | Self::Binding(..) | Self::Waits { .. } | Self::Slot(_) | Self::Tile => {
                Err("it is pressed and holds no value".to_owned())
            }
            Self::Field(written) if words.chars().count() > written.most => {
                Err(format!("it takes {} letters at most", written.most))
            }
            Self::Field(_) => Ok(Edit::Write(words.to_owned(), usize::MAX)),
            Self::Toggle(on) => match words.to_ascii_lowercase().as_str() {
                "on" | "true" | "yes" => Ok(Edit::Step(1)),
                "off" | "false" | "no" => Ok(Edit::Step(-1)),
                _ => Err(format!("it is on or off, and now {}", on_off(*on))),
            },
            Self::Choice(options, _) | Self::Tabs(options, _) => options
                .iter()
                .position(|option| option.eq_ignore_ascii_case(words))
                .map(Edit::Pick)
                .ok_or_else(|| format!("it is one of {}", options.join(", "))),
            Self::Slider(track) => {
                let (number, scale) = match words.strip_suffix('%') {
                    Some(number) if track.share() => (number, 0.01),
                    _ => (words.trim_end_matches(track.unit), 1.0),
                };
                number
                    .trim()
                    .parse::<f32>()
                    .ok()
                    .map(|number| number * scale)
                    .filter(|number| (track.low..=track.high).contains(number))
                    .map(Edit::Value)
                    .ok_or_else(|| {
                        format!(
                            "it goes from {} to {}, so give a number from {} to {}",
                            track.read(track.low),
                            track.read(track.high),
                            track.low,
                            track.high
                        )
                    })
            }
        }
    }
}

const fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}
