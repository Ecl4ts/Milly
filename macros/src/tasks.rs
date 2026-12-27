//! `#[tasks::loop_]`, `#[tasks::before_loop]`, `#[tasks::after_loop]` and `#[tasks::error]`.

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{
    Attribute, Error, Expr, ExprLit, ExprUnary, Ident, ImplItem, ImplItemFn, ItemFn, ItemImpl, Lit, Path,
    Result, Type, UnOp, Visibility,
};

use crate::args::Args;
use crate::cog;
use crate::command::{attribute_args, last_name};
use crate::func::{Function, prepare, register};

const LOOP_ARGS: &[&str] = &["seconds", "minutes", "hours", "time", "count", "reconnect", "name"];

/// The value of a number that is written out, such as `-5` or `2.5`.
fn number(expr: &Expr) -> Option<f64> {
    match expr {
        Expr::Lit(ExprLit { lit: Lit::Int(value), .. }) => value.base10_parse().ok(),
        Expr::Lit(ExprLit { lit: Lit::Float(value), .. }) => value.base10_parse().ok(),
        Expr::Unary(ExprUnary { op: UnOp::Neg(_), expr, .. }) => number(expr).map(|value| -value),
        Expr::Paren(inner) => number(&inner.expr),
        Expr::Group(inner) => number(&inner.expr),
        _ => None,
    }
}

