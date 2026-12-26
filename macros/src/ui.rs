//! `#[ui::view]` and the items inside it.

use proc_macro2::{Ident, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{
    Attribute, Error, Expr, FnArg, ImplItem, ImplItemFn, ItemImpl, Lit, Meta, ReceiverKind, Result,
    ReturnType, Type, parse_quote,
};

use crate::args::Args;
use crate::func::{add_result, type_name};

/// Functions in the block that are hooks and not callbacks.
const HOOKS: &[&str] = &["interaction_check", "on_timeout", "on_error"];

/// The attributes that make items: name, type and arguments.
const ITEMS: &[(&str, &str, &[&str])] =
    &[("button", "Button", &["label", "custom_id", "disabled", "style", "row", "id"])];

fn item_attribute(
    attr: &Attribute,
) -> Option<&'static (&'static str, &'static str, &'static [&'static str])> {
    let name = attr.path().segments.last()?.ident.to_string();
    ITEMS.iter().find(|(item, ..)| *item == name)
}

fn attribute_args(attr: &Attribute) -> Result<Args> {
    match &attr.meta {
        Meta::Path(_) => Args::parse(TokenStream::new()),
        Meta::List(list) => Args::parse(list.tokens.clone()),
        Meta::NameValue(other) => Err(Error::new(other.span(), "expected `(...)`")),
    }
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
    let args = attribute_args(attr)?;
    args.finish(allowed, name)?;
    let what = "a callback";
    check_async(function, what)?;
    let exclusive = is_exclusive(function, what)?;

    let item_type = Ident::new(item_type, attr.path().span());
    let mut build = quote!(::discord::ui::#item_type::new());
    for (key, value) in &args.named {
        let value = match value {
            Some(value) => quote!(#value),
            None => quote!(true),
        };
        build.extend(quote_spanned!(key.span()=> .#key(#value)));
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
            #build.__named(#label),
            |__core: ::std::sync::Arc<::discord::__private::ViewCore<#self_ty>>, __interaction, __item| {
                ::std::boxed::Box::pin(async move {
                    let #binding = __core.#lock().await?;
                    ::discord::__private::IntoHandlerResult::into_handler_result(__state.#ident(#(#call),*).await)
                })
            },
        )
    })
}

/// The method of the trait that forwards to the function the user wrote.
fn hook(function: &ImplItemFn) -> Result<TokenStream> {
    let ident = &function.sig.ident;
    let name = ident.to_string();
    check_async(function, &format!("`{name}`"))?;
    let exclusive = is_exclusive(function, &format!("`{name}`"))?;
    let given = parameters(function).len();
    let (receiver, params, output): (_, &[(&str, TokenStream)], _) = match name.as_str() {
        "interaction_check" => {
            (quote!(&self), &[("interaction", quote!(::discord::Interaction))], quote!(bool))
        }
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
    if exclusive && name != "on_timeout" {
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
    Ok(quote! {
        #[allow(unused_variables)]
        async fn #ident(#receiver, #(#names: #types),*) -> ::discord::Result<#output> {
            let __result = Self::#ident(self, #(#used),*).await;
            #convert
        }
    })
}

pub fn view(args: TokenStream, mut block: ItemImpl) -> Result<TokenStream> {
    let args = Args::parse(args)?;
    args.finish(&["timeout"], "view")?;
    if let Some((path, _)) = &block.trait_ {
        return Err(Error::new(path.span(), "`#[ui::view]` goes on `impl MyView`, without a trait"));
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
            } else if HOOKS.iter().any(|name| function.sig.ident == name) {
                hook(function).map(|def| hooks.push(def))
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
        quote!(fn __timeout() -> ::core::option::Option<::core::time::Duration> { #value })
    });
    let (impl_generics, _, where_clause) = block.generics.split_for_impl();
    let hooks = if errors.is_some() { Vec::new() } else { hooks };
    let items = if errors.is_some() { Vec::new() } else { items };
    Ok(quote! {
        #errors
        #block

        impl #impl_generics ::discord::ui::ViewState for #self_ty #where_clause {
            #timeout
            fn __items() -> ::std::vec::Vec<::discord::__private::ItemDef<Self>> {
                ::std::vec![#(#items),*]
            }
            #(#hooks)*
        }
    })
}

/// Item attributes only mean something inside `#[ui::view]`, which removes them.
pub fn stray(name: &str, span: proc_macro2::Span) -> Error {
    Error::new(span, format!("`#[ui::{name}]` only works on functions in an `impl` block with `#[ui::view]`"))
}
