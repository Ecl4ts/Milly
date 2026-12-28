//! Commands and groups of commands.

use std::any::TypeId;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fmt;
use std::ops::Deref;
use std::sync::{Arc, OnceLock, Weak};

use super::checks::{Check, IntoCheck};
use super::cog::{AnyCog, WeakCog};
use super::converter::Given;
use super::cooldowns::{ConcurrencySlot, CooldownMapping, MaxConcurrency};
use super::parameters::{AnyArg, Parameter, ParameterKind};
use super::{CheckFailure, CommandError, CommandRegistrationError, Context};
use crate::app_commands::commands::{ParameterData, numpy_parameters};
use crate::app_commands::{self, AnyCommand, AppCommandError};
use crate::errors::{Error, Result};
use crate::events::guarded;
use crate::internal::{BoxFuture, RwLock};

pub(crate) type Callback = Arc<dyn Fn(Context, Arguments) -> BoxFuture<'static, Result<()>> + Send + Sync>;
pub(crate) type CommandErrorHandler =
    Arc<dyn Fn(Context, CommandError) -> BoxFuture<'static, Result<()>> + Send + Sync>;
/// Something that runs before or after a command.
pub(crate) type Hook = Arc<dyn Fn(Context) -> BoxFuture<'static, Result<()>> + Send + Sync>;

