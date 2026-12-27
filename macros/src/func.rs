//! What all function attributes have in common.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote};
use syn::parse::Parser;
use syn::spanned::Spanned;
use syn::visit_mut::{self, VisitMut};
use syn::{
    Attribute, Block, Error, Expr, ExprAsync, ExprClosure, ExprReturn, FnArg, Ident, Item, ItemFn, Lit, Meta,
    Pat, Result, ReturnType, Stmt, Type, parse_quote,
};

/// A parameter, with the attributes this crate understands taken off.
pub struct Param {
    pub name: String,
    pub span: Span,
    pub ty: Type,
    pub attrs: Vec<Attribute>,
}

pub struct Function {
    pub ident: Ident,
    pub params: Vec<Param>,
    /// The doc comment, with paragraphs unwrapped like `inspect.cleandoc` leaves them.
    pub doc: Option<String>,
    /// The function as it will appear in the program.
    pub item: ItemFn,
}

/// Attributes on parameters that belong to this crate and must not reach the compiler.
const PARAM_ATTRS: &[&str] =
    &["default", "rest", "describe", "rename", "choices", "autocomplete", "param", "displayed_default"];

/// Rewrites `return;` into `return Ok(())`, staying out of anything with its own `return`.
struct BareReturns;

impl VisitMut for BareReturns {
    fn visit_expr_return_mut(&mut self, node: &mut ExprReturn) {
        visit_mut::visit_expr_return_mut(self, node);
        if node.expr.is_none() {
            node.expr = Some(parse_quote!(::core::result::Result::Ok(())));
        }
    }
    fn visit_expr_closure_mut(&mut self, _: &mut ExprClosure) {}
    fn visit_expr_async_mut(&mut self, _: &mut ExprAsync) {}
    fn visit_item_mut(&mut self, _: &mut Item) {}
}

/// Gives a function without a return type the type `discord::Result<()>`.
pub fn add_result(output: &mut ReturnType, block: &mut Block) {
    if !matches!(output, ReturnType::Default) {
        return;
    }
    *output = parse_quote!(-> ::discord::Result<()>);
    BareReturns.visit_block_mut(block);
    // The value of the last expression does not matter, like in Python.
    if let Some(Stmt::Expr(_, semi @ None)) = block.stmts.last_mut() {
        *semi = Some(Default::default());
    }
    block.stmts.push(parse_quote!(
        #[allow(unreachable_code, clippy::let_and_return)]
        let __result: ::discord::Result<()> = ::core::result::Result::Ok(());
    ));
    block.stmts.push(Stmt::Expr(parse_quote!(__result), None));
}

/// The text of doc comments.
pub fn doc_comment(attrs: &[Attribute]) -> Option<String> {
    let mut lines = Vec::new();
    for attr in attrs.iter().filter(|attr| attr.path().is_ident("doc")) {
        if let Meta::NameValue(meta) = &attr.meta
            && let Expr::Lit(lit) = &meta.value
            && let Lit::Str(text) = &lit.lit
        {
            let text = text.value();
            lines.extend(text.lines().map(|l| l.strip_prefix(' ').unwrap_or(l).trim_end().to_owned()));
            if text.is_empty() {
                lines.push(String::new());
            }
        }
    }
    let text = lines.join("\n");
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// The last part of a type's path, like `Context` for `commands::Context`.
pub fn type_name(ty: &Type) -> Option<String> {
    match ty {
        Type::Path(path) => path.path.segments.last().map(|segment| segment.ident.to_string()),
        Type::Reference(reference) => type_name(&reference.elem),
        Type::Paren(inner) => type_name(&inner.elem),
        Type::Group(inner) => type_name(&inner.elem),
        _ => None,
    }
}

/// Splits off the parameters and makes the function return a `Result`.
pub fn prepare(mut item: ItemFn, what: &str) -> Result<Function> {
    if item.sig.asyncness.is_none() {
        return Err(Error::new(item.sig.fn_token.span(), format!("{what} must be an `async fn`")));
    }
    if let Some(generic) = item.sig.generics.params.first() {
        return Err(Error::new(generic.span(), format!("{what} cannot be generic")));
    }
    let mut params = Vec::new();
    for (index, input) in item.sig.inputs.iter_mut().enumerate() {
        let FnArg::Typed(input) = input else {
            return Err(Error::new(
                input.span(),
                format!("{what} cannot take `self` here; put it in an `impl` block with `#[commands::cog]`"),
            ));
        };
        let name = match &*input.pat {
            Pat::Ident(pat) => pat.ident.to_string(),
            _ => format_ident!("arg{index}").to_string(),
        };
        let ours = |attr: &Attribute| PARAM_ATTRS.iter().any(|name| attr.path().is_ident(name));
        let attrs = input.attrs.iter().filter(|a| ours(a)).cloned().collect();
        input.attrs.retain(|attr| !ours(attr));
        params.push(Param {
            name: name.trim_start_matches("r#").to_owned(),
            span: input.pat.span(),
            ty: (*input.ty).clone(),
            attrs,
        });
    }
    let doc = doc_comment(&item.attrs);
    add_result(&mut item.sig.output, &mut item.block);
    Ok(Function { ident: item.sig.ident.clone(), params, doc, item })
}

/// Emits the function together with its registration.
pub fn register(function: &Function, target: &str, registration: &TokenStream) -> TokenStream {
    let item = &function.item;
    let ident = &function.ident;
    let target = format_ident!("{target}");
    quote! {
        #item

        const _: () = {
            fn __function() -> ::core::any::TypeId {
                ::discord::__private::type_id_of(&#ident)
            }
            ::discord::__private::inventory::submit! {
                ::discord::__private::Registration {
                    target: ::discord::__private::Target::#target,
                    function: __function,
                    item: ::discord::__private::Item::#registration,
                }
            }
        };
    }
}

/// Emits the function without its broken attribute, so that one mistake causes one error.
pub fn recover(tokens: TokenStream, error: &Error) -> TokenStream {
    let error = error.to_compile_error();
    let Ok(mut item) = syn::parse2::<ItemFn>(tokens) else { return error };
    for input in &mut item.sig.inputs {
        if let FnArg::Typed(input) = input {
            input.attrs.retain(|attr| !PARAM_ATTRS.iter().any(|name| attr.path().is_ident(name)));
        }
    }
    crate::command::take_modifiers(&mut item.attrs);
    crate::app::strip(&mut item.attrs);
    if item.sig.asyncness.is_some() {
        add_result(&mut item.sig.output, &mut item.block);
    }
    quote!(#error #[allow(dead_code)] #item)
}

/// Parses the function an attribute is on.
pub fn parse_item(tokens: &TokenStream, attribute: &str) -> Result<ItemFn> {
    ItemFn::parse_any(tokens.clone())
        .map_err(|error| Error::new(error.span(), format!("`{attribute}` only works on functions")))
}

trait ParseAny: Sized {
    fn parse_any(tokens: TokenStream) -> Result<Self>;
}
impl ParseAny for ItemFn {
    fn parse_any(tokens: TokenStream) -> Result<Self> {
        <ItemFn as syn::parse::Parse>::parse.parse2(tokens)
    }
}
