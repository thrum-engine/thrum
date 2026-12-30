//! Materialise admitted tiles, rebuild link attachments and validate restored routes against them.

use std::sync::Arc;

use super::{BuildJob, NavMesh, ReadyCounts, Resident, TileStore, loaded::Loaded};
use crate::{NavLevel, NavTile, TileBuilder, TileStatus, input::price};

impl NavMesh {
    /// Ready the bytes of every tile the nav state calls admitted or usable
    /// that the cache lacks: from the cache by identity, then the store, then
    /// by building. `run` executes the builds, side by side if it likes; they
    /// are joined in grid order. Call it before the tick's first query.
    /// After restore, a path whose gate entries contradict the ready tiles
    /// is discarded and its route waits for a new search.
    pub fn ready<R>(&mut self, level: NavLevel<'_>, store: &dyn TileStore, run: R) -> ReadyCounts
    where
        R: FnOnce(&mut [BuildJob], &(dyn Fn(&mut BuildJob) + Sync)),
    {
        let mut counts = ReadyCounts::default();
        let mut jobs = Vec::new();
        let wanted: Vec<([i32; 2], u32)> = self
            .state
            .slots
            .iter()
            .filter(|(coord, slot)| {
                slot.status != TileStatus::Queued
                    && self
                        .resident
                        .get(*coord)
                        .is_none_or(|r| r.generation != slot.generation)
            })
            .map(|(coord, slot)| (*coord, slot.generation))
            .collect();
        for (coord, generation) in wanted {
            let identity = price(level, &self.agent, coord, &mut self.scratch).identity;
            if let Some(loaded) = self.cache.get(&identity) {
                let loaded = Arc::clone(loaded);
                self.install(coord, Resident { generation, loaded });
                counts.cached += 1;
                continue;
            }
            if let Some(bytes) = store.fetch(identity) {
                if let Ok(tile) = NavTile::from_stored(&self.agent, coord, identity, &bytes) {
                    self.place(coord, identity, tile);
                    counts.stored += 1;
                    continue;
                }
                counts.refused += 1;
            }
            jobs.push(BuildJob {
                coord,
                identity,
                tile: None,
            });
        }
        let agent = self.agent;
        run(&mut jobs, &|job: &mut BuildJob| {
            job.tile = Some(TileBuilder::default().build(level, &agent, job.coord));
        });
        for job in jobs {
            let tile = job
                .tile
                .unwrap_or_else(|| TileBuilder::default().build(level, &agent, job.coord));
            self.place(job.coord, job.identity, tile);
            counts.built += 1;
        }
        if !self.state.links.is_empty() {
            self.refresh_links();
        }
        if std::mem::take(&mut self.restored_routes) {
            crate::route::pass::check_restored_routes(self);
        }
        let referenced: std::collections::BTreeSet<*const Loaded> = self
            .resident
            .values()
            .map(|r| Arc::as_ptr(&r.loaded))
            .collect();
        if self.cache.len() > 2 * self.resident.len() + 64 {
            self.cache
                .retain(|_, loaded| referenced.contains(&Arc::as_ptr(loaded)));
        }
        self.totals.cached += counts.cached;
        self.totals.stored += counts.stored;
        self.totals.built += counts.built;
        self.totals.refused += counts.refused;
        counts
    }
}
