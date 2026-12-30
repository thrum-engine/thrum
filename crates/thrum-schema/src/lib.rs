//! Source contracts shared by the cooker and headless games.
//! Parsing takes a path for diagnostics and source text supplied by the caller.
//!
//! ```
//! use std::path::Path;
//! use thrum_schema::{effect::Names, sheet};
//!
//! let path = Path::new("marks/marks.sheet.ron");
//! let sheet = sheet::load(path, r#"Sheet(grid: (16, 16), frames: ["spark"])"#).unwrap();
//! let mut names = Names::default();
//! names.add_sheet("marks", &sheet.frames, sheet.clips.keys());
//! let source = r#"Effect(sprite: Frame("marks/spark"))"#;
//! assert!(names.load(Path::new("burst.effect.ron"), source).is_ok());
//! ```

use serde::Serialize;
use std::path::Path;

pub mod effect;
pub mod sheet;

/// A refusal at a precise site in the authored file.
#[derive(Debug, Serialize)]
pub struct Diagnostic {
    /// Stable diagnostic code.
    pub code: &'static str,
    /// Path supplied by the caller.
    pub file: String,
    /// One-based source line.
    pub line: usize,
    /// One-based character position on the line.
    pub column: usize,
    /// What failed, including the field if known.
    pub message: String,
    /// A correction when one can be identified.
    pub suggested_fix: Option<String>,
}

impl std::fmt::Display for Diagnostic {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            out,
            "{}:{}:{}: {}: {}",
            self.file, self.line, self.column, self.code, self.message
        )?;
        if let Some(fix) = &self.suggested_fix {
            write!(out, ". Use {fix:?}.")?;
        }
        Ok(())
    }
}

impl std::error::Error for Diagnostic {}

/// Locate a quoted token in an authored file.
pub fn at(
    path: &Path,
    text: &str,
    token: &str,
    message: String,
    suggested_fix: Option<String>,
) -> Diagnostic {
    let needle = format!("\"{token}\"");
    at_offset(
        path,
        text,
        text.find(&needle).unwrap_or(0),
        message,
        suggested_fix,
    )
}

fn field_offset(text: &str, field: &str) -> usize {
    let needle = format!("{field}:");
    text.find(&needle).or_else(|| text.find(field)).unwrap_or(0)
}

fn field_error(
    path: &Path,
    text: &str,
    field: &str,
    message: String,
    suggested_fix: Option<String>,
) -> Diagnostic {
    at_offset(
        path,
        text,
        field_offset(text, field),
        message,
        suggested_fix,
    )
}

fn at_offset(
    path: &Path,
    text: &str,
    offset: usize,
    message: String,
    suggested_fix: Option<String>,
) -> Diagnostic {
    let prefix = &text[..offset];
    Diagnostic {
        code: "T0611",
        file: path.display().to_string(),
        line: prefix.lines().count() + usize::from(prefix.is_empty() || prefix.ends_with('\n')),
        column: prefix
            .rsplit('\n')
            .next()
            .map_or(1, |line| line.chars().count() + 1),
        message,
        suggested_fix,
    }
}

/// Edit distance in characters for a nearest-name suggestion.
pub fn distance(from: &str, to: &str) -> usize {
    let target: Vec<_> = to.chars().collect();
    let mut row: Vec<_> = (0..=target.len()).collect();
    for (i, from) in from.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, &to) in target.iter().enumerate() {
            let old = row[j + 1];
            row[j + 1] = (diagonal + usize::from(from != to)).min(old.min(row[j]) + 1);
            diagonal = old;
        }
    }
    row[target.len()]
}

#[cfg(test)]
mod tests;
