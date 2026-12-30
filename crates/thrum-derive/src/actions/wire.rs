//! Action packet layout and sampling share one order. The schema follows the
//! declaration, while packets put device fields before sent values.

use proc_macro2::{Ident, TokenStream as Tokens};
use quote::quote;
use syn::Type;

#[derive(Default)]
pub(crate) struct Wire<'a> {
    written: Vec<Field<'a>>,
}

struct Field<'a> {
    name: &'a Ident,
    ty: &'a Type,
    device: Option<Limits>,
}

struct Limits {
    aim: Tokens,
    zoom: Tokens,
}

impl Field<'_> {
    fn bytes(&self) -> Tokens {
        let ty = self.ty;
        if self.device.is_some() {
            quote!(<#ty as ::thrum::__derive::ActionField>::ACTION_BYTES)
        } else {
            quote!(<#ty as ::thrum::Data>::MAX_ENCODED_BYTES)
        }
    }

    fn bits(&self) -> Tokens {
        let ty = self.ty;
        if self.device.is_some() {
            quote!(<#ty as ::thrum::__derive::ActionField>::AXIS_BITS)
        } else {
            quote!(0)
        }
    }

    fn slot(&self) -> Tokens {
        let (name, ty) = (self.name, self.ty);
        let (bits, bytes) = (self.bits(), self.bytes());
        quote!((stringify!(#name), <#ty as ::thrum::Data>::SCHEMA_ID, #bits, #bytes))
    }

    fn original(&self) -> Tokens {
        let ty = self.ty;
        if self.device.is_some() {
            let bytes = self.bytes();
            quote!(::thrum::__derive::OriginalField::bound(#bytes))
        } else {
            quote!(::thrum::__derive::OriginalField::sent::<#ty>())
        }
    }

    fn former_schema(&self) -> Tokens {
        let ty = self.ty;
        quote!(<#ty as ::thrum::Data>::FORMER_SCHEMA_ID)
    }
}

impl<'a> Wire<'a> {
    pub(crate) fn bind(&mut self, name: &'a Ident, ty: &'a Type, aim: Tokens, zoom: Tokens) {
        self.written.push(Field {
            name,
            ty,
            device: Some(Limits { aim, zoom }),
        });
    }

    pub(crate) fn send(&mut self, name: &'a Ident, ty: &'a Type) {
        self.written.push(Field {
            name,
            ty,
            device: None,
        });
    }

    pub(crate) fn implementation(&self, name: &Ident, dev: &Tokens) -> Tokens {
        let wire_roles = self
            .written
            .iter()
            .map(|field| u128::from(field.device.is_none()));
        let action_bytes = self.written.iter().map(Field::bytes);

        let (bound, sent): (Vec<_>, Vec<_>) = self
            .written
            .iter()
            .partition(|field| field.device.is_some());
        let action_fields: Vec<_> = bound.iter().map(|field| field.name).collect();
        let sent_fields: Vec<_> = sent.iter().map(|field| field.name).collect();
        let axis_bits = bound.iter().map(|field| field.bits());
        // Every column describes the same packet positions, including on reload.
        let column = |emit: fn(&Field<'a>) -> Tokens| {
            let devices = bound.iter().copied().map(emit);
            let values = sent.iter().copied().map(emit);
            quote!(&[#(#devices,)* #(#values),*])
        };
        let slots = column(Field::slot);
        let original = column(Field::original);
        let former = column(Field::former_schema);
        let controls = self
            .written
            .iter()
            .filter_map(|field| field.device.as_ref());
        let limits = controls.clone().map(|limits| &limits.aim);
        let zoom_limits = controls.map(|limits| &limits.zoom);

        quote! {
            impl ::thrum::Actions for #name {
                const WIRE_SCHEMA: u128 = ::thrum::__derive::schema_id(
                    "action wire", &[<Self as ::thrum::Data>::SCHEMA_ID, #(#wire_roles),*],
                );
                const AXIS_BITS: usize = 0_usize #(.saturating_add(#axis_bits))*;
                const ACTION_BYTES: usize = 0_usize #(.saturating_add(#action_bytes))*;
                const SLOTS: &'static [(&'static str, u128, usize, usize)] =
                    #slots;
                const ORIGINAL_FIELDS: &'static [::thrum::__derive::OriginalField] =
                    #original;
                const FORMER_VALUES: &'static [u128] =
                    #former;

                #dev
                fn pack(&self, output: &mut ::thrum::__derive::InputCursor<'_>) {
                    #(::thrum::__derive::ActionField::pack(&self.#action_fields, output);)*
                    #(output.put_sent(&self.#sent_fields);)*
                }
                fn unpack(&mut self, input: &mut ::thrum::__derive::InputCursor<'_>) {
                    #(::thrum::__derive::ActionField::unpack(&mut self.#action_fields, input);)*
                    #(self.#sent_fields = input.take_sent();)*
                }
                fn admit(&mut self, sample: &Self, last: &mut Self, admission: ::thrum::__derive::InputAdmission) {
                    #(::thrum::__derive::ActionField::admit(&mut self.#action_fields, &sample.#action_fields, &mut last.#action_fields, admission);)*
                    #(::thrum::__derive::ActionField::limit(&mut self.#action_fields, #limits);)*
                    #(::thrum::__derive::ActionField::limit_zoom(&mut self.#action_fields, #zoom_limits);)*
                    if matches!(admission, ::thrum::__derive::InputAdmission::Sample | ::thrum::__derive::InputAdmission::Bot) {
                        #(::core::clone::Clone::clone_from(&mut self.#sent_fields, &sample.#sent_fields);)*
                    }
                }
                fn finish_sample(&mut self) {
                    #(::thrum::__derive::ActionField::finish_sample(&mut self.#action_fields);)*
                }
                fn resume_sample(&mut self, admitted: &Self, last: &Self) {
                    #(::thrum::__derive::ActionField::resume_sample(&mut self.#action_fields, &admitted.#action_fields, &last.#action_fields);)*
                    #(::core::clone::Clone::clone_from(&mut self.#sent_fields, &admitted.#sent_fields);)*
                }
                fn combine_controls(&mut self, controls: &Self) {
                    #(::thrum::__derive::ActionField::combine_controls(&mut self.#action_fields, &controls.#action_fields);)*
                }
                fn changed_by_a_press(&self) -> bool {
                    false #(|| ::thrum::__derive::ActionField::changed_by_a_press(&self.#action_fields))*
                }
            }
        }
    }
}
