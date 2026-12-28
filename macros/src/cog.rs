//! `#[commands::cog]` and the attributes inside it.

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{
    Attribute, Error, Expr, FnArg, Ident, ImplItem, ImplItemFn, ItemFn, ItemImpl, LitStr, ReceiverKind,
    Result, ReturnType,
};

use crate::app;
use crate::args::Args;
use crate::command::{self, Callee, attribute_args, finish_attrs, is_command, last_name};
use crate::events;
use crate::func::{Function, add_result, doc_comment, prepare};
use crate::tasks;

const CONTEXT: &str = "ctx: Context";
const INTERACTION: &str = "interaction: Interaction";

/// The special methods: name, what they take, and whether they answer yes or no.
const HOOKS: &[(&str, &[&str], bool)] = &[
    ("cog_load", &["bot: Bot"], false),
    ("cog_unload", &["bot: Bot"], false),
    ("cog_check", &[CONTEXT], true),
    ("bot_check", &[CONTEXT], true),
    ("bot_check_once", &[CONTEXT], true),
    ("cog_command_error", &[CONTEXT, "error: CommandError"], false),
    ("cog_before_invoke", &[CONTEXT], false),
    ("cog_after_invoke", &[CONTEXT], false),
    ("interaction_check", &[INTERACTION], true),
    ("cog_app_command_error", &[INTERACTION, "error: AppCommandError"], false),
];

/// Attributes that belong to another command of the cog, which is their argument.
const RELATED: &[&str] = &["error", "before_invoke", "after_invoke"];

/// Splits off the receiver, so that the method can be read like a function.
pub fn without_receiver(method: &ImplItemFn, what: &str) -> Result<(FnArg, ItemFn)> {
    let shared = method.sig.receiver().is_some_and(
        |receiver| matches!(&receiver.kind, ReceiverKind::Reference(_, _, mutability) if mutability.is_none()),
    );
    if !shared {
        return Err(Error::new(
            method.sig.ident.span(),
            format!(
                "{what} must take `&self`, because several can run at once; put what changes in a `Mutex`"
            ),
        ));
    }
    let mut sig = method.sig.clone();
    let mut inputs = sig.inputs.into_iter();
    let receiver = inputs.next().ok_or_else(|| Error::new(method.sig.ident.span(), "missing `&self`"))?;
    sig.inputs = inputs.collect();
    let item = ItemFn {
        attrs: method.attrs.clone(),
        vis: method.vis.clone(),
        sig,
        block: Box::new(method.block.clone()),
        modifiers: method.modifiers.clone(),
    };
    Ok((receiver, item))
}

/// Reads the method, and writes it back without the attributes on its parameters.
pub fn read(method: &mut ImplItemFn, what: &str) -> Result<Function> {
    let (receiver, item) = without_receiver(method, what)?;
    let function = prepare(item, what)?;
    write(method, &receiver, &function);
    Ok(function)
}

pub fn write(method: &mut ImplItemFn, receiver: &FnArg, function: &Function) {
    let ItemFn { attrs, sig, block, .. } = function.item.clone();
    method.attrs = attrs;
    method.sig = sig;
    method.sig.inputs.insert(0, receiver.clone());
    method.block = *block;
}

struct Parts {
    app: app::Parts,
    tasks: tasks::Parts,
    /// The variable of each command and the expression that builds it.
    commands: Vec<(Ident, TokenStream)>,
    /// Parent and child.
    children: Vec<(Ident, Ident)>,
    /// Statements that use the commands.
    related: Vec<TokenStream>,
    listeners: Vec<TokenStream>,
    hooks: Vec<TokenStream>,
}

pub fn variable(ident: &Ident) -> Ident {
    format_ident!("__command_{ident}", span = ident.span())
}

/// The name of another command of the same cog.
pub fn sibling(expr: &Expr, commands: &[Ident]) -> Result<Ident> {
    let name = match expr {
        Expr::Path(path) => path.path.segments.last().map(|segment| segment.ident.clone()),
        _ => None,
    };
    name.filter(|name| commands.contains(name))
        .map(|name| Ident::new(&variable(&name).to_string(), expr.span()))
        .ok_or_else(|| Error::new(expr.span(), "this is not a command of the same cog"))
}

