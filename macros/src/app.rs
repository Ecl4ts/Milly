//! `#[bot::tree::command]`, `#[app_commands::command]`, the attributes below them, context menus, error
//! handlers and `#[app_commands::group]`.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{
    Attribute, Error, Expr, FnArg, Ident, ImplItem, ImplItemFn, ItemFn, ItemImpl, LitStr, Member, Meta, Path,
    Result, ReturnType, parse_quote,
};

use crate::args::Args;
use crate::cog::{read, sibling, variable, without_receiver, write};
use crate::command::{Callee, attr_expr, attribute_args, is_hybrid, last_name, ordered, permissions};
use crate::derives::default_value;
use crate::func::{Function, Param, add_result, doc_comment, prepare, register, type_name};

/// The attributes that add something to the application command below which they are.
const MODIFIERS: &[&str] = &[
    "describe",
    "rename",
    "choices",
    "autocomplete",
    "check",
    "has_role",
    "has_any_role",
    "has_permissions",
    "bot_has_permissions",
    "cooldown",
    "dynamic_cooldown",
    "guilds",
    "guild_only",
    "private_channel_only",
    "dm_only",
    "allowed_contexts",
    "guild_install",
    "user_install",
    "allowed_installs",
    "default_permissions",
];

const CHECKS: &[&str] = &[
    "check",
    "has_role",
    "has_any_role",
    "has_permissions",
    "bot_has_permissions",
    "cooldown",
    "dynamic_cooldown",
];

/// The attributes about parameters, which can also go on the function.
const PARAMETERS: &[&str] = &["describe", "rename", "choices", "autocomplete"];

const FLAGS: &[&str] = &["nsfw", "auto_locale_strings"];

/// `app_commands::check` and `commands::check` have the same name, so the path tells them apart.
pub fn is_app(attr: &Attribute) -> bool {
    attr.path().segments.iter().any(|segment| segment.ident == "app_commands" || segment.ident == "tree")
}

pub fn is_command(attr: &Attribute) -> bool {
    is_app(attr) && ["command", "context_menu"].contains(&last_name(attr).as_str())
}

fn is_group(attr: &Attribute) -> bool {
    is_app(attr) && last_name(attr) == "group"
}

pub fn is_modifier(attr: &Attribute) -> bool {
    is_app(attr) && MODIFIERS.contains(&last_name(attr).as_str())
}

/// Takes off everything of ours, so that one mistake causes one error.
pub fn strip(attrs: &mut Vec<Attribute>) {
    attrs.retain(|attr| !is_app(attr));
}

/// The attributes that belong to an application command. Below one, `#[describe]` works without a path.
fn take_modifiers(attrs: &mut Vec<Attribute>) -> Result<Vec<Attribute>> {
    if let Some(other) =
        attrs.iter().find(|attr| crate::command::is_modifier(attr) && attr.path().segments.len() > 1)
    {
        let name = last_name(other);
        let hint = match name.as_str() {
            "check" => "; use `#[app_commands::check]`".to_owned(),
            other if CHECKS.contains(&other) => format!("; use `#[app_commands::checks::{name}]`"),
            other if MODIFIERS.contains(&other) => format!("; use `#[app_commands::{name}]`"),
            _ => String::new(),
        };
        return Err(Error::new(other.span(), format!("`{name}` is for prefix commands{hint}")));
    }
    Ok(attrs.extract_if(.., |attr| MODIFIERS.contains(&last_name(attr).as_str())).collect())
}

/// An attribute such as `#[app_commands::describe]` above the one that makes the command.
pub fn modifier(name: &str, args: TokenStream, item: &TokenStream) -> Result<TokenStream> {
    if syn::parse2::<ItemImpl>(item.clone()).is_ok() {
        return Err(Error::new(
            Span::call_site(),
            format!("`{name}` goes below `#[app_commands::group]` or `#[commands::group_cog]`"),
        ));
    }
    let name = Ident::new(name, Span::call_site());
    crate::command::move_modifier(
        parse_quote!(#[app_commands::#name(#args)]),
        item,
        |attr| is_command(attr) || is_hybrid(attr),
        is_modifier,
        "a slash command, so it goes below `#[bot::tree::command]`, `#[app_commands::command]` or \
         `#[bot::hybrid_command]`",
    )
}

fn is_none(expr: &Expr) -> bool {
    matches!(expr, Expr::Path(path) if path.path.is_ident("None"))
}

/// What the attributes are on.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Command,
    ContextMenu,
    Group,
}