/// The converted arguments of a command.
#[doc(hidden)]
#[derive(Default)]
pub struct Arguments(pub(crate) VecDeque<(&'static str, AnyArg)>);

impl Arguments {
    /// Takes the next argument.
    pub fn take<T: 'static>(&mut self) -> Result<T> {
        let (name, value) =
            self.0.pop_front().ok_or_else(|| Error::type_("a command got too few arguments"))?;
        value
            .downcast()
            .map(|value| *value)
            .map_err(|_| Error::type_(format!("the argument \"{name}\" of a command has the wrong type")))
    }
}

/// Takes the descriptions of parameters out of a doc comment with a NumPy `Parameters` section. What is
/// before that section is the help text, with one line per paragraph.
fn describe_from_doc(params: Vec<Parameter>, doc: &str) -> (Vec<Parameter>, Option<String>) {
    let lines: Vec<&str> = doc.lines().collect();
    let heading = lines.windows(2).position(|pair| {
        let title = pair[0].trim().to_ascii_lowercase();
        ["parameter", "parameters"].contains(&&*title)
            && pair[1].len() >= 3
            && pair[1].bytes().all(|byte| byte == b'-')
    });
    let Some(heading) = heading else { return (params, Some(doc.to_owned())) };
    let section = lines[heading + 2..].join("\n");
    let found = numpy_parameters(&section);
    let describe = |param: Parameter| {
        let text = found.iter().find(|(name, _)| *name == param.name() || *name == param.displayed_name());
        match text {
            Some((_, text)) if param.get_description().is_none() => param.description(text),
            _ => param,
        }
    };
    let paragraphs = lines[..heading].split(|line| line.is_empty()).filter(|lines| !lines.is_empty());
    let help = paragraphs.map(|lines| lines.join(" ")).collect::<Vec<_>>().join("\n");
    (params.into_iter().map(describe).collect(), Some(help))
}

/// What `ext.commands` makes of an error from the user's code.
pub(crate) fn invoke_error(error: Error) -> CommandError {
    match error {
        Error::CommandError(error) => *error,
        other => CommandError::CommandInvokeError { original: other.into() },
    }
}

/// Arguments for [`Context::invoke`]: a tuple with one value for each parameter.
pub trait IntoArguments {
    #[doc(hidden)]
    fn into_arguments(self) -> Vec<AnyArg>;
}

macro_rules! into_arguments {
    ($($t:ident)*) => {
        impl<$($t: Send + Sync + 'static),*> IntoArguments for ($($t,)*) {
            #[allow(non_snake_case)]
            fn into_arguments(self) -> Vec<AnyArg> {
                let ($($t,)*) = self;
                vec![$(Box::new($t)),*]
            }
        }
    };
}
into_arguments!();
into_arguments!(A);
into_arguments!(A B);
into_arguments!(A B C);
into_arguments!(A B C D);
into_arguments!(A B C D E);
into_arguments!(A B C D E F);
into_arguments!(A B C D E F G);
into_arguments!(A B C D E F G H);

struct Inner {
    params: Vec<Parameter>,
    callback: Callback,
    function: Option<TypeId>,
    module: &'static str,
    attrs: RwLock<Attrs>,
    on_error: RwLock<Option<CommandErrorHandler>>,
    before_invoke: RwLock<Option<Hook>>,
    after_invoke: RwLock<Option<Hook>>,
    checks: RwLock<Vec<Check>>,
    buckets: RwLock<Option<CooldownMapping>>,
    max_concurrency: RwLock<Option<MaxConcurrency>>,
    parent: RwLock<Weak<Inner>>,
    cog: RwLock<Option<WeakCog>>,
    group: OnceLock<GroupData>,
    app: OnceLock<AppSide>,
}

/// What makes a command a hybrid command.
struct AppSide {
    /// Nothing with `with_app_command = false`.
    command: Option<AnyCommand>,
    /// The subcommand that runs a group itself, as Discord cannot call groups.
    fallback: Option<app_commands::Command>,
}

/// A command that does not keep itself alive.
pub(crate) struct WeakCommand(Weak<Inner>);

impl WeakCommand {
    pub(crate) fn upgrade(&self) -> Option<Command> {
        self.0.upgrade().map(Command)
    }
}

struct GroupData {
    table: CommandTable,
    invoke_without_command: RwLock<bool>,
}

macro_rules! attributes {
    ($( $(#[$m:meta])* $get:ident, $set:ident: $t:ty; )*) => {
        #[derive(Clone, Default)]
        struct Attrs { $($get: $t),* }

        impl Command {
            $(
                $(#[$m])*
                pub fn $get(&self) -> $t {
                    self.0.attrs.read().$get.clone()
                }

                #[doc = concat!("Changes [`", stringify!($get), "`](Self::", stringify!($get), ").")]
                pub fn $set(&self, value: impl Into<$t>) {
                    self.0.attrs.write().$get = value.into();
                }
            )*
        }
    };
}

attributes! {
    /// The name.
    name, set_name: String;
    /// Whether the command can be used. If not, using it fails with
    /// [`CommandError::DisabledCommand`].
    enabled, set_enabled: bool;
    /// The long help text; the doc comment of the function unless given.
    help, set_help: Option<String>;
    /// The short help text.
    brief, set_brief: Option<String>;
    /// A replacement for the generated [`signature`](Command::signature) in the help.
    usage, set_usage: Option<String>;
    /// Whether a `#[rest]` parameter gets the text exactly as typed, including the whitespace
    /// around it.
    rest_is_raw, set_rest_is_raw: bool;
    /// Other names of the command.
    aliases, set_aliases: Vec<String>;
    /// Data of your own. The library does not use it.
    extras, set_extras: HashMap<String, serde_json::Value>;
    /// A text the help command shows before everything else.
    description, set_description: String;
    /// Whether the help command leaves the command out.
    hidden, set_hidden: bool;
    /// Whether a `Vec` parameter needs at least one value.
    require_var_positional, set_require_var_positional: bool;
    /// Whether arguments beyond the last parameter are ignored. If not, they are a
    /// [`CommandError::TooManyArguments`].
    ignore_extra, set_ignore_extra: bool;
    /// Whether the cooldown counts only after the arguments were converted.
    cooldown_after_parsing, set_cooldown_after_parsing: bool;
}

/// A command that is used by sending a message with its name.
///
/// Usually made with `#[bot::command]`. The value is a cheap handle: changes through one copy are
/// seen by all of them.
#[derive(Clone)]
pub struct Command(Arc<Inner>);

impl Command {
    /// Used by the macros.
    #[doc(hidden)]
    pub fn __new<Fut>(
        name: &str,
        function: Option<TypeId>,
        module: &'static str,
        callback: impl Fn(Context, Arguments) -> Fut + Send + Sync + 'static,
        params: Vec<Parameter>,
        doc: Option<&str>,
    ) -> Self
    where
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        let (params, help) = match doc {
            Some(doc) => describe_from_doc(params, doc),
            None => (params, None),
        };
        Self(Arc::new(Inner {
            params,
            callback: Arc::new(move |ctx, args| Box::pin(callback(ctx, args))),
            function,
            module,
            attrs: RwLock::new(Attrs {
                name: name.to_owned(),
                enabled: true,
                ignore_extra: true,
                help,
                ..Attrs::default()
            }),
            on_error: RwLock::default(),
            before_invoke: RwLock::default(),
            after_invoke: RwLock::default(),
            checks: RwLock::default(),
            buckets: RwLock::default(),
            max_concurrency: RwLock::default(),
            parent: RwLock::default(),
            cog: RwLock::default(),
            group: OnceLock::new(),
            app: OnceLock::new(),
        }))
    }

    /// Used by the macros: turns the command into a group.
    #[doc(hidden)]
    pub fn __group(&self, invoke_without_command: bool, case_insensitive: bool) {
        let _ = self.0.group.set(GroupData {
            table: CommandTable::new(case_insensitive),
            invoke_without_command: RwLock::new(invoke_without_command),
        });
    }

    /// The parameters without the context, in order.
    pub fn clean_params(&self) -> &[Parameter] {
        &self.0.params
    }

    pub(crate) fn function(&self) -> Option<TypeId> {
        self.0.function
    }

    /// The module the command was written in, such as `my_bot::cogs::music`.
    pub fn module(&self) -> &'static str {
        self.0.module
    }

    /// The command as a [`Group`], if it is one.
    pub fn as_group(&self) -> Option<Group> {
        self.0.group.get().map(|_| Group(self.clone()))
    }

    /// The group this command is in.
    pub fn parent(&self) -> Option<Group> {
        self.0.parent.read().upgrade().map(|inner| Group(Self(inner)))
    }

    /// The groups this command is in, starting with the closest.
    pub fn parents(&self) -> Vec<Group> {
        std::iter::successors(self.parent(), |group| group.parent()).collect()
    }

    /// The outermost group this command is in.
    pub fn root_parent(&self) -> Option<Group> {
        self.parents().pop()
    }

    /// The names of all groups this command is in. `one two` for the command `?one two three`.
    pub fn full_parent_name(&self) -> String {
        let names: Vec<_> = self.parents().iter().rev().map(|group| group.name()).collect();
        names.join(" ")
    }

    /// The name together with the names of the groups it is in, such as `one two three`.
    pub fn qualified_name(&self) -> String {
        let parent = self.full_parent_name();
        if parent.is_empty() { self.name() } else { format!("{parent} {}", self.name()) }
    }

    /// The cog this command belongs to.
    pub fn cog(&self) -> Option<AnyCog> {
        self.0.cog.read().as_ref().and_then(WeakCog::upgrade)
    }

    pub(crate) fn set_cog(&self, cog: &AnyCog) {
        *self.0.cog.write() = Some(cog.downgrade());
        self.app_side(|command| command.set_binding(cog));
    }

    pub(crate) fn unset_cog(&self) {
        *self.0.cog.write() = None;
        self.app_side(AnyCommand::unset_binding);
    }

    fn app_side(&self, change: impl Fn(&AnyCommand)) {
        if let Some(app) = self.0.app.get() {
            app.command.iter().for_each(&change);
            app.fallback.iter().for_each(|fallback| change(&fallback.into()));
        }
    }

    fn set_app_side(&self, app: AppSide) -> Result<()> {
        if let (Some(AnyCommand::Group(group)), Some(fallback)) = (&app.command, &app.fallback) {
            group.add_command(fallback)?;
        }
        for command in app.command.iter().filter_map(AnyCommand::as_command).chain(&app.fallback) {
            command.set_hybrid(WeakCommand(Arc::downgrade(&self.0)));
        }
        let _ = self.0.app.set(app);
        Ok(())
    }

    /// Used by the macros: makes this a hybrid command. Gives the slash command that runs it, if there is one,
    /// and the group for Discord if this is a group.
    #[doc(hidden)]
    pub fn __hybrid(
        &self,
        name: app_commands::locale_str,
        description: Option<app_commands::locale_str>,
        fallback: Option<app_commands::locale_str>,
        with_app_command: bool,
        params: impl FnOnce(&[Parameter]) -> Result<Vec<ParameterData>>,
    ) -> Result<(Option<app_commands::Command>, Option<app_commands::Group>)> {
        if !with_app_command {
            self.set_app_side(AppSide { command: None, fallback: None })?;
            return Ok((None, None));
        }
        let given = |text: String| (!text.is_empty()).then(|| text.into());
        let description = description
            .or_else(|| given(self.description()))
            .or_else(|| given(self.short_doc()))
            .unwrap_or_else(|| "…".into());
        let slash = |name| {
            let originals = &self.0.params;
            let params = app_commands::commands::spread_flags(params(originals)?, originals)?;
            let (help, module) = (self.help(), self.0.module);
            app_commands::Command::__new(
                name,
                Some(description.clone()),
                help.as_deref(),
                None,
                module,
                params,
                |_, _| async { Ok(()) },
            )
        };
        let (command, group, app) = if self.0.group.get().is_some() {
            let group = app_commands::Group::new(name, description.clone());
            group.set_module(self.0.module);
            let fallback = fallback.map(slash).transpose()?;
            let app = AppSide { command: Some(AnyCommand::Group(group.clone())), fallback: fallback.clone() };
            (fallback, Some(group), app)
        } else {
            let command = slash(name)?;
            let app = AppSide { command: Some((&command).into()), fallback: None };
            (Some(command), None, app)
        };
        self.set_app_side(app)?;
        Ok((command, group))
    }

    /// Whether this is a hybrid command: one made with `#[bot::hybrid_command]` or
    /// `#[bot::hybrid_group]`, which can be called with a prefix and as a slash command.
    pub fn is_hybrid(&self) -> bool {
        self.0.app.get().is_some()
    }

    /// The slash command of a hybrid command, or the group of slash commands of a hybrid group.
    /// `None` for other commands, and with `with_app_command = false`.
    pub fn app_command(&self) -> Option<AnyCommand> {
        self.0.app.get()?.command.clone()
    }

    /// The name of the slash command that runs a hybrid group itself.
    pub fn fallback(&self) -> Option<String> {
        self.0.app.get()?.fallback.as_ref().map(app_commands::Command::name)
    }

    /// Sets the function that suggests values for a parameter of a hybrid command while a user
    /// types. `#[autocomplete(function)]` on the parameter does the same.
    ///
    /// # Errors
    ///
    /// The command has no slash command, or no such parameter, or the parameter cannot have
    /// suggestions.
    pub fn autocomplete<M>(
        &self,
        name: &str,
        callback: impl app_commands::commands::IntoAutocomplete<M>,
    ) -> Result<()> {
        match (self.invoked_app_command(), self.as_group()) {
            (Some(command), _) => command.autocomplete(name, callback),
            (None, Some(_)) if self.is_hybrid() => Ok(()),
            (None, _) => Err(Error::type_("This command does not have a registered application command")),
        }
    }

    /// The slash command that runs this command.
    fn invoked_app_command(&self) -> Option<&app_commands::Command> {
        let app = self.0.app.get()?;
        app.command.as_ref().and_then(AnyCommand::as_command).or(app.fallback.as_ref())
    }

    /// The name of the cog this command belongs to.
    pub fn cog_name(&self) -> Option<String> {
        self.cog().map(|cog| cog.qualified_name())
    }

    /// The short help text: [`brief`](Self::brief), else the first line of [`help`](Self::help).
    pub fn short_doc(&self) -> String {
        let first_line = || self.help().and_then(|help| help.lines().next().map(str::to_owned));
        self.brief().or_else(first_line).unwrap_or_default()
    }

    /// How to use the command, such as `<member> [reason=None]`, for help texts.
    pub fn signature(&self) -> String {
        if let Some(usage) = self.usage() {
            return usage;
        }
        let require_var = self.require_var_positional();
        let parts: Vec<_> = self.0.params.iter().map(|param| param.signature(require_var)).collect();
        parts.join(" ")
    }

    /// A copy with the same settings and handlers. It is in no group or cog, and its cooldowns
    /// start afresh. A copied group has the same subcommands.
    pub fn copy(&self) -> Self {
        let inner = &self.0;
        let copy = Self(Arc::new(Inner {
            params: inner.params.clone(),
            callback: inner.callback.clone(),
            function: inner.function,
            module: inner.module,
            attrs: RwLock::new(inner.attrs.read().clone()),
            on_error: RwLock::new(inner.on_error.read().clone()),
            before_invoke: RwLock::new(inner.before_invoke.read().clone()),
            after_invoke: RwLock::new(inner.after_invoke.read().clone()),
            checks: RwLock::new(inner.checks.read().clone()),
            buckets: RwLock::new(inner.buckets.read().as_ref().map(CooldownMapping::copy)),
            max_concurrency: RwLock::new(inner.max_concurrency.read().as_ref().map(MaxConcurrency::copy)),
            parent: RwLock::default(),
            cog: RwLock::default(),
            group: OnceLock::new(),
            app: OnceLock::new(),
        }));
        if let Some(app) = inner.app.get() {
            let command = app.command.as_ref().map(|command| match command {
                AnyCommand::Command(command) => AnyCommand::Command(command.copy()),
                AnyCommand::Group(group) => AnyCommand::Group(group.copy()),
                menu @ AnyCommand::ContextMenu(_) => menu.clone(),
            });
            let fallback = app.fallback.as_ref().map(app_commands::Command::copy);
            // It worked for the original.
            let _ = copy.set_app_side(AppSide { command, fallback });
        }
        if let Some(group) = self.as_group() {
            copy.__group(group.invoke_without_command(), group.command_table().is_case_insensitive());
            for child in group.commands() {
                // The names were unique in the original.
                let _ = Group(copy.clone()).add_command(child.copy());
            }
        }
        copy
    }

    // Handlers, hooks and checks.

    /// Sets the function that is called when this command fails. The global
    /// `on_command_error` runs as well, but the default one stays silent.
    ///
    /// `#[bot::error(command)]` does the same.
    pub fn error<Fut>(&self, handler: impl Fn(Context, CommandError) -> Fut + Send + Sync + 'static)
    where
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        self.set_error_handler(Arc::new(move |ctx, error| Box::pin(handler(ctx, error))));
    }

    #[doc(hidden)]
    pub fn set_error_handler(&self, handler: CommandErrorHandler) {
        *self.0.on_error.write() = Some(handler);
    }

    pub(crate) fn clear_error_handler(&self) {
        *self.0.on_error.write() = None;
    }

    /// Whether the command has an error handler of its own.
    pub fn has_error_handler(&self) -> bool {
        self.0.on_error.read().is_some()
    }

    /// Sets a function that runs right before the command, after its checks and with its arguments
    /// converted.
    pub fn before_invoke<Fut>(&self, hook: impl Fn(Context) -> Fut + Send + Sync + 'static)
    where
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        self.set_before_invoke(Arc::new(move |ctx| Box::pin(hook(ctx))));
    }

    #[doc(hidden)]
    pub fn set_before_invoke(&self, hook: Hook) {
        *self.0.before_invoke.write() = Some(hook);
    }

    /// Sets a function that runs after the command, also if it failed. It does not run if the
    /// command could not start, for example because of a check.
    pub fn after_invoke<Fut>(&self, hook: impl Fn(Context) -> Fut + Send + Sync + 'static)
    where
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        self.set_after_invoke(Arc::new(move |ctx| Box::pin(hook(ctx))));
    }

    #[doc(hidden)]
    pub fn set_after_invoke(&self, hook: Hook) {
        *self.0.after_invoke.write() = Some(hook);
    }

    /// The checks of this command.
    pub fn checks(&self) -> Vec<Check> {
        self.0.checks.read().clone()
    }

    /// Adds a check: a function of the [`Context`] that decides whether the command may run.
    pub fn add_check<M>(&self, check: impl IntoCheck<M>) {
        self.0.checks.write().push(check.into_check());
    }

    /// Removes a check that was added. Nothing happens if the command does not have it.
    pub fn remove_check(&self, check: &Check) {
        self.0.checks.write().retain(|other| other != check);
    }

    /// The cooldown, if the command has one that does not depend on the context.
    pub fn cooldown(&self) -> Option<super::Cooldown> {
        self.0.buckets.read().as_ref().and_then(CooldownMapping::cooldown)
    }

    /// Sets or removes the cooldown. `#[commands::cooldown(rate, per, type)]` does the same.
    pub fn set_cooldown(&self, cooldown: impl Into<Option<CooldownMapping>>) {
        *self.0.buckets.write() = cooldown.into();
    }

    /// Sets or removes the limit on simultaneous uses. `#[commands::max_concurrency(number, per)]`
    /// does the same.
    pub fn set_max_concurrency(&self, limit: impl Into<Option<MaxConcurrency>>) {
        *self.0.max_concurrency.write() = limit.into();
    }

    fn buckets(&self) -> Option<CooldownMapping> {
        self.0.buckets.read().clone()
    }

    /// Whether the command is on cooldown for this context.
    pub fn is_on_cooldown(&self, ctx: &Context) -> bool {
        let time = ctx.timestamp();
        self.buckets()
            .and_then(|buckets| buckets.get_bucket(ctx, time))
            .is_some_and(|bucket| bucket.get_tokens(time) == 0)
    }

    /// Ends the cooldown for this context.
    pub fn reset_cooldown(&self, ctx: &Context) {
        if let Some(buckets) = self.buckets() {
            buckets.reset(ctx);
        }
    }

    /// How many seconds are left on the cooldown for this context; `0.0` if it is not on cooldown.
    pub fn get_cooldown_retry_after(&self, ctx: &Context) -> f64 {
        let time = ctx.timestamp();
        self.buckets()
            .and_then(|buckets| buckets.get_bucket(ctx, time))
            .map_or(0.0, |bucket| bucket.get_retry_after(time))
    }

    // Running.

    /// Reads and converts the arguments from the message.
    pub(crate) async fn parse_arguments(&self, ctx: &Context) -> Result<(), CommandError> {
        ctx.set_arguments(Arguments::default());
        let mut args = Arguments::default();
        for param in &self.0.params {
            ctx.set_current_parameter(Some(param.clone()));
            let eof = {
                let mut view = ctx.view();
                // A raw text keeps the whitespace in front of it.
                if !(param.kind() == ParameterKind::KeywordOnly && self.rest_is_raw()) {
                    view.skip_ws();
                }
                view.eof()
            };
            let missing = if param.type_().attachment { !ctx.has_attachments_left() } else { eof };
            if missing && param.kind() == ParameterKind::VarPositional && self.require_var_positional() {
                return Err(CommandError::MissingRequiredArgument { param: param.clone() });
            }
            let value = match param.get_default(ctx) {
                Some(default) if missing => default?,
                _ => param.transform(ctx).await?,
            };
            args.0.push_back((param.name(), value));
        }
        if !self.ignore_extra() {
            let mut view = ctx.view();
            view.skip_ws();
            if !view.eof() {
                let name = self.qualified_name();
                return Err(CommandError::TooManyArguments(format!("Too many arguments passed to {name}")));
            }
        }
        ctx.set_arguments(args);
        Ok(())
    }

    /// Gets the arguments from the options of a slash command, or from the message.
    async fn read_arguments(&self, ctx: &Context) -> Result<()> {
        let (Some(interaction), Some(command)) = (&ctx.interaction, self.invoked_app_command()) else {
            return Ok(self.parse_arguments(ctx).await?);
        };
        let namespace = interaction.namespace();
        let option = |name| namespace.get(&command.option_name(name)?);
        let mut args = Arguments::default();
        for param in &self.0.params {
            ctx.set_current_parameter(Some(param.clone()));
            let type_ = param.type_();
            let given = match type_.flags {
                Some(flags) => Given::Flags(
                    flags
                        .iter()
                        .filter_map(|flag| Some((flag.name.clone(), option(flag.attribute)?)))
                        .map(|(name, value)| Ok((name, super::hybrid::flag_texts(value)?)))
                        .collect::<Result<_>>()?,
                ),
                None => match (option(param.name()), param.get_default(ctx)) {
                    (Some(value), _) => Given::Value(value.clone()),
                    (None, Some(default)) => {
                        args.0.push_back((param.name(), default?));
                        continue;
                    }
                    // This is how an `Option` learns that there is nothing.
                    (None, None) if type_.optional => Given::Flags(BTreeMap::new()),
                    (None, None) => {
                        return Err(
                            AppCommandError::CommandSignatureMismatch { command: command.into() }.into()
                        );
                    }
                },
            };
            ctx.set_given(given);
            args.0.push_back((param.name(), param.transform(ctx).await?));
        }
        ctx.set_arguments(args);
        Ok(())
    }

    /// Runs the command for its slash command.
    pub(crate) async fn invoke_interaction(
        &self,
        ctx: &Context,
        command: &app_commands::Command,
    ) -> Result<(), Error> {
        let slot = self.prepare(ctx).await?;
        self.call(ctx, ctx.take_arguments())
            .await
            .map_err(|error| AppCommandError::from_invoke(&command.into(), error))?;
        drop(slot);
        self.call_after_hooks(ctx).await
    }

    fn prepare_cooldowns(&self, ctx: &Context) -> Result<(), CommandError> {
        let Some(buckets) = self.buckets() else { return Ok(()) };
        let time = ctx.timestamp();
        let bucket = buckets.get_bucket(ctx, time);
        match (buckets.update_rate_limit(ctx, time, 1), bucket) {
            (Some(retry_after), Some(cooldown)) => {
                Err(CommandError::CommandOnCooldown { cooldown, retry_after, type_: buckets.type_() })
            }
            _ => Ok(()),
        }
    }

    async fn prepare(&self, ctx: &Context) -> Result<Option<ConcurrencySlot>> {
        ctx.set_command(Some(self.clone()));
        if !self.can_run(ctx).await? {
            let name = self.qualified_name();
            return Err(
                CheckFailure::Message(format!("The check functions for command {name} failed.")).into()
            );
        }
        let limit = self.0.max_concurrency.read().clone();
        let slot = match limit {
            Some(limit) => Some(limit.acquire(ctx).await?),
            None => None,
        };
        if self.cooldown_after_parsing() {
            self.read_arguments(ctx).await?;
            self.prepare_cooldowns(ctx)?;
        } else {
            self.prepare_cooldowns(ctx)?;
            self.read_arguments(ctx).await?;
        }
        self.call_before_hooks(ctx).await?;
        Ok(slot)
    }

    /// Runs the function with the arguments that were parsed, and nothing around it.
    pub(crate) async fn call(&self, ctx: &Context, args: Arguments) -> Result<()> {
        guarded((self.0.callback)(ctx.clone(), args)).await
    }

    /// Runs the function and the hooks after it. `slot` is given back in between.
    async fn call_injected(&self, ctx: &Context, slot: Option<ConcurrencySlot>) -> Result<()> {
        let result = self.call(ctx, ctx.take_arguments()).await.map_err(|error| {
            ctx.set_command_failed();
            invoke_error(error).into()
        });
        drop(slot);
        self.call_after_hooks(ctx).await?;
        result
    }

    /// Runs the hooks that come before the command: its own, the cog's and the bot's.
    pub async fn call_before_hooks(&self, ctx: &Context) -> Result<()> {
        let own = self.0.before_invoke.read().clone();
        if let Some(hook) = own {
            hook(ctx.clone()).await?;
        }
        if let Some(cog) = self.cog() {
            cog.before_invoke(ctx.clone()).await?;
        }
        ctx.bot.call_hook(ctx, |bot| &bot.before_invoke).await
    }

    /// Runs the hooks that come after the command: its own, the cog's and the bot's.
    pub async fn call_after_hooks(&self, ctx: &Context) -> Result<()> {
        let own = self.0.after_invoke.read().clone();
        if let Some(hook) = own {
            hook(ctx.clone()).await?;
        }
        if let Some(cog) = self.cog() {
            cog.after_invoke(ctx.clone()).await?;
        }
        ctx.bot.call_hook(ctx, |bot| &bot.after_invoke).await
    }

    /// Runs the checks of the bot, the cog and the command. A check that fails with an error makes
    /// this fail with the same error.
    pub async fn can_run(&self, ctx: &Context) -> Result<bool> {
        if !self.enabled() {
            return Err(CommandError::DisabledCommand(format!("{} command is disabled", self.name())).into());
        }
        let original = ctx.command();
        ctx.set_command(Some(self.clone()));
        let result = self.run_checks(ctx).await;
        ctx.set_command(original);
        result
    }

    async fn run_checks(&self, ctx: &Context) -> Result<bool> {
        if let (Some(interaction), Some(command)) = (&ctx.interaction, self.invoked_app_command()) {
            let bot = &ctx.bot;
            if !bot.can_run(ctx, true).await?
                || !bot.can_run(ctx, false).await?
                || !command.check_can_run(interaction).await?
            {
                return Ok(false);
            }
        } else if !ctx.bot.can_run(ctx, false).await? {
            let name = self.qualified_name();
            return Err(CheckFailure::Message(format!(
                "The global check functions for command {name} failed."
            ))
            .into());
        }
        if let Some(cog) = self.cog()
            && !cog.check(ctx.clone()).await?
        {
            return Ok(false);
        }
        for check in self.checks() {
            if !check.predicate(ctx).await? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Runs the command the way a message does: with checks, cooldown, arguments from the message
    /// and hooks. A group looks for a subcommand.
    pub fn invoke<'a>(&'a self, ctx: &'a Context) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let Some(group) = self.0.group.get() else {
                let slot = self.prepare(ctx).await?;
                // The parent group has set these, but there is no further subcommand.
                ctx.set_subcommand(None, None);
                return self.call_injected(ctx, slot).await;
            };
            let early = !*group.invoke_without_command.read();
            let slot = if early { self.prepare(ctx).await? } else { None };
            let (subcommand, trigger, position) = self.next_subcommand(ctx, &group.table);
            if early {
                self.call_injected(ctx, slot).await?;
            }
            ctx.push_invoked_parent();
            if let Some(subcommand) = subcommand {
                ctx.set_invoked_with(trigger);
                subcommand.invoke(ctx).await
            } else if early {
                Ok(())
            } else {
                *ctx.view() = position;
                let slot = self.prepare(ctx).await?;
                ctx.set_subcommand(None, None);
                self.call_injected(ctx, slot).await
            }
        })
    }

    /// Runs the command again without checks and cooldowns. The arguments are read from the
    /// message again.
    pub fn reinvoke<'a>(&'a self, ctx: &'a Context, call_hooks: bool) -> BoxFuture<'a, Result<()>> {
        Box::pin(async move {
            let Some(group) = self.0.group.get() else {
                ctx.set_subcommand(None, None);
                return self.reinvoke_self(ctx, call_hooks).await;
            };
            let early = !*group.invoke_without_command.read();
            if early {
                ctx.set_command(Some(self.clone()));
                self.parse_arguments(ctx).await?;
                if call_hooks {
                    self.call_before_hooks(ctx).await?;
                }
            }
            let (subcommand, trigger, position) = self.next_subcommand(ctx, &group.table);
            if early {
                self.recall(ctx, call_hooks).await?;
            }
            ctx.push_invoked_parent();
            if let Some(subcommand) = subcommand {
                ctx.set_invoked_with(trigger);
                subcommand.reinvoke(ctx, call_hooks).await
            } else if early {
                Ok(())
            } else {
                *ctx.view() = position;
                ctx.set_subcommand(None, None);
                self.reinvoke_self(ctx, call_hooks).await
            }
        })
    }

    async fn reinvoke_self(&self, ctx: &Context, call_hooks: bool) -> Result<()> {
        ctx.set_command(Some(self.clone()));
        self.parse_arguments(ctx).await?;
        if call_hooks {
            self.call_before_hooks(ctx).await?;
        }
        self.recall(ctx, call_hooks).await
    }

    async fn recall(&self, ctx: &Context, call_hooks: bool) -> Result<()> {
        let result = self.call(ctx, ctx.take_arguments()).await;
        if result.is_err() {
            ctx.set_command_failed();
        }
        if call_hooks {
            self.call_after_hooks(ctx).await?;
        }
        result
    }

    /// Reads the name of a subcommand from the message. Also gives the position before it.
    fn next_subcommand(
        &self,
        ctx: &Context,
        table: &CommandTable,
    ) -> (Option<Self>, Option<String>, super::StringView) {
        let (trigger, position) = {
            let mut view = ctx.view();
            let position = view.clone();
            view.skip_ws();
            (view.get_word(), position)
        };
        let trigger = (!trigger.is_empty()).then_some(trigger);
        let subcommand = trigger.as_deref().and_then(|name| table.get(name));
        ctx.set_subcommand(subcommand.clone(), trigger.clone());
        (subcommand, trigger, position)
    }

    /// Calls the error handlers of the command and its cog, then dispatches `on_command_error`.
    pub(crate) async fn dispatch_error(&self, ctx: &Context, error: CommandError) -> Result<()> {
        ctx.set_command_failed();
        let own = self.0.on_error.read().clone();
        let handled = async {
            if let Some(handler) = own {
                guarded(handler(ctx.clone(), error.clone())).await?;
            }
            if let Some(cog) = self.cog() {
                cog.command_error(ctx.clone(), error.clone()).await?;
            }
            Ok(())
        }
        .await;
        ctx.bot.dispatch_command_error(ctx, error);
        handled
    }
}

