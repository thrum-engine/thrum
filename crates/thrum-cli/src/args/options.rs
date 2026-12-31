//! Options shared by built-in and contributed commands.

/// Whether a command line asks for JSON, read even from one that is refused.
pub(crate) fn wants_json(input: &[String]) -> bool {
    let mut words = input.iter();
    let mut json = false;
    while let Some(word) = words.next() {
        let format = match word.strip_prefix("--message-format=") {
            Some(format) => Some(format),
            None if word == "--message-format" => words.next().map(String::as_str),
            None => continue,
        };
        json = format == Some("json");
    }
    json
}

/// Take `--message-format` out of a finishing command's arguments, so no command reads it itself.
pub(crate) fn take_format(input: Vec<String>) -> Result<Vec<String>, String> {
    let mut rest = Vec::with_capacity(input.len());
    let mut words = input.into_iter();
    while let Some(word) = words.next() {
        let format = if word == "--message-format" {
            argument(&mut words, "--message-format")?
        } else if let Some(format) = word.strip_prefix("--message-format=") {
            format.to_owned()
        } else {
            rest.push(word);
            continue;
        };
        if !matches!(format.as_str(), "text" | "json") {
            return Err(format!("unknown message format {format}. Use text or json"));
        }
    }
    Ok(rest)
}

pub(crate) fn argument(
    input: &mut impl Iterator<Item = String>,
    option: &str,
) -> Result<String, String> {
    input
        .next()
        .filter(|value| !value.starts_with("--"))
        .ok_or_else(|| format!("{option} needs a value"))
}
