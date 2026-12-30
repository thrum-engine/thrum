//! Portable values, their schema and the implementations shared by the data derives.

use proc_macro2::{Ident, TokenStream as Tokens};
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Fields, Member, ext::IdentExt as _, spanned::Spanned};

use super::fields::{self, authored_name, bindings, construct, members, types};

fn scene_authored(input: &DeriveInput) -> Option<Tokens> {
    let Data::Struct(shape) = &input.data else {
        return None;
    };
    let type_name = &input.ident;
    let members = members(&shape.fields);
    let types = types(&shape.fields);
    let form = fields::shape(&shape.fields);
    let owns: Vec<_> = (0..members.len())
        .map(|index| format_ident!("own_{index}"))
        .collect();
    let read =
        members
            .iter()
            .zip(&types)
            .zip(&owns)
            .enumerate()
            .map(|(index, ((member, ty), own))| {
                let field = quote!((&&::thrum::__derive::SceneField::<#ty>::default()));
                match member {
                    Member::Named(name) => {
                        let name = name.unraw().to_string();
                        quote!(#field.named(&fields, #name, #own)?)
                    }
                    Member::Unnamed(_) => quote!(#field.indexed(&fields, #index)?),
                }
            });
    let value = construct(quote!(Self), &shape.fields, &members, read);
    let fields = shape.fields.iter().map(|field| {
        let ty = &field.ty;
        let name = authored_name(field);
        let written = quote!(#ty).to_string().replace(' ', "");
        quote!((&&::thrum::__derive::SceneField::<#ty>::default()).describe(#name, #written))
    });
    // What the scene itself says a field is when nobody does, which a type's own default may not be.
    let own = quote!((&::thrum::__derive::SceneField::<Self>::default()).own());
    let taken =
        matches!(&shape.fields, Fields::Named(fields) if !fields.named.is_empty()).then(|| {
            let whole = construct(
                quote!(Self),
                &shape.fields,
                &members,
                owns.iter().map(|own| quote!(#own)),
            );
            quote! {
                let (#(#owns,)*) = match own {
                    ::core::option::Option::Some(#whole) => {
                        (#(::core::option::Option::Some(#owns),)*)
                    }
                    ::core::option::Option::None => {
                        (#(::core::option::Option::None::<#types>,)*)
                    }
                };
            }
        });
    Some(quote! {
        fn __fields() -> ::std::vec::Vec<::thrum::__derive::AuthoredField> {
            use ::thrum::__derive::{OwnDefault as _, ReadSceneField as _};
            let own = #own.is_some();
            ::std::vec![#(#fields.or(own)),*]
        }


        fn __authored(text: &str) -> ::thrum::Result<Self> {
            use ::thrum::__derive::{OwnDefault as _, ReadSceneField as _};
            let own: ::core::option::Option<Self> = #own;
            if own.is_some() && !text.contains('(') {
                return Ok(own.expect("a value"));
            }
            #taken
            let fields = ::thrum::__derive::ContentInput::new(text).fields(stringify!(#type_name), #form)?;
            fields.check(#form)?;
            Ok(#value)
        }
    })
}

fn expand_dev_fields(variants: &[(Tokens, &Fields)], has_variants: bool) -> Tokens {
    let read_fields = variants.iter().map(|(path, fields)| {
        let keys = members(fields);
        let values = bindings(fields);
        let pattern = construct(
            path.clone(),
            fields,
            &keys,
            values.iter().map(|value| quote!(#value)),
        );
        let variant = has_variants.then(|| {
            let path: syn::Path = syn::parse2(path.clone()).expect("generated variant path");
            let name = &path.segments.last().expect("variant name").ident;
            quote!((
                "$variant",
                ::thrum::__derive::DevValue::from(stringify!(#name))
            ),)
        });
        let keys = keys.iter();
        quote!(#pattern => ::thrum::__derive::fields_value([
            #variant
            #((stringify!(#keys), ::thrum::Data::dev_read_in(#values,layers))),*
        ]))
    });
    let pick_fields = variants.iter().map(|(path, fields)| {
        let keys = members(fields);
        let values = bindings(fields);
        let pattern = construct(path.clone(), fields, &keys, values.iter().map(|value| quote!(#value)));
        let variant = has_variants.then(|| {
            let path: syn::Path = syn::parse2(path.clone()).expect("generated variant path");
            let name = &path.segments.last().expect("variant name").ident;
            quote!("$variant" if rest.is_empty() => Ok(::thrum::__derive::DevValue::from(stringify!(#name))),)
        });
        quote!(#pattern => match key.as_str() {
            #variant
            #(stringify!(#keys) => ::thrum::Data::dev_field(#values, rest,layers),)*
            _ => Err(::thrum::__derive::field_unknown(field, &[#(stringify!(#keys)),*])),
        })
    });
    let edit_fields = variants.iter().map(|(path, fields)| {
        let keys = members(fields);
        let values = bindings(fields);
        let pattern = construct(path.clone(), fields, &keys, values.iter().map(|value| quote!(#value)));
        quote!(#pattern => match field.split_first() {
            #(Some((key, rest)) if key == stringify!(#keys) => ::thrum::Data::dev_edit(#values, rest, value, content),)*
            _ => Err(::thrum::__derive::field_unknown(field, &[#(stringify!(#keys)),*])),
        })
    });
    let decode = variants.iter().map(|(path, fields)| {
        let keys = members(fields);
        let variant = has_variants.then(|| {
            let path: syn::Path = syn::parse2(path.clone()).expect("generated variant path");
            let name = &path.segments.last().expect("variant name").ident;
            quote!(Some(stringify!(#name)) =>)
        });
        let count = keys.len() + usize::from(has_variants);
        let value = construct(path.clone(), fields, &keys, keys.iter().map(|key| quote! {
            ::thrum::Data::dev_decode(fields.get(stringify!(#key)).ok_or_else(||
                ::thrum::Error::invalid(stringify!(#key), "missing field in dev value")
            )?, content)?
        }));
        quote! {
            #variant {
                if fields.len() != #count {
                    return Err(::thrum::Error::invalid(stringify!(#path), "wrong number of fields in dev value"));
                }
                Ok(#value)
            }
        }
    });
    let shapes = variants.iter().map(|(path, fields)| {
        let keys = members(fields);
        let types = types(fields);
        let variant = has_variants.then(|| {
            let path: syn::Path = syn::parse2(path.clone()).expect("generated variant path");
            let name = &path.segments.last().expect("variant name").ident;
            quote!((
                "$variant",
                ::thrum::__derive::DevValue::from(stringify!(#name))
            ),)
        });
        quote!(::thrum::__derive::fields_value([
            #variant
            #((stringify!(#keys), <#types as ::thrum::Data>::dev_shape())),*
        ]))
    });
    let shape = if has_variants {
        quote!(::thrum::__derive::variants_shape(::std::vec![#(#shapes),*]))
    } else {
        quote!(#(#shapes)*)
    };
    let decoded = if has_variants {
        quote! {
            match fields.get("$variant").and_then(|value| value.as_str()) {
                #(#decode,)*
                _ => Err(::thrum::Error::invalid(Self::SCHEMA, "expected a known `$variant` in dev value")),
            }
        }
    } else {
        quote!(#(#decode)*)
    };
    let replace_variant = has_variants.then(|| {
        quote! {
            if fields.contains_key("$variant") {
                *self = Self::dev_decode(value, content)?;
                return Ok(());
            }
        }
    });
    quote! {
            ::thrum::__derive::dev_fields! {
                fn dev_read(&self) -> ::thrum::__derive::FieldValue {
                    self.dev_read_in(&::thrum::__derive::LayerNames::default())
                }

                fn dev_read_in(&self, layers: &::thrum::__derive::LayerNames) -> ::thrum::__derive::FieldValue {
                    match self { #(#read_fields,)* }
                }

                fn dev_field(&self, field: &[::std::string::String], layers: &::thrum::__derive::LayerNames) -> ::thrum::Result<::thrum::__derive::FieldValue> {
                    let Some((key, rest)) = field.split_first() else { return Ok(self.dev_read_in(layers)); };
                    match self { #(#pick_fields,)* }
                }

                fn dev_decode(value: &::thrum::__derive::FieldValue, content: &mut ::thrum::__derive::EditNames<'_>) -> ::thrum::Result<Self> {
                    let fields = value.as_object()
                        .ok_or_else(|| ::thrum::Error::invalid(Self::SCHEMA, "expected an object in dev value"))?;
                    #decoded
                }

                fn dev_edit(&mut self, field: &[::std::string::String], value: &::thrum::__derive::FieldValue, content: &mut ::thrum::__derive::EditNames<'_>) -> ::thrum::Result {
                    if field.is_empty() {
                        if let Some(fields) = value.as_object() {
                            #replace_variant
                            for (name, value) in fields {
                                self.dev_edit(::core::slice::from_ref(name), value, content)?;
                            }
                            return Ok(());
                        }
                    }
                    match self { #(#edit_fields,)* }
                }

                fn dev_shape() -> ::thrum::__derive::FieldValue {
                    #shape
                }
            }
    }
}

fn shared_component(input: &DeriveInput) -> syn::Result<bool> {
    let mut options = input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("component"));
    let Some(option) = options.next() else {
        return Ok(false);
    };
    if option.parse_args::<Ident>()? != "shared" || options.next().is_some() {
        return Err(syn::Error::new_spanned(
            option,
            "expected #[component(shared)] once",
        ));
    }
    Ok(true)
}

fn marker_impl(
    input: &DeriveInput,
    generics: &syn::Generics,
    marker: Option<&str>,
    variants: &[(Tokens, &Fields)],
    shared: bool,
) -> Option<Tokens> {
    let name = &input.ident;
    marker.map(|marker| {
        let mut generics = generics.clone();
        let mut writable = None;
        if marker == "Component" {
            let copy = (!shared).then(|| {
                for parameter in generics.type_params_mut() {
                    parameter.bounds.push(syn::parse_quote!(::core::marker::Copy));
                }
                let (parameters, args, requirements) = generics.split_for_impl();
                quote!(impl #parameters ::core::marker::Copy for #name #args #requirements {})
            });
            let (parameters, args, requirements) = generics.split_for_impl();
            writable = Some(quote! {
                #copy
                impl #parameters ::thrum::__derive::WritableComponent for #name #args #requirements { type Edit = Self; }
                impl #parameters ::thrum::__derive::FrameComponent for #name #args #requirements {}
            });
        }
        let (implementation_generics, use_generics, requirements) = generics.split_for_impl();
        let known = match marker {
            "SceneType" => scene_authored(input),
            "PhaseType" => Some(plain_phases(variants)),
            _ => None,
        };
        let marker = format_ident!("{marker}");
        quote!(impl #implementation_generics ::thrum::#marker for #name #use_generics #requirements { #known } #writable)
    })
}

pub(super) fn expand_data(input: &DeriveInput, marker: Option<&str>) -> syn::Result<Tokens> {
    let name = &input.ident;
    let mut generics = input.generics.clone();
    let (write, read, declaration, variants) = match &input.data {
        Data::Struct(value) => {
            let fields = &value.fields;
            let members = members(fields);
            let types = types(fields);
            let construct = construct(
                quote!(Self),
                fields,
                &members,
                types
                    .iter()
                    .zip(&members)
                    .map(|(ty, member)| quote!(reader.field::<#ty>(stringify!(#member))?)),
            );
            let variants = vec![(quote!(Self), fields)];
            (
                quote!(#(::thrum::Data::write(&self.#members, writer);)*),
                construct,
                quote!(#fields),
                variants,
            )
        }
        Data::Enum(value) => {
            let mut write = Tokens::new();
            let mut read = Tokens::new();
            let mut declaration = Tokens::new();
            let mut variants = Vec::new();
            for (tag, variant) in (0_u32..).zip(&value.variants) {
                let variant_name = &variant.ident;
                let fields = &variant.fields;
                let members = members(fields);
                let types = types(fields);
                let bindings = bindings(fields);
                let path = quote!(Self::#variant_name);
                let pattern = construct(
                    path.clone(),
                    fields,
                    &members,
                    bindings.iter().map(|id| quote!(#id)),
                );
                let decoded = construct(
                    path.clone(),
                    fields,
                    &members,
                    types
                        .iter()
                        .zip(&members)
                        .map(|(ty, member)| quote!(reader.field::<#ty>(stringify!(#member))?)),
                );
                write.extend(quote!(#pattern => {
                    ::thrum::Data::write(&#tag, writer);
                    #(::thrum::Data::write(#bindings, writer);)*
                },));
                read.extend(quote!(#tag => #decoded,));
                declaration.extend(quote!(#variant_name #fields));
                variants.push((path, fields));
            }
            (
                quote!(match self { #write }),
                quote!(match <u32 as ::thrum::Data>::read(reader)? {
                    #read
                    _ => return Err(::thrum::__derive::InvalidData),
                }),
                declaration,
                variants,
            )
        }
        Data::Union(value) => {
            return Err(syn::Error::new(
                value.union_token.span(),
                "T0101: unions have no portable world representation; use a struct or enum",
            ));
        }
    };
    let own_debug = has_own_debug(input);
    let (implementation, same_encoding) = value_traits(name, own_debug, &input.generics, &variants);
    let field_types: Vec<_> = variants
        .iter()
        .flat_map(|(_, fields)| types(fields))
        .collect();
    let surface_bytes = variants.iter().map(|(_, fields)| {
        let types = types(fields);
        quote! { (
            0_usize #(.saturating_add(<#types as ::thrum::Data>::__SURFACE_STORAGE))*,
            0_usize #(.saturating_add(::core::mem::size_of::<#types>()
               .saturating_sub(<#types as ::thrum::Data>::__SURFACE_STORAGE)))*,
        ) }
    });
    let bound = |width: Ident| {
        let tag = usize::from(matches!(input.data, Data::Enum(_))) * 4;
        let variants = variants.iter().map(|(_, fields)| {
            let types = types(fields);
            quote!(0_usize #(.saturating_add(<#types as ::thrum::Data>::#width))*)
        });
        quote!({
            let mut largest = 0_usize;
            #(let size = #variants; if size > largest { largest = size; })*
            largest.saturating_add(#tag)
        })
    };
    let encoded = bound(format_ident!("MAX_ENCODED_BYTES"));
    let input_bytes = bound(format_ident!("__INPUT_BYTES"));
    for parameter in generics.type_params_mut() {
        parameter.bounds.push(syn::parse_quote!(::thrum::Data));
    }
    let (implementation_generics, use_generics, requirements) = generics.split_for_impl();
    let shared = shared_component(input)?;
    let marker = marker_impl(input, &generics, marker, &variants, shared);
    let update = variants.iter().map(|(path, fields)| {
        let values = bindings(fields);
        let pattern = construct(
            path.clone(),
            fields,
            &members(fields),
            values.iter().map(|name| quote!(#name)),
        );
        quote!(#pattern => { #(::thrum::Data::update_players(#values, players, new_tick);)* })
    });
    let dev_fields = if says(input, OWN_WORD) {
        quote! {
            ::thrum::__derive::dev_fields! {
                fn dev_read(&self) -> ::thrum::__derive::FieldValue {
                    self.dev_read_in(&::thrum::__derive::LayerNames::default())
                }

                fn dev_read_in(&self, layers: &::thrum::__derive::LayerNames) -> ::thrum::__derive::FieldValue {
                    self.word(layers).into()
                }
                fn dev_decode(value: &::thrum::__derive::FieldValue, content: &mut ::thrum::__derive::EditNames<'_>) -> ::thrum::Result<Self> {
                    Self::of_word(value,content)
                }
            }
        }
    } else {
        expand_dev_fields(&variants, matches!(input.data, Data::Enum(_)))
    };
    let codec = data_codec(input)?;
    let (write, decoded) = if let Some(codec) = codec {
        (
            quote!(#codec::write_fields(self, writer);),
            quote!(#codec::read_fields(reader)),
        )
    } else {
        (write, quote!(Ok(#read)))
    };
    let shape = format!("{name}{}", saved_shape(input)?);
    let saved_types = saved_types(input);
    let (schema, former, check_path) = schema_names(input, &shape, &declaration)?;
    let spatial = input
        .attrs
        .iter()
        .any(|a| a.path().is_ident("thrum_spatial"));
    Ok(quote! {
        #implementation
        #check_path
        impl #implementation_generics ::thrum::Data for #name #use_generics #requirements {
            const SPATIAL: bool = #spatial #(|| <#field_types as ::thrum::Data>::SPATIAL)*;
            const TRACKS_PLAYERS: bool = false #(|| <#field_types as ::thrum::Data>::TRACKS_PLAYERS)*;
            const SCHEMA: &'static str = #schema;
            const FORMER_SCHEMA: &'static str = #former;
            const FORMER_SCHEMA_ID: u128 = ::thrum::__derive::schema_id(
                Self::FORMER_SCHEMA, &[#(<#field_types as ::thrum::Data>::FORMER_SCHEMA_ID),*],
            );
            const SCHEMA_ID: u128 = ::thrum::__derive::schema_id(
                Self::SCHEMA, &[#(<#field_types as ::thrum::Data>::SCHEMA_ID),*],
            );
            const SAVED_ID: u128 = ::thrum::__derive::schema_id(
                #shape, &[#(<#saved_types as ::thrum::Data>::SAVED_ID),*],
            );
            const SAVED_WITH_CONTENT_PATHS: u128 = ::thrum::__derive::schema_id(
                #shape, &[#(<#saved_types as ::thrum::Data>::SAVED_WITH_CONTENT_PATHS),*],
            );
            const __SURFACE_STORAGE: usize = ::thrum::__derive::surface_storage::<Self>(&[#(#surface_bytes),*]);
            const MAX_ENCODED_BYTES: usize = #encoded;
            const __INPUT_BYTES: usize = #input_bytes;
            fn __spatial_content(path: &mut ::std::vec::Vec<::core::any::TypeId>) -> bool {
                false #(|| <#field_types as ::thrum::Data>::__spatial_content(path))*
            }
            fn same_encoding(&self, other: &Self) -> bool {
                #same_encoding
            }
            fn write(&self, writer: &mut ::thrum::__derive::DataWriter<'_, '_>) {
                #write
            }
            fn read(reader: &mut ::thrum::__derive::DataReader<'_, '_>) -> ::core::result::Result<Self, ::thrum::__derive::InvalidData> {
                #decoded
            }
            #dev_fields
            fn update_players(&mut self, players: impl ::thrum::__derive::PlayerSeats, new_tick: bool) {
                match self { #(#update,)* }
            }
        }
        #marker
    })
}

/// The phases that a value of the type names with no fields to choose.
fn plain_phases(variants: &[(Tokens, &Fields)]) -> Tokens {
    let plain = variants
        .iter()
        .filter(|(_, fields)| matches!(fields, Fields::Unit))
        .map(|(path, _)| path);
    quote! {
        fn __plain() -> ::std::vec::Vec<Self> {
            ::std::vec![#(#plain),*]
        }
    }
}

/// Authored components can share their short name across modules. Engine
/// declarations instead name a stable SDK item or a private subsystem.
/// Pre-layout saves and epoch 1 recordings keep the original spelling.
fn schema_names(
    input: &DeriveInput,
    shape: &str,
    declaration: &Tokens,
) -> syn::Result<(Tokens, Tokens, Tokens)> {
    let name = &input.ident;
    let mut schemas = input
        .attrs
        .iter()
        .filter(|a| a.path().is_ident("thrum_schema"));
    let (current, origin, check_path) = if let Some(schema) = schemas.next() {
        let arguments = schema.parse_args_with(
            syn::punctuated::Punctuated::<syn::LitStr, syn::Token![,]>::parse_terminated,
        )?;
        if arguments.len() != 2 || schemas.next().is_some() {
            return Err(syn::Error::new_spanned(
                schema,
                "expected a stable name and the original engine module",
            ));
        }
        let stable = &arguments[0];
        let original = &arguments[1];
        // An engine-only constructor also lets rustc reject this private
        // helper in games. All game identities retain their module.
        (
            quote!(crate::data::engine_schema(#stable)),
            quote!(concat!("thrum::", #original)),
            // A stable field layout alone cannot recover a command if its
            // generic argument moved. Check the real path, including inline
            // modules, even when the game never evaluates T::SCHEMA.
            quote! {
                const _: () = assert!(
                    crate::names::keeps_origin(
                        concat!(module_path!(), "::", stringify!(#name)),
                        concat!(#original, "::", stringify!(#name)),
                    ),
                    concat!("map ", module_path!(), "::", stringify!(#name),
                        " in names::MOVED to thrum::", #original, "::", stringify!(#name),
                        " to preserve the recorded type name"),
                );
            },
        )
    } else {
        (
            quote!(concat!(module_path!(), "::", #shape)),
            quote!(module_path!()),
            Tokens::new(),
        )
    };
    // Before epoch 2 a field's Rust visibility was part of its declaration.
    // These engine fields needed parent access only after a module split.
    let private;
    let declaration = if let Some(attr) = input
        .attrs
        .iter()
        .find(|a| a.path().is_ident("thrum_former_private"))
    {
        let Data::Struct(body) = &input.data else {
            return Err(syn::Error::new_spanned(attr, "expected an engine struct"));
        };
        if check_path.is_empty() || !matches!(attr.meta, syn::Meta::Path(_)) {
            return Err(syn::Error::new_spanned(
                attr,
                "only an engine struct can pin former visibility",
            ));
        }
        let mut fields = body.fields.clone();
        for field in &mut fields {
            field.vis = syn::Visibility::Inherited;
        }
        private = quote!(#fields);
        &private
    } else {
        declaration
    };
    Ok((
        current,
        quote!(concat!(#origin, "::", stringify!(#name), stringify!(#declaration))),
        check_path,
    ))
}

/// The type that writes and reads this data in place of its derived fields.
fn data_codec(input: &DeriveInput) -> syn::Result<Option<syn::Path>> {
    let mut codec = None;
    for attr in input
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("data"))
    {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident(OWN_DEBUG) || meta.path.is_ident(OWN_WORD) {
                return Ok(());
            }
            if !meta.path.is_ident("codec") || codec.is_some() {
                return Err(meta.error("expected a single data codec"));
            }
            codec = Some(meta.value()?.parse::<syn::Path>()?);
            Ok(())
        })?;
    }
    Ok(codec)
}

/// What a player's saves know of a declaration beside its fields' types: the names of its variants and fields.
pub(super) fn saved_shape(input: &DeriveInput) -> syn::Result<String> {
    use std::fmt::Write as _;

    let names = |fields: &Fields| -> String {
        let names: Vec<_> = members(fields)
            .into_iter()
            .map(|member| match member {
                Member::Named(name) => name.unraw().to_string(),
                Member::Unnamed(index) => index.index.to_string(),
            })
            .collect();
        format!("{{{}}}", names.join(","))
    };
    let mut shape = match &input.data {
        Data::Struct(value) => names(&value.fields),
        Data::Enum(value) => {
            let mut shape = String::from(" enum ");
            for variant in &value.variants {
                write!(shape, "{}{}", variant.ident.unraw(), names(&variant.fields))
                    .expect("write to a string");
            }
            shape
        }
        Data::Union(_) => String::new(),
    };
    if let Some(codec) = data_codec(input)? {
        write!(shape, " through {}", quote!(#codec)).expect("write to a string");
    }
    Ok(shape)
}

/// The types of every field, in the order `saved_shape` names them.
pub(super) fn saved_types(input: &DeriveInput) -> Vec<&syn::Type> {
    match &input.data {
        Data::Struct(value) => types(&value.fields),
        Data::Enum(value) => value
            .variants
            .iter()
            .flat_map(|variant| types(&variant.fields))
            .collect(),
        Data::Union(_) => Vec::new(),
    }
}

/// What `data` says of a type that writes its own `Debug`.
const OWN_DEBUG: &str = "own_debug";

/// What `data` says of a type that a tool reads and writes as one word, with its own `word` and `of_word`.
const OWN_WORD: &str = "own_word";

fn has_own_debug(input: &DeriveInput) -> bool {
    says(input, OWN_DEBUG)
}

fn says(input: &DeriveInput, asked: &str) -> bool {
    let data = input
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("data"));
    let mut words = data.filter_map(|attr| attr.parse_args::<Ident>().ok());
    words.any(|word| word == asked)
}

pub(super) fn value_traits(
    name: &Ident,
    own_debug: bool,
    generics: &syn::Generics,
    variants: &[(Tokens, &Fields)],
) -> (Tokens, Tokens) {
    let mut generics = generics.clone();
    for parameter in generics.type_params_mut() {
        parameter.bounds.push(syn::parse_quote!(::thrum::Data));
    }
    let (parameters, args, requirements) = generics.split_for_impl();
    let mut cloned = Tokens::new();
    let mut equality = Tokens::new();
    let mut encoding_equality = Tokens::new();
    let mut debug = Tokens::new();
    for (path, fields) in variants {
        let members = members(fields);
        let bindings = bindings(fields);
        let right: Vec<_> = (0..fields.len())
            .map(|index| format_ident!("right_{index}"))
            .collect();
        let pattern = construct(
            path.clone(),
            fields,
            &members,
            bindings.iter().map(|id| quote!(#id)),
        );
        let other = construct(
            path.clone(),
            fields,
            &members,
            right.iter().map(|id| quote!(#id)),
        );
        let new_value = construct(
            path.clone(),
            fields,
            &members,
            bindings
                .iter()
                .map(|id| quote!(::core::clone::Clone::clone(#id))),
        );
        cloned.extend(quote!(#pattern => #new_value,));
        equality.extend(quote!((#pattern, #other) => true #(&& #bindings == #right)*,));
        encoding_equality.extend(quote! {
            (#pattern, #other) => true #(&& ::thrum::Data::same_encoding(#bindings, #right))*,
        });
        let label = path.to_string().rsplit("::").next().map_or_else(
            || name.to_string(),
            |variant| {
                if variant == "Self" {
                    name.to_string()
                } else {
                    variant.trim().to_owned()
                }
            },
        );
        let labels = members.iter().map(|member| quote!(#member).to_string());
        let value = match fields {
            Fields::Named(_) => {
                quote!(formatter.debug_struct(#label)#(.field(#labels, #bindings))*.finish())
            }
            Fields::Unnamed(_) => {
                quote!(formatter.debug_tuple(#label)#(.field(#bindings))*.finish())
            }
            Fields::Unit => quote!(formatter.write_str(#label)),
        };
        debug.extend(quote!(#pattern => #value,));
    }
    let different = (variants.len() > 1).then(|| quote!(_ => false,));
    let debug = (!own_debug).then(|| {
        quote! {
            #[automatically_derived]
            impl #parameters ::core::fmt::Debug for #name #args #requirements {
                fn fmt(&self, formatter: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    match self { #debug }
                }
            }
        }
    });
    let implementation = quote! {
        #[automatically_derived]
        impl #parameters ::core::clone::Clone for #name #args #requirements {
            fn clone(&self) -> Self { match self { #cloned } }
        }
        #[automatically_derived]
        impl #parameters ::core::cmp::PartialEq for #name #args #requirements {
            fn eq(&self, other: &Self) -> bool { match (self, other) { #equality #different } }
        }
        #debug
    };
    (
        implementation,
        quote!(match (self, other) { #encoding_equality #different }),
    )
}