impl PartialEq for Command {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Command {}

/// The qualified name.
impl fmt::Display for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.qualified_name())
    }
}

impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Command name={:?}>", self.qualified_name())
    }
}

/// The commands of a bot or a group by name and alias.
#[doc(hidden)]
#[derive(Default)]
pub struct CommandTable(RwLock<Table>);

#[derive(Default)]
struct Table {
    case_insensitive: bool,
    commands: std::collections::BTreeMap<String, Command>,
}

impl Table {
    fn key(&self, name: &str) -> String {
        if self.case_insensitive { name.to_lowercase() } else { name.to_owned() }
    }
}

impl CommandTable {
    pub(crate) fn new(case_insensitive: bool) -> Self {
        Self(RwLock::new(Table { case_insensitive, ..Table::default() }))
    }

    pub(crate) fn get(&self, name: &str) -> Option<Command> {
        let table = self.0.read();
        table.commands.get(&table.key(name)).cloned()
    }

    pub(crate) fn is_case_insensitive(&self) -> bool {
        self.0.read().case_insensitive
    }

    /// Changes whether case matters. Commands that are already there are entered again, which fails if
    /// two names differ only in case.
    pub(crate) fn set_case_insensitive(&self, value: bool) -> Result<(), CommandRegistrationError> {
        let mut table = self.0.write();
        table.case_insensitive = value;
        for (name, command) in std::mem::take(&mut table.commands) {
            let key = table.key(&name);
            if table.commands.insert(key, command.clone()).is_some() {
                return Err(CommandRegistrationError { alias_conflict: command.name() != name, name });
            }
        }
        Ok(())
    }

