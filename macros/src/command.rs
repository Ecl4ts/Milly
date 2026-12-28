//! `#[bot::command]`, `#[bot::group]`, the attributes below them, and `#[bot::error]`.

use proc_macro2::TokenStream;
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Attribute, Error, Expr, ExprLit, Ident, ItemFn, Lit, LitStr, Meta, Path, Result, parse_quote};

use crate::app::{self, is_app};
use crate::args::{Args, lit_str};
use crate::events;
use crate::func::{Function, Param, parse_item, prepare, register, type_name};

/// The attributes that make a command.
const COMMANDS: &[&str] = &["command", "group", "hybrid_command", "hybrid_group"];

/// The attributes that add something to the command below which they are.
const MODIFIERS: &[&str] = &[
    "check",
    "check_any",
    "has_role",
    "has_any_role",
    "bot_has_role",
    "bot_has_any_role",
    "has_permissions",
    "bot_has_permissions",
    "has_guild_permissions",
    "bot_has_guild_permissions",
    "dm_only",
    "guild_only",
    "is_owner",
    "is_nsfw",
    "cooldown",
    "dynamic_cooldown",
    "max_concurrency",
    "before_invoke",
    "after_invoke",
];

const FLAGS: &[&str] =
    &["enabled", "hidden", "rest_is_raw", "require_var_positional", "ignore_extra", "cooldown_after_parsing"];
const GROUP_FLAGS: &[&str] = &["invoke_without_command", "case_insensitive"];
/// The arguments of `command` that are neither flags nor about its place.
const VALUES: &[&str] = &["aliases", "help", "brief", "usage", "description", "extras"];

pub fn last_name(attr: &Attribute) -> String {
    attr.path().segments.last().map(|segment| segment.ident.to_string()).unwrap_or_default()
}

pub fn is_command(attr: &Attribute) -> bool {
    !is_app(attr) && COMMANDS.contains(&last_name(attr).as_str())
}

pub fn is_modifier(attr: &Attribute) -> bool {
    !is_app(attr) && MODIFIERS.contains(&last_name(attr).as_str())
}

pub fn is_hybrid(attr: &Attribute) -> bool {
    is_command(attr) && last_name(attr).starts_with("hybrid")
}

/// Takes the attributes that belong to the command off the function.
pub fn take_modifiers(attrs: &mut Vec<Attribute>) -> Vec<Attribute> {
    attrs.extract_if(.., |attr| is_modifier(attr)).collect()
}

pub fn attribute_args(attr: &Attribute) -> Result<Args> {
    match &attr.meta {
        Meta::Path(_) => Args::parse(TokenStream::new()),
        Meta::List(list) => Args::parse(list.tokens.clone()),
        Meta::NameValue(other) => Err(Error::new(other.span(), "expected `(...)`")),
    }
}

