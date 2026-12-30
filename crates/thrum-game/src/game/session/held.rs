//! A control crossing a reload. Only the value, seat and hold lifetime
//! survive. The next sampler validates the binding in its own context.
use crate::{
    Aim, Angle, Heading, Player,
    ids::action::{ActionEdit, SeatAction},
    num,
    player::RecordingPlayer,
};
use serde::{Deserialize, Serialize};

/// One control that a tool holds, as the page or the app after it takes it over.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Held {
    #[serde(with = "RecordingPlayer")]
    player: Player,
    map: String,
    field: String,
    edit: Edit,
    ticks: Option<u32>,
    epoch: Option<u64>,
}

/// The edits that last. Angles are in turns.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Edit {
    Hold,
    Steer(f32, f32),
    Heading(f32),
    Aim(f32, f32),
    Zoom(f32),
}

impl Held {
    pub(in crate::game) fn of(
        action: &SeatAction,
        player: Player,
        epoch: Option<u64>,
    ) -> Option<Self> {
        let edit = match action.edit {
            ActionEdit::Hold { .. } => Edit::Hold,
            ActionEdit::Steer { x, y } => Edit::Steer(x, y),
            ActionEdit::Heading { angle } => Edit::Heading(angle.turns_f32()),
            ActionEdit::Aim { aim } => Edit::Aim(aim.yaw.turns_f32(), aim.pitch.turns_f32()),
            ActionEdit::Zoom { times } => Edit::Zoom(times),
            // They are over with the tick that reads them.
            ActionEdit::Press | ActionEdit::Release => return None,
        };
        Some(Self {
            player,
            map: action.map.clone(),
            field: action.field.clone(),
            edit,
            ticks: action.ticks,
            epoch,
        })
    }
}

impl Held {
    pub(in crate::game) fn into_action(self) -> (Player, SeatAction, Option<u64>) {
        let turns = |turns| Angle::turns(num(turns));
        let action = SeatAction {
            seat: self.player.seat(),
            map: self.map,
            field: self.field,
            edit: match self.edit {
                Edit::Hold => ActionEdit::Hold { edge: false },
                Edit::Steer(x, y) => ActionEdit::Steer { x, y },
                Edit::Heading(angle) => ActionEdit::Heading {
                    angle: Heading::of(turns(angle)).angle(),
                },
                Edit::Aim(yaw, pitch) => ActionEdit::Aim {
                    aim: Aim::of(turns(yaw), turns(pitch)),
                },
                Edit::Zoom(times) => ActionEdit::Zoom { times },
            },
            ticks: self.ticks,
        };

        (self.player, action, self.epoch)
    }
}
