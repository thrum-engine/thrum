//! The only part of a rules module needed for checking scheduled functions.
//! Neither the loader entry point nor the embedded art belongs to the rule.
use crate::{Error, Result};
#[derive(Clone, Copy)]
pub(crate) struct RuleSource {
    caller: &'static str,
    path: &'static str,
    defining_crate: Option<&'static str>,
}

impl RuleSource {
    pub(crate) const fn new(
        caller: &'static str,
        path: &'static str,
        defining_crate: Option<&'static str>,
    ) -> Self {
        Self {
            caller,
            path,
            defining_crate,
        }
    }
    pub(crate) fn check(self, name: &str, named: bool, route: &str) -> Result {
        let path: String = self.path.chars().filter(|c| !c.is_whitespace()).collect();
        let root = self.caller.split("::").next().unwrap_or(self.caller);
        let module = if let Some(defining_crate) = self.defining_crate {
            defining_crate.to_owned()
        } else if let Some(path) = path.strip_prefix("crate::") {
            format!("{root}::{path}")
        } else {
            path.trim_start_matches("::").to_owned()
        };
        let module = crate::names::as_reached(module);
        let name = crate::names::presented(name);
        let object = format!("{route} {name}, declared rules module {path}");
        if !named {
            return Err(Error::refused(
                "T0207",
                object,
                "a function pointer or closure has no named rules-module identity",
                "Register the function by name.",
            ));
        }
        // The steps are rules of the SDK's own, admitted by name.
        if crate::definition::steps::is_own(&name) {
            return Ok(());
        }
        if name
            .strip_prefix(&module)
            .is_none_or(|suffix| !suffix.starts_with("::"))
        {
            return Err(Error::refused(
                "T0208",
                object,
                "the function is defined outside the declared rules module",
                "Define the function in the declared rules module and register it by name.",
            ));
        }
        Ok(())
    }
}