fn special_name(name: &str, self_name: &str, ident: &Ident) -> Result<()> {
    if name.starts_with("cog_") || name.starts_with("bot_") {
        return Err(Error::new(
            ident.span(),
            format!("Commands or listeners must not start with cog_ or bot_ (in method {self_name}.{name})"),
        ));
    }
    Ok(())
}

fn hook(method: &mut ImplItemFn) -> Result<Option<TokenStream>> {
    let ident = method.sig.ident.clone();
    let name = ident.to_string();
    let Some((_, params, is_check)) = HOOKS.iter().find(|(hook, ..)| *hook == name) else { return Ok(None) };
    let (receiver, item) = without_receiver(method, &format!("`{name}`"))?;
    if item.sig.asyncness.is_none() {
        return Err(Error::new(item.sig.fn_token.span(), format!("`{name}` must be an `async fn`")));
    }
    let given = item.sig.inputs.len();
    if given > params.len() {
        return Err(Error::new(ident.span(), format!("`{name}` takes `{}`", params.join("`, `"))));
    }
    if !is_check {
        add_result(&mut method.sig.output, &mut method.block);
    } else if matches!(method.sig.output, ReturnType::Default) {
        return Err(Error::new(
            ident.span(),
            format!("`{name}` must return `bool` or `discord::Result<bool>`"),
        ));
    }
    let types = params.iter().map(|param| match *param {
        CONTEXT => quote!(::discord::ext::commands::Context),
        INTERACTION => quote!(::discord::Interaction),
        "error: AppCommandError" => quote!(::discord::app_commands::AppCommandError),
        "bot: Bot" => quote!(::discord::ext::commands::Bot),
        _ => quote!(::discord::ext::commands::CommandError),
    });
    let names: Vec<_> = (0..params.len()).map(|i| format_ident!("__arg{i}")).collect();
    let used = &names[..given];
    let (output, convert) = match is_check {
        true => (
            quote!(bool),
            quote!(::core::convert::Into::<::discord::__private::CheckResult>::into(__result).0),
        ),
        false => (quote!(()), quote!(::discord::__private::IntoHandlerResult::into_handler_result(__result))),
    };
    let handles_errors = match name.as_str() {
        "cog_command_error" => Some(format_ident!("has_error_handler")),
        "cog_app_command_error" => Some(format_ident!("has_app_command_error_handler")),
        _ => None,
    }
    .into_iter();
    Ok(Some(quote! {
        #(
            fn #handles_errors(&self) -> bool {
                true
            }
        )*
        #[allow(unused_variables)]
        async fn #ident(#receiver, #(#names: #types),*) -> ::discord::Result<#output> {
            let __result = Self::#ident(self, #(#used),*).await;
            #convert
        }
    }))
}

