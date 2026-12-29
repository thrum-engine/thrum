use std::sync::Arc;

use serde::{Deserialize, Serialize};
use thrum_core::profile::{StateBytes, StateReader};

use super::{Game, TestGame};
use crate::{
    Data, Result,
    data::DataReader,
    runtime::{AuthorityState, EntryCounts, Value, ValueRef},
    scene::Program,
};

const LIMIT: usize = 64 * 1024;
pub(super) enum Entry {
    Ordinary,
    #[cfg(feature = "multiplayer")]
    Match {
        headless: bool,
        startup_slot: bool,
    },
    Fresh,
    Resume(Restart),
    Reload(Box<super::reload::ReloadHandoff>),
    Replay {
        epoch: crate::ids::Epoch,
        start: Restart,
        restore_counts: bool,
        headless: bool,
    },
    ReplayImage(super::reload::ReloadImage),
}

impl Entry {
    pub(super) fn epoch(&self) -> crate::ids::Epoch {
        match self {
            Self::Replay { epoch, .. } => *epoch,
            Self::Reload(handoff) => handoff.image.shape.epoch,
            Self::ReplayImage(image) => image.shape.epoch,
            _ => crate::ids::Epoch::Canonical,
        }
    }

    #[cfg(feature = "multiplayer")]
    pub(super) const fn holds_lobby_checkpoint(&self) -> bool {
        matches!(
            self,
            Self::Match {
                startup_slot: true,
                ..
            } | Self::Replay { .. }
        )
    }

    #[cfg(feature = "multiplayer")]
    pub(super) const fn reports_lobby_checkpoint(&self) -> bool {
        matches!(
            self,
            Self::Match {
                startup_slot: true,
                headless: true,
            }
        )
    }

    pub(super) const fn starts_without_player(&self) -> bool {
        match self {
            #[cfg(feature = "multiplayer")]
            Self::Match { headless, .. } => *headless,
            Self::Replay { headless, .. } => *headless,
            _ => false,
        }
    }

    pub(super) fn select(&self, value: &mut ValueRef, program: &Program) -> Result<Option<String>> {
        if let Self::Replay { start, .. } = self {
            *value = start
                .resolve(program)
                .map_err(|why| crate::Error::invalid("recording entry", why))?;
        }
        if let Self::Resume(restart) = self {
            match restart.resolve(program) {
                Ok(resumed) => *value = resumed,
                Err(issue) => return Ok(Some(restart.warning(&issue, value.label()))),
            }
        }
        if let Self::Reload(handoff) = self
            && let Some(restart) = &handoff.restart
        {
            match restart.resolve(program) {
                Ok(resumed) => *value = resumed,
                Err(issue) => return Ok(Some(restart.warning(&issue, value.label()))),
            }
        }
        Ok(None)
    }

