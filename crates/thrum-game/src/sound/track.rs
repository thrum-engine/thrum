//! Static identity of a music product and its ordered layers.
use crate::{
    Data,
    data::{DataReader, DataWriter, InvalidData, schema_id},
};
/// One cooked music track and the names of its layers, in their order.
///
/// ```
/// const NIGHT: thrum::MusicAsset = thrum::MusicAsset::new("music/night", &["calm", "boss"]);
/// assert_eq!(NIGHT.layers(), ["calm", "boss"]);
/// ```
#[derive(Clone, Copy)]
pub struct MusicAsset {
    pub(crate) id: u128,
    pub(crate) label: Option<&'static str>,
    pub(crate) layers: &'static [&'static str],
}

impl MusicAsset {
    /// No music: saying it fades the music out.
    ///
    /// ```
    /// fn quiet(mut music: thrum::Screen<thrum::Music>) { music.track = thrum::MusicAsset::SILENCE; }
    /// ```
    pub const SILENCE: Self = Self {
        id: 0,
        label: None,
        layers: &[],
    };

    /// Name a track of the asset catalog with the layer names its `Music(..)` file lists.
    ///
    /// ```
    /// const DUSK: thrum::MusicAsset = thrum::MusicAsset::new("music/dusk", &[]);
    /// ```
    pub const fn new(name: &'static str, layers: &'static [&'static str]) -> Self {
        Self {
            id: schema_id(name, &[]),
            label: Some(name),
            layers,
        }
    }

    /// The layer names in the order the catalog lists them. A track of one recording has none.
    ///
    /// ```
    /// assert!(thrum::MusicAsset::new("music/dusk", &[]).layers().is_empty());
    /// ```
    pub const fn layers(self) -> &'static [&'static str] {
        self.layers
    }

    /// The track's catalog name, or `None` for silence.
    ///
    /// ```
    /// assert_eq!(thrum::MusicAsset::new("music/dusk", &[]).name(), Some("music/dusk"));
    /// ```
    pub const fn name(self) -> Option<&'static str> {
        self.label
    }

    pub(crate) const fn is_silence(self) -> bool {
        self.id == 0
    }
}

impl std::fmt::Debug for MusicAsset {
    fn fmt(&self, output: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.label {
            Some(label) => output.write_str(label),
            None if self.is_silence() => output.write_str("silence"),
            None => write!(output, "{:032x}", self.id),
        }
    }
}

impl PartialEq for MusicAsset {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Data for MusicAsset {
    const SCHEMA: &'static str = "thrum::MusicAsset";
    const MAX_ENCODED_BYTES: usize = 16;

    fn same_encoding(&self, other: &Self) -> bool {
        self == other
    }

    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        self.id.write(writer);
    }

    #[cfg(feature = "dev")]
    fn dev_read(&self) -> crate::ids::FieldValue {
        format!("0x{:032x}", self.id).into()
    }

    #[cfg(feature = "dev")]
    fn dev_decode(
        value: &crate::ids::FieldValue,
        _: &mut crate::ids::layer::EditNames<'_>,
    ) -> crate::Result<Self> {
        let name = value
            .as_str()
            .ok_or_else(|| crate::Error::invalid(Self::SCHEMA, "expected a track name"))?;
        let id = if let Some(hex) = name.strip_prefix("0x") {
            u128::from_str_radix(hex, 16)
                .map_err(|_| crate::Error::invalid(Self::SCHEMA, "invalid track identity"))?
        } else {
            schema_id(name, &[])
        };
        Ok(Self {
            id,
            label: None,
            layers: &[],
        })
    }

    fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        Ok(Self {
            id: u128::read(reader)?,
            label: None,
            layers: &[],
        })
    }
}

/// One layer of a layered track: its place in the `Music(..)` file's list.
///
/// ```
/// const BOSS: thrum::MusicLayer = thrum::MusicLayer::new("music/night", 1);
/// assert_eq!(BOSS.index(), 1);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MusicLayer {
    pub(crate) track: u128,
    pub(crate) index: u8,
}

impl MusicLayer {
    /// Name the layer at `index` of a track's list.
    ///
    /// ```
    /// const CALM: thrum::MusicLayer = thrum::MusicLayer::new("music/night", 0);
    /// ```
    pub const fn new(track: &'static str, index: u8) -> Self {
        Self {
            track: schema_id(track, &[]),
            index,
        }
    }

    /// The layer's place in its track's list.
    ///
    /// ```
    /// assert_eq!(thrum::MusicLayer::new("music/night", 2).index(), 2);
    /// ```
    pub const fn index(self) -> u8 {
        self.index
    }
}
