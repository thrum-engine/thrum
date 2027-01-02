//! Combine only the evidence needed for a named cue or layer. Summing by recording would
//! count another source that shared its clip, and averaging percentages would favour short plays.
use std::collections::BTreeMap;

use crate::track::Fact;

/// All takes of one cue or all bands of one layer, optionally for a single source.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Group {
    /// How many distinct voices were heard.
    pub voices: usize,
    /// When the first voice was heard, in seconds since the beginning of the run.
    pub first_second: f32,
    /// Share of the group's weighted sound that came through the whole mix.
    pub through: f32,
    /// What hid the largest part of it and its share of the hidden part.
    pub hidden_by: Option<(String, f32)>,
}

#[derive(Default)]
struct Total {
    group: Group,
    heard: f64,
    weight: f64,
    hiders: BTreeMap<String, f32>,
}

#[derive(Default)]
pub(super) struct Groups(BTreeMap<String, Total>);

impl Groups {
    pub(super) fn add(
        &mut self,
        fact: &Fact,
        from: f32,
        looks: &[(usize, f32, f32)],
        hiders: &BTreeMap<String, f32>,
    ) {
        let (prefix, name, source) = if let Some(cue) = &fact.cue {
            ("cue", &cue.name, &cue.source)
        } else if let Some(layer) = &fact.layer {
            ("layer", &layer.name, &layer.source)
        } else {
            return;
        };
        let (heard, weight) = looks.iter().fold((0., 0.), |(a, b), &(_, came, there)| {
            (a + f64::from(came), b + f64::from(there))
        });
        for key in [
            format!("{prefix}:{name}"),
            format!("{prefix}[{source}]:{name}"),
        ] {
            let sum = self.0.entry(key).or_default();
            if sum.group.voices == 0 || from < sum.group.first_second {
                sum.group.first_second = from;
            }
            sum.group.voices += 1;
            sum.heard += heard;
            sum.weight += weight;
            for (name, value) in hiders {
                *sum.hiders.entry(name.clone()).or_default() += value;
            }
        }
    }

    pub(super) fn finish(self) -> BTreeMap<String, Group> {
        self.0
            .into_iter()
            .map(|(key, mut sum)| {
                if sum.weight > 0. {
                    #[expect(clippy::cast_possible_truncation, reason = "a share of one")]
                    let share = (sum.heard / sum.weight) as f32;
                    sum.group.through = share;
                }
                sum.group.hidden_by = hidden_by(&sum.hiders);
                (key, sum.group)
            })
            .collect()
    }
}

pub(super) fn hidden_by(hiders: &BTreeMap<String, f32>) -> Option<(String, f32)> {
    let all: f32 = hiders.values().sum();
    let (name, share) = hiders.iter().max_by(|a, b| a.1.total_cmp(b.1))?;
    (all > 0.0 && !name.is_empty()).then(|| (name.clone(), share / all))
}
