//! `#[ui::view]`, `#[ui::modal]` and the items inside them.

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{
    Attribute, Data, DataStruct, DeriveInput, Error, Expr, Fields, FnArg, ImplItem, ImplItemFn, ItemImpl,
    Lit, Meta, ReceiverKind, Result, ReturnType, Type, parse_quote,
};

use crate::args::Args;
use crate::command::attribute_args;
use crate::func::{add_result, type_name};

/// What the `impl` block is for.
#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    View,
    Modal,
}

impl Kind {
    /// Functions in the block that are hooks and not callbacks.
    fn hooks(self) -> &'static [&'static str] {
        match self {
            Self::View => &["interaction_check", "on_timeout", "on_error"],
            Self::Modal => &["interaction_check", "on_timeout", "on_error", "on_submit"],
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::View => "view",
            Self::Modal => "modal",
        }
    }
}

/// The attributes that make items: name, type and arguments.
const ITEMS: &[(&str, &str, &[&str])] = &[
    ("button", "Button", &["label", "custom_id", "disabled", "style", "emoji", "row", "id", "parent"]),
    (
        "select",
        "Select",
        &[
            "cls",
            "options",
            "channel_types",
            "placeholder",
            "custom_id",
            "min_values",
            "max_values",
            "disabled",
            "default_values",
            "row",
            "id",
            "parent",
        ],
    ),
];

fn item_attribute(
    attr: &Attribute,
) -> Option<&'static (&'static str, &'static str, &'static [&'static str])> {
    let name = attr.path().segments.last()?.ident.to_string();
    ITEMS.iter().find(|(item, ..)| *item == name)
}

