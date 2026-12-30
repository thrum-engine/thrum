//! A stored game value. Its portable codec checks the exact input bytes
//! against the same schema and content source used by a world image.

use super::{DataReader, DataWriter, ImageSource};
use crate::{Data, Error, Result, names::registered};
use std::{
    any::{Any, TypeId},
    sync::Arc,
};
use thrum_core::profile::{Digest, StateBytes, StateEncode, StateReader};

pub(crate) const LIMIT: usize = 64 * 1024;

pub(crate) trait Value: Any + Send + Sync {
    fn id(&self) -> TypeId;
    fn describe(&self) -> String;
    #[cfg(feature = "dev")]
    fn read_fields(&self, layers: &crate::ids::layer::LayerNames) -> crate::ids::FieldValue;
    #[cfg(feature = "dev")]
    fn shape(&self) -> crate::ids::FieldValue;
    #[cfg(feature = "dev")]
    fn read_field(
        &self,
        field: &[String],
        layers: &crate::ids::layer::LayerNames,
    ) -> Result<crate::ids::FieldValue>;
    #[cfg(feature = "dev")]
    fn edit_field(
        &mut self,
        field: &[String],
        value: &crate::ids::FieldValue,
        content: &mut crate::ids::layer::EditNames<'_>,
    ) -> Result;
    fn spatial(&self) -> bool;
    fn schema(&self) -> u128;
    /// The identity a recording gives the value, which outlives an edited comment.
    fn saved(&self) -> u128;
    /// Accept the layouts actually written by each generation of recordings.
    fn recorded_as(&self, schema: u128) -> bool;
    /// Stable declaration used by the world digest and schema order.
    fn name(&self) -> &'static str;
    /// Diagnostic spelling retained for tools and game messages.
    fn label(&self) -> &'static str;
    fn former_schema(&self) -> u128;
    fn any(&self) -> &dyn Any;
    fn any_mut(&mut self) -> &mut dyn Any;
    fn copy_box(&self) -> Box<dyn Value>;
    fn copy_arc(&self) -> ValueRef;
    fn needs_player_update(&self, players: crate::Players<'_>, new_tick: bool) -> bool;
    fn read_image_value(
        &self,
        reader: &mut StateReader<'_>,
        content: &dyn ImageSource,
        owner: Option<String>,
    ) -> std::result::Result<ValueRef, thrum_core::profile::StateDecodeError>;
    fn copy_to(&self, target: &mut dyn Value);
    fn encode_value(&self, digest: &mut Digest<'_>);
    fn visit_content_ids(&self, visit: &mut dyn FnMut(TypeId, u128));
    fn equals(&self, other: &dyn Value) -> bool;
    fn update_players(&mut self, players: crate::Players<'_>, new_tick: bool);
}

impl<T: Data> Value for T {
    fn id(&self) -> TypeId {
        TypeId::of::<T>()
    }
    fn describe(&self) -> String {
        format!("{self:?}")
    }
    #[cfg(feature = "dev")]
    fn read_fields(&self, layers: &crate::ids::layer::LayerNames) -> crate::ids::FieldValue {
        self.dev_read_in(layers)
    }
    #[cfg(feature = "dev")]
    fn shape(&self) -> crate::ids::FieldValue {
        T::dev_shape()
    }
    #[cfg(feature = "dev")]
    fn read_field(
        &self,
        field: &[String],
        layers: &crate::ids::layer::LayerNames,
    ) -> Result<crate::ids::FieldValue> {
        self.dev_field(field, layers)
    }
    #[cfg(feature = "dev")]
    fn edit_field(
        &mut self,
        field: &[String],
        value: &crate::ids::FieldValue,
        content: &mut crate::ids::layer::EditNames<'_>,
    ) -> Result {
        self.dev_edit(field, value, content)
    }
    fn spatial(&self) -> bool {
        crate::data::needs_spatial_set::<T>()
    }
    fn schema(&self) -> u128 {
        T::SCHEMA_ID
    }
    fn saved(&self) -> u128 {
        T::SAVED_ID
    }
    fn recorded_as(&self, schema: u128) -> bool {
        [
            T::SAVED_ID,
            T::SAVED_WITH_CONTENT_PATHS,
            T::SCHEMA_ID,
            T::FORMER_SCHEMA_ID,
        ]
        .contains(&schema)
    }
    fn name(&self) -> &'static str {
        T::SCHEMA
    }
    fn former_schema(&self) -> u128 {
        T::FORMER_SCHEMA_ID
    }
    fn label(&self) -> &'static str {
        registered::<T>()
    }
    fn any(&self) -> &dyn Any {
        self
    }
    fn any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn copy_arc(&self) -> ValueRef {
        Arc::new(self.clone())
    }
    fn needs_player_update(&self, players: crate::Players<'_>, new_tick: bool) -> bool {
        T::TRACKS_PLAYERS && !self.__players_current(players, new_tick)
    }
    fn copy_box(&self) -> Box<dyn Value> {
        Box::new(self.clone())
    }
    fn read_image_value(
        &self,
        reader: &mut StateReader<'_>,
        content: &dyn ImageSource,
        owner: Option<String>,
    ) -> std::result::Result<ValueRef, thrum_core::profile::StateDecodeError> {
        use thrum_core::profile::StateDecodeError;
        reader.charge_allocation(size_of::<T>())?;
        let value = T::read(&mut DataReader::checking_for(reader, content, owner))
            .map_err(|_| StateDecodeError::Invalid)?;
        Ok(Arc::new(value))
    }
    fn copy_to(&self, target: &mut dyn Value) {
        target
            .any_mut()
            .downcast_mut::<T>()
            .expect("same resource type")
            .clone_from(self);
    }
    fn equals(&self, other: &dyn Value) -> bool {
        other
            .any()
            .downcast_ref::<T>()
            .is_some_and(|other| self.same_encoding(other))
    }
    fn update_players(&mut self, players: crate::Players<'_>, new_tick: bool) {
        Data::update_players(self, players, new_tick);
    }
    fn encode_value(&self, digest: &mut Digest<'_>) {
        self.write(&mut DataWriter::new(digest));
    }
    fn visit_content_ids(&self, visit: &mut dyn FnMut(TypeId, u128)) {
        self.write(&mut DataWriter::visiting_content_ids(
            &mut Digest::default(),
            visit,
        ));
    }
}

impl StateEncode for dyn Value + '_ {
    fn encode(&self, digest: &mut Digest<'_>) {
        self.encode_value(digest);
    }
}

pub(crate) fn check_value(value: &dyn Value) -> Result {
    if value.is_finite() {
        Ok(())
    } else {
        Err(Error::refused(
            "T0308",
            value.label(),
            "the value contains a non-finite Num",
            "Supply a finite world value.",
        ))
    }
}

pub(crate) type DecodeValue = fn(&[u8], &dyn ImageSource) -> std::result::Result<ValueRef, String>;

pub(crate) type ValueRef = Arc<dyn Value>;

pub(crate) fn encode(value: &dyn Value) -> Option<Vec<u8>> {
    let mut bytes = StateBytes::new(LIMIT);
    bytes.record(|digest| value.encode_value(digest));
    bytes.into_bytes()
}

pub(crate) fn decode<T: Data>(
    bytes: &[u8],
    content: &dyn ImageSource,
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
