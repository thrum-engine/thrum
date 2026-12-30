//! An internal part of [Thrum](https://github.com/thrum-engine/thrum), not a standalone API.
//!
//! Game SDK derives for portable, named world data.

use proc_macro::TokenStream;
use proc_macro2::{Ident, TokenStream as Tokens};
use quote::{format_ident, quote};
use syn::{Data, DeriveInput, Fields, parse_macro_input, spanned::Spanned};

mod actions;
mod bindings;
mod choice;
mod content;
mod data;
mod fields;
mod looks;
mod rules_dependency;
mod rules_sources;
mod save;
mod settings;

use data::expand_data;
use fields::{construct, members, types};

/// Resolve a rules dependency to its unambiguous library target during compilation.
#[doc(hidden)]
#[proc_macro]
pub fn rules_dependency(input: TokenStream) -> TokenStream {
    let alias = parse_macro_input!(input as Ident);
    rules_dependency::resolve(&alias)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// The input sources a binding can name, as `[(family, [name, ..]), ..]`, for the SDK's own check of them.
#[doc(hidden)]
#[proc_macro]
pub fn input_sources(_: TokenStream) -> TokenStream {
    let families = bindings::SOURCES
        .iter()
        .map(|(family, names)| quote!((#family, &[#(#names),*])));
    quote!([#(#families),*]).into()
}

/// Fingerprint the local rules module in the compiled game.
#[doc(hidden)]
#[proc_macro]
pub fn rules_sources(input: TokenStream) -> TokenStream {
    let module = parse_macro_input!(input as Ident);
    rules_sources::local(&module).into()
}

/// The names of the layers in the source of the game that is compiled.
#[doc(hidden)]
#[proc_macro]
pub fn layer_names(_: TokenStream) -> TokenStream {
    rules_sources::layers().into()
}

/// Declare portable world data.
///
/// It brings `Clone`, `PartialEq` and `Debug`, so derive none of them beside it. An enum of plain
/// names is also a `Choice` a player can make, whose words `#[label("..")]` on a name replaces.
#[proc_macro_derive(
    Data,
    attributes(data, label, thrum_schema, thrum_spatial, thrum_former_private)
)]
pub fn data(input: TokenStream) -> TokenStream {
    derive_data(input, None)
}

/// Declare data attached to an entity.
///
/// It brings `Clone`, `Copy`, `PartialEq` and `Debug`. Use `#[component(shared)]`
/// to omit `Copy` on a component that owns handles such as a `Model`.
#[proc_macro_derive(Component, attributes(component, thrum_schema, thrum_spatial))]
pub fn component(input: TokenStream) -> TokenStream {
    derive_data(input, Some("Component"))
}

/// Declare data shared across rules.
///
/// It brings `Clone`, `PartialEq` and `Debug`, so derive none of them beside it.
#[proc_macro_derive(Resource, attributes(thrum_schema, thrum_spatial))]
pub fn resource(input: TokenStream) -> TokenStream {
    derive_data(input, Some("Resource"))
}

/// Declare versioned data kept in a slot.
///
/// It brings `Clone`, `PartialEq` and `Debug`, so derive none of them beside it.
#[proc_macro_derive(Save, attributes(save))]
pub fn save(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    save::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Declare data sent to later rules of a tick.
///
/// It brings `Clone`, `PartialEq` and `Debug`, so derive none of them beside it.
#[proc_macro_derive(Event, attributes(thrum_schema, thrum_spatial))]
pub fn event(input: TokenStream) -> TokenStream {
    derive_data(input, Some("Event"))
}

/// Declare a message sent once by a screen.
///
/// It brings `Clone`, `PartialEq` and `Debug`, so derive none of them beside it.
#[proc_macro_derive(Command, attributes(thrum_schema, thrum_spatial))]
pub fn command(input: TokenStream) -> TokenStream {
    derive_data(input, Some("Command"))
}

/// Declare the data a scene is entered with.
///
/// It brings `Clone`, `PartialEq` and `Debug`, so derive none of them beside it.
#[proc_macro_derive(Scene, attributes(thrum_schema, thrum_spatial))]
pub fn scene(input: TokenStream) -> TokenStream {
    derive_data(input, Some("SceneType"))
}

/// Declare the phases of a scene.
///
/// It brings `Clone`, `PartialEq` and `Debug`, so derive none of them beside it.
/// Every variant without fields is a phase of any scene that starts in one of them.
#[proc_macro_derive(Phase, attributes(thrum_schema, thrum_spatial))]
pub fn phase(input: TokenStream) -> TokenStream {
    derive_data(input, Some("PhaseType"))
}

/// Declare a map of shared actions.
#[proc_macro_derive(Actions, attributes(aim, bind, context, hold, label, sent, zoom))]
pub fn actions(input: TokenStream) -> TokenStream {
    derive_actions(input, true)
}

/// Declare a map of actions read by the local screen.
#[proc_macro_derive(LocalActions, attributes(aim, bind, context, hold, label, sent, zoom))]
pub fn local_actions(input: TokenStream) -> TokenStream {
    derive_actions(input, false)
}

fn derive_actions(input: TokenStream, shared: bool) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand_actions(&input, shared)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// An action map's named fields, or the T0231 error for any other shape.
fn action_fields(input: &DeriveInput) -> syn::Result<&syn::FieldsNamed> {
    let shape_error = || {
        syn::Error::new(
            input.ident.span(),
            "T0231: use a struct with named action fields",
        )
    };
    let Data::Struct(shape) = &input.data else {
        return Err(shape_error());
    };
    let Fields::Named(fields) = &shape.fields else {
        return Err(shape_error());
    };
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new(
            input.generics.span(),
            "T0231: use concrete field types in an action map",
        ));
    }
    Ok(fields)
}

/// The input context an action map names, or the one its kind starts in.
fn context(input: &DeriveInput, shared: bool) -> syn::Result<Tokens> {
    let context = input
        .attrs
        .iter()
        .find(|attr| attr.path().is_ident("context"))
        .map(syn::Attribute::parse_args::<syn::Expr>)
        .transpose()?;
    Ok(match context {
        Some(context) => quote!(Some(#context)),
        None if shared => quote!(Some(::thrum::InputContext::PLAY)),
        None => quote!(None),
    })
}

/// What a player reads for an action in a menu of controls, and whether it is a button that does its
/// work for as long as it is held.
fn action_words(field: &syn::Field) -> syn::Result<(String, bool)> {
    let name = field.ident.as_ref().expect("named field");
    let mut label = choice::words(&name.to_string());
    let mut holds = false;
    for attr in &field.attrs {
        if attr.path().is_ident("label") {
            label = attr.parse_args::<syn::LitStr>()?.value();
        } else if attr.path().is_ident("hold") {
            attr.meta.require_path_only()?;
            holds = true;
        }
    }
    Ok((label, holds))
}

/// The constant that names one action, such as `Walk::JUMP`.
fn action_constant(field: &syn::Field, name: &Ident) -> Tokens {
    let constant = format_ident!(
        "{}",
        name.to_string().trim_start_matches("r#").to_uppercase()
    );
    let (visibility, ty) = (&field.vis, &field.ty);
    quote! {
        #[doc = "The typed name of this action."]
        #visibility const #constant: ::thrum::Action<Self, #ty> =
            ::thrum::Action::new(|map| &mut map.#name);
    }
}

/// What one action takes in a recorded frame: its name, the identity of its value, its axis bits and
/// its action bytes.
/// What binds an action, and what a player's menu calls it.
fn field_binding(
    field: &syn::Field,
    sources: &[String],
    [aim, zoom]: [&Tokens; 2],
    (label, holds): (String, bool),
) -> Tokens {
    let (name, ty) = (&field.ident, &field.ty);
    quote! {
        ::thrum::__derive::FieldBinding {
            name: stringify!(#name),
            offset: ::core::mem::offset_of!(Self, #name),
            bindings: &[#(#sources),*],
            aim: if <#ty as ::thrum::__derive::BoundField>::AIMS { Some(#aim) } else { None },
            zoom: if <#ty as ::thrum::__derive::BoundField>::KIND == 64 { Some(#zoom) } else { None },
            kind: <#ty as ::thrum::__derive::BoundField>::KIND,
            label: #label,
            holds: #holds,
        }
    }
}

fn control_argument(name: &Ident) -> Tokens {
    quote! {
        impl ::thrum::__derive::ControlArgument for #name {
            fn describe_control(name: &str, list: &mut ::thrum::__derive::ParameterList) {
                list.control_input::<Self>(name);
            }
            fn read_control(context: &::thrum::__derive::ReadContext<'_>) -> ::thrum::Result<Self> {
                context.control_input::<Self>()
            }
        }
    }
}

fn expand_actions(input: &DeriveInput, shared: bool) -> syn::Result<Tokens> {
    let name = &input.ident;
    let fields = action_fields(input)?;
    let mut constants = Vec::new();
    let mut defaults = Vec::new();
    let mut wire = actions::Wire::default();
    let mut field_bindings = Vec::new();
    let mut dev_bindings = Vec::new();
    let mut dev_kinds = Vec::new();
    let mut touch_controls = Vec::new();
    let mut field_table = Vec::new();
    let mut mouse_look = false;
    let mut looks = looks::Looks::new(name);
    let mut look_fields = Vec::new();
    let context = context(input, shared)?;
    for field in &fields.named {
        let field_name = field.ident.as_ref().expect("named field");
        let ty = &field.ty;
        let source = actions::Source::read(name, field, shared)?;
        let sent = matches!(source, actions::Source::Sent);
        let aim = looks::limits(name, field, sent)?;
        let zoom = looks::zoom_limits(name, field, sent)?;
        match source {
            actions::Source::Bound(arguments) => {
                let arguments: Vec<_> = arguments.iter().collect();
                let sources = arguments
                    .iter()
                    .map(|argument| bindings::spelled(argument))
                    .collect::<syn::Result<Vec<_>>>()?;
                mouse_look |= sources
                    .iter()
                    .any(|source| source.starts_with("Mouse::look") || source == "Pointer::LOOK");
                let words = action_words(field)?;
                looks.field(field, &arguments, &sources, words.1);
                look_fields.push(field_name);
                for argument in &arguments {
                    if let Some(binding) = touch_binding_tokens(argument) {
                        touch_controls.push(binding);
                    }
                }
                dev_kinds.push(quote! {
                    (stringify!(#field_name), <#ty as ::thrum::__derive::ActionField>::DEV_KIND)
                });
                dev_bindings.push(dev_binding(field_name, &sources));
                field_bindings.push(quote! {
                    input.sample_field::<Self, _>(
                        &mut self.#field_name,
                        stringify!(#field_name),
                        &[#(#sources),*],
                    );
                });
                field_table.push(field_binding(field, &sources, [&aim, &zoom], words));
                wire.bind(field_name, ty, aim, zoom);
            }
            actions::Source::Sent => wire.send(field_name, ty),
        }
        constants.push(action_constant(field, field_name));
        defaults.push(quote!(#field_name: ::core::default::Default::default()));
    }
    let (edit, device) = if dev_bindings.is_empty() {
        (format_ident!("_edit"), format_ident!("_device"))
    } else {
        (format_ident!("edit"), format_ident!("device"))
    };
    let implementation = if shared {
        wire.implementation(name, &quote! {
                ::thrum::__derive::dev_fields! {
                    fn dev_kinds() -> &'static [(&'static str, &'static str)] {
                        &[#(#dev_kinds),*]
                    }

                    fn dev_control(
                        &mut self,
                        field: &str,
                        #edit: &::thrum::__derive::ActionEdit,
                        #device: Option<&::thrum::__derive::DeviceInput<'_>>,
                    ) -> ::thrum::Result<::thrum::__derive::ActionEdit> {
                        match field {
                            #(#dev_bindings)*
                            _ => Err(::thrum::Error::invalid(field, "no input action by that name")),
                        }
                    }
                }
        })
    } else {
        quote! { impl ::thrum::LocalActions for #name {} }
    };
    let control = shared.then(|| control_argument(name));
    let data = if shared {
        Some(expand_data(input, None)?)
    } else {
        None
    };
    Ok(quote! {
        #data
        #control
        #looks
        #implementation
        impl ::thrum::__derive::ScreenActions for #name {
            const CONTEXT: Option<::thrum::InputContext> = #context;
            const LOCAL: bool = !#shared;
            const MOUSE_LOOK: bool = #mouse_look;
            const TOUCH_CONTROLS: &'static [::thrum::__derive::TouchBinding] = &[#(#touch_controls),*];
            const FIELDS: &'static [::thrum::__derive::FieldBinding] = &[#(#field_table),*];

            fn sample(&mut self, input: &::thrum::__derive::DeviceInput<'_>) {
                #(#field_bindings)*
            }

            fn look(&self, field: &str) -> Option<::thrum::Aim> {
                #(if field == stringify!(#look_fields) {
                    return ::thrum::__derive::BoundField::as_aim(&self.#look_fields);
                })*
                None
            }
        }
        impl #name { #(#constants)* }
        impl ::core::default::Default for #name {
            fn default() -> Self { Self { #(#defaults),* } }
        }
    })
}

/// The arm that lets the agent set one action, and reads its device again where the edit leaves it to.
fn dev_binding(field_name: &Ident, sources: &[String]) -> Tokens {
    quote! {
        stringify!(#field_name) => {
            let edit = ::thrum::__derive::ActionField::dev_control(&mut self.#field_name, edit)?;
            if let Some(input) = device {
                input.restore_field::<Self, _>(
                    &mut self.#field_name,
                    stringify!(#field_name),
                    &[#(#sources),*],
                );
            }
            Ok(edit)
        }
    }
}

fn touch_binding_tokens(expr: &syn::Expr) -> Option<Tokens> {
    let syn::Expr::Call(call) = expr else {
        return None;
    };
    let syn::Expr::Path(path) = &*call.func else {
        return None;
    };
    let segments: Vec<_> = path
        .path
        .segments
        .iter()
        .map(|s| s.ident.to_string())
        .collect();
    let [.., family, name] = segments.as_slice() else {
        return None;
    };
    if family != "Touch" {
        return None;
    }
    match name.as_str() {
        "stick" => Some(quote!(::thrum::__derive::TouchBinding::Stick)),
        "stick_x" => Some(quote!(::thrum::__derive::TouchBinding::StickX)),
        "drag_x" => Some(quote!(::thrum::__derive::TouchBinding::DragX)),
        "tap" => Some(quote!(::thrum::__derive::TouchBinding::Tap)),
        "pinch" => Some(quote!(::thrum::__derive::TouchBinding::Pinch)),
        "look_x" => Some(quote!(::thrum::__derive::TouchBinding::LookX)),
        "look" => Some(quote!(::thrum::__derive::TouchBinding::Look)),
        "button" => {
            let syn::Expr::Lit(syn::ExprLit {
                lit: syn::Lit::Str(label),
                ..
            }) = call.args.first()?
            else {
                return None;
            };
            Some(quote!(::thrum::__derive::TouchBinding::Button(#label)))
        }
        _ => None,
    }
}

fn derive_data(input: TokenStream, marker: Option<&str>) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    let choice = if marker.is_none() {
        choice::expand(&input)
    } else {
        Ok(Tokens::new())
    };
    expand_data(&input, marker)
        .and_then(|data| choice.map(|choice| quote!(#data #choice)))
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Bundle named parameters into one, for a rule or for a frame function.
///
/// The struct's one lifetime is the function's run, and every loan in a field names it, a query's
/// components too: `decks: Query<'t, &'t Deck>`.
///
/// Its fields say who can take it. With something of the screen in it, such as `Me`, `Screen`,
/// `Shown`, `Ui` or a pose, a frame function can. With something that changes the world, or a
/// transform, a rule can. One that only reads what both read serves both. `#[params(frame)]` says
/// that it is for a frame function alone, so that a field which none can take is refused where it
/// is written.
#[proc_macro_derive(Params, attributes(params))]
pub fn params(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    expand_params(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Where a type names `'static`, which no loan of the world lives for.
fn lasting(ty: Tokens) -> Option<proc_macro2::Span> {
    use proc_macro2::TokenTree;
    let mut quoted = false;
    for token in ty {
        match token {
            TokenTree::Ident(name) if quoted && name == "static" => return Some(name.span()),
            TokenTree::Group(group) => {
                if let Some(span) = lasting(group.stream()) {
                    return Some(span);
                }
            }
            TokenTree::Punct(mark) if mark.as_char() == '\'' => {
                quoted = true;
                continue;
            }
            _ => {}
        }
        quoted = false;
    }
    None
}

/// A field's type as one run lends it: for `'__thrum` in place of the struct's own lifetime.
fn lent(ty: Tokens, lifetime: &syn::Lifetime) -> Tokens {
    use proc_macro2::{Span, TokenTree};
    let mut quoted = false;
    let lent = ty.into_iter().map(|token| {
        let named = std::mem::take(&mut quoted);
        match token {
            TokenTree::Ident(name) if named && name == lifetime.ident => {
                Ident::new("__thrum", Span::call_site()).into()
            }
            TokenTree::Group(group) => {
                let mut inner =
                    proc_macro2::Group::new(group.delimiter(), lent(group.stream(), lifetime));
                inner.set_span(group.span());
                inner.into()
            }
            TokenTree::Punct(mark) => {
                quoted = mark.as_char() == '\'';
                mark.into()
            }
            other => other,
        }
    });
    lent.collect()
}

/// A parameter for a struct that was refused already, so that nothing which takes it is refused as well.
fn refused_params(name: &Ident, frame: bool) -> Tokens {
    let for_a_picture = quote! {
            impl ::thrum::__derive::FrameArgument for #name<'_> {
                type Scratch = ();
                type Item<'__thrum> = #name<'__thrum>;
                fn item<'__thrum>(
                    _: &'__thrum mut (),
                    _: &'__thrum ::thrum::__derive::FrameContext<'_>,
                    _: &::thrum::__derive::EventCursor,
                ) -> ::thrum::Result<Self::Item<'__thrum>> { loop {} }
            }
    };
    if frame {
        return for_a_picture;
    }
    quote! {
        #for_a_picture
        unsafe impl ::thrum::__derive::Param for #name<'_> {
            type State = ();
            type Item<'__thrum> = #name<'__thrum>;
            fn describe(_: &str, _: &mut ::thrum::__derive::ParameterList) {}
            fn read(_: &mut (), _: &::thrum::__derive::ReadContext<'_>) -> ::thrum::Result { Ok(()) }
            fn item<'__thrum>(_: &'__thrum mut (), _: &'__thrum ::thrum::__derive::ReadContext<'_>) -> Self::Item<'__thrum> { loop {} }
        }
    }
}

fn expand_params(input: &DeriveInput) -> syn::Result<Tokens> {
    let name = &input.ident;
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            name.span(),
            "T0102: Params needs a struct of rule parameters",
        ));
    };
    let Some(lifetime) = input
        .generics
        .lifetimes()
        .next()
        .map(|param| &param.lifetime)
    else {
        return Err(syn::Error::new(
            name.span(),
            "T0102: Params needs the lifetime of its rule invocation",
        ));
    };
    if input.generics.params.len() != 1 {
        return Err(syn::Error::new(
            name.span(),
            "T0102: Params takes one rule lifetime",
        ));
    }
    let members = members(&data.fields);
    let indices: Vec<_> = (0..members.len()).map(syn::Index::from).collect();
    let field_types = types(&data.fields);
    let mut frame = false;
    for attr in input
        .attrs
        .iter()
        .filter(|attr| attr.path().is_ident("params"))
    {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("frame") {
                frame = true;
                Ok(())
            } else {
                Err(meta.error("expected `frame` in #[params(frame)]"))
            }
        })?;
    }
    if let Some(span) = field_types.iter().find_map(|ty| lasting(quote!(#ty))) {
        let message = format!(
            "T0102: Params lends its fields for one run of the rule, so write `{lifetime}` here in place of `'static`"
        );
        let refusal = syn::Error::new(span, message).into_compile_error();
        let stub = refused_params(name, frame);
        return Ok(quote!(#refusal #stub));
    }
    // The types of the fields decide who can take the struct, and never what they are called: an
    // alias hides a write, and a game may have a `Session` of its own. So it serves a rule where
    // every field does and a frame function where every field does. The lifetime of each bound lets
    // it name a type that never meets it. A bound that isn't met leaves functions that nothing can
    // call, and a shared library has every function that isn't inline: the compiler fails on them.
    let lent: Vec<_> = field_types
        .iter()
        .map(|ty| lent(quote!(#ty), lifetime))
        .collect();
    let takes = |parameter: Tokens| quote!(where #(#field_types: for<'__thrum> ::thrum::__derive::#parameter<Item<'__thrum> = #lent>,)*);
    let for_a_picture = {
        let bounds = if frame {
            Tokens::new()
        } else {
            takes(quote!(FrameArgument))
        };
        let construct = construct(quote!(#name), &data.fields, &members, field_types.iter().zip(&indices).map(|(ty, index)| {
            quote!(<#ty as ::thrum::__derive::FrameArgument>::item(&mut scratch.#index, context, cursor)?)
        }));
        quote! {
            #[automatically_derived]
            impl<#lifetime> ::thrum::__derive::FrameArgument for #name<#lifetime> #bounds {
                type Scratch = (#(<#field_types as ::thrum::__derive::FrameArgument>::Scratch,)*);
                type Item<'__thrum> = #name<'__thrum>;
                const READS_EVENTS: bool = false #(|| <#field_types as ::thrum::__derive::FrameArgument>::READS_EVENTS)*;
                const USES_UI: bool = false #(|| <#field_types as ::thrum::__derive::FrameArgument>::USES_UI)*;
                const PRIMARY_ONLY: bool=false #(|| <#field_types as ::thrum::__derive::FrameArgument>::PRIMARY_ONLY)*;

                #[inline]
                fn screens(values: &mut Vec<::thrum::__derive::MakeValue>) {
                    #(<#field_types as ::thrum::__derive::FrameArgument>::screens(values);)*
                }
                #[inline]
                fn captures(bindings: &mut Vec<(Option<::thrum::InputContext>, bool)>) {
                    #(<#field_types as ::thrum::__derive::FrameArgument>::captures(bindings);)*
                }
                #[inline]
                fn touch_bindings(bindings: &mut Vec<(Option<::thrum::InputContext>, &'static [::thrum::__derive::TouchBinding])>) {
                    #(<#field_types as ::thrum::__derive::FrameArgument>::touch_bindings(bindings);)*
                }
                #[inline]
                fn actions(maps: &mut Vec<::thrum::__derive::ActionMap>) {
                    #(<#field_types as ::thrum::__derive::FrameArgument>::actions(maps);)*
                }
                #[inline]
                fn columns(columns: &mut Vec<::thrum::__derive::Column>) {
                    #(<#field_types as ::thrum::__derive::FrameArgument>::columns(columns);)*
                }
                #[inline]
                fn needs(needs: &mut Vec<::thrum::__derive::Need>) {
                    #(<#field_types as ::thrum::__derive::FrameArgument>::needs(needs);)*
                }
                #[inline]
                fn item<'__thrum>(
                    scratch: &'__thrum mut Self::Scratch,
                    context: &'__thrum ::thrum::__derive::FrameContext<'_>,
                    cursor: &::thrum::__derive::EventCursor,
                ) -> ::thrum::Result<Self::Item<'__thrum>> {
                    Ok(#construct)
                }
            }
        }
    };
    if frame {
        return Ok(for_a_picture);
    }
    let labels = members.iter().map(|member| quote!(#member).to_string());
    let bounds = takes(quote!(Param));
    let construct = construct(quote!(#name), &data.fields, &members, field_types.iter().zip(&indices).map(|(ty, index)| {
        quote!(<#ty as ::thrum::__derive::Param>::item(&mut state.#index, context))
    }));
    Ok(quote! {
        #for_a_picture
        #[automatically_derived]
        unsafe impl<#lifetime> ::thrum::__derive::Param for #name<#lifetime> #bounds {
            type State = (#(<#field_types as ::thrum::__derive::Param>::State,)*);
            type Item<'__thrum> = #name<'__thrum>;
            #[inline]
            fn describe(name: &str, list: &mut ::thrum::__derive::ParameterList) {
                #(<#field_types as ::thrum::__derive::Param>::describe(&format!("{name}.{}", #labels), list);)*
            }
            #[inline]
            fn read(state: &mut Self::State, context: &::thrum::__derive::ReadContext<'_>) -> ::thrum::Result {
                #(<#field_types as ::thrum::__derive::Param>::read(&mut state.#indices, context)?;)*
                Ok(())
            }
            #[inline]
            fn item<'__thrum>(state: &'__thrum mut Self::State, context: &'__thrum ::thrum::__derive::ReadContext<'_>) -> Self::Item<'__thrum> {
                #construct
            }
            #[inline]
            fn journal(state: &mut Self::State, context: &mut ::thrum::__derive::Context<'_, '_>) -> ::thrum::Result {
                let result = Ok(());
                #(let result = result.and(<#field_types as ::thrum::__derive::Param>::journal(&mut state.#indices, context));)*
                result
            }
            #[inline]
            fn write(state: &mut Self::State, context: &mut ::thrum::__derive::Context<'_, '_>) -> ::thrum::Result {
                #(<#field_types as ::thrum::__derive::Param>::write(&mut state.#indices, context)?;)*
                Ok(())
            }
        }
        #[automatically_derived]
        impl<#lifetime> ::thrum::__derive::ReadOnly for #name<#lifetime>
        #bounds #(#field_types: for<'__thrum> ::thrum::__derive::ReadOnly,)*
        {}
    })
}

/// Decode authored records and check their supported field types.
#[proc_macro_derive(Content, attributes(content))]
pub fn content(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    content::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// Register shared defaults as a game resource.
#[proc_macro_derive(Settings, attributes(slider, toggle, choice, readout, label))]
pub fn settings(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    settings::expand(&input)
        .unwrap_or_else(syn::Error::into_compile_error)
        .into()
}

/// The source build of the SDK's rule and wire derives.
#[doc(hidden)]
#[proc_macro]
pub fn simulation_build(_: TokenStream) -> TokenStream {
    let build = env!("THRUM_SIMULATION_BUILD");
    quote::quote!(#build).into()
}

#[cfg(test)]
mod tests {
    use syn::{ImplItem, Item, parse_quote};

    /// A struct that only a rule can take has the functions of a frame parameter all the same, whose
    /// bounds are never met. The compiler stops with a fault of its own on such a function in the
    /// shared library of an engine or a game, unless it is inline.
    #[test]
    fn no_function_of_a_parameter_struct_goes_into_a_shared_library() {
        let input = parse_quote!(
            struct Doorposts<'t> {
                level: Level3d<'t>,
                used: Emit<'t, Used>,
            }
        );
        let written = super::expand_params(&input).expect("a struct of parameters");
        let file: syn::File = syn::parse2(written).expect("Rust");
        let mut functions = 0;
        for item in &file.items {
            let Item::Impl(item) = item else { continue };
            for own in &item.items {
                let ImplItem::Fn(own) = own else { continue };
                functions += 1;
                let inline = own.attrs.iter().any(|attr| attr.path().is_ident("inline"));
                assert!(inline, "{}", own.sig.ident);
            }
        }
        assert_eq!(functions, 12);
    }
}