    fn add(&self, command: &Command) -> Result<(), CommandRegistrationError> {
        let mut table = self.0.write();
        let names = std::iter::once(command.name()).chain(command.aliases());
        let mut entered = Vec::new();
        for (index, name) in names.enumerate() {
            let key = table.key(&name);
            if table.commands.contains_key(&key) {
                for key in entered {
                    table.commands.remove(&key);
                }
                return Err(CommandRegistrationError { name, alias_conflict: index > 0 });
            }
            table.commands.insert(key.clone(), command.clone());
            entered.push(key);
        }
        Ok(())
    }

    fn remove(&self, name: &str) -> Option<Command> {
        let mut table = self.0.write();
        let key = table.key(name);
        let command = table.commands.remove(&key)?;
        // Removing an alias leaves the command and its other aliases.
        let is_alias = command.aliases().iter().any(|alias| table.key(alias) == key);
        if !is_alias {
            table.commands.retain(|_, other| *other != command);
        }
        Some(command)
    }
}

/// What a [`Bot`](super::Bot) and a [`Group`] have in common: they contain commands.
pub trait GroupMixin {
    #[doc(hidden)]
    fn command_table(&self) -> &CommandTable;

    /// Whether the commands in it are found in any mix of upper and lower case.
    fn case_insensitive(&self) -> bool {
        self.command_table().is_case_insensitive()
    }

