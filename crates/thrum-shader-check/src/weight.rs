//! What a shader costs to compile, counted without a device.
//!
//! A graphics chip's compiler puts every function in the place of each call to it, so a function called from
//! four places is compiled four times, and one that calls another twice doubles what is under it. [`weigh`]
//! counts the operations of an entry point as they stand after that. A shader of 40,000 takes Metal about two
//! seconds on an M3 Max, and time grows faster than the count. Whoever starts a game for the first time waits
//! for the slowest one of its first picture.

use std::collections::BTreeMap;

use naga::{Block, Function, Handle, Module, Statement, front::wgsl};

/// The operations of an entry point with every call written out.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Weight {
    /// All of them.
    pub total: u64,
    /// Each function by the operations it brings with all its copies, the heaviest first: its name, how many
    /// copies there are, and the operations of one, without the functions it calls.
    pub functions: Vec<(String, u64, u64)>,
}

impl std::fmt::Display for Weight {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} operations", self.total)?;
        for (name, copies, own) in self.functions.iter().take(8) {
            write!(
                f,
                "\n{:>8}  {copies} x {name}, {own} each",
                copies.saturating_mul(*own)
            )?;
        }
        Ok(())
    }
}

/// One function: its own operations, and how often it calls each other one.
#[derive(Default)]
struct Counted {
    own: u64,
    calls: BTreeMap<Handle<Function>, u64>,
}

impl Counted {
    fn of(function: &Function) -> Self {
        let mut counted = Self::default();
        counted.block(&function.body);
        counted
    }

    fn block(&mut self, block: &Block) {
        for statement in block {
            match statement {
                Statement::Emit(range) => self.own += range.clone().count() as u64,
                Statement::Block(block) => self.block(block),
                Statement::If { accept, reject, .. } => {
                    self.own += 1;
                    self.block(accept);
                    self.block(reject);
                }
                Statement::Switch { cases, .. } => {
                    self.own += 1;
                    for case in cases {
                        self.block(&case.body);
                    }
                }
                Statement::Loop {
                    body, continuing, ..
                } => {
                    self.own += 1;
                    self.block(body);
                    self.block(continuing);
                }
                Statement::Call { function, .. } => *self.calls.entry(*function).or_default() += 1,
                _ => self.own += 1,
            }
        }
    }
}

/// Weigh the entry points of `source`, by name.
///
/// # Panics
/// If `source` is not valid WGSL.
#[must_use]
pub fn weigh(source: &str) -> BTreeMap<String, Weight> {
    let module =
        wgsl::parse_str(source).unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
    weigh_module(&module)
}

/// Weigh the entry points of a parsed `module`, by name.
#[must_use]
pub fn weigh_module(module: &Module) -> BTreeMap<String, Weight> {
    let functions: Vec<_> = module
        .functions
        .iter()
        .map(|(handle, function)| (handle, function, Counted::of(function)))
        .collect();
    let entries = module.entry_points.iter();
    entries
        .map(|entry| (entry.name.clone(), written_out(&functions, &entry.function)))
        .collect()
}

fn written_out(functions: &[(Handle<Function>, &Function, Counted)], entry: &Function) -> Weight {
    let entry = Counted::of(entry);
    let mut copies: BTreeMap<_, u64> = entry.calls.clone();
    let mut brings = Vec::new();
    // WGSL has a function's callees before it, so from the last one back every caller has been counted.
    for (handle, function, counted) in functions.iter().rev() {
        let Some(&count) = copies.get(handle) else {
            continue;
        };
        for (callee, calls) in &counted.calls {
            let total = copies.entry(*callee).or_default();
            *total = total.saturating_add(count.saturating_mul(*calls));
        }
        let name = function.name.clone().unwrap_or_default();
        brings.push((name, count, counted.own));
    }
    brings.sort_by_key(|(_, copies, own)| std::cmp::Reverse(copies.saturating_mul(*own)));
    Weight {
        total: brings.iter().fold(entry.own, |sum, (_, copies, own)| {
            sum.saturating_add(copies.saturating_mul(*own))
        }),
        functions: brings,
    }
}

#[cfg(test)]
mod tests {
    use super::weigh;

    #[test]
    fn a_function_counts_once_for_every_place_it_is_called_from() {
        let twice = "fn leaf(x: f32) -> f32 { return sin(x) * cos(x); }
            fn pair(x: f32) -> f32 { return leaf(x) + leaf(x + 1.0); }
            @group(0) @binding(0) var<storage, read_write> out: f32;
            @compute @workgroup_size(1) fn four() { out = pair(out) + pair(out); }
            @compute @workgroup_size(1) fn looped() { for (var i = 0; i < 4; i++) { out += leaf(out); } }
            @compute @workgroup_size(1) fn none() { out = 0.0; }";
        let weights = weigh(twice);
        let copies = |entry: &str, name: &str| {
            let functions = weights[entry].functions.iter();
            let mut found = functions.filter(|(function, ..)| function == name);
            found.next().map_or(0, |(_, copies, _)| *copies)
        };
        assert_eq!((copies("four", "pair"), copies("four", "leaf")), (2, 4));
        assert_eq!(copies("looped", "leaf"), 1);
        assert!(weights["four"].total > weights["looped"].total);
        assert_eq!(weights["none"].functions, Vec::new());
    }
}
