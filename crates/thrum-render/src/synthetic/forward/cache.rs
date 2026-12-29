//! A surface's light groups follow the acceleration structure, the exposure buffers of
//! this eye and its selected probe atlas. Each target and view owns its own cache.

use crate::error::RenderError;
use std::sync::Mutex;

#[derive(Clone, Copy, PartialEq)]
pub(in crate::synthetic) struct LightKey<'a> {
    pub(in crate::synthetic) tlas: Option<&'a wgpu::Tlas>,
    pub(in crate::synthetic) exposure: &'a wgpu::Buffer,
    pub(in crate::synthetic) volume: Option<&'a wgpu::Buffer>,
}

struct Entry<T> {
    tlas: Option<wgpu::Tlas>,
    exposure: wgpu::Buffer,
    volume: Option<wgpu::Buffer>,
    groups: T,
}

impl<T> Entry<T> {
    fn key(&self) -> LightKey<'_> {
        LightKey {
            tlas: self.tlas.as_ref(),
            exposure: &self.exposure,
            volume: self.volume.as_ref(),
        }
    }
}

pub(in crate::synthetic) struct LightCache<T>(Mutex<Option<Entry<T>>>);

impl<T> LightCache<T> {
    pub(in crate::synthetic) fn new() -> Self {
        Self(Mutex::new(None))
    }

    /// Retain the handles only on a miss. A failed build keeps the last usable groups.
    pub(in crate::synthetic) fn group(
        &self,
        key: LightKey<'_>,
        build: impl FnOnce() -> Result<T, RenderError>,
        select: impl FnOnce(&T) -> &wgpu::BindGroup,
    ) -> Result<wgpu::BindGroup, RenderError> {
        let mut cached = self.0.lock().map_err(|_| RenderError::GraphPassMismatch)?;
        if cached.as_ref().is_none_or(|old| old.key() != key) {
            *cached = Some(Entry {
                groups: build()?,
                tlas: key.tlas.cloned(),
                exposure: key.exposure.clone(),
                volume: key.volume.cloned(),
            });
        }
        let entry = cached.as_ref().expect("prepared light groups");
        Ok(select(&entry.groups).clone())
    }

    pub(in crate::synthetic) fn invalidate(&self) {
        if let Ok(mut cached) = self.0.lock() {
            *cached = None;
        }
    }
}
