//! What a shader file of a game's own declares, read from its text alone. A browser holds no
//! checker of WGSL, so it binds by the same reading that the native check proved.

use super::{Function, HookError};

/// The most fields one shader's `Inputs` may hold, a design constant like the eight sheet slots.
pub const MAX_SHADER_INPUTS: usize = 16;

/// Bytes of a block of values: sixteen fields of at most 16 bytes each.
pub const BLOCK: usize = 256;

/// One field of a shader's `Inputs`, where it lies in the block the pass binds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShaderInputField {
    /// The field's name in the shader.
    pub name: String,
    /// One for an `f32`, two to four for a `vec2<f32>` to a `vec4<f32>`.
    pub components: u8,
    /// Byte offset in the block, by WGSL's uniform layout.
    pub offset: u32,
}

impl ShaderInputField {
    /// The WGSL type of the field.
    #[must_use]
    pub const fn wgsl_type(&self) -> &'static str {
        match self.components {
            1 => "f32",
            2 => "vec2<f32>",
            3 => "vec3<f32>",
            _ => "vec4<f32>",
        }
    }
}

/// One value a game set for a field of its shader's `Inputs`, for one picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HookValue<'a> {
    /// The field's name.
    pub name: &'a str,
    /// One to four components; the value fills a field of the same width only.
    pub components: u8,
    /// The components, unused ones zero.
    pub value: [f32; 4],
}

/// Pack `values` into the block in `fields`' layout. A field with no value of its name and
/// width is zero, so a reload that renames or retypes a field starts it at zero and keeps the
/// rest.
pub fn pack_shader_inputs(
    fields: &[ShaderInputField],
    values: &[HookValue<'_>],
    block: &mut [u8; BLOCK],
) {
    block.fill(0);
    for field in fields {
        let Some(value) = values
            .iter()
            .rev()
            .find(|value| value.name == field.name && value.components == field.components)
        else {
            continue;
        };
        let at = field.offset as usize;
        for (index, component) in value.value[..usize::from(field.components)]
            .iter()
            .enumerate()
        {
            block[at + 4 * index..at + 4 * index + 4].copy_from_slice(&component.to_le_bytes());
        }
    }
}

/// What a hook's file declares of the engine's values, and does with a surface.
#[derive(Clone, Debug, Default)]
pub(crate) struct Declared {
    /// Only changes to a clock this hook reads require a write.
    pub(crate) clocks: [bool; 2],
    /// The fields of its `Inputs`, `None` when it declares none.
    pub(crate) inputs: Option<Vec<ShaderInputField>>,
    /// The file asks for [`super::NOISE`].
    pub(crate) noise: bool,
    /// The file asks for [`super::VEIL`].
    pub(crate) veil: bool,
    /// The file may say that a point of a surface is not there.
    pub(crate) cuts: bool,
    /// How far, in metres, the file may move a point of a surface, if it moves any.
    pub(crate) reach: Option<f32>,
}

impl Declared {
    /// Whether what the file draws changes by itself while time goes on.
    pub(crate) fn keeps_changing(&self) -> bool {
        self.clocks.contains(&true)
    }
}

struct Token<'a> {
    text: &'a str,
    at: usize,
}