    /// The group itself, unless this is a bot.
    #[doc(hidden)]
    fn as_command(&self) -> Option<&Command> {
        None
    }

    /// All commands by their names and aliases.
    fn all_commands(&self) -> HashMap<String, Command> {
        self.command_table().0.read().commands.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
    }

    /// The commands, each once, sorted by name.
    fn commands(&self) -> Vec<Command> {
        let mut seen = HashSet::new();
        let table = self.command_table().0.read();
        let mut commands: Vec<_> =
            table.commands.values().filter(|command| seen.insert(Arc::as_ptr(&command.0))).cloned().collect();
        drop(table);
        commands.sort_by_cached_key(Command::name);
        commands
    }

    /// Adds a command. Fails with [`CommandRegistrationError`] if the name or an alias is taken.
    fn add_command<M>(&self, command: impl IntoCommand<M>) -> Result<()>
    where
        Self: Sized,
    {
        let command = command.into_command()?;
        self.command_table().add(&command)?;
        if let Err(error) = self.add_app_command(&command) {
            self.command_table().remove(&command.name());
            return Err(error);
        }
        if let Some(parent) = self.as_command() {
            *command.0.parent.write() = Arc::downgrade(&parent.0);
        }
        Ok(())
    }

    /// Removes a command by its name, and gives it back. With an alias, only that alias is removed.
    fn remove_command(&self, name: &str) -> Option<Command> {
        let command = self.command_table().remove(name)?;
        if command.name() == name {
            self.remove_app_command(&command);
        }
        Some(command)
    }

