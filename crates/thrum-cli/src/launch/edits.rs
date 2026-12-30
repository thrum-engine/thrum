//! Watch a game whose edits require restarting the program. Keep the current game
//! running while the cooker publishes sheets and recheck the inputs before relaunch.

use super::{
    build::{build, development},
    changes, ios,
};
use crate::{
    Result,
    args::{GameCommand, Mode},
    catalog,
    direct::reported::Reported,
    metadata,
    own::Session,
    rules::Cargo,
};
use std::path::{Path, PathBuf};

pub(super) struct Edits {
    changes: changes::Changes,
    pending: Option<(catalog::Assets, Option<thrum_asset::Head>)>,
}

impl Edits {
    pub(super) fn new(cargo: &Cargo<'_>, reported: &Reported) -> Result<Self> {
        let mut changes = changes::Changes::new(cargo)?;
        changes.restarted(reported)?;
        Ok(Self {
            changes,
            pending: None,
        })
    }

    pub(super) fn ready(
        &mut self,
        cargo: &Cargo<'_>,
        output: &Path,
        command: &GameCommand,
        watch: &catalog::promotion::AssetWatch,
        session: &Session,
    ) -> Result<Option<Result<(PathBuf, catalog::Assets)>>> {
        if self.changes.ready()? {
            self.pending = match self.prepare(cargo, command, watch) {
                Ok(assets) => Some((assets, None)),
                Err(error) => {
                    self.pending = None;
                    return Ok(Some(Err(error)));
                }
            };
        }
        if self.changes.settling() {
            return Ok(None);
        }
        let Some((assets, head)) = &mut self.pending else {
            return Ok(None);
        };
        match assets.sheets_published(head) {
            Ok(false) => Ok(None),
            // The old game keeps running while the cooker publishes.
            Ok(true) => Ok(self.pending.take().map(|(assets, _)| {
                reload(
                    cargo,
                    output,
                    command,
                    assets,
                    watch,
                    session,
                    &mut self.changes,
                )
            })),
            Err(error) => {
                self.pending = None;
                Ok(Some(Err(error)))
            }
        }
    }

    fn prepare(
        &mut self,
        cargo: &Cargo<'_>,
        command: &GameCommand,
        watch: &catalog::promotion::AssetWatch,
    ) -> Result<catalog::Assets> {
        // A running tool has to agree with the current game before writing
        // another catalog, just as a newly dispatched command does.
        let _admission = watch.admission();
        let metadata = metadata::matched(cargo.directory, cargo.legacy)?;
        let resolved = Cargo {
            game: metadata::package(&metadata, cargo.directory)?,
            metadata: &metadata,
            ..cargo.clone()
        };
        let assets = cargo.assets.refresh(cargo.directory, command.json);
        // Keep watching the new inputs even when the catalog was refused.
        self.changes.retarget(&resolved)?;
        assets
    }
}

fn reload(
    cargo: &Cargo<'_>,
    output: &Path,
    command: &GameCommand,
    assets: catalog::Assets,
    watch: &catalog::promotion::AssetWatch,
    session: &Session,
    changes: &mut changes::Changes,
) -> Result<(PathBuf, catalog::Assets)> {
    // Publication of newly added sheets can delay this step. Resolve again
    // so the rule check and build don't reuse the graph from before that wait.
    let metadata = {
        let _admission = watch.admission();
        metadata::matched(cargo.directory, cargo.legacy)?
    };
    let rebuilt = Cargo {
        game: metadata::package(&metadata, cargo.directory)?,
        metadata: &metadata,
        assets: &assets,
        ..cargo.clone()
    };
    // The notes were told when the game started.
    let digest = crate::rules::check_saved_identities(&rebuilt, output, None)?.digest;
    // A pin can also change during the isolated rules check. Don't build
    // or launch a game on a graph different from the one just checked.
    let current = {
        let _admission = watch.admission();
        metadata::matched_locked(cargo.directory, cargo.legacy)?
    };
    if current["resolve"] != metadata["resolve"] {
        return Err(
            "the game's Cargo resolution changed during its rules check; save again to rebuild"
                .into(),
        );
    }
    let executable = if command.mode == Mode::Ios {
        let rebuild_dir = output.join(format!("ios-rebuild-{}", std::process::id()));
        let (program, _, reported) = ios::build_app(
            &rebuilt,
            &digest,
            &rebuild_dir,
            development(&rebuilt, command),
        )?;
        changes.restarted(&reported)?;
        program
    } else {
        let built = build(
            &rebuilt,
            &digest,
            command.mode,
            development(&rebuilt, command),
            session,
        )?;
        changes.restarted(&built.reported)?;
        built.program
    };
    Ok((executable, assets))
}
