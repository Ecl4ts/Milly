//! `#[bot::event]` and `#[bot::listen]`.

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Error, Ident, ItemFn, Result};

use crate::args::Args;
use crate::command::Callee;
use crate::func::{Function, Param, prepare, register, type_name};

/// Every event with the names discord.py documents for its arguments.
const EVENTS: &[(&str, &[&str])] = &[
    ("app_command_completion", &["interaction", "command"]),
    ("audit_log_entry_create", &["entry"]),
    ("automod_action", &["execution"]),
    ("automod_rule_create", &["rule"]),
    ("automod_rule_delete", &["rule"]),
    ("automod_rule_update", &["rule"]),
    ("bulk_message_delete", &["messages"]),
    ("command", &["ctx"]),
    ("command_completion", &["ctx"]),
    ("command_error", &["ctx", "error"]),
    ("connect", &[]),
    ("disconnect", &[]),
    ("entitlement_create", &["entitlement"]),
    ("entitlement_delete", &["entitlement"]),
    ("entitlement_update", &["entitlement"]),
    ("guild_available", &["guild"]),
    ("guild_channel_create", &["channel"]),
    ("guild_channel_delete", &["channel"]),
    ("guild_channel_pins_update", &["channel", "last_pin"]),
    ("guild_channel_update", &["before", "after"]),
    ("guild_emojis_update", &["guild", "before", "after"]),
    ("guild_integrations_update", &["guild"]),
    ("guild_join", &["guild"]),
    ("guild_remove", &["guild"]),
    ("guild_role_create", &["role"]),
    ("guild_role_delete", &["role"]),
    ("guild_role_update", &["before", "after"]),
    ("guild_stickers_update", &["guild", "before", "after"]),
    ("guild_unavailable", &["guild"]),
    ("guild_update", &["before", "after"]),
    ("integration_create", &["integration"]),
    ("integration_update", &["integration"]),
    ("interaction", &["interaction"]),
    ("invite_create", &["invite"]),
    ("invite_delete", &["invite"]),
    ("member_ban", &["guild", "user"]),
    ("member_join", &["member"]),
    ("member_remove", &["member"]),
    ("member_unban", &["guild", "user"]),
    ("member_update", &["before", "after"]),
    ("message", &["message"]),
    ("message_delete", &["message"]),
    ("message_edit", &["before", "after"]),
    ("poll_vote_add", &["user", "answer"]),
    ("poll_vote_remove", &["user", "answer"]),
    ("presence_update", &["before", "after"]),
    ("private_channel_pins_update", &["channel", "last_pin"]),
    ("private_channel_update", &["before", "after"]),
    ("raw_app_command_permissions_update", &["payload"]),
    ("raw_bulk_message_delete", &["payload"]),
    ("raw_integration_delete", &["payload"]),
    ("raw_member_remove", &["payload"]),
    ("raw_message_delete", &["payload"]),
    ("raw_message_edit", &["payload"]),
    ("raw_poll_vote_add", &["payload"]),
    ("raw_poll_vote_remove", &["payload"]),
    ("raw_presence_update", &["payload"]),
    ("raw_reaction_add", &["payload"]),
    ("raw_reaction_clear", &["payload"]),
    ("raw_reaction_clear_emoji", &["payload"]),
    ("raw_reaction_remove", &["payload"]),
    ("raw_thread_delete", &["payload"]),
    ("raw_thread_member_remove", &["payload"]),
    ("raw_thread_update", &["payload"]),
    ("raw_typing", &["payload"]),
    ("reaction_add", &["reaction", "user"]),
    ("reaction_clear", &["message", "reactions"]),
    ("reaction_clear_emoji", &["reaction"]),
    ("reaction_remove", &["reaction", "user"]),
    ("ready", &[]),
    ("resumed", &[]),
    ("scheduled_event_create", &["event"]),
    ("scheduled_event_delete", &["event"]),
    ("scheduled_event_update", &["before", "after"]),
    ("scheduled_event_user_add", &["event", "user"]),
    ("scheduled_event_user_remove", &["event", "user"]),
    ("shard_connect", &["shard_id"]),
    ("shard_disconnect", &["shard_id"]),
    ("shard_ready", &["shard_id"]),
    ("shard_resumed", &["shard_id"]),
    ("socket_event_type", &["event_type"]),
    ("socket_raw_receive", &["msg"]),
    ("socket_raw_send", &["payload"]),
    ("soundboard_sound_create", &["sound"]),
    ("soundboard_sound_delete", &["sound"]),
    ("soundboard_sound_update", &["before", "after"]),
    ("stage_instance_create", &["stage_instance"]),
    ("stage_instance_delete", &["stage_instance"]),
    ("stage_instance_update", &["before", "after"]),
    ("subscription_create", &["subscription"]),
    ("subscription_delete", &["subscription"]),
    ("subscription_update", &["subscription"]),
    ("thread_create", &["thread"]),
    ("thread_delete", &["thread"]),
    ("thread_join", &["thread"]),
    ("thread_member_join", &["member"]),
    ("thread_member_remove", &["member"]),
    ("thread_remove", &["thread"]),
    ("thread_update", &["before", "after"]),
    ("typing", &["channel", "user", "when"]),
    ("user_update", &["before", "after"]),
    ("voice_channel_effect", &["effect"]),
    ("voice_state_update", &["member", "before", "after"]),
    ("webhooks_update", &["channel"]),
];

