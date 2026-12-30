//! The CLI prints text or JSON. MCP shares the same answers as JSON.

use super::{lookup::Answer, search::Hit};
use serde_json::{Value, json};

/// What `docs` answers with for a name, on the command line and over MCP.
pub(crate) fn found_document(found: &Answer) -> Value {
    let mut document = json!({"kind": found.kind, "name": found.name, "text": found.text});
    if !found.also.is_empty() {
        document["also"] = json!(found.also);
    }
    document
}

pub(crate) fn found_text(found: &Answer) -> String {
    let mut text = found.text.clone();
    if !found.also.is_empty() {
        let names: Vec<_> = found
            .also
            .iter()
            .map(|name| format!("`thrum docs {name}`"))
            .collect();
        text = format!(
            "{}\n\nAlso of this name: {}",
            text.trim_end(),
            names.join(", ")
        );
    }
    text
}

pub(crate) fn search_document(words: &str, hits: &[Hit]) -> Value {
    let rows: Vec<_> = hits
        .iter()
        .map(|hit| json!({"name": hit.name, "about": hit.about}))
        .collect();
    json!({"search": words, "results": rows})
}

pub(crate) fn search_text(words: &str, hits: &[Hit]) -> String {
    if hits.is_empty() {
        return format!("Nothing in the book matches `{words}`. `thrum docs` lists its chapters.");
    }
    let mut text = String::new();
    for hit in hits {
        for part in [&hit.name, "  ", &hit.about, "\n"] {
            text.push_str(part);
        }
    }
    text + "\nOpen one with `thrum docs <name>`."
}