/// Read what a hook declares, refusing a binding of its own and any `Inputs` the engine
/// cannot bind, each at its place in the file.
pub(crate) fn scan(name: &str, hook: &str, function: Function) -> Result<Declared, HookError> {
    let what = function.file();
    let code = without_comments(hook);
    let tokens = tokens(&code);
    let refuse = |at: usize, message: String| {
        let before = &hook[..at];
        HookError {
            file: name.into(),
            line: 1 + before.matches('\n').count(),
            column: 1 + before.rsplit('\n').next().unwrap_or("").chars().count(),
            message,
        }
    };
    let mut declared = Declared::default();
    let mut depth = 0_i32;
    let mut index = 0;
    while index < tokens.len() {
        let token = &tokens[index];
        match token.text {
            "{" => depth += 1,
            "}" => depth -= 1,

            "var" | "override" if depth == 0 => {
                return Err(refuse(
                    token.at,
                    format!(
                        "{what} declares no binding or global of its own: the engine binds \
                         `thrum` and the file's `Inputs`"
                    ),
                ));
            }
            "@" if depth == 0
                && tokens
                    .get(index + 1)
                    .is_some_and(|next| matches!(next.text, "group" | "binding")) =>
            {
                return Err(refuse(
                    token.at,
                    format!(
                        "{what} declares no binding of its own: the engine binds `thrum` \
                         and the file's `Inputs`"
                    ),
                ));
            }
            "struct"
                if depth == 0
                    && tokens
                        .get(index + 1)
                        .is_some_and(|next| next.text == "Inputs") =>
            {
                if declared.inputs.is_some() {
                    return Err(refuse(
                        token.at,
                        format!("{what} declares one struct named Inputs"),
                    ));
                }
                let (fields, end) = inputs(&tokens, index + 2, &refuse)?;
                declared.inputs = Some(fields);
                index = end;
                continue;
            }
            _ => {}
        }
        index += 1;
    }
    declared.clocks = clock_reads(&tokens);
    let asks = |name| tokens.iter().any(|token| token.text == name);
    declared.noise = asks("thrum_noise");
    declared.veil = function == Function::Surface && asks("thrum_veil");
    let taken: fn(&str) -> bool = match function {
        Function::Surface => super::is_taken,
        // A browser takes a file that was checked before.
        #[cfg(not(target_arch = "wasm32"))]
        Function::Picture => |name| {
            name.starts_with("thrum")
                || matches!(name, "inputs" | "made_values")
                || super::TAKEN_PICTURE.binary_search(&name).is_ok()
        },
        #[cfg(not(target_arch = "wasm32"))]
        Function::Sprite => |name| super::TAKEN_SPRITE.binary_search(&name).is_ok(),
        #[cfg(target_arch = "wasm32")]
        _ => |_| false,
    };
    if let Some(own) = names(&tokens).find(|own| taken(own.text)) {
        return Err(refuse(
            own.at,
            format!(
                "the engine has a `{}` here already: give it another name",
                own.text
            ),
        ));
    }
    if function == Function::Surface {
        declared.cuts = tokens.windows(2).any(|pair| {
            pair[1].text == "there" && pair[0].text == "."
                || pair[0].text == "Surface" && pair[1].text == "("
        });
        if let Some(moves) = defines(&tokens, MOVES) {
            declared.reach = Some(reach(&tokens, &code).ok_or_else(|| {
                refuse(
                    moves,
                    format!(
                        "say how far {MOVES} may move a point at most, in metres, for its shadow and its \
                         place on the screen: const REACH: f32 = 0.5;"
                    ),
                )
            })?);
        }
    }
    Ok(declared)
}

/// The function that moves the points of a surface.
pub(crate) const MOVES: &str = "move_surface";

/// The names of everything that a text of the engine's declares outside its functions.
#[cfg(not(target_arch = "wasm32"))]
pub fn declared_in(text: &str) -> std::collections::BTreeSet<String> {
    let code = without_comments(text);
    let tokens = tokens(&code);
    let mut depth = 0_i32;
    let mut found = std::collections::BTreeSet::new();
    for (at, token) in tokens.iter().enumerate() {
        match token.text {
            "{" | "(" => depth += 1,
            "}" | ")" => depth -= 1,
            "fn" | "struct" | "const" | "alias" | "var" | "override" if depth == 0 => {
                let mut after = tokens[at + 1..].iter().map(|token| token.text);
                let mut name = after.next();
                if name == Some("<") {
                    name = after.skip_while(|text| *text != ">").nth(1);
                }
                found.extend(name.map(str::to_owned));
            }
            _ => {}
        }
    }
    found
}

