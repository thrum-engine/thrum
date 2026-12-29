//! The bank below a scene whose sky starts over clouds.
use std::cell::Cell;

use crate::Sky;
use thrum_render::{cloud_sea::Bank, contribution::FeatureEntry};

#[cfg(test)]
mod tests;

/// A scene can clear and restore the bank without recreating the pass.
pub(super) struct CloudSea {
    bank: Option<Bank>,
    told: Cell<bool>,
    notice: Cell<bool>,
}

impl CloudSea {
    pub(super) fn of(make: Option<fn() -> Bank>) -> Self {
        Self {
            bank: make.map(|make| make()),
            told: Cell::new(false),
            notice: Cell::new(false),
        }
    }

    /// A fast reload keeps the publication attached to the existing pass.
    #[cfg(feature = "dev")]
    #[cfg(any(test, not(target_os = "ios")))]
    pub(super) fn again(&self, make: Option<fn() -> Bank>) -> Self {
        Self {
            bank: self.bank.clone().or_else(|| make.map(|make| make())),
            told: Cell::new(false),
            notice: Cell::new(false),
        }
    }

    pub(super) fn drawer(&self) -> Option<Box<dyn FeatureEntry>> {
        self.bank.as_ref().map(Bank::drawer)
    }

    #[cfg(all(feature = "dev", target_os = "macos"))]
    pub(super) fn draws(&self, required: bool) -> bool {
        self.bank.is_some() || !required
    }

    pub(super) fn show(&self, sky: &Sky, ticks: u64, rate: u32) {
        let height = sky.cloud_height().filter(|top| top.is_finite());
        if let Some(bank) = &self.bank {
            #[expect(clippy::cast_precision_loss, reason = "a game of a million years")]
            let seconds = ticks as f64 / f64::from(rate);
            bank.show(height, seconds);
        } else if height.is_some() && !self.told.replace(true) {
            self.notice.set(true);
        }
    }

    /// What the player should be told of a cloud that is not drawn.
    pub(super) fn take_notice(&self) -> Option<String> {
        self.notice.take().then(|| {
            String::from(
                "A frame function set Sky::below to Below::Clouds, and no scene of this game starts \
                 over clouds, so nothing draws them. Give one of its scenes a sky with over_clouds.",
            )
        })
    }
}
