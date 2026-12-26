//! `#[bot::command]` and `#[bot::error]`.

use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Attribute, Error, Expr, ExprLit, ItemFn, Lit, LitStr, Path, Result};

use crate::args::{Args, lit_str};
use crate::func::{Function, Param, prepare, register, type_name};

const COMMAND_ARGS: &[&str] = &["name", "aliases", "help"];

fn attr_expr(attr: &Attribute) -> Result<Expr> {
    attr.parse_args::<Expr>().map_err(|error| {
        let name = attr.path().to_token_stream();
        Error::new(error.span(), format!("`#[{name}(...)]` needs a value"))
    })
}

/// How a default is shown in help: strings without quotes, everything else as written.
fn displayed(expr: &Expr) -> String {
    match expr {
        Expr::Lit(ExprLit { lit: Lit::Str(text), .. }) => text.value(),
        other => other.to_token_stream().to_string(),
    }
}

/// `Parameter::new::<T>("name")` with everything its attributes say.
fn parameter(param: &Param, is_last: bool) -> Result<TokenStream> {
    let Param { name, ty, attrs, .. } = param;
    let mut out = quote_spanned!(ty.span()=> ::discord::ext::commands::Parameter::new::<#ty>(#name));
    for attr in attrs {
        let ident = attr.path().get_ident().map(ToString::to_string).unwrap_or_default();
        match ident.as_str() {
            "rest" => {
                if !is_last {
                    return Err(Error::new(
                        attr.span(),
                        "`#[rest]` must be on the last parameter, because it takes everything that is left",
                    ));
                }
                out.extend(quote!(.rest()));
            }
            "default" => {
                let expr = attr_expr(attr)?;
                let shown = displayed(&expr);
                let value = match &expr {
                    Expr::Closure(closure) => quote_spanned!(expr.span()=> #closure),
                    Expr::Lit(ExprLit { lit: Lit::Str(text), .. }) => {
                        quote_spanned!(expr.span()=> |_| -> #ty { ::core::convert::Into::into(#text) })
                    }
                    other => quote_spanned!(expr.span()=> |_| -> #ty { #other }),
                };
                out.extend(quote!(.default::<#ty>(#value, #shown)));
            }
            "describe" => {
                let text = lit_str(&attr_expr(attr)?, "describe")?;
                out.extend(quote!(.description(#text)));
            }
            "rename" => {
                let text = lit_str(&attr_expr(attr)?, "rename")?;
                out.extend(quote!(.displayed_name_as(#text)));
            }
            other => {
                return Err(Error::new(
                    attr.span(),
                    format!("`#[{other}]` does not work on prefix commands"),
                ));
            }
        }
    }
    Ok(out)
}

fn check_context(function: &Function, what: &str) -> Result<()> {
    match function.params.first() {
        None => Err(Error::new(
            function.item.sig.paren_token.span.join(),
            format!("the first parameter of {what} must be `ctx: Context`"),
        )),
        Some(first) if type_name(&first.ty).as_deref() != Some("Context") => {
            Err(Error::new(first.ty.span(), format!("the first parameter of {what} must be `ctx: Context`")))
        }
        Some(_) => Ok(()),
    }
}

pub fn command(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    let args = Args::parse(args)?;
    args.finish(COMMAND_ARGS, "command")?;
    let function = prepare(item, "a command")?;
    check_context(&function, "a command")?;

    let ident = &function.ident;
    let name = args
        .string_or_positional("name")?
        .unwrap_or_else(|| LitStr::new(ident.to_string().trim_start_matches("r#"), ident.span()));
    let aliases = args.strings("aliases")?;
    let help = args.string("help")?.map(|text| text.value()).or_else(|| function.doc.clone());
    let help = match help {
        Some(text) => quote!(::core::option::Option::Some(#text)),
        None => quote!(::core::option::Option::None),
    };

    let params = &function.params[1..];
    let mut described = Vec::new();
    for (index, param) in params.iter().enumerate() {
        described.push(parameter(param, index + 1 == params.len())?);
    }
    let values: Vec<_> = (0..params.len()).map(|i| format_ident!("__value{i}")).collect();
    let types = params.iter().map(|param| &param.ty);
    let build = quote!(Command(|| {
        ::discord::ext::commands::Command::__new(
            #name,
            ::discord::__private::type_id_of(&#ident),
            |__ctx: ::discord::ext::commands::Context, mut __args: ::discord::__private::Arguments| async move {
                #( let #values = __args.take::<#types>()?; )*
                ::discord::__private::IntoHandlerResult::into_handler_result(#ident(__ctx, #(#values),*).await)
            },
            ::std::vec![#(#described),*],
            #help,
            &[#(#aliases),*],
        )
    }));
    Ok(register(&function, target, &build))
}

/// `#[bot::error(ping)]`: handles the errors of one command.
pub fn error(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    let command: Path = syn::parse2(args).map_err(|error| {
        Error::new(
            error.span(),
            "`error` needs the command whose errors to handle, like `#[bot::error(ping)]`",
        )
    })?;
    let function = prepare(item, "an error handler")?;
    check_context(&function, "an error handler")?;
    if let Some(extra) = function.params.get(2) {
        return Err(Error::new(
            extra.span,
            "an error handler takes `ctx: Context` and `error: CommandError`",
        ));
    }
    let ident = &function.ident;
    let error = function.params.get(1).map(|param| quote_spanned!(param.ty.span()=> , __error));
    let handler = quote!(CommandError(
        || ::discord::__private::type_id_of(&#command),
        || ::std::sync::Arc::new(|__ctx, __error| ::std::boxed::Box::pin(async move {
            ::discord::__private::IntoHandlerResult::into_handler_result(#ident(__ctx #error).await)
        })),
    ));
    Ok(register(&function, target, &handler))
}
