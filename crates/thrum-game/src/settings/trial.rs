//! A trial must run at the requested setting. Only a person dragging the
//! control may silently accept a different value.
use super::{Error, Json, Kind, Owner, Panel, Resources, Result, SettingValue, Shared, ValueRef};
use std::collections::BTreeMap;

impl Panel {
    /// Build a private panel for the complete request. A refusal discards
    /// both this panel and all overrides already accumulated for the trial.
    pub(crate) fn for_trial(
        mut world: Resources,
        shared: &[Shared],
        asked: &BTreeMap<String, Json>,
    ) -> Result<(Vec<ValueRef>, Self)> {
        let mut panel = Self::default();
        for &setting in shared {
            panel.register(Owner::Shared(setting), |panel| {
                setting.declare(&world, &[], panel)
            })?;
        }
        let mut changed = Vec::with_capacity(asked.len());
        for (key, value) in asked {
            let (_, field) = super::split(key)?;
            let held = super::edit_value(&mut panel, key, value)?;
            if let (SettingValue::Number(held), Some(asked)) = (held, value.as_f64())
                && !panel.accepts_step(key, asked, held)
            {
                let why = format!(
                    "{asked} is outside its range or between its steps. The nearest is {held}"
                );
                return Err(Error::invalid(key, why));
            }
            let Some(Owner::Shared(setting)) = panel.owner(key) else {
                return Err(Error::invalid(key, "not a shared setting"));
            };
            let next = (setting.edit)(&world, &[], field, held)?;
            world.install(next.as_ref(), false);
            changed.push(next);
        }
        Ok((changed, panel))
    }

    fn accepts_step(&self, key: &str, asked: f64, held: f32) -> bool {
        let id = self.controls.find(key).expect("edited control");
        let Kind::Slider {
            min,
            max,
            step,
            display,
        } = *self.controls.specs()[id.index()].kind()
        else {
            return false;
        };
        let value = display.to_engine(asked);
        if !(min..=max).contains(&value) || !held.is_finite() {
            return false;
        }
        // A decimal endpoint such as 0.7 and the exact f32 value sent
        // back by the panel must both be legal. A request past both is
        // out of range even if it would round to the same endpoint.
        let decimal = |n: f32| n.to_string().parse::<f64>().expect("finite slider number");
        if (asked > display.to_display(max) && asked > decimal(max))
            || (asked < display.to_display(min) && asked < decimal(min))
        {
            return false;
        }
        if step == 0.0 || (value - held) == 0.0 {
            return true;
        }
        // Different positions on the grid must never be treated as equal.
        if (value - held).abs() >= step * 0.5 {
            return false;
        }
        // The drag rounds at each f32 operation. In particular -1 + 13 × 0.1
        // can differ from 0.3. On this uncommon path check the declared
        // decimal step as well, at the same precision as the setting.
        let (origin, stride) = (decimal(min), decimal(step));
        let index = ((f64::from(value) - origin) / stride).round();
        display.to_engine(origin + index * stride).to_bits() == value.to_bits()
    }
}
