//! The contacts the tools show for either dimension.
use crate::Entity;

/// A touching pair as the dev link reads it.
pub(crate) struct Resting {
    pair: (Entity, Option<Entity>),
    points: usize,
    impulse: f32,
}

impl Resting {
    /// The most pairs one read lists.
    const LISTED: usize = 32;

    /// Add a contact to the pair it is part of, which is the last one if it is known.
    pub(crate) fn add(
        pairs: &mut Vec<Self>,
        pair: (Entity, Option<Entity>),
        points: usize,
        impulse: f32,
    ) {
        match pairs.last_mut() {
            Some(last) if last.pair == pair => {
                last.points += points;
                last.impulse += impulse;
            }
            _ => pairs.push(Self {
                pair,
                points,
                impulse,
            }),
        }
    }

    /// An entity by the name that the tools take.
    pub(crate) fn id(entity: Entity) -> crate::ids::FieldValue {
        format!("{:032x}", entity.0).into()
    }

    pub(crate) fn read(mut pairs: Vec<Self>) -> crate::ids::FieldValue {
        pairs.sort_by(|a, b| b.impulse.total_cmp(&a.impulse));
        let hardest = pairs.iter().take(Self::LISTED).map(|resting| {
            let (a, b) = resting.pair;
            let b = b.map_or_else(|| "level".into(), Self::id);
            serde_json::json!({
                "a": Self::id(a), "b": b, "points": resting.points, "impulse": resting.impulse,
            })
        });
        serde_json::json!({"pairs": pairs.len(), "hardest": hardest.collect::<Vec<_>>()})
    }
}
