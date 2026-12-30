//! A data save has one destination. A native replay uses the accepted values
//! kept here. A page reopened by its user or by a replay reads its own edition.
use super::{Bridge, Promotion, Result, Unconfirmed, Write, catalog, changes, elapsed};
use crate::launch::web::Server;
use serde_json::{Value, json};
use std::{path::Path, time::Instant};

pub(super) enum Target<'a> {
    Web(&'a Server),
    Native {
        shaders: &'a mut Option<Value>,
        effects: &'a mut Option<Value>,
    },
}

pub(super) fn promote(
    base: &Path,
    plan: &changes::Plan,
    bridge: &Bridge,
    unconfirmed: &mut Unconfirmed,
    mut target: Target<'_>,
) -> Result<Promotion> {
    let check = Instant::now();
    let shaders = plan
        .shaders
        .then(|| catalog::shaders(&base.join("assets"), true))
        .transpose()?;
    let effects = plan
        .effects
        .then(|| catalog::effects(&base.join("assets"), true))
        .transpose()?;
    let check_ms = elapsed(check);
    let handoff = Instant::now();
    let waiting = matches!(target, Target::Web(_)) && !bridge.page_ready();
    let mut reply = Value::Null;
    if plan.content {
        let write = if plan.world {
            Write::World
        } else {
            Write::Content
        };
        let mut notify = || {
            if waiting {
                unconfirmed.sent(write);
                Ok(Value::Null)
            } else {
                unconfirmed.request(write, bridge, json!({"request":"reload_content"}))
            }
        };
        reply = if let Target::Web(server) = &target {
            server.refresh_content(base, notify)?
        } else {
            notify()?
        };
    }
    if let Some(shaders) = shaders {
        if !waiting {
            unconfirmed.request(
                Write::Shaders,
                bridge,
                json!({"request":"reload_shader","shaders":shaders}),
            )?;
        }
        match &mut target {
            Target::Web(server) => {
                server.store_shaders(&shaders)?;
                unconfirmed.sent(Write::Shaders);
            }
            Target::Native { shaders: saved, .. } => **saved = Some(serde_json::to_value(shaders)?),
        }
    }
    if let Some(effects) = effects {
        if !waiting {
            reply = unconfirmed.request(
                Write::Effects,
                bridge,
                json!({"request":"reload_effects","effects":effects}),
            )?;
        }
        match target {
            Target::Web(server) => {
                server.store_effects(&effects)?;
                unconfirmed.sent(Write::Effects);
            }
            Target::Native { effects: saved, .. } => *saved = Some(serde_json::to_value(effects)?),
        }
    }
    if waiting {
        reply = json!({"waiting_for_tab":true});
    }
    Ok(Promotion {
        reply,
        check_ms,
        handoff,
        compile_ms: 0.,
        checked_by: None,
        units: Vec::new(),
        direct: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use thrum_test_support::Scratch;

    #[test]
    fn an_effect_saved_without_a_tab_survives_reopening_and_removing_the_last_file() -> Result<()> {
        let game = Scratch::new("web-effect-edition");
        let folder = game.path();
        let assets = folder.join("assets");
        let bundle = folder.join("page");
        crate::fs::create_dir_all(&assets)?;
        crate::fs::create_dir_all(&bundle)?;
        let bridge = Bridge::default();
        let page = Server::at_rest(bundle.clone());
        let plan = changes::Plan {
            effects: true,
            ..changes::Plan::default()
        };
        let file = assets.join("dust.effect.ron");
        for count in [Some(3), Some(7), None] {
            if let Some(count) = count {
                crate::fs::write(&file, format!("Effect3d(look: Puff, count: {count})"))?;
            } else {
                crate::fs::remove_file(&file)?;
            }
            let expected = serde_json::to_value(catalog::effects(&assets, true)?)?;
            assert_eq!(expected.get("dust").is_some(), count.is_some());
            let mut receipt = Unconfirmed::default();
            let promotion = promote(folder, &plan, &bridge, &mut receipt, Target::Web(&page))?;
            assert_eq!(promotion.reply["waiting_for_tab"], true);
            let held = crate::fs::read(bundle.join("effects.json")).ok();
            let restored = held
                .as_deref()
                .map(serde_json::from_slice::<Value>)
                .transpose()?;
            assert_eq!(
                restored,
                Some(expected),
                "the next tab must receive the saved effects"
            );
            let changed = receipt.plan(changes::Plan::default());
            assert!(changed.effects && !changed.shaders && !changed.code);
        }
        Ok(())
    }
}