fn camel(name: &str) -> String {
    let words = name.split('_').map(|word| {
        let mut chars = word.chars();
        chars.next().map(|c| c.to_ascii_uppercase().to_string() + chars.as_str()).unwrap_or_default()
    });
    words.collect()
}

/// How many single-character edits separate two names. For suggesting corrections.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.chars().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let substitute = previous + usize::from(x != *y);
            previous = row[j + 1];
            row[j + 1] = substitute.min(row[j] + 1).min(previous + 1);
        }
    }
    row[b.len()]
}

fn unknown_event(name: &str, span: Span) -> Error {
    let closest = EVENTS.iter().map(|(event, _)| (distance(name, event), event)).min();
    let hint = match closest {
        Some((d, event)) if d <= 3 => format!("; did you mean `on_{event}`?"),
        _ => String::new(),
    };
    Error::new(span, format!("discord.py has no event called `on_{name}`{hint}"))
}

/// Whether the parameter is filled from the client and not from the event.
fn is_client_type(param: &Param) -> bool {
    matches!(
        type_name(&param.ty).as_deref(),
        Some("Bot" | "AutoShardedBot" | "Client" | "AutoShardedClient" | "Data" | "CommandTree")
    )
}

/// Works out the call `function(...)`, matching parameters to arguments by name, then by position.
/// Returns the arguments of the call.
pub fn match_params(
    params: &[Param],
    names: &[&str],
    function: &str,
    first: usize,
) -> Result<Vec<TokenStream>> {
    let mut used = vec![false; names.len()];
    let position = |param: &Param| names.iter().position(|name| param.name.trim_start_matches('_') == *name);
    for param in params.iter().skip(first).filter(|p| !is_client_type(p)) {
        if let Some(index) = position(param) {
            used[index] = true;
        }
    }
    let mut out = Vec::new();
    for param in params.iter().skip(first) {
        let ty = &param.ty;
        if is_client_type(param) {
            out.push(
                quote_spanned!(ty.span()=> <#ty as ::discord::events::FromClient>::from_client(&__client)?),
            );
            continue;
        }
        let index = position(param).or_else(|| {
            let free = used.iter().position(|used| !used)?;
            used[free] = true;
            Some(free)
        });
        let Some(index) = index else {
            let takes = match names {
                [] => "takes no arguments besides `Bot` or `Client`".to_owned(),
                names => format!("only has `{}`, besides `Bot` or `Client`", names.join("`, `")),
            };
            return Err(Error::new(param.span, format!("`{function}` {takes}")));
        };
        let arg = format_ident!("__arg{index}", span = ty.span());
        out.push(quote_spanned!(ty.span()=> #arg.clone()));
    }
    Ok(out)
}

fn pattern(count: usize) -> TokenStream {
    let args: Vec<_> = (0..count).map(|i| format_ident!("__arg{i}")).collect();
    match count {
        0 => quote!(_),
        1 => quote!(__arg0),
        _ => quote!((#(#args),*)),
    }
}

/// The handler as an expression of type `events::Handler`.
pub fn handler(callee: Callee<'_>, marker: &TokenStream, call: &[TokenStream], count: usize) -> TokenStream {
    let pattern = pattern(count);
    let call = callee.call(call);
    let capture = callee.capture();
    quote! {
        ::discord::__private::event_handler::<#marker, _>(move |__client, __args| {
            #capture
            async move {
                #[allow(unused_variables)]
                let #pattern = __args;
                #[allow(clippy::clone_on_copy)]
                let __result = #call.await;
                ::discord::__private::IntoHandlerResult::into_handler_result(__result)
            }
        })
    }
}

/// The marker type and argument names for a function called `on_*`.
pub fn lookup(ident: &Ident) -> Result<(TokenStream, &'static [&'static str], String)> {
    let full = ident.to_string();
    let Some(name) = full.strip_prefix("on_") else {
        return Err(Error::new(ident.span(), "the name of an event handler must start with `on_`"));
    };
    let Some((_, names)) = EVENTS.iter().find(|(event, _)| *event == name) else {
        return Err(unknown_event(name, ident.span()));
    };
    let marker = Ident::new(&camel(name), ident.span());
    Ok((quote!(::discord::events::#marker), names, name.to_owned()))
}

pub fn event(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    let args = Args::parse(args)?;
    args.finish(&[], "event")?;
    let function = prepare(item, "an event handler")?;
    let ident = &function.ident;
    let callee = Callee::Function(ident);
    if ident == "setup_hook" {
        let call = match_params(&function.params, &[], "setup_hook", 0)?;
        let handler = handler(callee, &quote!(::discord::events::Connect), &call, 0);
        return Ok(register(&function, target, &quote!(SetupHook(|| #handler))));
    }
    if ident == "before_identify_hook" {
        let names = ["shard_id", "initial"];
        let call = match_params(&function.params, &names, "before_identify_hook", 0)?;
        let handler = handler(callee, &quote!(::discord::events::BeforeIdentifyHook), &call, 2);
        return Ok(register(&function, target, &quote!(BeforeIdentifyHook(|| #handler))));
    }
    if ident == "on_error" {
        let call = match_params(&function.params, &["event", "error"], "on_error", 0)?;
        let call = call.into_iter().map(|arg| {
            // The error cannot be cloned, but there is only one handler for it.
            let text = arg.to_string();
            if text == "__arg0 . clone ()" {
                quote!(__event.into())
            } else if text == "__arg1 . clone ()" {
                quote!(__error)
            } else {
                arg
            }
        });
        let item = quote!(OnError(|| ::std::sync::Arc::new(|__client, __event, __error| {
            let __client = __client.clone();
            ::std::boxed::Box::pin(async move {
                ::discord::__private::IntoHandlerResult::into_handler_result(#ident(#(#call),*).await)
            })
        })));
        return Ok(register(&function, target, &item));
    }
    let (marker, names, name) = lookup(ident)?;
    let call = match_params(&function.params, names, &format!("on_{name}"), 0)?;
    let handler = handler(callee, &marker, &call, names.len());
    Ok(register(&function, target, &quote!(Event(#name, || #handler))))
}

pub fn listen(args: TokenStream, item: ItemFn, target: &str) -> Result<TokenStream> {
    let args = Args::parse(args)?;
    let function = prepare(item, "a listener")?;
    let (name, handler) = listener(&args, "listen", &function, Callee::Function(&function.ident))?;
    Ok(register(&function, target, &quote!(Listener(#name, || #handler))))
}

/// The name of the event and the handler of a function that listens for it.
pub fn listener(
    args: &Args,
    attribute: &str,
    function: &Function,
    callee: Callee<'_>,
) -> Result<(String, TokenStream)> {
    args.finish(&["name"], attribute)?;
    let event = match args.string_or_positional("name")? {
        Some(name) => Ident::new(&name.value(), name.span()),
        None => function.ident.clone(),
    };
    let (marker, names, name) = lookup(&event)?;
    let call = match_params(&function.params, names, &format!("on_{name}"), 0)?;
    Ok((name, handler(callee, &marker, &call, names.len())))
}
