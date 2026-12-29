//! A release page has one immutable publication. Its CPU products survive a device replacement.
//! Rebuild every view from the same verified bytes before publishing the replacement set.

use std::sync::{Arc, Mutex};

use thrum_asset::{ProductKind, Products, Profile, SheetProduct};

use super::cooked::{SpriteSheetPage, SpriteSheetPublication, SpriteSheetSource};
use crate::{
    capabilities::{DeviceCapabilities, DeviceGeneration},
    error::RenderError,
    products::{check_texture, wgpu_format},
};

#[derive(Debug)]
pub(super) struct ExportedSheets {
    generation: u64,
    pages: Vec<(String, Arc<SheetProduct>)>,
    current: Mutex<Option<(DeviceGeneration, Arc<SpriteSheetPublication>)>>,
}

impl SpriteSheetSource for ExportedSheets {
    fn sheet_publication(&self) -> Option<Arc<SpriteSheetPublication>> {
        self.current
            .lock()
            .ok()?
            .as_ref()
            .map(|(_, set)| Arc::clone(set))
    }
}

impl ExportedSheets {
    pub(super) fn open(
        generation: u64,
        source: Products<'_>,
        names: &[super::cooked::CookedSpriteSheet],
    ) -> Result<Self, RenderError> {
        let pages = names
            .iter()
            .map(|sheet| {
                let name = &sheet.name;
                let invalid = || RenderError::InvalidSpriteSheet(name.clone());
                let entry = source
                    .resolve(name, &[Profile::Portable])
                    .filter(|entry| entry.kind == ProductKind::SpriteSheet)
                    .ok_or_else(invalid)?;
                let product = source
                    .map(&entry.product)
                    .and_then(SheetProduct::open)
                    .map_err(|why| RenderError::InvalidSpriteSheet(format!("{name}: {why}")))?;
                Ok((name.clone(), Arc::new(product)))
            })
            .collect::<Result<_, RenderError>>()?;
        Ok(Self {
            generation,
            pages,
            current: Mutex::default(),
        })
    }

    pub(super) fn prepare(
        &self,
        capabilities: &DeviceCapabilities,
        queue: &wgpu::Queue,
    ) -> Result<(), RenderError> {
        let mut current = self
            .current
            .lock()
            .map_err(|_| RenderError::NativePreparationPoisoned)?;
        let device_generation = capabilities.generation();
        if current.as_ref().is_some_and(|(gpu, set)| {
            capabilities.key() == gpu && set.device_generation == device_generation
        }) {
            return Ok(());
        }
        let device = capabilities.site();
        for (name, product) in &self.pages {
            check_texture(device, product.texture(), false, true)
                .map_err(|why| RenderError::InvalidSpriteSheet(format!("{name}: {why}")))?;
        }
        let sheets = self
            .pages
            .iter()
            .map(|(name, product)| {
                let data = product.texture();
                let base = data.levels()[0];
                let format = data.format();
                let layers = data.array_layers().max(1);
                let texture = device.create_texture(&wgpu::TextureDescriptor {
                    label: Some("exported sheet"),
                    size: wgpu::Extent3d {
                        width: base.width,
                        height: base.height,
                        depth_or_array_layers: layers,
                    },
                    mip_level_count: u32::try_from(data.levels().len())
                        .expect("validated mip count"),
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu_format(format),
                    usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                    view_formats: &[],
                });
                let (block_width, block_height) = format.block_dimensions();
                for (mip, level) in data.levels().iter().enumerate() {
                    queue.write_texture(
                        wgpu::TexelCopyTextureInfo {
                            texture: &texture,
                            mip_level: u32::try_from(mip).expect("validated mip"),
                            origin: wgpu::Origin3d::ZERO,
                            aspect: wgpu::TextureAspect::All,
                        },
                        data.level_data(level),
                        wgpu::TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(level.bytes_per_row(format)),
                            rows_per_image: Some(level.rows_per_image(format)),
                        },
                        wgpu::Extent3d {
                            width: level.width.next_multiple_of(block_width),
                            height: level.height.next_multiple_of(block_height),
                            depth_or_array_layers: layers,
                        },
                    );
                }
                SpriteSheetPage {
                    name: name.clone(),
                    product: Arc::clone(product),
                    view: texture.create_view(&wgpu::TextureViewDescriptor {
                        dimension: Some(wgpu::TextureViewDimension::D2Array),
                        ..Default::default()
                    }),
                }
            })
            .collect();
        let publication = SpriteSheetPublication {
            generation: self.generation,
            device_generation,
            sheets,
            paint_stamp: None,
        };
        #[cfg_attr(
            target_arch = "wasm32",
            expect(
                clippy::arc_with_non_send_sync,
                reason = "sprite and UI readers share one publication on native workers or the page thread"
            )
        )]
        let offer = Arc::new(publication);
        *current = Some((capabilities.key().clone(), offer));
        Ok(())
    }
}
