//! Recognize an authored entry point and report errors in the file's own coordinates.
//! Keep byte offsets stable when reading past comments, even on a browser without Naga.

/// What a shader file draws, told by the function that it defines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Function {
    /// `shade_sprite`: every sprite of a 2D scene.
    Sprite,
    /// `shade_surface`: the surface of the things in a 3D scene that wear it.
    Surface,
    /// `shade_picture`: the finished picture of a 3D scene.
    Picture,
}

impl Function {
    pub(crate) const ALL: [Self; 3] = [Self::Sprite, Self::Surface, Self::Picture];

    /// The function a file defines, or `None` for one that defines none of them.
    ///
    /// ```
    /// use thrum_shader_check::Function;
    ///
    /// let file = "fn shade_surface(sample: SurfaceSample) -> Surface { return sample.surface; }";
    /// assert_eq!(Function::of(file), Some(Function::Surface));
    /// assert_eq!(Function::of("// fn shade_surface\n"), None);
    /// ```
    #[must_use]
    pub fn of(file: &str) -> Option<Self> {
        drawn_by(file)
    }

    /// The function's name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Sprite => "shade_sprite",
            Self::Surface => "shade_surface",
            Self::Picture => "shade_picture",
        }
    }

    /// How the file declares it.
    #[must_use]
    pub const fn signature(self) -> &'static str {
        match self {
            Self::Sprite => "fn shade_sprite(sample: SpriteSample) -> vec4<f32>",
            Self::Surface => "fn shade_surface(sample: SurfaceSample) -> Surface",
            Self::Picture => "fn shade_picture(sample: PictureSample) -> vec3<f32>",
        }
    }

    /// What a message calls such a file.
    pub(crate) const fn file(self) -> &'static str {
        match self {
            Self::Sprite => "a sprite shader",
            Self::Surface => "a surface shader",
            Self::Picture => "a picture shader",
        }
    }
}

/// Why a shader file was refused, at its place in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookError {
    /// Path supplied when the file was checked.
    pub file: String,
    /// One-based line number.
    pub line: usize,
    /// One-based column number.
    pub column: usize,
    /// Why it was refused.
    pub message: String,
}

impl HookError {
    pub(super) fn at(name: &str, hook: &str, at: usize, message: String) -> Self {
        let before = &hook[..at];
        Self {
            file: name.into(),
            line: 1 + before.matches('\n').count(),
            column: 1 + before.rsplit('\n').next().unwrap_or("").chars().count(),
            message,
        }
    }
}

impl std::fmt::Display for HookError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}:{}:{}: {}",
            self.file, self.line, self.column, self.message
        )
    }
}

impl std::error::Error for HookError {}

/// A file in the module it is checked in: after one line of the engine's.
#[derive(Clone, Copy)]
pub struct Placed<'a> {
    pub(crate) name: &'a str,
    pub(crate) hook: &'a str,
    pub(crate) function: Function,
    /// Bytes of the engine's line before it.
    pub(crate) prefix: usize,
}

impl Placed<'_> {
    /// A refusal at the function itself, for what no line of the file is to blame for.
    pub(crate) fn at_function(&self, message: impl Into<String>) -> HookError {
        let hook = self.hook;
        let at = function_offset(hook, self.function).unwrap_or(0);
        HookError::at(self.name, hook, at, message.into())
    }

    /// The error of a browser's compiler, if it lies in the file.
    #[must_use]
    pub fn compiler_error(
        &self,
        line: u32,
        column: u32,
        offset: u32,
        message: String,
    ) -> Option<HookError> {
        (line > 1
            && offset as usize >= self.prefix
            && offset as usize <= self.prefix + self.hook.len())
        .then(|| HookError {
            file: self.name.into(),
            line: (line - 1) as usize,
            column: column as usize,
            message,
        })
    }
}

pub(super) struct Token<'a> {
    pub(super) text: &'a str,
    pub(super) at: usize,
}

/// Where the file defines a function of this name.
pub(super) fn defines(tokens: &[Token<'_>], name: &str) -> Option<usize> {
    let mut pairs = tokens.windows(2);
    let found = pairs.find(|pair| pair[0].text == "fn" && pair[1].text == name)?;
    Some(found[1].at)
}

fn function_offset(hook: &str, function: Function) -> Option<usize> {
    let code = without_comments(hook);
    defines(&tokens(&code), function.name())
}

/// The function that a file draws with, from its own text.
fn drawn_by(hook: &str) -> Option<Function> {
    let code = without_comments(hook);
    let tokens = tokens(&code);
    Function::ALL
        .into_iter()
        .find(|function| defines(&tokens, function.name()).is_some())
}

/// The text with each comment replaced by spaces, so every offset stays where it was.
pub(super) fn without_comments(text: &str) -> String {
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

pub(super) fn tokens(code: &str) -> Vec<Token<'_>> {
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
