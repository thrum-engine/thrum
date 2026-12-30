//! An action has one writer. A binding can listen to several devices.

mod wire;
pub(super) use wire::Wire;

use syn::{Expr, Field, Ident, Meta, Token, punctuated::Punctuated};

pub(super) enum Source {
    Bound(Punctuated<Expr, Token![,]>),
    Sent,
}

impl Source {
    pub(super) fn read(map: &Ident, field: &Field, shared: bool) -> syn::Result<Self> {
        let name = field.ident.as_ref().expect("named action field");
        let fault = |message: &str| format!("T0231: action {map}::{name} {message}");
        let mut sources = field.attrs.iter().filter(|attribute| {
            attribute.path().is_ident("bind") || attribute.path().is_ident("sent")
        });
        let Some(first) = sources.next() else {
            let remedy = if shared {
                "has no input source. Add #[bind(..)] or #[sent]."
            } else {
                "has no input source. Add #[bind(..)] to a LocalActions field."
            };
            return Err(syn::Error::new(name.span(), fault(remedy)));
        };
        let sent = first.path().is_ident("sent");
        if let Some(extra) = sources.next() {
            let remedy = if sent != extra.path().is_ident("sent") {
                "has two writers. Use either #[bind(..)] or #[sent]."
            } else if sent {
                "repeats #[sent]. Keep one #[sent]."
            } else {
                "repeats #[bind]. List the devices in one #[bind(..)] separated by commas."
            };
            return Err(syn::Error::new_spanned(extra, fault(remedy)));
        }
        let refuse = |message: &str| syn::Error::new_spanned(first, fault(message));
        if sent {
            if !matches!(first.meta, Meta::Path(_)) {
                return Err(refuse("uses #[sent], which takes no arguments."));
            }
            if !shared {
                return Err(refuse(
                    "cannot be sent from LocalActions. Use #[bind(..)] or derive Actions.",
                ));
            }
            return Ok(Self::Sent);
        }
        let arguments = first.parse_args_with(Punctuated::parse_terminated)?;
        if arguments.is_empty() {
            return Err(refuse(
                "has an empty #[bind()]. Give at least one device source.",
            ));
        }
        Ok(Self::Bound(arguments))
    }
}

#[cfg(test)]
mod tests {
    use syn::parse_quote;

    #[test]
    fn one_source_declaration_per_action() {
        let cases = [
            ("#[bind(Key::D)] #[bind(Key::F)]", true, "one #[bind"),
            ("#[sent] #[bind(Key::F)]", true, "either #[bind"),
            ("#[bind(Key::F)] #[sent]", true, "either #[bind"),
            ("#[bind()]", true, "at least one"),
            ("#[sent] #[sent]", true, "one #[sent]"),
            ("#[sent(Key::F)]", true, "takes no arguments"),
            ("#[sent]", false, "LocalActions"),
        ];
        for (attributes, shared, repair) in cases {
            let code = format!("struct Controls {{ {attributes} fire: Button }}");
            let input = syn::parse_str(&code).unwrap();
            let error = crate::expand_actions(&input, shared)
                .unwrap_err()
                .to_string();
            for expected in ["T0231", "Controls::fire", repair] {
                assert!(
                    error.contains(expected),
                    "{attributes} needs {expected} in {error}"
                );
            }
        }
        let both = parse_quote! {
            struct Controls {
                #[bind(Key::D, Key::F)]
                fire: Button,
            }
        };
        for shared in [true, false] {
            crate::expand_actions(&both, shared).unwrap();
        }
    }
}