/// `timeout = 60`, `timeout = 1.5` or `timeout = None`.
fn timeout(expr: &Expr) -> TokenStream {
    match expr {
        Expr::Path(path) if path.path.is_ident("None") => quote!(::core::option::Option::None),
        Expr::Lit(lit) if matches!(lit.lit, Lit::Int(_)) => {
            quote_spanned!(expr.span()=> ::core::option::Option::Some(::core::time::Duration::from_secs(#expr)))
        }
        other => {
            quote_spanned!(other.span()=> ::core::option::Option::Some(::core::time::Duration::from_secs_f64(#other)))
        }
    }
}

/// Whether the function takes `&mut self`; an error if it takes no reference to `self`.
fn is_exclusive(function: &ImplItemFn, what: &str) -> Result<bool> {
    match function.sig.receiver().map(|receiver| &receiver.kind) {
        Some(ReceiverKind::Reference(_, _, mutability)) => Ok(mutability.is_some()),
        _ => Err(Error::new(function.sig.ident.span(), format!("{what} must take `&self` or `&mut self`"))),
    }
}

/// The parameters after `self`.
fn parameters(function: &ImplItemFn) -> Vec<&Type> {
    let typed = function.sig.inputs.iter().filter_map(|input| match input {
        FnArg::Typed(input) => Some(&*input.ty),
        FnArg::Receiver(_) => None,
    });
    typed.collect()
}

fn check_async(function: &ImplItemFn, what: &str) -> Result<()> {
    match function.sig.asyncness {
        Some(_) => Ok(()),
        None => Err(Error::new(function.sig.fn_token.span(), format!("{what} must be an `async fn`"))),
    }
}

/// One item with its callback, as an `ItemDef`.
fn item(function: &ImplItemFn, attr: &Attribute, self_ty: &Type) -> Result<TokenStream> {
    let Some((name, item_type, allowed)) = item_attribute(attr) else {
        return Err(Error::new(attr.span(), "unknown item"));
    };
    let mut args = attribute_args(attr)?;
    args.name_flags(&["disabled"]);
    args.finish(allowed, name)?;
    let what = "a callback";
    check_async(function, what)?;
    let exclusive = is_exclusive(function, what)?;

    let item_type = Ident::new(item_type, attr.path().span());
    let mut build = quote!(::discord::ui::#item_type::new());
    if let Some(cls) = args.get("cls") {
        build = quote!(<#cls>::new());
    }
    let mut parent = None;
    for (key, value) in &args.named {
        if key == "parent" {
            parent = Some(quote_spanned!(value.span()=> .__parent(&self.#value)));
        } else if key != "cls" {
            build.extend(quote_spanned!(key.span()=> .#key(#value)));
        }
    }

    let ident = &function.sig.ident;
    let label = ident.to_string();
    let mut call = Vec::new();
    for ty in parameters(function) {
        call.push(if type_name(ty).as_deref() == Some("Interaction") {
            quote_spanned!(ty.span()=> __interaction.clone())
        } else {
            quote_spanned!(ty.span()=> <#ty as ::discord::__private::FromItem>::from_item(&__item)?)
        });
    }
    let (lock, binding) = if exclusive { ("write", quote!(mut __state)) } else { ("read", quote!(__state)) };
    let lock = format_ident!("{lock}");
    Ok(quote! {
        ::discord::__private::ItemDef::new(
            ::discord::__private::NamedItem::named(#build, #label),
            |__core: ::std::sync::Arc<::discord::__private::ViewCore<#self_ty>>, __interaction, __item| {
                ::std::boxed::Box::pin(async move {
                    let #binding = __core.#lock().await?;
                    ::discord::__private::IntoHandlerResult::into_handler_result(__state.#ident(#(#call),*).await)
                })
            },
        )
        #parent
    })
}

/// The method of the trait that forwards to the function the user wrote.
fn hook(function: &ImplItemFn, kind: Kind) -> Result<TokenStream> {
    let ident = &function.sig.ident;
    let name = ident.to_string();
    check_async(function, &format!("`{name}`"))?;
    let exclusive = is_exclusive(function, &format!("`{name}`"))?;
    let given = parameters(function).len();
    let (receiver, params, output): (_, &[(&str, TokenStream)], _) = match name.as_str() {
        "interaction_check" => {
            (quote!(&self), &[("interaction", quote!(::discord::Interaction))], quote!(bool))
        }
        "on_error" if kind == Kind::Modal => (
            quote!(&self),
            &[("interaction", quote!(::discord::Interaction)), ("error", quote!(::discord::Error))],
            quote!(()),
        ),
        "on_submit" => (quote!(&mut self), &[("interaction", quote!(::discord::Interaction))], quote!(())),
        "on_error" => (
            quote!(&self),
            &[
                ("interaction", quote!(::discord::Interaction)),
                ("error", quote!(::discord::Error)),
                ("item", quote!(::discord::ui::Item)),
            ],
            quote!(()),
        ),
        _ => (quote!(&mut self), &[], quote!(())),
    };
    if exclusive && !matches!(name.as_str(), "on_timeout" | "on_submit") {
        return Err(Error::new(
            ident.span(),
            format!("`{name}` must take `&self`, because callbacks may be running"),
        ));
    }
    if given > params.len() {
        let names: Vec<_> = params.iter().map(|(name, _)| *name).collect();
        return Err(Error::new(ident.span(), format!("`{name}` takes `{}`", names.join("`, `"))));
    }
    let names: Vec<_> = params.iter().map(|(name, _)| format_ident!("{name}")).collect();
    let types = params.iter().map(|(_, ty)| ty);
    let used = &names[..given];
    let convert = if name == "interaction_check" {
        quote!(::core::convert::Into::<::discord::__private::CheckResult>::into(__result).0)
    } else {
        quote!(::discord::__private::IntoHandlerResult::into_handler_result(__result))
    };
    let method = match (kind, name.as_str()) {
        (Kind::Modal, "on_error") => format_ident!("__on_modal_error"),
        _ => ident.clone(),
    };
    Ok(quote! {
        #[allow(unused_variables)]
        async fn #method(#receiver, #(#names: #types),*) -> ::discord::Result<#output> {
            let __result = Self::#ident(self, #(#used),*).await;
            #convert
        }
    })
}

pub fn view(args: TokenStream, mut block: ItemImpl, kind: Kind) -> Result<TokenStream> {
    let args = Args::parse(args)?;
    let allowed: &[_] = if kind == Kind::Modal { &["title", "timeout", "custom_id"] } else { &["timeout"] };
    args.finish(allowed, kind.name())?;
    if let Some((path, _)) = &block.trait_ {
        let message = format!("`#[ui::{}]` goes on `impl MyType`, without a trait", kind.name());
        return Err(Error::new(path.span(), message));
    }
    let self_ty = block.self_ty.clone();
    let (mut items, mut hooks) = (Vec::new(), Vec::new());
    let mut errors: Option<Error> = None;
    for entry in &mut block.items {
        let ImplItem::Fn(function) = entry else { continue };
        let mut is_item = false;
        let result =
            if let Some(index) = function.attrs.iter().position(|attr| item_attribute(attr).is_some()) {
                is_item = true;
                let attr = function.attrs.remove(index);
                item(function, &attr, &self_ty).map(|def| items.push(def))
            } else if kind.hooks().iter().any(|name| function.sig.ident == name) {
                hook(function, kind).map(|def| hooks.push(def))
            } else {
                continue;
            };
        if is_item {
            // The signature is prescribed, so an unused parameter is not worth a warning.
            for input in &mut function.sig.inputs {
                if let FnArg::Typed(input) = input {
                    input.attrs.push(parse_quote!(#[allow(unused_variables)]));
                }
            }
        }
        match (&mut errors, result) {
            (None, Err(error)) => errors = Some(error),
            (Some(errors), Err(error)) => errors.combine(error),
            (_, Ok(())) => {}
        }
        if function.sig.ident != "interaction_check" || !matches!(function.sig.output, ReturnType::Default) {
            add_result(&mut function.sig.output, &mut function.block);
        }
    }
    let errors = errors.map(|error| error.to_compile_error());
    let timeout = args.get("timeout").map(|expr| {
        let value = timeout(expr);
        quote! {
            fn __timeout() -> ::core::option::Option<::core::option::Option<::core::time::Duration>> {
                ::core::option::Option::Some(#value)
            }
        }
    });
    let texts =
        [("title", "__title"), ("custom_id", "__custom_id")].into_iter().filter_map(|(name, method)| {
            let value = args.get(name)?;
            let method = format_ident!("{method}");
            Some(quote! {
                fn #method() -> ::core::option::Option<&'static str> {
                    ::core::option::Option::Some(#value)
                }
            })
        });
    let (impl_generics, _, where_clause) = block.generics.split_for_impl();
    let hooks = if errors.is_some() { Vec::new() } else { hooks };
    let items = if errors.is_some() { Vec::new() } else { items };
    Ok(quote! {
        #errors
        #block

        impl #impl_generics ::discord::ui::ViewState for #self_ty #where_clause {
            #timeout
            #(#texts)*
            fn __fields(&self) -> ::std::vec::Vec<::discord::ui::Item> {
                #[allow(unused_imports)]
                use ::discord::__private::NoFields as _;
                ::discord::__private::Fields(self).fields()
            }
            fn __items(&self) -> ::std::vec::Vec<::discord::__private::ItemDef<Self>> {
                ::std::vec![#(#items),*]
            }
            #(#hooks)*
        }
    })
}

/// `#[derive(ui::Items)]`: the fields that are items, and `Default` if `#[item(..)]` says how to make them.
pub fn items(input: DeriveInput) -> Result<TokenStream> {
    let Data::Struct(DataStruct { fields: Fields::Named(fields), .. }) = &input.data else {
        return Err(Error::new(
            input.ident.span(),
            "`Items` can only be derived for structs with named fields",
        ));
    };
    let mut values = Vec::new();
    let mut listed = Vec::new();
    for field in &fields.named {
        let Some(name) = &field.ident else { continue };
        let Some(attr) = field.attrs.iter().find(|attr| attr.path().is_ident("item")) else {
            values.push((name, quote!(::core::default::Default::default())));
            continue;
        };
        let (key, ty) = (name.to_string(), &field.ty);
        listed.push(quote_spanned!(ty.span()=>
            ::discord::ui::IntoItem::into_item(
                <#ty as ::discord::__private::NamedItem>::named(::core::clone::Clone::clone(&self.#name), #key)
            )
        ));
        if !matches!(attr.meta, Meta::Path(_)) {
            let value: Expr = attr.parse_args()?;
            if let Expr::Assign(assign) = &value {
                let message = "`#[item(..)]` takes the item itself, such as `#[item(TextInput::new().label(\"Name\"))]`";
                return Err(Error::new_spanned(assign, message));
            }
            values.push((name, quote!(#value)));
        }
    }
    if listed.is_empty() {
        let message = "mark the fields that are items with `#[item]` or `#[item(TextInput::new())]`";
        return Err(Error::new(input.ident.span(), message));
    }
    let ident = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    // With a bare `#[item]` the struct is built by hand.
    let default = (values.len() == fields.named.len()).then(|| {
        let (names, values): (Vec<_>, Vec<_>) = values.into_iter().unzip();
        let types = fields.named.iter().map(|field| &field.ty);
        quote! {
            impl #impl_generics ::core::default::Default for #ident #ty_generics #where_clause {
                fn default() -> Self {
                    #(let #names: #types = #values;)*
                    Self { #(#names),* }
                }
            }
        }
    });
    Ok(quote! {
        #default
        impl #impl_generics ::discord::ui::Items for #ident #ty_generics #where_clause {
            fn items(&self) -> ::std::vec::Vec<::discord::ui::Item> {
                ::std::vec![#(#listed),*]
            }
        }
    })
}

/// Item attributes only mean something inside `#[ui::view]`, which removes them.
pub fn stray(name: &str, span: proc_macro2::Span) -> Error {
    Error::new(span, format!("`#[ui::{name}]` only works on functions in an `impl` block with `#[ui::view]`"))
}