/// What an attribute below the command does to `__command`.
fn modify(attr: &Attribute, kind: Kind) -> Result<TokenStream> {
    let name = last_name(attr);
    let function = Ident::new(&name, attr.path().span());
    let mut args = attribute_args(attr)?;
    if kind == Kind::Group && CHECKS.contains(&name.as_str()) {
        return Err(Error::new(
            attr.span(),
            "a group has no checks of its own; add an `interaction_check` method, or check every command",
        ));
    }
    let checks = quote!(::discord::app_commands::checks);
    let positional = &args.positional;
    let context = |bit: u8| quote!(__command.merge_context(#bit, true););
    let bits = |args: &mut Args, names: &[&str], merge: &str| -> Result<TokenStream> {
        args.name_flags(names);
        args.finish(names, &name)?;
        if let Some(extra) = args.positional.first() {
            return Err(Error::new(extra.span(), format!("`{name}` takes `{}`", names.join("`, `"))));
        }
        let merge = Ident::new(merge, attr.span());
        let set = args.named.iter().map(|(given, value)| {
            let bit = names.iter().position(|name| given == name).unwrap_or_default() as u8;
            quote_spanned!(value.span()=> __command.#merge(#bit, #value);)
        });
        Ok(quote!(#(#set)*))
    };
    Ok(match name.as_str() {
        "check" => {
            let predicate = &ordered(&args, &["predicate"], 1, attr)?[0];
            quote_spanned!(predicate.span()=> __command.add_check(#predicate);)
        }
        "has_role" => {
            let item = &ordered(&args, &["item"], 1, attr)?[0];
            quote!(__command.add_check(#checks::has_role(#item));)
        }
        "has_any_role" => quote!(__command.add_check(#checks::has_any_role(
            [#(::discord::ext::commands::RoleRef::from(#positional)),*]
        ));),
        "has_permissions" | "bot_has_permissions" => {
            let permissions = permissions(&args)?;
            quote!(__command.add_check(#checks::#function(#permissions));)
        }
        "cooldown" | "dynamic_cooldown" => {
            let (names, required): (&[&str], _) = match name.as_str() {
                "cooldown" => (&["rate", "per", "key"], 2),
                _ => (&["factory", "key"], 1),
            };
            let values = ordered(&args, names, required, attr)?;
            let key = values[required].as_ref().map(|key| match is_none(key) {
                true => quote!(.key(|_| ())),
                false => quote_spanned!(key.span()=> .key(#key)),
            });
            let first = &values[0];
            let per = (required == 2).then(|| &values[1]).map(|per| quote!((#per) as f64));
            quote!(__command.add_check(#checks::#function(#first, #per)#key);)
        }
        "guilds" => {
            let ids = guild_ids(positional);
            quote!(__command.set_guild_ids(::core::option::Option::Some(#ids));)
        }
        "guild_only" | "private_channel_only" | "dm_only" => {
            args.finish(&[], &name)?;
            let (only, context) = match name.as_str() {
                "guild_only" => (true, context(0)),
                "dm_only" => (false, context(1)),
                _ => (false, context(2)),
            };
            quote!(__command.set_guild_only(#only); #context)
        }
        "allowed_contexts" => {
            let set = bits(&mut args, &["guilds", "dms", "private_channels"], "merge_context")?;
            quote!(__command.set_guild_only(false); #set)
        }
        "allowed_installs" => bits(&mut args, &["guilds", "users"], "merge_install")?,
        "guild_install" | "user_install" => {
            args.finish(&[], &name)?;
            let bit = u8::from(name == "user_install");
            quote!(__command.merge_install(#bit, true);)
        }
        _ => {
            let permissions = default_permissions(&args);
            quote!(__command.set_default_permissions(::core::option::Option::Some(#permissions));)
        }
    })
}

/// `manage_messages, kick_members = true`, or one value of type `Permissions`.
fn default_permissions(args: &Args) -> TokenStream {
    let name = |expr: &Expr| match expr {
        Expr::Path(path) => {
            path.path.get_ident().filter(|name| name.to_string().chars().all(|c| !c.is_uppercase())).cloned()
        }
        _ => None,
    };
    let mut out = quote!(::discord::Permissions::default());
    for expr in &args.positional {
        match name(expr) {
            Some(name) => out.extend(quote!(.#name(true))),
            None => out = quote!(#expr),
        }
    }
    for (name, value) in &args.named {
        out.extend(quote_spanned!(name.span()=> .#name(#value)));
    }
    out
}

fn guild_ids<'a>(guilds: impl IntoIterator<Item = &'a Expr>) -> TokenStream {
    let ids = guilds.into_iter().map(|g| quote_spanned!(g.span()=> ::discord::abc::Snowflake::id(&#g)));
    quote!(::std::vec![#(#ids),*])
}

/// `describe(member = "...")` on the function is `#[describe("...")]` on the parameter.
fn spread(modifiers: &mut Vec<Attribute>, params: &mut [Param]) -> Result<()> {
    for attr in modifiers.extract_if(.., |attr| PARAMETERS.contains(&last_name(attr).as_str())) {
        let args = attribute_args(&attr)?;
        let ident = Ident::new(&last_name(&attr), attr.path().span());
        if let Some(value) = args.positional.first() {
            return Err(Error::new(
                value.span(),
                format!("here `{ident}` needs the name of the parameter, like `{ident}(member = ...)`"),
            ));
        }
        for (name, value) in args.named {
            let Some(param) = params.iter_mut().find(|param| name == param.name) else {
                return Err(Error::new(name.span(), format!("unknown parameter given: {name}")));
            };
            param.attrs.push(parse_quote!(#[#ident(#value)]));
        }
    }
    Ok(())
}

fn parameter(param: &Param, callee: Callee<'_>) -> Result<TokenStream> {
    let (name, ty) = (&param.name, &param.ty);
    let new = quote_spanned!(ty.span()=> ::discord::__private::ParameterData::new::<#ty>(#name)?);
    describe(new, param, &param.attrs, callee)
}

/// Adds what the attributes of a parameter say to its `ParameterData`.
fn describe<'a>(
    mut out: TokenStream,
    param: &Param,
    attrs: impl IntoIterator<Item = &'a Attribute>,
    callee: Callee<'_>,
) -> Result<TokenStream> {
    let ty = &param.ty;
    for attr in attrs {
        let ident = last_name(attr);
        let value = attr_expr(attr)?;
        out.extend(match ident.as_str() {
            "describe" => quote_spanned!(value.span()=> .describe(#value)),
            "rename" => quote_spanned!(value.span()=> .rename(#value)),
            "choices" => quote_spanned!(value.span()=> .choices(#value)?),
            "autocomplete" => match (&value, callee) {
                (Expr::Field(field), Callee::Method(_))
                    if matches!(&*field.base, Expr::Path(path) if path.path.is_ident("self")) =>
                {
                    let Member::Named(method) = &field.member else {
                        return Err(Error::new(field.span(), "expected the name of a method"));
                    };
                    quote_spanned!(value.span()=> .autocomplete({
                        let __this = ::std::sync::Arc::clone(&__this);
                        move |__interaction: ::discord::Interaction, __current: ::std::string::String| {
                            let __this = ::std::sync::Arc::clone(&__this);
                            async move { Self::#method(&__this, __interaction, __current).await }
                        }
                    })?)
                }
                _ => quote_spanned!(value.span()=> .autocomplete(#value)?),
            },
            "default" => {
                if let Expr::Closure(closure) = &value {
                    return Err(Error::new(
                        closure.span(),
                        "a default worked out from the context only exists in prefix commands; take an \
                         `Option` and work it out in the function",
                    ));
                }
                let default = default_value(&value, ty);
                quote_spanned!(value.span()=> .default::<#ty>(|| { let __default = #default; __default(()) }))
            }
            _ => {
                return Err(Error::new(
                    attr.span(),
                    format!("`#[{ident}]` only works on parameters of prefix commands"),
                ));
            }
        });
    }
    Ok(out)
}

/// The arguments of `hybrid_command` and `hybrid_group` that are about the slash command.
pub const HYBRID: &[&str] = &["description", "with_app_command", "fallback", "guild_ids"];

/// The slash side of a hybrid command: the code before and after the one that makes the command.
#[derive(Default)]
pub struct Hybrid {
    pub before: TokenStream,
    pub after: TokenStream,
}

/// `modifiers` are those of the prefix command, two of which also count for the slash command.
pub fn hybrid(
    function: &mut Function,
    args: &Args,
    modifiers: &[Attribute],
    callee: Callee<'_>,
) -> Result<Hybrid> {
    let is_bare =
        |attr: &Attribute| attr.path().get_ident().is_some_and(|name| PARAMETERS.iter().any(|p| name == p));
    let mut app: Vec<_> =
        function.item.attrs.extract_if(.., |attr| is_modifier(attr) || is_bare(attr)).collect();
    spread(&mut app, &mut function.params)?;

    let mut params = Vec::new();
    for (index, param) in function.params[1..].iter().enumerate() {
        let attrs = param.attrs.iter().filter(|attr| PARAMETERS.contains(&last_name(attr).as_str()));
        let new =
            quote_spanned!(param.ty.span()=> ::discord::__private::ParameterData::hybrid(&__all[#index])?);
        params.push(describe(new, param, attrs, callee)?);
    }
    let ident = &function.ident;
    let name = name(args, LitStr::new(ident.to_string().trim_start_matches("r#"), ident.span()));
    let text = |name| match args.get(name) {
        Some(text) => quote_spanned!(text.span()=> ::core::option::Option::Some(
            ::discord::app_commands::locale_str::from(#text)
        )),
        None => quote!(::core::option::Option::None),
    };
    let (description, fallback) = (text("description"), text("fallback"));
    let with_app_command = args.get("with_app_command").cloned().unwrap_or_else(|| parse_quote!(true));
    let capture = callee.capture();
    let before = quote!(
        let __name = ::discord::app_commands::locale_str::from(#name);
        let __description: ::core::option::Option<::discord::app_commands::locale_str> = #description;
        let __params = {
            #capture
            move |__all: &[::discord::ext::commands::Parameter]| -> ::discord::Result<
                ::std::vec::Vec<::discord::__private::ParameterData>
            > { ::core::result::Result::Ok(::std::vec![#(#params),*]) }
        };
    );

    let mut group = Vec::new();
    let mut command = Vec::new();
    for attr in &app {
        let name = last_name(attr);
        if !CHECKS.contains(&name.as_str()) {
            group.push(modify(attr, Kind::Group)?);
        }
        // The group has the guilds of its fallback.
        if name != "guilds" || args.get("fallback").is_none() {
            command.push(modify(attr, Kind::Command)?);
        }
    }
    for attr in modifiers {
        let set = match last_name(attr).as_str() {
            "guild_only" => quote!(__command.set_guild_only(true);),
            "is_nsfw" => quote!(__command.set_nsfw(true);),
            _ => continue,
        };
        group.push(set.clone());
        command.push(set);
    }
    if let Some(ids) = args.get("guild_ids") {
        group.push(quote_spanned!(ids.span()=> __command.set_guild_ids(
            ::core::option::Option::Some(::core::convert::Into::into(#ids))
        );));
    }
    let after = quote!(
        if let ::core::option::Option::Some(__text) = &__description {
            __command.set_description(::std::string::String::clone(&__text.message));
        }
        let (__app, __app_group) =
            __command.__hybrid(__name, __description, #fallback, #with_app_command, __params)?;
        if let ::core::option::Option::Some(__command) = &__app { #(#command)* }
        if let ::core::option::Option::Some(__command) = &__app_group { #(#group)* }
    );
    Ok(Hybrid { before, after })
}

fn check_interaction(function: &Function, what: &str) -> Result<()> {
    let first = function.params.first();
    if first.and_then(|first| type_name(&first.ty)).as_deref() == Some("Interaction") {
        return Ok(());
    }
    let span = first.map_or(function.item.sig.paren_token.span.join(), |first| first.ty.span());
    Err(Error::new(span, format!("the first parameter of {what} must be `interaction: Interaction`")))
}

/// Statements for the arguments that commands, menus and groups share.
fn settings(args: &Args) -> TokenStream {
    let mut out = TokenStream::new();
    for (name, value) in &args.named {
        out.extend(match name.to_string().as_str() {
            "nsfw" | "auto_locale_strings" | "extras" => {
                let setter = format_ident!("set_{name}", span = name.span());
                quote_spanned!(value.span()=> __command.#setter(#value);)
            }
            "guild" | "guilds" => {
                let ids = match value {
                    Expr::Array(array) => guild_ids(&array.elems),
                    _ if name == "guild" => guild_ids([value]),
                    _ => quote_spanned!(value.span()=> ::core::iter::IntoIterator::into_iter(#value)
                        .map(|__guild| ::discord::abc::Snowflake::id(&__guild))
                        .collect()),
                };
                quote!(__command.set_guild_ids(::core::option::Option::Some(#ids));)
            }
            _ => continue,
        });
    }
    out
}

fn finish(args: &mut Args, attribute: &str, extra: &[&str]) -> Result<()> {
    args.name_flags(FLAGS);
    args.finish(&[&["name", "extras"], FLAGS, extra].concat(), attribute)?;
    if let Some(extra) = args.positional.get(1) {
        return Err(Error::new(extra.span(), "only the name can be given without saying what it is"));
    }
    if let (Some(_), Some(guilds)) = (args.get("guild"), args.get("guilds")) {
        return Err(Error::new(guilds.span(), "cannot mix guild and guilds keyword arguments"));
    }
    if let (Some(parent), true) = (args.get("parent"), args.get("guild").or(args.get("guilds")).is_some()) {
        return Err(Error::new(
            parent.span(),
            "child commands cannot have default guilds set, consider setting them in the parent instead",
        ));
    }
    Ok(())
}

/// The expression for the name, which can be a `locale_str`.
fn name(args: &Args, default: LitStr) -> TokenStream {
    match args.positional.first().or_else(|| args.get("name")) {
        Some(name) => name.to_token_stream(),
        None => default.to_token_stream(),
    }
}

fn type_id(callee: Callee<'_>) -> TokenStream {
    match callee {
        Callee::Function(ident) => {
            quote!(::core::option::Option::Some(::discord::__private::type_id_of(&#ident)))
        }
        Callee::Method(_) => quote!(::core::option::Option::None),
    }
}

/// An expression of type `Result<Command>`.
fn build(function: &mut Function, args: &Args, callee: Callee<'_>) -> Result<TokenStream> {
    check_interaction(function, "an application command")?;
    let mut modifiers = take_modifiers(&mut function.item.attrs)?;
    spread(&mut modifiers, &mut function.params)?;
    let ident = &function.ident;
    let name = name(args, LitStr::new(ident.to_string().trim_start_matches("r#"), ident.span()));
    let description = match args.get("description") {
        Some(text) => {
            quote_spanned!(text.span()=> ::core::option::Option::Some(::core::convert::Into::into(#text)))
        }
        None => quote!(::core::option::Option::None),
    };
    let doc = match &function.doc {
        Some(text) => quote!(::core::option::Option::Some(#text)),
        None => quote!(::core::option::Option::None),
    };
    let settings = settings(args);
    let modify = modifiers.iter().map(|attr| modify(attr, Kind::Command)).collect::<Result<Vec<_>>>()?;

    let params = &function.params[1..];
    let described = params.iter().map(|param| parameter(param, callee)).collect::<Result<Vec<_>>>()?;
    let values: Vec<_> = (0..params.len()).map(|i| format_ident!("__value{i}")).collect();
    let types = params.iter().map(|param| &param.ty);
    let mut call = vec![quote!(__interaction)];
    call.extend(values.iter().map(|value| quote!(#value)));
    let (call, capture, type_id) = (callee.call(&call), callee.capture(), type_id(callee));
    Ok(quote!({
        #[allow(unused_mut)]
        let __command = ::discord::app_commands::Command::__new(
            #name,
            #description,
            #doc,
            #type_id,
            ::core::module_path!(),
            ::std::vec![#(#described),*],
            move |__interaction: ::discord::Interaction, mut __args: ::discord::__private::Arguments| {
                #capture
                async move {
                    #( let #values = __args.take::<#types>()?; )*
                    ::discord::__private::IntoHandlerResult::into_handler_result(#call.await)
                }
            },
        )?;
        #settings
        #(#modify)*
        ::core::result::Result::<_, ::discord::Error>::Ok(__command)
    }))
}

fn any(build: &TokenStream) -> TokenStream {
    quote!(::core::result::Result::map(#build, ::discord::app_commands::AnyCommand::from))
}

/// `#[bot::tree::command]` (target `Bot`) and `#[app_commands::command]` (target `None`).
pub fn command(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    let mut args = Args::parse(args)?;
    if let (Some(parent), "None") = (args.get("parent"), target) {
        return Err(Error::new(
            parent.span(),
            "outside a cog, use `#[bot::tree::command(parent = GROUP)]`, or `GROUP.add_command(...)`",
        ));
    }
    let places: &[&str] = if target == "Bot" { &["guild", "guilds", "parent"] } else { &[] };
    finish(&mut args, "command", &[places, &["description"]].concat())?;
    let mut function = prepare(item, "an application command")?;
    let ident = function.ident.clone();
    let build = any(&build(&mut function, &args, Callee::Function(&ident))?);
    let parent = match args.get("parent") {
        Some(parent) => quote_spanned!(parent.span()=> ::core::option::Option::Some(
            || ::discord::__private::IntoAppParent::app_parent(&#parent)
        )),
        None => quote!(::core::option::Option::None),
    };
    Ok(register(&function, target, &quote!(AppCommand(|| #build, #parent))))
}

/// `str.title()`, which names context menus after their function.
fn title(name: &str) -> String {
    let mut start = true;
    let mut out = String::new();
    for c in name.trim_start_matches("r#").chars() {
        if start {
            out.extend(c.to_uppercase())
        } else {
            out.extend(c.to_lowercase())
        }
        start = !c.is_alphabetic();
    }
    out
}

pub fn context_menu(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    let mut args = Args::parse(args)?;
    let places: &[&str] = if target == "Bot" { &["guild", "guilds"] } else { &[] };
    finish(&mut args, "context_menu", places)?;
    let mut function = prepare(item, "a context menu")?;
    check_interaction(&function, "a context menu")?;
    let ident = function.ident.clone();
    let [_, on] = &function.params[..] else {
        return Err(Error::new(
            ident.span(),
            "context menus require 2 parameters, the first one being the interaction and the other one \
             the target: a `Message`, `Member`, `User` or `MemberOrUser`",
        ));
    };
    if let Some(attr) = on.attrs.first() {
        return Err(Error::new(attr.span(), "the target of a context menu cannot have attributes"));
    }
    let ty = on.ty.clone();
    let modifiers = take_modifiers(&mut function.item.attrs)?;
    if let Some(attr) = modifiers.iter().find(|attr| PARAMETERS.contains(&last_name(attr).as_str())) {
        return Err(Error::new(attr.span(), "context menus have no options"));
    }
    let modify = modifiers.iter().map(|attr| modify(attr, Kind::ContextMenu)).collect::<Result<Vec<_>>>()?;
    let name = name(&args, LitStr::new(&title(&ident.to_string()), ident.span()));
    let settings = settings(&args);
    let type_id = type_id(Callee::Function(&ident));
    // The type of the target is on the closure, so that a wrong one is reported there.
    let callback = quote_spanned!(ty.span()=> |__interaction: ::discord::Interaction, __target: #ty| async move {
        ::discord::__private::IntoHandlerResult::into_handler_result(#ident(__interaction, __target).await)
    });
    let build = any(&quote!({
        let __command = ::discord::app_commands::ContextMenu::__new(
            #name,
            #type_id,
            ::core::module_path!(),
            #callback,
        )?;
        #settings
        #(#modify)*
        ::core::result::Result::<_, ::discord::Error>::Ok(__command)
    }));
    Ok(register(&function, target, &quote!(AppCommand(|| #build, ::core::option::Option::None))))
}

fn error_handler(function: &Function, callee: Callee<'_>) -> Result<TokenStream> {
    check_interaction(function, "an error handler of application commands")?;
    if let Some(extra) = function.params.get(2) {
        return Err(Error::new(
            extra.span,
            "an error handler takes `interaction: Interaction` and `error: AppCommandError`",
        ));
    }
    let mut args = vec![quote!(__interaction)];
    args.extend(function.params.get(1).map(|param| quote_spanned!(param.ty.span()=> __error)));
    let (call, capture) = (callee.call(&args), callee.capture());
    Ok(quote!(::std::sync::Arc::new(move |__interaction, __error| {
        #capture
        ::std::boxed::Box::pin(async move {
            ::discord::__private::IntoHandlerResult::into_handler_result(#call.await)
        })
    })))
}

/// `#[bot::tree::error]` for the whole tree, and `#[app_commands::error(ping)]` for one command.
pub fn error(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    if args.is_empty() && target == "None" {
        return Err(Error::new(
            Span::call_site(),
            "`error` needs the command whose errors to handle, like `#[app_commands::error(ping)]`; \
             `#[bot::tree::error]` handles those of all commands",
        ));
    }
    let command = (!args.is_empty()).then(|| syn::parse2::<Path>(args)).transpose()?;
    let function = prepare(item, "an error handler")?;
    let handler = error_handler(&function, Callee::Function(&function.ident))?;
    Ok(match command {
        Some(command) => register(
            &function,
            "None",
            &quote!(AppCommandError(|| ::discord::__private::type_id_of(&#command), || #handler)),
        ),
        None => register(&function, target, &quote!(TreeError(|| #handler))),
    })
}

/// The application commands in an `impl` block of a cog or group.
#[derive(Default)]
pub struct Parts {
    /// The names of the methods that are commands, and of the functions that are groups.
    pub commands: Vec<Ident>,
    groups: Vec<Ident>,
    hybrid_groups: Vec<Ident>,
    builds: Vec<TokenStream>,
    /// Parent and child.
    children: Vec<(Ident, Ident)>,
    /// The same, for the children of hybrid groups.
    pub hybrid_children: Vec<(Ident, Ident)>,
    related: Vec<TokenStream>,
}

impl Parts {
    pub fn new(block: &ItemImpl) -> Self {
        let named = |is: fn(&Attribute) -> bool| {
            let mut names = Vec::new();
            for item in &block.items {
                if let ImplItem::Fn(method) = item
                    && method.attrs.iter().any(is)
                {
                    names.push(method.sig.ident.clone());
                }
            }
            names
        };
        Self {
            commands: named(is_command),
            groups: named(is_group),
            hybrid_groups: named(|attr| last_name(attr) == "hybrid_group"),
            ..Self::default()
        }
    }

    fn parent(&mut self, args: &Args, child: &Ident) -> Result<()> {
        if let Some(parent) = args.get("parent") {
            if let Ok(parent) = sibling(parent, &self.hybrid_groups) {
                self.hybrid_children.push((parent, variable(child)));
                return Ok(());
            }
            let parent = sibling(parent, &self.groups)
                .map_err(|error| Error::new(error.span(), "this is not an `#[app_commands::group]` here"))?;
            self.children.push((parent, variable(child)));
        }
        Ok(())
    }

    /// Reads the method if it has something to do with application commands.
    pub fn method(&mut self, method: &mut ImplItemFn) -> Result<bool> {
        let ident = method.sig.ident.clone();
        let callee = Callee::Method(&ident);
        let variable = variable(&ident);
        if let Some(index) = method.attrs.iter().position(is_command) {
            let attr = method.attrs.remove(index);
            if last_name(&attr) == "context_menu" {
                return Err(Error::new(attr.span(), "context menus cannot be defined inside a class"));
            }
            let mut args = attribute_args(&attr)?;
            finish(&mut args, "command", &["parent", "description"])?;
            let (receiver, item) = without_receiver(method, "an application command")?;
            let mut function = prepare(item, "an application command")?;
            let build = build(&mut function, &args, callee)?;
            write(method, &receiver, &function);
            self.parent(&args, &ident)?;
            self.builds.push(quote!(let #variable: ::discord::app_commands::Command = #build?;));
            return Ok(true);
        }
        if let Some(index) = method.attrs.iter().position(is_group) {
            let attr = method.attrs.remove(index);
            let args = attribute_args(&attr)?;
            args.finish(&["parent"], "group")?;
            if !method.sig.inputs.is_empty()
                || method.sig.asyncness.is_some()
                || matches!(method.sig.output, ReturnType::Default)
            {
                return Err(Error::new(
                    ident.span(),
                    "a group in an `impl` block is a function without parameters: \
                     `fn name() -> app_commands::Group`",
                ));
            }
            let modify = take_modifiers(&mut method.attrs)?
                .iter()
                .map(|attr| modify(attr, Kind::Group))
                .collect::<Result<Vec<_>>>()?;
            self.parent(&args, &ident)?;
            self.builds.push(quote!(
                let #variable: ::discord::app_commands::Group = {
                    let __command = Self::#ident();
                    #(#modify)*
                    __command
                };
            ));
            return Ok(true);
        }
        let of_app = |attr: &Attribute| {
            last_name(attr) == "error"
                && attr.parse_args::<Expr>().is_ok_and(|expr| {
                    is_app(attr)
                        || sibling(&expr, &self.commands).is_ok()
                        || sibling(&expr, &self.groups).is_ok()
                })
        };
        if let Some(index) = method.attrs.iter().position(of_app) {
            let command = attr_expr(&method.attrs.remove(index))?;
            let command = sibling(&command, &self.commands).or_else(|_| sibling(&command, &self.groups))?;
            let function = read(method, "an error handler")?;
            let handler = error_handler(&function, callee)?;
            self.related.push(quote!(#command.set_error_handler(#handler);));
            return Ok(true);
        }
        Ok(false)
    }

    /// Statements that build everything. Then `add` puts what has no parent in its place.
    pub fn define(&self, add: impl Fn(&Ident) -> TokenStream) -> TokenStream {
        let Self { builds, related, children, .. } = self;
        let children = children
            .iter()
            .map(|(parent, child)| quote_spanned!(parent.span()=> #parent.add_command(#child.clone())?;));
        let roots = self
            .groups
            .iter()
            .chain(&self.commands)
            .map(variable)
            .filter(|name| self.children.iter().chain(&self.hybrid_children).all(|(_, child)| child != name))
            .map(|name| add(&name));
        quote! {
            #( let __this = ::std::sync::Arc::clone(__cog); #builds )*
            #( let __this = ::std::sync::Arc::clone(__cog); #related )*
            #(#children)*
            #(#roots)*
        }
    }
}

/// Leaves a method that has a mistake as a plain method, so that it causes one error.
pub fn recover_method(function: &mut ImplItemFn) {
    function.attrs.retain(|attr| {
        matches!(attr.meta, Meta::NameValue(_)) || !(crate::cog::is_ours(attr) || is_app(attr))
    });
    crate::command::take_modifiers(&mut function.attrs);
    for input in &mut function.sig.inputs {
        if let FnArg::Typed(input) = input {
            input.attrs.clear();
        }
    }
    if function.sig.asyncness.is_some() {
        add_result(&mut function.sig.output, &mut function.block);
    }
}

/// `MyGroup` as `my-group`, like discord.py names groups after their class.
pub fn kebab(name: &str) -> String {
    let mut out = String::new();
    for (i, c) in name.chars().enumerate() {
        if c.is_uppercase() && i > 0 {
            out.push('-');
        }
        out.extend(c.to_lowercase());
    }
    out
}

/// `__command`, a new group with the attributes that are on the `impl` block.
pub fn new_group(
    args: &Args,
    name: &TokenStream,
    doc: Option<&str>,
    attrs: &mut Vec<Attribute>,
) -> Result<TokenStream> {
    let description = match args.get("description") {
        Some(text) => text.to_token_stream(),
        None => {
            let text = doc.unwrap_or("…");
            quote!(::discord::__private::shorten(#text))
        }
    };
    let settings = settings(args);
    let modify = take_modifiers(attrs)?
        .iter()
        .map(|attr| match PARAMETERS.contains(&last_name(attr).as_str()) {
            true => Err(Error::new(attr.span(), "a group has no parameters")),
            false => modify(attr, Kind::Group),
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(quote!(
        let __command = ::discord::app_commands::Group::new(#name, #description);
        #settings
        #(#modify)*
    ))
}

/// `#[app_commands::group] impl Permissions { ... }`, like a subclass of `app_commands.Group`.
pub fn group(args: TokenStream, mut block: ItemImpl) -> Result<TokenStream> {
    let mut args = Args::parse(args)?;
    finish(&mut args, "group", &["description", "guild", "guilds"])?;
    if let Some((path, _)) = &block.trait_ {
        return Err(Error::new(
            path.span(),
            "`#[app_commands::group]` goes on `impl MyGroup`, without a trait",
        ));
    }
    let self_ty = block.self_ty.clone();
    let class = type_name(&self_ty).unwrap_or_default();
    let name = name(&args, LitStr::new(&kebab(&class), self_ty.span()));
    let doc = doc_comment(&block.attrs);
    let new = new_group(&args, &name, doc.as_deref(), &mut block.attrs)?;

    let mut parts = Parts::new(&block);
    let mut hooks = Vec::new();
    let mut errors: Option<Error> = None;
    for item in &mut block.items {
        let ImplItem::Fn(function) = item else { continue };
        let read = parts.method(function).and_then(|done| match done {
            true => Ok(None),
            false => group_hook(function),
        });
        match read {
            Ok(hook) => hooks.extend(hook),
            Err(error) => {
                recover_method(function);
                match &mut errors {
                    Some(errors) => errors.combine(error),
                    None => errors = Some(error),
                }
            }
        }
    }
    let (impl_generics, _, where_clause) = block.generics.split_for_impl();
    let body = match errors {
        Some(errors) => {
            let errors = errors.to_compile_error();
            return Ok(quote! {
                #errors
                #block
                impl #impl_generics ::discord::app_commands::IntoAppCommand<()> for #self_ty #where_clause {
                    fn into_app_command(self) -> ::discord::Result<::discord::app_commands::AnyCommand> {
                        ::core::unreachable!()
                    }
                }
            });
        }
        None => parts.define(|name| quote!(__group.add_command(#name.clone())?;)),
    };
    Ok(quote! {
        #block

        impl #impl_generics ::discord::app_commands::IntoAppCommand<()> for #self_ty #where_clause {
            fn into_app_command(self) -> ::discord::Result<::discord::app_commands::AnyCommand> {
                let __cog = &::std::sync::Arc::new(self);
                #new
                let __group = __command;
                #( let __this = ::std::sync::Arc::clone(__cog); #hooks )*
                #body
                ::core::result::Result::Ok(::discord::app_commands::AnyCommand::from(__group))
            }
        }
    })
}

/// `interaction_check` and `on_error`, the methods a group can override.
fn group_hook(method: &mut ImplItemFn) -> Result<Option<TokenStream>> {
    let ident = method.sig.ident.clone();
    let callee = Callee::Method(&ident);
    match ident.to_string().as_str() {
        "on_error" => {
            let handler = error_handler(&read(method, "an error handler")?, callee)?;
            Ok(Some(quote!(__group.set_error_handler(#handler);)))
        }
        "interaction_check" => {
            if matches!(method.sig.output, ReturnType::Default) {
                return Err(Error::new(
                    ident.span(),
                    "`interaction_check` must return `bool` or `discord::Result<bool>`",
                ));
            }
            let function = read(method, "`interaction_check`")?;
            check_interaction(&function, "`interaction_check`")?;
            Ok(Some(quote!(__group.set_interaction_check(move |__interaction: ::discord::Interaction| {
                let __this = ::std::sync::Arc::clone(&__this);
                async move { Self::#ident(&__this, __interaction).await }
            });)))
        }
        _ => Ok(None),
    }
}

/// The error for `#[app_commands::group]` on a function outside an `impl` block.
pub fn stray_group() -> Error {
    Error::new(
        Span::call_site(),
        "`group` goes on an `impl` block, or on a function in one with `#[commands::cog]` or \
         `#[app_commands::group]`; elsewhere, make a `static` with `app_commands::Group::new`",
    )
}
