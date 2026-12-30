use proc_macro2::TokenStream as Tokens;
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Fields, Member, Path, ext::IdentExt as _, spanned::Spanned};

pub(super) fn expand(input: &DeriveInput) -> syn::Result<Tokens> {
    let name = &input.ident;
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new(
            input.generics.span(),
            "T0601: use a concrete content type",
        ));
    }
    let mut validator = None::<Path>;
    for attribute in &input.attrs {
        if attribute.path().is_ident("content") {
            attribute.parse_nested_meta(|meta| {
                if meta.path.is_ident("validate") && validator.is_none() {
                    validator = Some(meta.value()?.parse()?);
                    Ok(())
                } else {
                    Err(meta.error("expected one content validator"))
                }
            })?;
        }
    }
    let mut types = Vec::new();
    let mut bind = Vec::new();
    let mut references = Vec::new();
    let sample = match &input.data {
        Data::Struct(data) => sample(name, &data.fields),
        Data::Enum(data) => data.variants.first().map_or_else(
            || quote!(None),
            |variant| sample(&variant.ident, &variant.fields),
        ),
        Data::Union(_) => quote!(None),
    };
    let decode = match &input.data {
        Data::Struct(data) => {
            types.extend(super::types(&data.fields));
            let shape = shape(&data.fields);
            let members = super::members(&data.fields);
            for member in &members {
                let field = quote!(#member).to_string();
                // A user field may also have an inherent method called check.
                bind.push(quote!(check.field(#field, |check| {
                    ::thrum::__derive::ContentField::check(&mut self.#member, check)
                })?;));
                references.push(quote!(check.field(#field, |check| {
                    ::thrum::__derive::ContentField::references(&self.#member, check)
                })?;));
            }
            let convert = super::construct(
                quote!(Self),
                &data.fields,
                &members,
                members.iter().map(field),
            );
            quote! {
                let shape = #shape;
                let fields = input.fields(stringify!(#name), shape)?;
                fields.check(shape)?;
                Ok(#convert)
            }
        }
        Data::Enum(data) => {
            let mut variants = Vec::new();
            let mut convert = Vec::new();
            let mut bind_arms = Vec::new();
            let mut reference_arms = Vec::new();
            for (index, variant) in data.variants.iter().enumerate() {
                let variant_name = &variant.ident;
                types.extend(super::types(&variant.fields));
                let shape = shape(&variant.fields);
                let label = variant_name.to_string();
                variants.push(quote!((#label, #shape)));
                let members = super::members(&variant.fields);
                let names = super::bindings(&variant.fields);
                let pattern = |path| {
                    super::construct(
                        path,
                        &variant.fields,
                        &members,
                        names.iter().map(|name| quote!(#name)),
                    )
                };
                let value = super::construct(
                    quote!(Self::#variant_name),
                    &variant.fields,
                    &members,
                    members.iter().map(field),
                );
                convert.push(quote!(#index => { fields.check(#shape)?; #value }));
                let variant_label = variant_name.to_string();
                let visit = |method: &str| {
                    let method = format_ident!("{method}");
                    let pattern = pattern(quote!(Self::#variant_name));
                    let visits = members.iter().zip(&names).map(|(member, name)| {
                        let field = quote!(#member).to_string();
                        quote!(check.field(#field, |check| {
                            ::thrum::__derive::ContentField::#method(#name, check)
                        })?;)
                    });
                    quote!(#pattern => check.field(#variant_label, |check| {
                        #(#visits)*
                        let _ = check;
                        Ok(())
                    })?)
                };
                bind_arms.push(visit("check"));
                reference_arms.push(visit("references"));
            }
            bind.push(quote!(match self { #(#bind_arms,)* };));
            references.push(quote!(match self { #(#reference_arms,)* };));
            quote! {
                let (variant, fields) = input.variant(stringify!(#name), &[#(#variants,)*])?;
                Ok(match variant { #(#convert,)* _ => unreachable!("known content variant") })
            }
        }
        Data::Union(data) => {
            return Err(syn::Error::new(
                data.union_token.span(),
                "T0601: use a struct or enum for content",
            ));
        }
    };
    let validate = validator.map(|validator| {
        quote! {
            fn validate(&self, catalog: &::thrum::__derive::ContentCatalog) -> ::thrum::Result {
                ::thrum::__derive::ValidateContent::validate(#validator, self, catalog)
            }
        }
    });
    // A record can refer back to itself through an ID or a collection.
    let declarations = ["declares_water", "declares_spatial"].map(|method| {
        let method = format_ident!("{method}");
        let fields = &types;
        quote! {
            fn #method(path: &mut ::std::vec::Vec<::core::any::TypeId>) -> bool {
                let id = ::core::any::TypeId::of::<Self>();
                if path.contains(&id) {
                    return false;
                }
                path.push(id);
                let found = false #(|| <#fields as ::thrum::__derive::ContentField>::#method(path))*;
                path.pop();
                found
            }
        }
    });
    Ok(quote! {
        impl ::thrum::__derive::ContentField for #name {
            #(#declarations)*

            fn decode(input: ::thrum::__derive::ContentInput<'_>) -> ::thrum::Result<Self> {
                #decode
            }

            fn sample() -> ::core::option::Option<::std::string::String> {
                #sample
            }

            fn check(&mut self, check: &mut ::thrum::__derive::FieldCheck<'_>) -> ::thrum::Result {
                #(#bind)*
                let _ = check;
                Ok(())
            }

            fn references(&self, check: &mut ::thrum::__derive::FieldCheck<'_>) -> ::thrum::Result {
                check.record(self)?;
                #(#references)*
                Ok(())
            }
        }

        impl ::thrum::ContentType for #name {
            const SCHEMA: u128 = ::thrum::__derive::schema_id(concat!(module_path!(), "::", stringify!(#name)), &[]);
            const SAVED_KIND: u128 = ::thrum::__derive::schema_id(stringify!(#name), &[]);
            #validate
        }
    })
}

/// How a value with these fields is written.
fn sample(name: &syn::Ident, fields: &Fields) -> Tokens {
    let label = name.to_string();
    let fields = fields.iter().map(|field| {
        let ty = &field.ty;
        let name = super::authored_name(field);
        quote!((#name, <#ty as ::thrum::__derive::ContentField>::sample()))
    });
    quote!(::thrum::__derive::written(#label, &[#(#fields),*]))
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

fn field(member: &Member) -> Tokens {
    match member {
        Member::Named(name) => {
            let name = name.unraw().to_string();
            quote!(fields.named(#name)?)
        }
        Member::Unnamed(index) => {
            let index = index.index as usize;
            quote!(fields.indexed(#index)?)
        }
    }
}