/// What the file declares outside every function, by name.
fn names<'t, 'a>(tokens: &'t [Token<'a>]) -> impl Iterator<Item = &'t Token<'a>> {
    let mut depth = 0_i32;
    tokens.windows(2).filter_map(move |pair| {
        match pair[0].text {
            "{" => depth += 1,
            "}" => depth -= 1,
            _ => {}
        }
        (depth == 0 && matches!(pair[0].text, "fn" | "struct" | "const" | "alias"))
            .then_some(&pair[1])
    })
}

/// Where the file defines a function of this name.
fn defines(tokens: &[Token<'_>], name: &str) -> Option<usize> {
    let mut pairs = tokens.windows(2);
    let found = pairs.find(|pair| pair[0].text == "fn" && pair[1].text == name)?;
    Some(found[1].at)
}

/// The number that the file gives `const REACH`.
fn reach(tokens: &[Token<'_>], code: &str) -> Option<f32> {
    let at = tokens
        .windows(2)
        .position(|pair| pair[0].text == "const" && pair[1].text == "REACH")?;
    let rest = &tokens[at..];
    let from = rest.iter().find(|token| token.text == "=")?.at + 1;
    let to = rest.iter().find(|token| token.text == ";")?.at;
    let number = code.get(from..to)?.trim().trim_end_matches('f');
    let metres: f32 = number.parse().ok()?;
    (metres.is_finite() && metres >= 0.0).then_some(metres)
}

pub(super) fn function_offset(hook: &str, function: Function) -> Option<usize> {
    let code = without_comments(hook);
    defines(&tokens(&code), function.name())
}

/// The function that a file draws with, from its own text.
pub(super) fn drawn_by(hook: &str) -> Option<Function> {
    let code = without_comments(hook);
    let tokens = tokens(&code);
    Function::ALL
        .into_iter()
        .find(|function| defines(&tokens, function.name()).is_some())
}

// A pre-existing hook may own the name at module scope (even after its use), in
// a parameter or inside a nested block. Only free references need the engine global.
// Resolve on the same tokens in the browser, where the native validator isn't linked.
fn clock_reads(tokens: &[Token<'_>]) -> [bool; 2] {
    let mut reads = [false; 2];
    let mut depth = 0_i32;
    let mut shadow = None;
    let mut previous = "";
    for (i, token) in tokens.iter().enumerate() {
        match token.text {
            "{" => depth += 1,
            "}" => {
                if shadow == Some(depth) {
                    shadow = None;
                }
                depth -= 1;
            }
            "thrum" if previous != "." => {
                if depth == 0 && matches!(previous, "fn" | "const" | "struct" | "alias") {
                    return [false; 2];
                }
                let next = tokens.get(i + 1).map(|t| t.text);
                if depth == 0 && next == Some(":") {
                    shadow = Some(1);
                } else if matches!(previous, "let" | "var" | "const") {
                    shadow.get_or_insert(depth);
                } else if depth > 0 && shadow.is_none() && next != Some(":") {
                    match (next, tokens.get(i + 2).map(|t| t.text)) {
                        (Some("."), Some("time")) => reads[0] = true,
                        (Some("."), Some("scene_time")) => reads[1] = true,
                        _ => reads = [true; 2],
                    }
                }
            }
            _ => {}
        }
        previous = token.text;
    }
    reads
}

fn inputs(
    tokens: &[Token<'_>],
    mut index: usize,
    refuse: &dyn Fn(usize, String) -> HookError,
) -> Result<(Vec<ShaderInputField>, usize), HookError> {
    let expect = |index: usize, text: &str| {
        tokens
            .get(index)
            .filter(|token| token.text == text)
            .ok_or_else(|| {
                refuse(
                    tokens.get(index).map_or(0, |token| token.at),
                    format!("expected `{text}` in struct Inputs"),
                )
            })
    };
    expect(index, "{")?;
    index += 1;
    let mut fields: Vec<ShaderInputField> = Vec::new();
    let mut end = 0_u32;
    loop {
        let Some(token) = tokens.get(index) else {
            return Err(refuse(0, "struct Inputs is not closed".into()));
        };
        if token.text == "}" {
            return Ok((fields, index + 1));
        }
        if token.text == "@" {
            return Err(refuse(
                token.at,
                "a field of Inputs takes no attribute: the engine lays the fields out".into(),
            ));
        }
        if fields.len() == MAX_SHADER_INPUTS {
            return Err(refuse(
                token.at,
                format!("Inputs has more than {MAX_SHADER_INPUTS} fields"),
            ));
        }
        let field = token;
        expect(index + 1, ":")?;
        index += 2;
        let start = index;
        let mut angle = 0_i32;
        while let Some(token) = tokens.get(index) {
            match token.text {
                "<" => angle += 1,
                ">" => angle -= 1,
                "," | "}" if angle == 0 => break,
                _ => {}
            }
            index += 1;
        }
        let kind: String = tokens[start..index.min(tokens.len())]
            .iter()
            .map(|token| token.text)
            .collect();
        let (components, align, size) = match kind.as_str() {
            "f32" => (1, 4, 4),
            "vec2<f32>" | "vec2f" => (2, 8, 8),
            "vec3<f32>" | "vec3f" => (3, 16, 12),
            "vec4<f32>" | "vec4f" => (4, 16, 16),
            _ => {
                return Err(refuse(
                    field.at,
                    format!(
                        "field `{}` of Inputs is a `{kind}`: a field is an f32, a vec2<f32>, a \
                         vec3<f32> or a vec4<f32>",
                        field.text
                    ),
                ));
            }
        };
        if !field
            .text
            .chars()
            .next()
            .is_some_and(|c| c.is_alphabetic() || c == '_')
        {
            return Err(refuse(
                field.at,
                "expected a field name in struct Inputs".into(),
            ));
        }
        let offset = end.div_ceil(align) * align;
        end = offset + size;
        fields.push(ShaderInputField {
            name: field.text.to_owned(),
            components,
            offset,
        });
        if tokens.get(index).is_some_and(|token| token.text == ",") {
            index += 1;
        }
    }
}

/// The text with each comment replaced by spaces, so every offset stays where it was.
fn without_comments(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = bytes.to_vec();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index..].starts_with(b"//") {
            while index < bytes.len() && bytes[index] != b'\n' {
                out[index] = b' ';
                index += 1;
            }
        } else if bytes[index..].starts_with(b"/*") {
            let mut depth = 0;
            while index < bytes.len() {
                if bytes[index..].starts_with(b"/*") {
                    depth += 1;
                    out[index] = b' ';
                    out[index + 1] = b' ';
                    index += 2;
                } else if bytes[index..].starts_with(b"*/") {
                    depth -= 1;
                    out[index] = b' ';
                    out[index + 1] = b' ';
                    index += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    if bytes[index] != b'\n' {
                        out[index] = b' ';
                    }
                    index += 1;
                }
            }
        } else {
            index += 1;
        }
    }
    // Only ASCII bytes were replaced, by ASCII spaces, inside or after a comment's
    // ASCII delimiters, except bytes of multi-byte characters inside a comment.
    String::from_utf8(out).unwrap_or_else(|error| {
        String::from_utf8_lossy(error.as_bytes())
            .chars()
            .map(|c| if c == '\u{FFFD}' { ' ' } else { c })
            .collect()
    })
}

fn tokens(code: &str) -> Vec<Token<'_>> {
    let mut tokens = Vec::new();
    let mut chars = code.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        if c.is_whitespace() {
            continue;
        }
        if c.is_alphanumeric() || c == '_' {
            let mut end = at + c.len_utf8();
            while let Some(&(next, c)) = chars.peek() {
                if c.is_alphanumeric() || c == '_' {
                    end = next + c.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
            tokens.push(Token {
                text: &code[at..end],
                at,
            });
        } else {
            tokens.push(Token {
                text: &code[at..at + c.len_utf8()],
                at,
            });
        }
    }
    tokens
}