/// Turns the arguments of `loop_` into `tasks::loop_().seconds(5.0)`. Mistakes that are visible in the
/// source are reported here, everything else when the loop is built.
pub fn options(args: &Args) -> Result<TokenStream> {
    args.finish(LOOP_ARGS, "loop_")?;
    if let Some(extra) = args.positional.first() {
        return Err(Error::new(extra.span(), "`loop_` only takes named arguments, like `seconds = 5.0`"));
    }

    let relative: Vec<_> = [("seconds", 1.0), ("minutes", 60.0), ("hours", 3600.0)]
        .into_iter()
        .filter_map(|(name, factor)| Some((args.get(name)?, factor)))
        .collect();
    if let Some(time) = args.get("time") {
        if !relative.is_empty() {
            return Err(Error::new(time.span(), "Cannot mix explicit time with relative time"));
        }
        if matches!(time, Expr::Array(list) if list.elems.is_empty()) {
            return Err(Error::new(time.span(), "time parameter must not be an empty sequence."));
        }
    }
    let total: Option<f64> = relative.iter().map(|(expr, factor)| Some(number(expr)? * factor)).sum();
    if total.is_some_and(|total| total < 0.0) {
        let culprit = relative.iter().find(|(expr, _)| number(expr).is_some_and(|value| value < 0.0));
        let span = culprit.map_or_else(proc_macro2::Span::call_site, |(expr, _)| expr.span());
        return Err(Error::new(span, "Total number of seconds cannot be less than zero."));
    }
    if let Some(count) = args.get("count")
        && number(count).is_some_and(|count| count <= 0.0)
    {
        return Err(Error::new(count.span(), "count must be greater than 0 or None."));
    }

    let calls = args.named.iter().map(|(name, value)| {
        // Converted one by one, so that a list can mix times with and without a time zone.
        let value = match value {
            Expr::Array(list) if name == "time" => {
                let times = list
                    .elems
                    .iter()
                    .map(|time| quote_spanned!(time.span()=> ::discord::tasks::Time::from(#time)));
                quote!([#(#times),*])
            }
            other => quote!(#other),
        };
        quote_spanned!(value.span()=> .#name(#value))
    });
    Ok(quote!(::discord::tasks::loop_() #(#calls)*))
}

pub fn loop_(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    let options = options(&Args::parse(args)?)?;
    let function = prepare(item, "a loop")?;
    check_params(&function)?;
    let ident = &function.ident;
    let name = plain_name(ident);
    let build = quote!(Loop(|| #options.__build(#name, #ident).map(::discord::tasks::__erase)));
    Ok(register(&function, target, &build))
}

fn plain_name(ident: &Ident) -> String {
    ident.to_string().trim_start_matches("r#").to_owned()
}

fn check_params(function: &Function) -> Result<()> {
    for param in &function.params {
        if let Type::Reference(reference) = &param.ty
            && reference.lifetime.as_ref().is_none_or(|lifetime| lifetime.ident != "static")
        {
            return Err(Error::new(
                param.ty.span(),
                "a loop keeps its arguments between iterations, so it cannot take a reference; \
                 take the value itself",
            ));
        }
    }
    Ok(())
}

/// The variable of a loop while its cog is set up.
fn variable(ident: &Ident) -> Ident {
    format_ident!("__loop_{ident}", span = ident.span())
}

/// The closure that calls a method of the cog, and has the type a loop can tell its arguments from.
fn closure(function: &Function, method: &Ident) -> TokenStream {
    let types: Vec<_> = function.params.iter().map(|param| &param.ty).collect();
    let names: Vec<_> = (0..types.len()).map(|i| format_ident!("__arg{i}")).collect();
    quote!({
        let __this = ::std::sync::Arc::clone(__cog);
        move |#(#names: #types),*| {
            let __this = ::std::sync::Arc::clone(&__this);
            async move { __this.#method(#(#names),*).await }
        }
    })
}

/// What the loops of a cog add to it.
#[derive(Default)]
pub struct Parts {
    names: Vec<Ident>,
    /// Statements that build the loops.
    pub loops: Vec<TokenStream>,
    /// Statements that add the hooks to them.
    pub hooks: Vec<TokenStream>,
    /// The methods that return the loops.
    pub accessors: Vec<TokenStream>,
}

fn is_loop(attr: &Attribute) -> bool {
    last_name(attr) == "loop_"
}

pub fn is_ours(attr: &Attribute) -> bool {
    matches!(last_name(attr).as_str(), "loop_" | "before_loop" | "after_loop")
}

impl Parts {
    pub fn new(block: &ItemImpl) -> Self {
        let names = block.items.iter().filter_map(|item| match item {
            ImplItem::Fn(method) if method.attrs.iter().any(is_loop) => Some(method.sig.ident.clone()),
            _ => None,
        });
        Self { names: names.collect(), ..Self::default() }
    }

    /// Whether the attribute is `error` for a loop, and not for a command of the cog.
    fn is_error(&self, attr: &Attribute) -> bool {
        last_name(attr) == "error"
            && (attr.path().segments.iter().any(|segment| segment.ident == "tasks")
                || attr
                    .parse_args::<Path>()
                    .is_ok_and(|path| path.get_ident().is_some_and(|i| self.names.contains(i))))
    }

    /// Reads a method of a cog if it is a loop or belongs to one.
    pub fn method(&mut self, method: &mut ImplItemFn) -> Result<bool> {
        if let Some(index) = method.attrs.iter().position(is_loop) {
            let attr = method.attrs.remove(index);
            self.loop_(method, &attr)?;
            return Ok(true);
        }
        let Some(index) = method.attrs.iter().position(|attr| is_ours(attr) || self.is_error(attr)) else {
            return Ok(false);
        };
        let attr = method.attrs.remove(index);
        let attribute = last_name(&attr);
        let path = attr.parse_args::<Path>().map_err(|error| missing_loop(&error, &attribute))?;
        let name =
            path.segments.last().map(|segment| &segment.ident).filter(|name| self.names.contains(name));
        let Some(name) = name else {
            return Err(Error::new(path.span(), "this is not a loop of the same cog"));
        };
        let target = Ident::new(&variable(name).to_string(), path.span());
        let function = cog::read(method, "a loop hook")?;
        let closure = closure(&function, &function.ident);
        let attribute = format_ident!("{attribute}");
        self.hooks.push(quote_spanned!(function.ident.span()=> #target.#attribute(#closure);));
        Ok(true)
    }

    fn loop_(&mut self, method: &mut ImplItemFn, attr: &Attribute) -> Result<()> {
        let function = cog::read(method, "a loop")?;
        let options = options(&attribute_args(attr)?)?;
        check_params(&function)?;
        let ident = function.ident.clone();
        let name = plain_name(&ident);
        let variable = variable(&ident);
        let vis = std::mem::replace(&mut method.vis, Visibility::Inherited);
        let docs = method.attrs.iter().filter(|attr| attr.path().is_ident("doc"));
        let types = function.params.iter().map(|param| &param.ty);
        self.accessors.push(quote! {
            #(#docs)*
            #[allow(dead_code)]
            #vis fn #ident(&self) -> ::discord::tasks::Loop<(#(#types,)*)> {
                ::discord::tasks::__cog_loop(self, #name)
            }
        });
        // The same identifier serves as the variable and as the method that holds the body.
        method.sig.ident = variable.clone();
        let closure = closure(&function, &variable);
        self.loops.push(quote! {
            let #variable = #options.__build(#name, #closure)?;
            __definition.loops.push(::discord::tasks::__add_to_cog(&#variable, __cog, #name));
        });
        Ok(())
    }
}

fn missing_loop(error: &Error, attribute: &str) -> Error {
    Error::new(
        error.span(),
        format!("`{attribute}` needs the loop it belongs to, like `#[tasks::{attribute}(heartbeat)]`"),
    )
}

/// `#[tasks::before_loop(heartbeat)]` and the others, which differ only in their name.
pub fn hook(args: TokenStream, item: ItemFn, attribute: &str) -> Result<TokenStream> {
    let task: Path = syn::parse2(args).map_err(|error| missing_loop(&error, attribute))?;
    let function = prepare(item, "a loop hook")?;
    let ident = &function.ident;
    let attach = format_ident!("__{attribute}");
    let attach = quote_spanned!(ident.span()=> ::discord::tasks::#attach(#task, #ident, __loop));
    let registration = quote!(LoopHook(|| ::discord::__private::type_id_of(&#task), |__loop| #attach));
    Ok(register(&function, "None", &registration))
}