/// An attribute such as `#[commands::guild_only]` that is above `#[bot::command]` and so is expanded
/// first. Moves it and its neighbours below, where `command` reads them.
pub fn modifier(name: &str, args: TokenStream, item: &TokenStream) -> Result<TokenStream> {
    let ident = format_ident!("{name}");
    move_modifier(
        parse_quote!(#[#ident(#args)]),
        item,
        is_command,
        is_modifier,
        "a command, so it goes below `#[bot::command]` or `#[commands::command]`",
    )
}

pub fn move_modifier(
    attr: Attribute,
    item: &TokenStream,
    is_command: fn(&Attribute) -> bool,
    is_modifier: fn(&Attribute) -> bool,
    what: &str,
) -> Result<TokenStream> {
    let name = last_name(&attr);
    let mut function = parse_item(item, &name)?;
    let Some(command) = function.attrs.iter().position(is_command) else {
        return Err(Error::new(proc_macro2::Span::call_site(), format!("`{name}` changes {what}")));
    };
    let mut moved = vec![attr];
    let mut index = 0;
    for _ in 0..command {
        if is_modifier(&function.attrs[index]) {
            moved.push(function.attrs.remove(index));
        } else {
            index += 1;
        }
    }
    function.attrs.splice(index + 1..index + 1, moved);
    Ok(function.into_token_stream())
}

pub fn attr_expr(attr: &Attribute) -> Result<Expr> {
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

/// `Author`, `CurrentChannel` and `CurrentGuild`, which take the value from the message.
fn is_context_default(expr: &Expr) -> bool {
    let Expr::Path(path) = expr else { return false };
    let last = path.path.segments.last().map(|segment| segment.ident.to_string());
    matches!(last.as_deref(), Some("Author" | "CurrentChannel" | "CurrentGuild"))
}

/// `Parameter::new::<T>("name")` with everything its attributes say.
fn parameter(param: &Param, is_last: bool, is_hybrid: bool) -> Result<TokenStream> {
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
                if is_context_default(&expr) {
                    out.extend(quote_spanned!(expr.span()=> .context_default::<#ty, _>(#expr)));
                    continue;
                }
                let shown = displayed(&expr);
                let value = crate::derives::default_value(&expr, ty);
                out.extend(quote!(.default::<#ty>(#value, #shown)));
            }
            // These are about the slash command.
            "choices" | "autocomplete" if is_hybrid => {}
            "describe" | "rename" | "displayed_default" => {
                let text = match attr_expr(attr)? {
                    // It can be a `locale_str`.
                    text if is_hybrid && ident != "displayed_default" => {
                        quote_spanned!(text.span()=> &::discord::app_commands::locale_str::from(#text).message)
                    }
                    text => lit_str(&text, &ident)?.into_token_stream(),
                };
                out.extend(match ident.as_str() {
                    "describe" => quote!(.description(#text)),
                    "rename" => quote!(.displayed_name_as(#text)),
                    _ => quote!(.displayed_default_as(#text)),
                });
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

pub fn check_context(function: &Function, what: &str) -> Result<()> {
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

/// The function that generated code calls: a free function, or a method of a cog with `__this`.
#[derive(Clone, Copy)]
pub enum Callee<'a> {
    Function(&'a Ident),
    Method(&'a Ident),
}

impl Callee<'_> {
    /// `function(` or `Self::method(&__this, `, without the closing part.
    pub fn call(self, args: &[TokenStream]) -> TokenStream {
        match self {
            Self::Function(ident) => quote!(#ident(#(#args),*)),
            Self::Method(ident) => quote!(Self::#ident(&__this, #(#args),*)),
        }
    }

    /// Lets every call of a closure have its own handle on the cog.
    pub fn capture(self) -> TokenStream {
        match self {
            Self::Function(_) => TokenStream::new(),
            Self::Method(_) => quote!(let __this = ::std::sync::Arc::clone(&__this);),
        }
    }
}

/// `before_invoke` and the like, as a `Hook`.
pub fn hook(function: &Function, callee: Callee<'_>) -> Result<TokenStream> {
    check_context(function, "a hook")?;
    if let Some(extra) = function.params.get(1) {
        return Err(Error::new(extra.span, "a hook only takes `ctx: Context`"));
    }
    let call = callee.call(&[quote!(__ctx)]);
    let capture = callee.capture();
    Ok(quote!(::std::sync::Arc::new(move |__ctx| {
        #capture
        ::std::boxed::Box::pin(async move {
            ::discord::__private::IntoHandlerResult::into_handler_result(#call.await)
        })
    })))
}

/// The handler of a command's errors.
pub fn error_handler(function: &Function, callee: Callee<'_>) -> Result<TokenStream> {
    check_context(function, "an error handler")?;
    if let Some(extra) = function.params.get(2) {
        return Err(Error::new(
            extra.span,
            "an error handler takes `ctx: Context` and `error: CommandError`",
        ));
    }
    let mut args = vec![quote!(__ctx)];
    args.extend(function.params.get(1).map(|param| quote_spanned!(param.ty.span()=> __error)));
    let call = callee.call(&args);
    let capture = callee.capture();
    Ok(quote!(::std::sync::Arc::new(move |__ctx, __error| {
        #capture
        ::std::boxed::Box::pin(async move {
            ::discord::__private::IntoHandlerResult::into_handler_result(#call.await)
        })
    })))
}

/// `manage_messages, kick_members = false` as a `PermissionOverwrite`.
pub fn permissions(args: &Args) -> Result<TokenStream> {
    let mut out = quote!(::discord::PermissionOverwrite::new());
    for expr in &args.positional {
        match expr {
            Expr::Path(path) if path.path.get_ident().is_some() => {
                out.extend(quote_spanned!(expr.span()=> .#path(true)));
            }
            _ => {
                return Err(Error::new(
                    expr.span(),
                    "expected the names of permissions, like `manage_messages, kick_members = false`",
                ));
            }
        }
    }
    for (name, value) in &args.named {
        out.extend(quote_spanned!(name.span()=> .#name(#value)));
    }
    Ok(out)
}

/// The arguments of an attribute in the order of the names, given by position or by name.
pub fn ordered(args: &Args, names: &[&str], required: usize, attr: &Attribute) -> Result<Vec<Option<Expr>>> {
    let attribute = last_name(attr);
    args.finish(names, &attribute)?;
    if let Some(extra) = args.positional.get(names.len()) {
        return Err(Error::new(extra.span(), format!("`{attribute}` takes `{}`", names.join("`, `"))));
    }
    let values: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(i, name)| args.positional.get(i).or_else(|| args.get(name)).cloned())
        .collect();
    match values.iter().take(required).position(Option::is_none) {
        Some(missing) => {
            Err(Error::new(attr.span(), format!("`{attribute}` needs the argument `{}`", names[missing])))
        }
        None => Ok(values),
    }
}

/// What an attribute below `#[command]` does to `__command`.
fn modify(attr: &Attribute) -> Result<TokenStream> {
    let args = attribute_args(attr)?;
    let name = last_name(attr);
    let function = Ident::new(&name, attr.path().span());
    let positional = &args.positional;
    let commands = quote!(::discord::ext::commands);
    let bucket = |type_: &Option<Expr>| match type_ {
        Some(type_) => quote!(#type_),
        None => quote!(#commands::BucketType::Default),
    };
    Ok(match name.as_str() {
        "check" => {
            let [Some(predicate)] = &ordered(&args, &["predicate"], 1, attr)?[..] else { unreachable!() };
            quote_spanned!(predicate.span()=> __command.add_check(#predicate);)
        }
        "check_any" => {
            args.finish(&[], "check_any")
                .or_else(|error| if args.named.is_empty() { Ok(()) } else { Err(error) })?;
            quote!(__command.add_check(#commands::check_any([#(#commands::check(#positional)),*]));)
        }
        "has_role" | "bot_has_role" => {
            let item = &ordered(&args, &["item"], 1, attr)?[0];
            quote!(__command.add_check(#commands::#function(#commands::RoleRef::from(#item)));)
        }
        "has_any_role" | "bot_has_any_role" => {
            quote!(__command.add_check(#commands::#function([#(#commands::RoleRef::from(#positional)),*]));)
        }
        "has_permissions" | "bot_has_permissions" | "has_guild_permissions" | "bot_has_guild_permissions" => {
            let permissions = permissions(&args)?;
            quote!(__command.add_check(#commands::#function(#permissions));)
        }
        "dm_only" | "guild_only" | "is_owner" | "is_nsfw" => {
            args.finish(&[], &name)?;
            quote!(__command.add_check(#commands::#function());)
        }
        "cooldown" => {
            let values = ordered(&args, &["rate", "per", "type_"], 2, attr)?;
            let (rate, per, type_) = (&values[0], &values[1], bucket(&values[2]));
            quote!(__command.set_cooldown(#commands::CooldownMapping::from_cooldown(#rate, (#per) as f64, #type_));)
        }
        "dynamic_cooldown" => {
            let values = ordered(&args, &["cooldown", "type_"], 1, attr)?;
            let (cooldown, type_) = (&values[0], bucket(&values[1]));
            quote!(__command.set_cooldown(#commands::CooldownMapping::dynamic(#cooldown, #type_)?);)
        }
        "max_concurrency" => {
            let values = ordered(&args, &["number", "per", "wait"], 1, attr)?;
            let (number, per) = (&values[0], bucket(&values[1]));
            let wait = values[2].clone().unwrap_or_else(|| parse_quote!(false));
            quote!(__command.set_max_concurrency(#commands::MaxConcurrency::new(#number, #per, #wait)?);)
        }
        _ => {
            let call = &ordered(&args, &["coro"], 1, attr)?[0];
            let set = format_ident!("set_{name}");
            quote!(__command.#set(::std::sync::Arc::new(|__ctx| ::std::boxed::Box::pin(async move {
                ::discord::__private::IntoHandlerResult::into_handler_result((#call)(__ctx).await)
            })));)
        }
    })
}

/// `__command.set_x(value);` for one argument of `command`.
fn set(name: &Ident, value: &Expr) -> Result<TokenStream> {
    let text = name.to_string();
    let setter = format_ident!("set_{text}", span = name.span());
    let is_none = matches!(value, Expr::Path(path) if path.path.is_ident("None"));
    Ok(match text.as_str() {
        "aliases" => {
            let Expr::Array(array) = value else {
                return Err(Error::new(
                    value.span(),
                    "`aliases` must be a list, like `aliases = [\"a\", \"b\"]`",
                ));
            };
            let aliases = array.elems.iter().map(|e| lit_str(e, "aliases")).collect::<Result<Vec<_>>>()?;
            quote!(__command.#setter(::std::vec![#(::std::string::String::from(#aliases)),*]);)
        }
        "help" | "brief" | "usage" if is_none => quote!(__command.#setter(::core::option::Option::None);),
        "help" | "brief" | "usage" => {
            quote_spanned!(value.span()=> __command.#setter(::core::option::Option::Some(::std::string::String::from(#value)));)
        }
        "description" => {
            quote_spanned!(value.span()=> __command.#setter(::std::string::String::from(#value));)
        }
        "extras" => quote_spanned!(value.span()=> __command.#setter(::core::convert::Into::into(#value));),
        _ => quote_spanned!(value.span()=> __command.#setter(#value);),
    })
}

/// The arguments that `command` or `group` can have, without its name and parent.
pub fn finish_attrs(args: &mut Args, attribute: &str, extra: &[&str]) -> Result<()> {
    let mut allowed = [extra, VALUES, FLAGS].concat();
    args.name_flags(FLAGS);
    allowed.extend(match attribute {
        "group" => GROUP_FLAGS,
        "hybrid_command" => &["with_app_command"][..],
        "hybrid_group" => &["with_app_command", "case_insensitive", "fallback", "guild_ids"],
        _ => &[],
    });
    if attribute.ends_with("group") {
        args.name_flags(GROUP_FLAGS);
    }
    args.finish(&allowed, attribute)
}

/// An expression that builds the command, of type `Result<Command>`. `defaults` are the
/// `command_attrs` of the cog.
pub fn build(
    function: &mut Function,
    args: &Args,
    attribute: &str,
    defaults: Option<&Args>,
    callee: Callee<'_>,
) -> Result<TokenStream> {
    check_context(function, "a command")?;
    let modifiers = take_modifiers(&mut function.item.attrs);
    let is_hybrid = attribute.starts_with("hybrid");
    let hybrid =
        if is_hybrid { app::hybrid(function, args, &modifiers, callee)? } else { Default::default() };
    let app::Hybrid { before, after } = hybrid;
    let ident = &function.ident;
    let default_name = || LitStr::new(ident.to_string().trim_start_matches("r#"), ident.span());
    let name = match is_hybrid {
        true => quote!(&__name.message),
        false => args.string_or_positional("name")?.unwrap_or_else(default_name).into_token_stream(),
    };
    if let Some(extra) = args.positional.get(1) {
        return Err(Error::new(extra.span(), "only the name can be given without saying what it is"));
    }
    let help = match &function.doc {
        // As in discord.py, the doc comment is not read at all then.
        _ if args.get("help").is_some() => quote!(::core::option::Option::None),
        Some(text) => quote!(::core::option::Option::Some(#text)),
        None => quote!(::core::option::Option::None),
    };

    let mut body = TokenStream::new();
    if attribute.ends_with("group") {
        let flag = |name: &str| args.get(name).cloned().unwrap_or_else(|| parse_quote!(false));
        let (mut without_command, insensitive) = (flag("invoke_without_command"), flag("case_insensitive"));
        if is_hybrid {
            without_command = parse_quote!(true);
        }
        body.extend(quote!(__command.__group(#without_command, #insensitive);));
    }
    let given = args
        .named
        .iter()
        .filter(|(name, _)| !["name", "parent"].iter().chain(GROUP_FLAGS).any(|other| name == other))
        .filter(|(name, _)| !(is_hybrid && app::HYBRID.iter().any(|other| name == other)));
    for (name, value) in defaults.iter().flat_map(|args| &args.named).chain(given) {
        body.extend(set(name, value)?);
    }
    for attr in &modifiers {
        body.extend(modify(attr)?);
    }

    let params = &function.params[1..];
    let mut described = Vec::new();
    for (index, param) in params.iter().enumerate() {
        described.push(parameter(param, index + 1 == params.len(), is_hybrid)?);
    }
    let values: Vec<_> = (0..params.len()).map(|i| format_ident!("__value{i}")).collect();
    let types = params.iter().map(|param| &param.ty);
    let mut call = vec![quote!(__ctx)];
    call.extend(values.iter().map(|value| quote!(#value)));
    let call = callee.call(&call);
    let capture = callee.capture();
    let type_id = match callee {
        Callee::Function(ident) => {
            quote!(::core::option::Option::Some(::discord::__private::type_id_of(&#ident)))
        }
        Callee::Method(_) => quote!(::core::option::Option::None),
    };
    Ok(quote!({
        #before
        let __command = ::discord::ext::commands::Command::__new(
            #name,
            #type_id,
            ::core::module_path!(),
            move |__ctx: ::discord::ext::commands::Context, mut __args: ::discord::__private::Arguments| {
                #capture
                async move {
                    #( let #values = __args.take::<#types>()?; )*
                    ::discord::__private::IntoHandlerResult::into_handler_result(#call.await)
                }
            },
            ::std::vec![#(#described),*],
            #help,
        );
        #body
        #after
        ::core::result::Result::<_, ::discord::Error>::Ok(__command)
    }))
}

fn define(args: TokenStream, item: ItemFn, target: &str, attribute: &str) -> Result<TokenStream> {
    let mut args = Args::parse(args)?;
    finish_attrs(&mut args, attribute, &["name", "parent"])?;
    let mut function = prepare(item, "a command")?;
    let ident = function.ident.clone();
    let build = build(&mut function, &args, attribute, None, Callee::Function(&ident))?;
    let parent = match args.get("parent") {
        Some(parent) => {
            quote_spanned!(parent.span()=> ::core::option::Option::Some(|| ::discord::__private::type_id_of(&#parent)))
        }
        None => quote!(::core::option::Option::None),
    };
    Ok(register(&function, target, &quote!(Command(|| #build, #parent))))
}

pub fn command(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    define(args, item, target, "command")
}

pub fn group(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    define(args, item, target, "group")
}

pub fn hybrid_command(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    define(args, item, target, "hybrid_command")
}

pub fn hybrid_group(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    define(args, item, target, "hybrid_group")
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
    let handler = error_handler(&function, Callee::Function(&function.ident))?;
    let item = quote!(CommandError(|| ::discord::__private::type_id_of(&#command), || #handler));
    Ok(register(&function, target, &item))
}

/// `#[bot::before_invoke]` for every command, `#[bot::before_invoke(ping)]` for one.
fn invoke_hook(args: TokenStream, item: ItemFn, target: &str, name: &str) -> Result<TokenStream> {
    let command = match args.is_empty() {
        true => quote!(::core::option::Option::None),
        false => {
            let command: Path = syn::parse2(args)?;
            quote!(::core::option::Option::Some(|| ::discord::__private::type_id_of(&#command)))
        }
    };
    let function = prepare(item, "a hook")?;
    let hook = hook(&function, Callee::Function(&function.ident))?;
    let kind = format_ident!("{}", if name == "before_invoke" { "BeforeInvoke" } else { "AfterInvoke" });
    Ok(register(&function, target, &quote!(#kind(#command, || #hook))))
}

pub fn before_invoke(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    invoke_hook(args, item, target, "before_invoke")
}

pub fn after_invoke(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    invoke_hook(args, item, target, "after_invoke")
}

fn bot_check(args: TokenStream, item: ItemFn, target: &str, call_once: bool) -> Result<TokenStream> {
    Args::parse(args)?.finish(&[], if call_once { "check_once" } else { "check" })?;
    let ident = item.sig.ident.clone();
    let check = quote!(Check(|| ::discord::ext::commands::check(#ident), #call_once));
    Ok(register(&Function { ident, params: Vec::new(), doc: None, item }, target, &check))
}

pub fn check(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    bot_check(args, item, target, false)
}

pub fn check_once(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    bot_check(args, item, target, true)
}

fn extension(args: TokenStream, item: ItemFn, target: &str, kind: &str, name: &str) -> Result<TokenStream> {
    Args::parse(args)?.finish(&[], name)?;
    let function = prepare(item, "a function of an extension")?;
    let call = events::match_params(&function.params, &[], name, 0)?;
    let marker = quote!(::discord::events::Connect);
    let handler = events::handler(Callee::Function(&function.ident), &marker, &call, 0);
    let kind = format_ident!("{kind}");
    Ok(register(&function, target, &quote!(#kind(::core::module_path!(), || #handler))))
}

pub fn setup(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    extension(args, item, target, "Setup", "setup")
}

pub fn teardown(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    extension(args, item, target, "Teardown", "teardown")
}