fn method(
    method: &mut ImplItemFn,
    self_name: &str,
    commands: &[Ident],
    defaults: Option<&Args>,
    parts: &mut Parts,
) -> Result<()> {
    let ident = method.sig.ident.clone();
    let name = ident.to_string();
    let callee = Callee::Method(&ident);

    if method.attrs.iter().any(app::is_command) {
        special_name(&name, self_name, &ident)?;
    }
    if parts.tasks.method(method)? || parts.app.method(method)? {
        return Ok(());
    }
    if let Some(index) = method.attrs.iter().position(is_command) {
        special_name(&name, self_name, &ident)?;
        let attr = method.attrs.remove(index);
        let attribute = last_name(&attr);
        let mut args = attribute_args(&attr)?;
        finish_attrs(&mut args, &attribute, &["name", "parent"])?;
        let (receiver, item) = without_receiver(method, "a command")?;
        let mut function = prepare(item, "a command")?;
        let build = command::build(&mut function, &args, &attribute, defaults, callee)?;
        write(method, &receiver, &function);
        if let Some(parent) = args.get("parent") {
            parts.children.push((sibling(parent, commands)?, variable(&ident)));
        }
        parts.commands.push((variable(&ident), build));
        return Ok(());
    }

    let is_listener = |attr: &Attribute| last_name(attr) == "listener";
    let listeners: Vec<_> = method.attrs.extract_if(.., |attr| is_listener(attr)).collect();
    if !listeners.is_empty() {
        special_name(&name, self_name, &ident)?;
        let function = read(method, "a listener")?;
        for attr in &listeners {
            let args = attribute_args(attr)?;
            let (event, handler) = events::listener(&args, "listener", &function, callee)?;
            parts.listeners.push(quote!((#event, #handler)));
        }
        return Ok(());
    }

    if let Some(index) = method.attrs.iter().position(|attr| RELATED.contains(&last_name(attr).as_str())) {
        let attr = method.attrs.remove(index);
        let attribute = last_name(&attr);
        let command = attr.parse_args::<Expr>().map_err(|error| {
            Error::new(
                error.span(),
                format!("`{attribute}` needs a command, like `#[commands::{attribute}(ping)]`"),
            )
        })?;
        let command = sibling(&command, commands)?;
        let (handler, set) = match attribute.as_str() {
            "error" => {
                let function = read(method, "an error handler")?;
                (command::error_handler(&function, callee)?, format_ident!("set_error_handler"))
            }
            _ => {
                let function = read(method, "a hook")?;
                (command::hook(&function, callee)?, format_ident!("set_{attribute}"))
            }
        };
        parts.related.push(quote!(#command.#set(#handler);));
        return Ok(());
    }

    parts.hooks.extend(hook(method)?);
    Ok(())
}

/// `is_group`: `#[commands::group_cog]`, whose application commands are in a group.
pub fn cog(args: TokenStream, mut block: ItemImpl, is_group: bool) -> Result<TokenStream> {
    let args = Args::parse(args)?;
    let mut defaults = None;
    let mut rest = Args { positional: Vec::new(), named: args.named };
    for expr in args.positional {
        match &expr {
            Expr::Call(call) if matches!(&*call.func, Expr::Path(path) if path.path.is_ident("command_attrs")) =>
            {
                let given = &call.args;
                let mut attrs = Args::parse(quote!(#given))?;
                finish_attrs(&mut attrs, "command_attrs", &[])?;
                defaults = Some(attrs);
            }
            _ => rest.positional.push(expr),
        }
    }
    let mut group = Args { positional: Vec::new(), named: Vec::new() };
    if is_group {
        rest.name_flags(&["group_nsfw", "group_auto_locale_strings"]);
        for (name, value) in std::mem::take(&mut rest.named) {
            match name.to_string().strip_prefix("group_") {
                Some("name" | "description" | "nsfw" | "auto_locale_strings" | "extras") => {
                    let short = Ident::new(&name.to_string()["group_".len()..], name.span());
                    group.named.push((short, value));
                }
                _ => rest.named.push((name, value)),
            }
        }
    }
    rest.finish(&["name", "description"], if is_group { "group_cog" } else { "cog" })?;
    if let Some((path, _)) = &block.trait_ {
        return Err(Error::new(path.span(), "`#[commands::cog]` goes on `impl MyCog`, without a trait"));
    }

    let self_ty = block.self_ty.clone();
    let self_name = crate::func::type_name(&self_ty).unwrap_or_default();
    let methods = |item: &ImplItem| match item {
        ImplItem::Fn(method) if method.attrs.iter().any(is_command) => Some(method.sig.ident.clone()),
        _ => None,
    };
    let commands: Vec<Ident> = block.items.iter().filter_map(methods).collect();

    let mut parts = Parts {
        app: app::Parts::new(&block),
        tasks: tasks::Parts::new(&block),
        commands: Vec::new(),
        children: Vec::new(),
        related: Vec::new(),
        listeners: Vec::new(),
        hooks: Vec::new(),
    };
    let mut errors: Option<Error> = None;
    for item in &mut block.items {
        let ImplItem::Fn(function) = item else { continue };
        if let Err(error) = method(function, &self_name, &commands, defaults.as_ref(), &mut parts) {
            app::recover_method(function);
            match &mut errors {
                Some(errors) => errors.combine(error),
                None => errors = Some(error),
            }
        }
    }
    let (impl_generics, _, where_clause) = block.generics.split_for_impl();
    let tasks::Parts { loops, hooks: loop_hooks, accessors, .. } = parts.tasks;
    let accessors = (!accessors.is_empty())
        .then(|| quote!(impl #impl_generics #self_ty #where_clause { #(#accessors)* }));
    if let Some(errors) = errors {
        let errors = errors.to_compile_error();
        return Ok(
            quote!(#errors #block #accessors impl #impl_generics ::discord::ext::commands::Cog for #self_ty #where_clause {}),
        );
    }

    let name =
        rest.string("name")?.map(|name| quote!(__definition.name = ::core::option::Option::Some(#name);));
    let description = match rest.string("description")? {
        Some(text) => Some(text.value()),
        None => doc_comment(&block.attrs),
    };
    let group = match is_group {
        true => {
            let name = match (group.get("name"), rest.string("name")?) {
                (Some(name), _) => quote!(#name),
                (None, Some(name)) => quote!(#name),
                (None, None) => {
                    let name = LitStr::new(&app::kebab(&self_name), self_ty.span());
                    quote!(#name)
                }
            };
            let new = app::new_group(&group, &name, description.as_deref(), &mut block.attrs)?;
            Some(quote!(__definition.group = ::core::option::Option::Some({ #new __command });))
        }
        false => None,
    };
    let description =
        description.map(|text| quote!(__definition.description = ::core::option::Option::Some(#text);));
    let Parts { app, commands, children, related, listeners, hooks, .. } = parts;
    let app_children = app.hybrid_children.iter().map(|(parent, child)| {
        quote_spanned!(parent.span()=> ::discord::__private::add_app_child(&#parent, #child.clone())?;)
    });
    let app = app.define(|name| {
        quote!(__definition.app_commands.push(::discord::app_commands::AnyCommand::from(#name.clone()));)
    });
    let roots =
        commands.iter().map(|(name, _)| name).filter(|name| children.iter().all(|(_, child)| child != *name));
    let builds =
        commands.iter().map(|(name, build)| quote!(let #name: ::discord::ext::commands::Command = #build?;));
    let children = children.iter().map(|(parent, child)| {
        quote_spanned!(parent.span()=> ::discord::__private::add_child(&#parent, #child.clone())?;)
    });
    Ok(quote! {
        #block
        #accessors

        impl #impl_generics ::discord::ext::commands::Cog for #self_ty #where_clause {
            #[doc(hidden)]
            fn __define(
                __cog: &::std::sync::Arc<Self>,
                __definition: &mut ::discord::__private::CogDefinition,
            ) -> ::discord::Result<()> {
                #name
                #description
                #group
                #app
                #( let __this = ::std::sync::Arc::clone(__cog); #builds )*
                #( let __this = ::std::sync::Arc::clone(__cog); #related )*
                #(#children)*
                #(#app_children)*
                #(#loops)*
                #(#loop_hooks)*
                #( __definition.commands.push(#roots.clone()); )*
                #( let __this = ::std::sync::Arc::clone(__cog); __definition.listeners.push(#listeners); )*
                ::core::result::Result::Ok(())
            }
            #(#hooks)*
        }
    })
}

pub fn is_ours(attr: &Attribute) -> bool {
    is_command(attr)
        || tasks::is_ours(attr)
        || last_name(attr) == "listener"
        || RELATED.contains(&last_name(attr).as_str())
}

/// The error for an attribute that only means something in a cog.
pub fn stray(name: &str) -> Error {
    Error::new(
        proc_macro2::Span::call_site(),
        format!("`{name}` goes on a method in an `impl` block with `#[commands::cog]`"),
    )
}