    pub(super) fn restore_counts(&self, state: &mut AuthorityState) {
        if self.starts_without_player() {
            state.players.roster = crate::player::Roster::empty();
        }
        match self {
            Self::Fresh => state.entry_counts = Some(EntryCounts::default()),
            Self::Resume(restart)
            | Self::Replay {
                start: restart,
                restore_counts: true,
                ..
            } => restart.counts.restore(state),
            _ => (),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Restart {
    scene: String,
    schema: String,
    bytes: Vec<u8>,
    pub(super) counts: EntryCounts,
    /// The counts at which the running scene was entered, where `counts` are those it has reached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    entered: Option<EntryCounts>,
}

impl Restart {
    pub(super) fn read(record: &str) -> Option<Self> {
        (record.len() <= LIMIT * 5)
            .then(|| serde_json::from_str(record).ok())
            .flatten()
    }

    pub(super) fn record_struct(game: &TestGame) -> Option<Self> {
        let state = game.session.world().state();
        let restart = Self::at_start(state, EntryCounts::at_entry(state))?;
        Some(Self {
            entered: state.entry_counts,
            ..restart
        })
    }

    /// The same entry with the identities that the scene gave out when it was entered, for a game
    /// of its own. In the running game they are taken.
    #[cfg(feature = "dev")]
    pub(super) fn with_first_counts(mut self) -> Self {
        self.counts = self.entered.unwrap_or(self.counts);
        self
    }

    pub(super) fn record(game: &TestGame) -> Option<String> {
        let state = game.session.world().state();
        let data = Self::at_start(state, state.entry_counts?)?;
        serde_json::to_string(&data).ok()
    }

    pub(super) fn at_start(state: &AuthorityState, counts: EntryCounts) -> Option<Self> {
        let value = state.stage.scene_value.as_ref()?;
        let bytes = encode(value.0.as_ref())?;
        Some(Self {
            scene: crate::names::presented(value.0.label()).into_owned(),
            schema: format!("{:032x}", value.0.saved()),
            bytes,
            counts,
            entered: None,
        })
    }

    pub(super) fn resolve(&self, program: &Program) -> std::result::Result<ValueRef, String> {
        let (_, names) = program
            .names()
            .0
            .iter()
            .enumerate()
            .find(|(index, _)| crate::names::presented(program.scene_label(*index)) == self.scene)
            .ok_or("its name is gone")?;
        let known =
            [names.saved, names.schema, names.former_schema].map(|schema| format!("{schema:032x}"));
        if !known.contains(&self.schema) {
            return Err("its fields changed".into());
        }
        (names.portable)(&self.bytes, &program.content)
    }

    pub(super) fn warning(&self, issue: &str, fallback: &str) -> String {
        format!(
            "T0311: could not return to {}: {issue}; started in {} instead",
            self.scene,
            short_name(fallback)
        )
    }
}

fn short_name(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

pub(crate) fn encode(value: &dyn Value) -> Option<Vec<u8>> {
    let mut bytes = StateBytes::new(LIMIT);
    bytes.record(|digest| value.encode_value(digest));
    bytes.into_bytes()
}

pub(crate) fn decode<T: Data>(
    bytes: &[u8],
    content: &crate::content::Catalog,
) -> std::result::Result<ValueRef, String> {
    let mut encoded = StateReader::new(bytes, LIMIT).map_err(|error| error.to_string())?;
    let mut reader = DataReader::checking(&mut encoded, content);
    let value = T::read(&mut reader).map_err(|_| {
        reader
            .issue()
            .unwrap_or("its portable value could not be read")
            .to_owned()
    })?;
    if encode(&value).as_deref() != Some(bytes) {
        return Err("its portable value could not be read whole".into());
    }
    Ok(Arc::new(value))
}

impl Game {
    pub(super) fn start_for_tool(
        self,
        scene: Option<&str>,
        restart: Option<Restart>,
    ) -> Result<TestGame> {
        let first = (self.first)();
        let value = if restart.is_none() {
            if let Some(scene) = scene {
                self.authored_value(scene)?
            } else {
                first
            }
        } else {
            first
        };
        self.start_with_entry(
            value,
            0,
            super::DEFAULT_HISTORY,
            &restart.map_or(Entry::Fresh, Entry::Resume),
        )
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn opening_another_catalog_does_not_change_a_frozen_decoder() {
        let own = crate::content::Catalog::default();
        let data = encode(&crate::SoundAsset::new("other-library/ping")).unwrap();
        let display = || {
            let sound = decode::<crate::SoundAsset>(&data, &own).unwrap();
            format!(
                "{:?}",
                sound.any().downcast_ref::<crate::SoundAsset>().unwrap()
            )
        };
        let before = display();
        let _other =
            crate::game::assets::Assets::read(r#"[{"sound":"other-library/ping"}]"#, None).unwrap();
        assert_eq!(display(), before);
    }

    use super::*;
    use crate::prelude::{
        Offer, OfferId, Offers, PlayerStatus, Players, PlayersMut, Res, ResMut, Scenes,
    };
    use crate::{Scene, SceneType};

    #[derive(crate::Scene, Default)]
    struct First;

    mod bonus {
        #[derive(crate::Scene)]
        pub(super) struct First(pub(super) super::Gift);
    }

    #[derive(crate::Data)]
    enum Gift {
        First,
        Kept,
    }

    #[derive(crate::Scene)]
    struct Award(Gift);

    fn description() -> Game {
        Game::new("Restart check")
            .scene(|_: &mut Scene<First>| {})
            .scene(|_: &mut Scene<bonus::First>| {})
            .scene(|_: &mut Scene<Award>| {})
    }

    #[test]
    fn another_scene_with_the_same_short_name_is_not_the_entry() {
        let previous = entered(bonus::First(Gift::Kept));
        let record = Restart::record(&previous).expect("an entered scene");
        let next = description()
            .start_for_tool(None, Restart::read(&record))
            .expect("restart");
        assert_eq!(next.scene::<bonus::First>().unwrap().0, Gift::Kept);
        assert!(next.session.services().restart_warning.is_none());
    }

    fn entered<S: SceneType>(value: S) -> TestGame {
        description()
            .start_with_entry(
                Arc::new(value),
                0,
                super::super::DEFAULT_HISTORY,
                &Entry::Fresh,
            )
            .expect("tool-managed scene")
    }

    #[test]
    fn portable_scene_value_is_not_authored_ron() {
        let previous = entered(Award(Gift::Kept));
        let record = Restart::record(&previous).expect("an entered scene");
        assert!(description().authored_value("Award(Kept)").is_err());
        let next = description()
            .start_for_tool(None, Restart::read(&record))
            .expect("restart");
        assert_eq!(
            next.scene::<Award>().expect("returned to Award").0,
            Gift::Kept
        );
        assert!(next.session.services().restart_warning.is_none());
    }

    #[test]
    fn schema_failure_precedes_even_an_unreadable_value() {
        let previous = entered(Award(Gift::Kept));
        let record = Restart::record(&previous).expect("an entered scene");
        let mut restart = Restart::read(&record).expect("a restart record");
        restart.schema = "not this schema".to_owned();
        restart.bytes.clear();
        let next = description()
            .start_for_tool(None, Some(restart))
            .expect("fallback starts");
        assert!(next.in_scene::<First>());
        let line = next
            .session
            .services()
            .restart_warning
            .as_deref()
            .expect("fallback is reported");
        assert!(
            line.contains("Award: its fields changed") && line.contains("First instead"),
            "{line}"
        );
    }

    #[test]
    fn a_carried_offer_id_stays_dead_through_tool_restore() -> Result {
        #[derive(crate::Scene)]
        struct Results(OfferId);

        #[derive(crate::Resource, Default)]
        struct Score(OfferId, u32);

        fn carry(mut offers: Offers<'_, u32>, mut scenes: Scenes<'_>) {
            scenes.go_to(Results(offers.open(Offer::to_each_player().choices([41]))));
        }

        fn deal(
            mut offers: Offers<'_, u32>,
            mut players: PlayersMut<'_>,
            mut score: ResMut<'_, Score>,
        ) {
            players.add_bot();
            score.0 = offers.open(Offer::to_each_player().choices([41]));
        }

        fn game() -> Game {
            Game::new("Offer IDs across tool restore")
                .scene(|scene: &mut Scene<First>| {
                    scene.on_enter(carry);
                })
                .scene(|scene: &mut Scene<Results>| {
                    scene.resource(Score::default());
                    scene.on_enter(deal);
                })
        }

        let mut previous = game().start_for_tool(None, None)?;
        previous.step()?;
        let carried = previous.scene::<Results>()?.0;
        let entry = previous.session.world().state().stage.scene_entry;
        let record = Restart::record(&previous).expect("an entered Results scene");
        let mut restored = game().start_for_tool(None, Restart::read(&record))?;
        assert_eq!(restored.scene::<Results>()?.0, carried);
        restored.step()?;

        let (stale, awards) = restored.run(
            |mut offers: Offers<'_, u32>, players: Players<'_>, value: Res<'_, Results>| {
                let bot = players
                    .iter()
                    .find(|&p| players.status(p) == PlayerStatus::Bot)
                    .unwrap();
                let accepted = offers.answer_for(bot, value.0, 41);
                (accepted, offers.accept().count())
            },
        )?;
        assert_eq!((stale, awards), (false, 0));
        assert_eq!(
            restored.session.world().authority().state.stage.scene_entry,
            entry
        );
        assert_ne!(restored.resource::<Score>()?.0, carried);

        let accepted = restored.run(
            |mut offers: Offers<'_, u32>, players: Players<'_>, mut score: ResMut<'_, Score>| {
                let bot = players
                    .iter()
                    .find(|&p| players.status(p) == PlayerStatus::Bot)
                    .unwrap();
                let accepted = offers.answer_for(bot, score.0, 41);
                score.1 += offers.accept().map(|answer| answer.choice).sum::<u32>();
                assert_eq!(offers.accept().count(), 0);
                accepted
            },
        )?;
        assert!(accepted);
        assert_eq!(restored.resource::<Score>()?.1, 41);
        Ok(())
    }

    #[test]
    fn a_saved_prefab_uses_its_frozen_catalog_on_a_fresh_thread() {
        use crate::{__derive::Declaration, Prefab};
        static COIN: Declaration = Declaration::new(
            "coin",
            module_path!(),
            "COIN",
            Prefab::<()>::__requirement(),
        );
        let (catalog, bytes) = crate::__library_load_scope(|| {
            COIN.__register();
            let coin = Prefab::<()>::__declared(&COIN);
            let game = Game::new("Catalog")
                .prefab(coin, ())
                .scene(|_: &mut Scene| {})
                .test()
                .unwrap();
            (
                Arc::clone(&game.definition.program().content),
                encode(&coin).unwrap(),
            )
        });
        let decoded = std::thread::spawn(move || {
            let value = decode::<Prefab>(&bytes, &catalog).unwrap();
            *value.any().downcast_ref::<Prefab>().unwrap()
        })
        .join()
        .unwrap();
        assert_eq!(decoded, Prefab::__declared(&COIN));
    }
}
