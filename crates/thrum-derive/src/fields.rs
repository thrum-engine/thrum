//! Field order, construction and RON spelling shared by the SDK derives.

use proc_macro2::{Ident, TokenStream as Tokens};
use quote::{format_ident, quote};
use syn::{Fields, Member, ext::IdentExt as _};

/// The name a field is written with in RON, which has no `r#`, or none for one of a tuple.
pub(super) fn authored_name(field: &syn::Field) -> Tokens {
    field.ident.as_ref().map_or_else(
        || quote!(::core::option::Option::None),
        |name| {
            let name = name.unraw().to_string();
            quote!(::core::option::Option::Some(#name))
        },
    )
}

pub(super) fn members(fields: &Fields) -> Vec<Member> {
    fields.members().collect()
}

pub(super) fn types(fields: &Fields) -> Vec<&syn::Type> {
    fields.iter().map(|field| &field.ty).collect()
}

pub(super) fn bindings(fields: &Fields) -> Vec<Ident> {
    (0..fields.len())
        .map(|index| format_ident!("field_{index}"))
        .collect()
}

pub(super) fn construct(
    path: Tokens,
    fields: &Fields,
    members: &[Member],
    values: impl Iterator<Item = Tokens>,
) -> Tokens {
    match fields {
        Fields::Named(_) => quote!(#path { #(#members: #values),* }),
        Fields::Unnamed(_) => quote!(#path(#(#values),*)),
        Fields::Unit => path,
    }
}

/// The fields of a value as RON names them.
pub(super) fn shape(fields: &Fields) -> Tokens {
    match fields {
        Fields::Named(fields) => {
            let fields = fields.named.iter().map(|field| {
                field
                    .ident
                    .as_ref()
                    .expect("named field")
                    .unraw()
                    .to_string()
            });
            quote!(::thrum::__derive::ContentShape::Named(&[#(#fields),*]))
        }
        Fields::Unnamed(fields) => {
            let count = fields.unnamed.len();
            quote!(::thrum::__derive::ContentShape::Tuple(#count))
        }
        Fields::Unit => quote!(::thrum::__derive::ContentShape::Unit),
    }
}
