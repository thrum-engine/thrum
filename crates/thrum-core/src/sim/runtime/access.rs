//! The typed contracts shared by storage, publication and transactions.
//! Their implementations and the authority to issue permits stay inside the runtime.

pub use super::{
    permit::{StructuralPermit, WritePermit},
    rule_storage::{RuleColumn, RuleRows, RuleStorage},
};