    /// Adds the slash command of a hybrid command where this command was added.
    #[doc(hidden)]
    fn add_app_command(&self, command: &Command) -> Result<()> {
        let Some(parent) = self.as_command() else { return Ok(()) };
        let nested = command.is_hybrid() && command.0.group.get().is_some();
        if !parent.is_hybrid() {
            return if nested {
                Err(Error::type_("HybridGroup parent must be HybridGroup not Group"))
            } else {
                Ok(())
            };
        }
        if !command.is_hybrid() {
            let text = "The command passed must be a subclass of HybridCommand or HybridGroup";
            return Err(Error::type_(text));
        }
        if nested && parent.parent().is_some() {
            let name = command.qualified_name();
            let text = format!("'{name}' is too nested, groups can only be nested at most one level");
            return Err(Error::value(text));
        }
        if let (Some(AnyCommand::Group(group)), Some(command)) = (parent.app_command(), command.app_command())
        {
            group.add_command(command)?;
        }
        Ok(())
    }

    #[doc(hidden)]
    fn remove_app_command(&self, command: &Command) {
        if let (Some(AnyCommand::Group(group)), Some(command)) =
            (self.as_command().and_then(Command::app_command), command.app_command())
        {
            group.remove_command(&command.name());
        }
    }

    /// All commands, including those in groups.
    fn walk_commands(&self) -> Vec<Command> {
        let mut result = Vec::new();
        for command in self.commands() {
            result.push(command.clone());
            if let Some(group) = command.as_group() {
                result.extend(group.walk_commands());
            }
        }
        result
    }

