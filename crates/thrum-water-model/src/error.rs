/// Invalid authored water, with the declaration's name and actionable cause.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaterError {
    /// Body or resource that failed validation.
    pub name: String,
    /// Why preparation refused it.
    pub reason: &'static str,
}

impl WaterError {
    pub(crate) fn new(name: &str, reason: &'static str) -> Self {
        Self {
            name: name.into(),
            reason,
        }
    }
}
