//! The process exit code and its one answer, shared by built-in commands and contributors.

use crate::{Result, refusal};
use serde_json::Value;
use std::{io::Write, process::ExitCode};

/// Print a finished command's answer: one JSON document, or its text when it has any.
pub(super) fn answer(
    stdout: &mut dyn Write,
    document: &Value,
    text: &str,
    json: bool,
) -> Result<ExitCode> {
    if json {
        let mut document = document.clone();
        if document.get("success").is_none() {
            document["success"] = true.into();
        }
        writeln!(stdout, "{document}")?;
    } else if !text.is_empty() {
        writeln!(stdout, "{}", text.trim_end_matches('\n'))?;
    }
    Ok(ExitCode::SUCCESS)
}

/// Report a refusal as text, or as the one document every refusal has, and give its exit code.
pub(crate) fn fail_to(
    error: &(dyn std::error::Error + 'static),
    json: bool,
    stdout: &mut dyn Write,
    stderr: &mut dyn Write,
) -> ExitCode {
    if json {
        let _reported = writeln!(stdout, "{}", refusal::document(error));
    } else {
        let _reported = writeln!(stderr, "thrum: {error}");
    }
    refusal::ending(error).into()
}