    /// Finds a command by its name or alias. Names of subcommands follow their group after a
    /// space, such as `"tag create"`.
    fn get_command(&self, name: &str) -> Option<Command> {
        let mut names = name.split_whitespace();
        let mut command = self.command_table().get(names.next()?)?;
        for name in names {
            // As in discord.py, what follows a command that is not a group is ignored.
            let Some(group) = command.as_group() else { break };
            command = group.command_table().get(name)?;
        }
        Some(command)
    }

    /// Removes all commands, also from the groups inside.
    fn recursively_remove_all_commands(&self) {
        for command in self.commands() {
            if let Some(group) = command.as_group() {
                group.recursively_remove_all_commands();
            }
            self.remove_command(&command.name());
        }
    }
}

/// A command that contains other commands. It dereferences to [`Command`].
#[derive(Clone, PartialEq, Eq)]
pub struct Group(pub(crate) Command);

impl Group {
    /// Whether the group's own function runs only if no subcommand was used.
    pub fn invoke_without_command(&self) -> bool {
        self.0.0.group.get().is_some_and(|group| *group.invoke_without_command.read())
    }

    /// Changes [`invoke_without_command`](Self::invoke_without_command).
    pub fn set_invoke_without_command(&self, value: bool) {
        if let Some(group) = self.0.0.group.get() {
            *group.invoke_without_command.write() = value;
        }
    }
}

