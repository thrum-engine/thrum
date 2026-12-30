//! A single replay tick. Direct writes are visible on return. A structural
//! barrier, when present, supersedes that observation before the next slot.
mod capture;
use crate::{data::value::ValueRef, definition::column::Column, rule::access::Matches};
use serde_json::Value;
use std::{
    any::TypeId,
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

#[derive(Default)]
pub(crate) struct RuleTrace {
    pub(crate) rows: Vec<Value>,
    current: Option<Observation>,
    pub(crate) actions: Value,
    pub(crate) previous: Value,
}

struct Observation {
    columns: Vec<Column>,
    structural: bool,
    resources: Vec<TypeId>,
    before: Fields,
    emitted: Vec<(TypeId, &'static str, usize)>,
    commands: Vec<(usize, &'static str, usize, Value)>,
    answers: Vec<crate::input::offer::Reply>,
    maps: Vec<Cow<'static, str>>,
    seats: Vec<usize>,
    reads: BTreeSet<(Cow<'static, str>, usize)>,
    level: Option<Value>,
    level3d: Option<Value>,
    transition: Value,
    offers: std::sync::Arc<crate::input::offer::OfferBook>,
    roster: crate::player::Roster,
    controls: crate::input::frame::Maps,
    saves: usize,
    inputs: Inputs,
}

#[derive(Default)]
struct Fields {
    data: BTreeMap<String, ValueRef>,
    entities: BTreeMap<String, Value>,
}

#[derive(Default)]
struct Inputs {
    queries: Vec<(String, Matches)>,
    events: Vec<(String, String, usize)>,
    /// What a control rule takes of its character, such as `&mut Transform2d`.
    character: Option<Vec<String>>,
    /// Each seat's character before the rule ran.
    characters: Vec<(usize, crate::Entity)>,
    /// Every other parameter by name.
    others: Vec<String>,
}
