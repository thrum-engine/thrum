//! Read and validate fields at a tool boundary without a connection.
use crate::{Error, Result};
use serde_json::Value;

/// JSON field or group of fields copied for the dev link.
#[doc(hidden)]
pub use crate::ids::FieldValue;

/// Build the field object of a game-data derive.
#[doc(hidden)]
pub fn fields_value<const N: usize>(fields: [(&str, FieldValue); N]) -> FieldValue {
    Value::Object(
        fields
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    )
}

/// Refuse a missing or uneditable path in a dev link field request.
pub(crate) fn field_missing(field: &[String]) -> Error {
    Error::invalid(field.join("."), "no writable field at that path")
}

/// Refuse a path into a value that has the `known` fields and not the one asked for.
#[doc(hidden)]
pub fn field_unknown(field: &[String], known: &[&str]) -> Error {
    match field.first() {
        Some(name) => crate::error::unknown_name("field", name, known.iter().copied()),
        None => Error::invalid(
            "dev field",
            format!("expected an object with some of {}", known.join(", ")),
        ),
    }
}

pub(crate) fn select_field(mut fields: Value, field: &[String]) -> Result<Value> {
    for key in field {
        if let Value::Object(object) = &fields
            && !object.contains_key(key)
        {
            let known = object.keys().map(String::as_str);
            return Err(crate::error::unknown_name("field", key, known));
        }
        let child = match &mut fields {
            Value::Object(object) => object.remove(key),
            Value::Array(values) => key
                .parse::<usize>()
                .ok()
                .and_then(|index| values.get_mut(index))
                .map(Value::take),
            _ => None,
        };
        fields = child.ok_or_else(|| field_missing(field))?;
    }
    Ok(fields)
}

pub(crate) fn array(value: &Value, length: std::ops::RangeInclusive<usize>) -> Result<&[Value]> {
    value
        .as_array()
        .filter(|values| length.contains(&values.len()))
        .map(Vec::as_slice)
        .ok_or_else(|| {
            Error::invalid(
                "dev field",
                format!("expected an array with {length:?} values"),
            )
        })
}

pub(crate) fn scalar<T: serde::de::DeserializeOwned>(field: &[String], value: &Value) -> Result<T> {
    if !field.is_empty() {
        return Err(field_missing(field));
    }
    serde_json::from_value(value.clone())
        .map_err(|error| Error::invalid("dev field", error.to_string()))
}

pub(crate) fn names_match(full: &str, name: &str) -> bool {
    full == name
        || crate::names::short(full) == name
        || crate::names::presented(full) == name
        || (name.contains('<') && short_type(full) == name)
}

/// A type's name without lifetimes or the modules its parts live in, as in `PerPlayer<Score>`.
pub(crate) fn short_type(full: &str) -> String {
    let full = full.replace("'_, ", "").replace("<'_>", "");
    let mut short = String::new();
    let mut word = String::new();
    for character in full.chars() {
        if character.is_alphanumeric() || matches!(character, '_' | ':') {
            word.push(character);
        } else {
            short.push_str(word.rsplit("::").next().unwrap_or_default());
            word.clear();
            short.push(character);
        }
    }
    short + word.rsplit("::").next().unwrap_or_default()
}

/// The shape of a sequence: `name` over a plain item, or the item's own shape beside its length.
pub(crate) fn sequence_shape(item: Value, length: &str, count: usize) -> Value {
    match item {
        Value::String(item) if length == "length" => format!("[{item}; {count}]").into(),
        Value::String(item) => format!("List<{item}, {count}>").into(),
        item => serde_json::json!({"list": item, length: count}),
    }
}

/// The shape of an enum: its variants' names when they hold nothing, or each variant's fields.
#[doc(hidden)]
pub fn variants_shape(variants: Vec<FieldValue>) -> FieldValue {
    if variants
        .iter()
        .all(|variant| variant.as_object().is_some_and(|fields| fields.len() == 1))
    {
        let names: Vec<_> = variants
            .into_iter()
            .map(|mut variant| variant["$variant"].take())
            .collect();
        serde_json::json!({ "$variant": names })
    } else {
        serde_json::json!({ "one_of": variants })
    }
}