impl Deref for Group {
    type Target = Command;

    fn deref(&self) -> &Command {
        &self.0
    }
}

impl GroupMixin for Group {
    fn command_table(&self) -> &CommandTable {
        // A `Group` is only made from commands that have group data.
        &self
            .0
            .0
            .group
            .get_or_init(|| GroupData {
                table: CommandTable::default(),
                invoke_without_command: RwLock::default(),
            })
            .table
    }

    fn as_command(&self) -> Option<&Command> {
        Some(&self.0)
    }
}

impl fmt::Display for Group {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl fmt::Debug for Group {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<Group name={:?}>", self.qualified_name())
    }
}

/// Things that can be used where a command is expected: a [`Command`], a [`Group`], or a function
/// with a command attribute.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a command",
    note = "functions need `#[bot::command]` or `#[commands::command]`"
)]
pub trait IntoCommand<Marker> {
    #[doc(hidden)]
    fn into_command(self) -> Result<Command>;
}

impl IntoCommand<()> for Command {
    fn into_command(self) -> Result<Command> {
        Ok(self)
    }
}

impl IntoCommand<()> for Group {
    fn into_command(self) -> Result<Command> {
        Ok(self.0)
    }
}

impl<M, F: crate::registry::FnItem<M>> IntoCommand<(M,)> for F {
    fn into_command(self) -> Result<Command> {
        crate::registry::command_for(TypeId::of::<F>())
            .unwrap_or_else(|| Err(Error::type_(format!("{} is not a command", std::any::type_name::<F>()))))
    }
}
