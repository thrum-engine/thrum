//! Find a setting's default in its declaration, including unspoken defaults.
use super::{
    Sources, Spot,
    style::{Form, Whole},
    value,
};
use serde_json::Value;
use syn::{Attribute, Expr, Fields, Meta, Token, spanned::Spanned as _, visit::Visit};

impl Sources {
    /// The place of a setting's default, by the key that the tools have for it.
    pub(crate) fn setting(&self, key: &str, control: &Value) -> Result<Spot, String> {
        let (group, field) = key.split_once('.').ok_or("it has no field")?;
        let mut found = Vec::new();
        for (at, file) in self.files.iter().enumerate() {
            let mut structs = Structs(Vec::new());
            structs.visit_file(&file.rust);
            let of_group = |item: &&&syn::ItemStruct| {
                item.ident.to_string().to_ascii_lowercase() == group
                    && derives(&item.attrs, "Settings")
            };
            found.extend(structs.0.iter().filter(of_group).map(|item| (at, *item)));
        }
        let [(at, item)] = found[..] else {
            return Err(match found.len() {
                0 => format!("no struct in src that derives Settings gives {group}"),
                many => format!("{many} structs in src give {group}, so it may be any of them"),
            });
        };
        let Fields::Named(fields) = &item.fields else {
            return Err(format!("{} has no named fields", item.ident));
        };
        let field = fields
            .named
            .iter()
            .find(|one| one.ident.as_ref().is_some_and(|name| name == field));
        let field = field.ok_or_else(|| format!("{} has no field {key}", item.ident))?;
        let kinds = ["slider", "toggle", "choice"];
        let attr = field
            .attrs
            .iter()
            .find(|attr| kinds.iter().any(|kind| attr.path().is_ident(kind)));
        let attr = attr.ok_or_else(|| format!("{key} is shown and not set"))?;
        let form = if attr.path().is_ident("slider") {
            Form::Number { whole: Whole::Any }
        } else if attr.path().is_ident("toggle") {
            Form::Flag
        } else {
            self.choices(&field.ty, control)?
        };
        let Some(default) = default_of(attr)? else {
            return Ok(self.unsaid(at, attr, form));
        };
        if !attr.path().is_ident("slider") {
            return Ok(self.spot(at, &default, form));
        }
        self.scalar(&value::Within::file(at), &default)
    }

    /// Where a `default = ..` goes in an attribute that has none.
    fn unsaid(&self, file: usize, attr: &Attribute, form: Form) -> Spot {
        let (place, around) = match &attr.meta {
            Meta::List(list) => {
                let open = list.delimiter.span().open().byte_range().end;
                (open, ["default = ".into(), ", ".into()])
            }
            other => (
                other.span().byte_range().end,
                ["(default = ".into(), ")".into()],
            ),
        };
        Spot {
            around,
            range: place..place,
            says: String::new(),
            ..self.at(file, attr.span(), form)
        }
    }

    /// The variants of the enum that a `#[choice]` holds, in their order, with what the page shows.
    fn choices(&self, of: &syn::Type, control: &Value) -> Result<Form, String> {
        let syn::Type::Path(path) = of else {
            return Err("its type is no enum of the game".into());
        };
        let name = &path
            .path
            .segments
            .last()
            .ok_or("its type has no name")?
            .ident;
        let mut enums = Enums(Vec::new());
        for file in &self.files {
            enums.visit_file(&file.rust);
        }
        let found = enums.0.iter().find(|one| one.ident == *name);
        let found = found.ok_or_else(|| format!("no enum in src is called {name}"))?;
        let shown = control["choices"].as_array();
        let choices = found.variants.iter().enumerate().map(|(at, variant)| {
            let label = shown.and_then(|shown| shown.get(at)?.as_str());
            [
                variant.ident.to_string(),
                label.unwrap_or_default().to_owned(),
            ]
        });
        Ok(Form::Named {
            path: quote_path(&path.path),
            choices: choices.collect(),
        })
    }
}

fn quote_path(path: &syn::Path) -> String {
    let parts: Vec<_> = path
        .segments
        .iter()
        .map(|part| part.ident.to_string())
        .collect();
    parts.join("::")
}

fn derives(attrs: &[Attribute], name: &str) -> bool {
    let list = |attr: &&Attribute| attr.path().is_ident("derive");
    attrs.iter().filter(list).any(|attr| {
        let paths = attr
            .parse_args_with(syn::punctuated::Punctuated::<syn::Path, Token![,]>::parse_terminated);
        paths.is_ok_and(|paths| {
            paths
                .iter()
                .any(|path| path.segments.last().is_some_and(|part| part.ident == name))
        })
    })
}

/// The expression after `default =` in `#[slider(4.0..=14.0, default = 8.0)]`.
fn default_of(attr: &Attribute) -> Result<Option<Expr>, String> {
    use proc_macro2::{TokenStream, TokenTree};
    let Meta::List(list) = &attr.meta else {
        return Ok(None);
    };
    let is = |token: &TokenTree, mark| matches!(token, TokenTree::Punct(punct) if punct.as_char() == mark);
    let mut tokens = list.tokens.clone().into_iter().peekable();
    while let Some(token) = tokens.next() {
        if matches!(&token, TokenTree::Ident(word) if word == "default")
            && tokens.next_if(|next| is(next, '=')).is_some()
        {
            let mut said = Vec::new();
            while let Some(token) = tokens.next_if(|next| !is(next, ',')) {
                said.push(token);
            }
            let said = syn::parse2(said.into_iter().collect::<TokenStream>());
            return said.map(Some).map_err(|why| why.to_string());
        }
    }
    Ok(None)
}

struct Structs<'a>(Vec<&'a syn::ItemStruct>);

impl<'a> Visit<'a> for Structs<'a> {
    fn visit_item_struct(&mut self, item: &'a syn::ItemStruct) {
        self.0.push(item);
    }
}

struct Enums<'a>(Vec<&'a syn::ItemEnum>);

impl<'a> Visit<'a> for Enums<'a> {
    fn visit_item_enum(&mut self, item: &'a syn::ItemEnum) {
        self.0.push(item);
    }
}
