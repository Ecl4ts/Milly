//! The help command: [`DefaultHelpCommand`], [`MinimalHelpCommand`] and the means to write your own.

use std::fmt;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use super::bot::Bot;
use super::checks::{Check, IntoCheck};
use super::cog::AnyCog;
use super::context::Context;
use super::core::{Arguments, Command, Group, GroupMixin};
use super::errors::CommandError;
use super::parameters::Parameter;
use crate::abc::{MessageTarget, Messageable};
use crate::channel::MessageableChannel;
use crate::internal::BoxFuture;
use crate::member::MemberOrUser;
use crate::message::{MentionKind, find_mentions};
use crate::{Error, Result};

/// Collects lines into pages that fit into Discord messages.
///
/// ```
/// use discord::ext::commands::Paginator;
///
/// let mut paginator = Paginator::new().max_size(40);
/// for number in 1..=6 {
///     paginator.add_line(&format!("line {number}"))?;
/// }
/// assert_eq!(paginator.pages()[1], "```\nline 5\nline 6\n```");
/// # Ok::<(), discord::Error>(())
/// ```
#[derive(Clone, Debug)]
pub struct Paginator {
    /// The first line of every page. Three backticks by default.
    pub prefix: Option<String>,
    /// The last line of every page. Three backticks by default.
    pub suffix: Option<String>,
    /// How many characters a page may have. 2000 by default.
    pub max_size: usize,
    /// What separates lines. A line break by default.
    pub linesep: String,
    current: Vec<String>,
    count: usize,
    pages: Vec<String>,
}

impl Default for Paginator {
    fn default() -> Self {
        Self::new()
    }
}

fn length(text: &str) -> usize {
    text.chars().count()
}

impl Paginator {
    /// Creates a paginator that wraps pages in a code block.
    pub fn new() -> Self {
        let mut paginator = Self {
            prefix: Some("```".to_owned()),
            suffix: Some("```".to_owned()),
            max_size: 2000,
            linesep: "\n".to_owned(),
            current: Vec::new(),
            count: 0,
            pages: Vec::new(),
        };
        paginator.clear();
        paginator
    }

    /// The first line of every page, or `None` for none.
    #[must_use]
    pub fn prefix<'a>(mut self, prefix: impl Into<Option<&'a str>>) -> Self {
        self.prefix = prefix.into().map(str::to_owned);
        self.clear();
        self
    }

    /// The last line of every page, or `None` for none.
    #[must_use]
    pub fn suffix<'a>(mut self, suffix: impl Into<Option<&'a str>>) -> Self {
        self.suffix = suffix.into().map(str::to_owned);
        self
    }

    /// How many characters a page may have.
    #[must_use]
    pub fn max_size(mut self, max_size: usize) -> Self {
        self.max_size = max_size;
        self
    }

    /// What separates lines.
    #[must_use]
    pub fn linesep(mut self, linesep: &str) -> Self {
        linesep.clone_into(&mut self.linesep);
        self.clear();
        self
    }

    /// Removes all pages.
    pub fn clear(&mut self) {
        self.pages.clear();
        self.start_page();
    }

    fn start_page(&mut self) {
        self.current = self.prefix.iter().cloned().collect();
        self.count = self.prefix.as_ref().map_or(0, |prefix| length(prefix) + length(&self.linesep));
    }

    /// Adds a line, on a new page if the current one is full. Chain `.empty(true)` to have an empty line
    /// after it.
    ///
    /// Fails if the line does not fit on a page of its own.
    pub fn add_line(&mut self, line: &str) -> Result<AddedLine<'_>> {
        let (size, linesep) = (length(line), length(&self.linesep));
        let prefix = self.prefix.as_deref().map_or(0, length);
        let suffix = self.suffix.as_deref().map_or(0, length);
        let largest = self.max_size.saturating_sub(prefix + suffix + 2 * linesep);
        if size > largest {
            return Err(Error::msg(format!("Line exceeds maximum page size {largest}")));
        }
        if self.count + size + linesep > self.max_size.saturating_sub(suffix) {
            self.close_page();
        }
        self.count += size + linesep;
        self.current.push(line.to_owned());
        Ok(AddedLine(self))
    }

    /// Ends the current page, so that the next line starts a new one.
    pub fn close_page(&mut self) {
        self.current.extend(self.suffix.clone());
        self.pages.push(self.current.join(&self.linesep));
        self.start_page();
    }

    /// The number of characters on all pages.
    pub fn len(&self) -> usize {
        self.pages.iter().map(|page| length(page)).sum::<usize>() + self.count
    }

    /// Whether nothing was added yet.
    pub fn is_empty(&self) -> bool {
        self.pages.is_empty() && self.current.len() <= usize::from(self.prefix.is_some())
    }

    /// Ends the current page if it has lines, and returns all pages.
    pub fn pages(&mut self) -> Vec<String> {
        if self.current.len() > usize::from(self.prefix.is_some()) {
            self.close_page();
        }
        self.pages.clone()
    }
}

/// A line that [`Paginator::add_line`] added.
#[derive(Debug)]
pub struct AddedLine<'a>(&'a mut Paginator);

impl AddedLine<'_> {
    /// Whether an empty line follows.
    pub fn empty(self, value: bool) {
        if value {
            self.0.count += length(&self.0.linesep);
            self.0.current.push(String::new());
        }
    }
}

/// Where a help command sends its pages.
#[derive(Clone, Debug)]
pub enum HelpDestination {
    /// The channel of the command.
    Channel(MessageableChannel),
    /// The direct messages of the one who asked.
    Author(MemberOrUser),
}

impl Messageable for HelpDestination {
    fn message_target(&self) -> MessageTarget {
        match self {
            Self::Channel(channel) => channel.message_target(),
            Self::Author(author) => author.message_target(),
        }
    }
}

/// Every cog with its commands. The commands without a cog are under `None`, at the end.
pub type BotMapping = Vec<(Option<AnyCog>, Vec<Command>)>;

macro_rules! hooks {
    (
        async { $( $(#[$am:meta])* fn $an:ident($($aa:ident: $at:ty),*) -> $ao:ty; )* }
        sync { $( $(#[$sm:meta])* fn $sn:ident($($sa:ident: $st:ty),*) -> $so:ty; )* }
    ) => {
        /// A help command. Implement it to change one of the built-in ones or to write your own.
        ///
        /// Inheritance works like this: put the help command you start from in a field, name its type as
        /// [`Parent`](Self::Parent) and return the field from [`parent`](Self::parent). Everything you do
        /// not define comes from there. Where Python says `super().method(...)`, write
        /// `MinimalHelpCommand::method(self, ...)`.
        ///
        /// ```
        /// use discord::prelude::*;
        /// use discord::ext::commands::{HelpCommand, MinimalHelpCommand};
        ///
        /// #[derive(Clone, Default)]
        /// struct EmbedHelp {
        ///     base: MinimalHelpCommand,
        /// }
        ///
        /// impl HelpCommand for EmbedHelp {
        ///     type Parent = MinimalHelpCommand;
        ///     fn parent(&mut self) -> &mut MinimalHelpCommand {
        ///         &mut self.base
        ///     }
        ///
        ///     async fn send_pages(&mut self) -> discord::Result<()> {
        ///         let destination = self.get_destination();
        ///         for page in self.base.paginator.pages() {
        ///             destination.send("").embed(Embed::new().description(page)).await?;
        ///         }
        ///         Ok(())
        ///     }
        /// }
        ///
        /// let bot = commands::Bot::new("!", Intents::default()).help_command(EmbedHelp::default());
        /// ```
        ///
        /// To start from nothing, use [`BaseHelpCommand`], which is `commands.HelpCommand` in discord.py.
        ///
        /// Each use of the command works on a clone of its own, so the methods may change `self`.
        pub trait HelpCommand: Clone + Send + Sync + 'static {
            /// The help command to inherit from: [`BaseHelpCommand`], [`DefaultHelpCommand`] or
            /// [`MinimalHelpCommand`].
            type Parent: HelpParent;

            /// The field with the parent.
            fn parent(&mut self) -> &mut Self::Parent;

            /// The context the command was used in.
            ///
            /// # Panics
            ///
            /// If the help command is not running.
            fn context(&mut self) -> Context {
                self.parent().base().context.clone().expect("the help command is not running")
            }

            /// The name the command was called by, which may be an alias. If it was started by
            /// [`Context::send_help`], this is the name of the command.
            fn invoked_with(&mut self) -> String {
                let own_name = self.parent().base().command_name.clone();
                let ctx = self.context();
                match ctx.command() {
                    Some(command) if command.name() == own_name => ctx.invoked_with().unwrap_or(own_name),
                    _ => own_name,
                }
            }

            $( $(#[$am])*
            fn $an(&mut self $(, $aa: $at)*) -> impl Future<Output = Result<$ao>> + Send {
                <Self::Parent as HelpParent>::$an(self $(, $aa)*)
            } )*
            $( $(#[$sm])*
            fn $sn(&mut self $(, $sa: $st)*) -> $so {
                <Self::Parent as HelpParent>::$sn(self $(, $sa)*)
            } )*
        }

        /// The built-in help commands, which others can inherit from. There is no need to use it directly.
        #[allow(missing_docs, reason = "the same methods as in `HelpCommand`")]
        pub trait HelpParent: Send + Sync + Sized + 'static {
            #[doc(hidden)]
            fn base(&mut self) -> &mut BaseHelpCommand;
            $( #[doc(hidden)]
            fn $an<H: HelpCommand<Parent = Self>>(this: &mut H $(, $aa: $at)*)
                -> impl Future<Output = Result<$ao>> + Send
            {
                BaseHelpCommand::$an(this $(, $aa)*)
            } )*
            $( #[doc(hidden)]
            fn $sn<H: HelpCommand<Parent = Self>>(this: &mut H $(, $sa: $st)*) -> $so {
                BaseHelpCommand::$sn(this $(, $sa)*)
            } )*
        }
    };
}

hooks! {
    async {
        /// Runs before anything else, with the text after the command.
        fn prepare_help_command(ctx: Context, command: Option<String>) -> ();
        /// What the command does: finds what was asked for and calls the matching `send_` method.
        fn command_callback(ctx: Context, command: Option<String>) -> ();
        /// Shows the overview of the bot. Does nothing in [`BaseHelpCommand`], like the other `send_`
        /// methods for help pages.
        fn send_bot_help(mapping: BotMapping) -> ();
        /// Shows help for a cog.
        fn send_cog_help(cog: AnyCog) -> ();
        /// Shows help for a group.
        fn send_group_help(group: Group) -> ();
        /// Shows help for a command.
        fn send_command_help(command: Command) -> ();
        /// Sends the pages that were written. Unused by [`BaseHelpCommand`].
        fn send_pages() -> ();
        /// Tells the user that there is no such command.
        fn send_error_message(error: String) -> ();
        /// Called when the help command fails. If you do not define it, the error is handled like that of
        /// any command.
        fn on_help_command_error(ctx: Context, error: CommandError) -> ();
        /// Leaves out commands that are hidden or that the user may not use, and sorts by name if `sort` is
        /// true.
        ///
        /// discord.py takes a `key` function to sort by. Here, sort the result.
        fn filter_commands(commands: Vec<Command>, sort: bool) -> Vec<Command>;
        /// The text for a command that does not exist.
        fn command_not_found(string: String) -> String;
        /// The text for a subcommand that does not exist.
        fn subcommand_not_found(command: Command, string: String) -> String;
    }
    sync {
        /// Every cog with its commands.
        fn get_bot_mapping() -> BotMapping;
        /// How to use a command, such as `!tag [create|new] <name>`.
        fn get_command_signature(command: &Command) -> String;
        /// Replaces mentions, so that nobody is pinged by a search for a command.
        fn remove_mentions(string: &str) -> String;
        /// The width of the longest name.
        fn get_max_size(commands: &[Command]) -> usize;
        /// Where to send the help.
        fn get_destination() -> HelpDestination;
        /// The text at the end of the overview.
        fn get_ending_note() -> String;
        /// The text at the start of the overview. Only used by [`MinimalHelpCommand`].
        fn get_opening_note() -> String;
        /// Cuts text to the configured width. Only used by [`DefaultHelpCommand`].
        fn shorten_text(text: &str) -> String;
        /// Writes a heading and a line for each command. Only used by [`DefaultHelpCommand`].
        fn add_indented_commands(commands: &[Command], heading: &str, max_size: Option<usize>) -> Result<()>;
        /// Writes the parameters of a command. Only used by [`DefaultHelpCommand`].
        fn add_command_arguments(command: &Command) -> Result<()>;
        /// Writes the description, signature and help of a command.
        fn add_command_formatting(command: &Command) -> Result<()>;
        /// Writes the names of the commands in a category. Only used by [`MinimalHelpCommand`].
        fn add_bot_commands_formatting(commands: &[Command], heading: &str) -> Result<()>;
        /// Writes one line about a subcommand. Only used by [`MinimalHelpCommand`].
        fn add_subcommand_formatting(command: &Command) -> Result<()>;
        /// Writes the aliases of a command. Only used by [`MinimalHelpCommand`].
        fn add_aliases_formatting(aliases: &[String]) -> Result<()>;
    }
}

type CommandAttrs = Arc<dyn Fn(&Command) + Send + Sync>;

/// Declares a help command with its options, which are both public fields and chainable methods.
macro_rules! help_command {
    (
        $(#[$m:meta])*
        $name:ident { $($(#[$fm:meta])* $field:ident: $t:ty = $default:expr,)* }
    ) => {
        $(#[$m])*
        #[derive(Clone)]
        pub struct $name {
            base: BaseHelpCommand,
            $( $(#[$fm])* pub $field: $t, )*
        }

        impl Default for $name {
            fn default() -> Self {
                Self { base: BaseHelpCommand::default(), $($field: $default),* }
            }
        }

        impl $name {
            $( $(#[$fm])*
            #[must_use]
            pub fn $field(mut self, value: impl Into<$t>) -> Self {
                self.$field = value.into();
                self
            } )*
        }

        impl Deref for $name {
            type Target = BaseHelpCommand;
            fn deref(&self) -> &BaseHelpCommand {
                &self.base
            }
        }

        impl DerefMut for $name {
            fn deref_mut(&mut self) -> &mut BaseHelpCommand {
                &mut self.base
            }
        }

        base_options!($name, base);
    };
}

macro_rules! base_options {
    ($name:ident $(, $base:ident)?) => {
        impl $name {
            /// Creates the help command with the default options.
            pub fn new() -> Self {
                Self::default()
            }

            /// Whether to list hidden commands.
            #[must_use]
            pub fn show_hidden(mut self, value: bool) -> Self {
                self$(.$base)?.show_hidden = value;
                self
            }

            /// Whether to leave out commands whose checks fail. `None` means only in guilds.
            #[must_use]
            pub fn verify_checks(mut self, value: impl Into<Option<bool>>) -> Self {
                self$(.$base)?.verify_checks = value.into();
                self
            }

            /// Changes the command that is added to the bot, such as its name, aliases or cooldown.
            ///
            /// ```
            /// # use discord::ext::commands::DefaultHelpCommand;
            /// let help = DefaultHelpCommand::new().command_attrs(|command| {
            ///     command.set_name("commands");
            ///     command.set_hidden(true);
            /// });
            /// ```
            #[must_use]
            pub fn command_attrs(mut self, attrs: impl Fn(&Command) + Send + Sync + 'static) -> Self {
                self$(.$base)?.command_attrs = Some(Arc::new(attrs));
                self
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
    };
}

/// The base of all help commands, which finds what was asked for but sends nothing. This is
/// `commands.HelpCommand` in discord.py. See the trait [`HelpCommand`].
#[derive(Clone)]
pub struct BaseHelpCommand {
    /// Whether to list hidden commands. Off by default.
    pub show_hidden: bool,
    /// Whether to leave out commands whose checks fail. On by default; `None` means only in guilds.
    pub verify_checks: Option<bool>,
    command_attrs: Option<CommandAttrs>,
    command_name: String,
    context: Option<Context>,
    /// Set when `on_help_command_error` was not overridden.
    error_unhandled: bool,
}

impl Default for BaseHelpCommand {
    fn default() -> Self {
        Self {
            show_hidden: false,
            verify_checks: Some(true),
            command_attrs: None,
            command_name: "help".to_owned(),
            context: None,
            error_unhandled: false,
        }
    }
}

base_options!(BaseHelpCommand);

impl HelpCommand for BaseHelpCommand {
    type Parent = Self;
    fn parent(&mut self) -> &mut Self {
        self
    }
}

impl HelpParent for BaseHelpCommand {
    fn base(&mut self) -> &mut BaseHelpCommand {
        self
    }
}

// shortcut: only the common wide blocks count as two columns, add Unicode's table if alignment matters more
fn string_width(text: &str) -> usize {
    let wide = |c: char| {
        matches!(u32::from(c),
            0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1F64F | 0x1F900..=0x1F9FF | 0x20000..=0x3FFFD)
    };
    text.chars().map(|c| 1 + usize::from(wide(c))).sum()
}

fn widest<'a>(names: impl IntoIterator<Item = &'a str>) -> usize {
    names.into_iter().map(string_width).max().unwrap_or(0)
}

/// `text` with spaces after it until it is `width` columns wide.
fn padded(text: &str, width: usize) -> String {
    format!("{text}{}", " ".repeat(width.saturating_sub(string_width(text))))
}

/// The default behaviour of each method, for use where Python has `super()`.
#[allow(clippy::unused_async, reason = "these are overridden by functions that wait")]
impl BaseHelpCommand {
    /// See [`HelpCommand::prepare_help_command`].
    pub async fn prepare_help_command<H: HelpCommand>(
        _this: &mut H,
        _ctx: Context,
        _command: Option<String>,
    ) -> Result<()> {
        Ok(())
    }

    /// See [`HelpCommand::command_callback`].
    pub async fn command_callback<H: HelpCommand>(
        this: &mut H,
        ctx: Context,
        command: Option<String>,
    ) -> Result<()> {
        this.prepare_help_command(ctx.clone(), command.clone()).await?;
        let Some(command) = command else {
            let mapping = this.get_bot_mapping();
            return this.send_bot_help(mapping).await;
        };
        if let Some(cog) = ctx.bot.get_cog(&command) {
            return this.send_cog_help(cog).await;
        }
        let mut keys = command.split(' ');
        let first = keys.next().unwrap_or_default();
        let Some(mut found) = ctx.bot.get_command(first) else {
            let name = this.remove_mentions(first);
            let error = this.command_not_found(name).await?;
            return this.send_error_message(error).await;
        };
        for key in keys {
            let Some(next) = found.as_group().and_then(|group| group.get_command(key)) else {
                let name = this.remove_mentions(key);
                let error = this.subcommand_not_found(found, name).await?;
                return this.send_error_message(error).await;
            };
            found = next;
        }
        match found.as_group() {
            Some(group) => this.send_group_help(group).await,
            None => this.send_command_help(found).await,
        }
    }

    /// See [`HelpCommand::send_bot_help`].
    pub async fn send_bot_help<H: HelpCommand>(_this: &mut H, _mapping: BotMapping) -> Result<()> {
        Ok(())
    }

    /// See [`HelpCommand::send_cog_help`].
    pub async fn send_cog_help<H: HelpCommand>(_this: &mut H, _cog: AnyCog) -> Result<()> {
        Ok(())
    }

    /// See [`HelpCommand::send_group_help`].
    pub async fn send_group_help<H: HelpCommand>(_this: &mut H, _group: Group) -> Result<()> {
        Ok(())
    }

    /// See [`HelpCommand::send_command_help`].
    pub async fn send_command_help<H: HelpCommand>(_this: &mut H, _command: Command) -> Result<()> {
        Ok(())
    }

    async fn send_pages<H: HelpCommand>(_this: &mut H) -> Result<()> {
        Ok(())
    }

    /// See [`HelpCommand::send_error_message`].
    pub async fn send_error_message<H: HelpCommand>(this: &mut H, error: String) -> Result<()> {
        this.get_destination().send(error).await?;
        Ok(())
    }

    /// See [`HelpCommand::on_help_command_error`].
    pub async fn on_help_command_error<H: HelpCommand>(
        this: &mut H,
        _ctx: Context,
        _error: CommandError,
    ) -> Result<()> {
        this.parent().base().error_unhandled = true;
        Ok(())
    }

    /// See [`HelpCommand::filter_commands`].
    pub async fn filter_commands<H: HelpCommand>(
        this: &mut H,
        mut commands: Vec<Command>,
        sort: bool,
    ) -> Result<Vec<Command>> {
        let ctx = this.context();
        let base = this.parent().base();
        if !base.show_hidden {
            commands.retain(|command| !command.hidden());
        }
        if base.verify_checks.unwrap_or(ctx.guild.is_some()) {
            let mut usable = Vec::with_capacity(commands.len());
            for command in commands {
                match command.can_run(&ctx).await {
                    Ok(true) => usable.push(command),
                    Ok(false) | Err(Error::CommandError(_)) => {}
                    Err(error) => return Err(error),
                }
            }
            commands = usable;
        }
        if sort {
            commands.sort_by_key(Command::name);
        }
        Ok(commands)
    }

    /// See [`HelpCommand::command_not_found`].
    pub async fn command_not_found<H: HelpCommand>(_this: &mut H, string: String) -> Result<String> {
        Ok(format!("No command called \"{string}\" found."))
    }

    /// See [`HelpCommand::subcommand_not_found`].
    pub async fn subcommand_not_found<H: HelpCommand>(
        _this: &mut H,
        command: Command,
        string: String,
    ) -> Result<String> {
        let name = command.qualified_name();
        Ok(match command.as_group() {
            Some(group) if !group.commands().is_empty() => {
                format!("Command \"{name}\" has no subcommand named {string}")
            }
            _ => format!("Command \"{name}\" has no subcommands."),
        })
    }

    /// See [`HelpCommand::get_bot_mapping`].
    pub fn get_bot_mapping<H: HelpCommand>(this: &mut H) -> BotMapping {
        let bot = this.context().bot;
        let mut mapping: BotMapping =
            bot.cogs().into_iter().map(|cog| (Some(cog.clone()), cog.get_commands())).collect();
        mapping.push((None, bot.commands().into_iter().filter(|command| command.cog().is_none()).collect()));
        mapping
    }

    /// See [`HelpCommand::get_command_signature`].
    pub fn get_command_signature<H: HelpCommand>(this: &mut H, command: &Command) -> String {
        let mut text = this.context().clean_prefix();
        for parent in command.parents().iter().rev() {
            text += &parent.name();
            let signature = parent.signature();
            if !signature.is_empty() && !parent.invoke_without_command() {
                text = text + " " + &signature;
            }
            text.push(' ');
        }
        let aliases = command.aliases();
        if aliases.is_empty() {
            text += &command.name();
        } else {
            text += &format!("[{}|{}]", command.name(), aliases.join("|"));
        }
        text + " " + &command.signature()
    }

    /// See [`HelpCommand::remove_mentions`].
    pub fn remove_mentions<H: HelpCommand>(_this: &mut H, string: &str) -> String {
        let mut text = String::with_capacity(string.len());
        let mut end = 0;
        for (range, kind, _) in find_mentions(string) {
            let name = match kind {
                MentionKind::User => "@deleted-user",
                MentionKind::Role => "@deleted-role",
                MentionKind::Channel => continue,
            };
            text += &string[end..range.start];
            text += name;
            end = range.end;
        }
        text += &string[end..];
        text.replace("@everyone", "@\u{200b}everyone").replace("@here", "@\u{200b}here")
    }

    /// See [`HelpCommand::get_max_size`].
    pub fn get_max_size<H: HelpCommand>(_this: &mut H, commands: &[Command]) -> usize {
        commands.iter().map(|command| string_width(&command.name())).max().unwrap_or(0)
    }

    /// See [`HelpCommand::get_destination`].
    pub fn get_destination<H: HelpCommand>(this: &mut H) -> HelpDestination {
        HelpDestination::Channel(this.context().channel)
    }

    fn get_ending_note<H: HelpCommand>(_this: &mut H) -> String {
        String::new()
    }

    fn get_opening_note<H: HelpCommand>(_this: &mut H) -> String {
        String::new()
    }

    fn shorten_text<H: HelpCommand>(_this: &mut H, text: &str) -> String {
        text.to_owned()
    }

    fn add_indented_commands<H: HelpCommand>(
        _this: &mut H,
        _commands: &[Command],
        _heading: &str,
        _max_size: Option<usize>,
    ) -> Result<()> {
        Ok(())
    }

    fn add_command_arguments<H: HelpCommand>(_this: &mut H, _command: &Command) -> Result<()> {
        Ok(())
    }

    fn add_command_formatting<H: HelpCommand>(_this: &mut H, _command: &Command) -> Result<()> {
        Ok(())
    }

    fn add_bot_commands_formatting<H: HelpCommand>(
        _this: &mut H,
        _commands: &[Command],
        _heading: &str,
    ) -> Result<()> {
        Ok(())
    }

    fn add_subcommand_formatting<H: HelpCommand>(_this: &mut H, _command: &Command) -> Result<()> {
        Ok(())
    }

    fn add_aliases_formatting<H: HelpCommand>(_this: &mut H, _aliases: &[String]) -> Result<()> {
        Ok(())
    }
}

/// Declares what a built-in help command does differently from [`BaseHelpCommand`]: as functions of the
/// type, for use where Python has `super()`, and for the trait.
macro_rules! overrides {
    (
        $parent:ident;
        async { $( fn $an:ident($at:ident $(, $aa:ident: $ap:ty)*) $ab:block )* }
        sync { $( fn $sn:ident($st:ident $(, $sa:ident: $sp:ty)*) -> $so:ty $sb:block )* }
    ) => {
        /// The default behaviour of each method, for use where Python has `super()`.
        #[allow(clippy::unused_async, reason = "all of them may be overridden by functions that wait")]
        impl $parent {
            $( #[doc = concat!("See [`HelpCommand::", stringify!($an), "`].")]
            pub async fn $an<H: HelpCommand<Parent = Self>>($at: &mut H $(, $aa: $ap)*) -> Result<()> $ab )*
            $( #[doc = concat!("See [`HelpCommand::", stringify!($sn), "`].")]
            pub fn $sn<H: HelpCommand<Parent = Self>>($st: &mut H $(, $sa: $sp)*) -> $so $sb )*
        }

        impl HelpParent for $parent {
            fn base(&mut self) -> &mut BaseHelpCommand {
                &mut self.base
            }
            $( fn $an<H: HelpCommand<Parent = Self>>($at: &mut H $(, $aa: $ap)*)
                -> impl Future<Output = Result<()>> + Send { Self::$an($at $(, $aa)*) } )*
            $( fn $sn<H: HelpCommand<Parent = Self>>($st: &mut H $(, $sa: $sp)*) -> $so {
                Self::$sn($st $(, $sa)*)
            } )*
        }

        impl HelpCommand for $parent {
            type Parent = Self;
            fn parent(&mut self) -> &mut Self {
                self
            }
        }
    };
}

help_command! {
    /// The help command that bots have unless you give them another. It writes into code blocks.
    ///
    /// ```
    /// # use discord::prelude::*;
    /// use discord::ext::commands::DefaultHelpCommand;
    ///
    /// let help = DefaultHelpCommand::new().no_category("Other").dm_help(true);
    /// let bot = commands::Bot::new("!", Intents::default()).help_command(help);
    /// ```
    DefaultHelpCommand {
        /// The greatest number of characters in a line. 80 by default.
        width: usize = 80,
        /// Whether commands are sorted by name. On by default.
        sort_commands: bool = true,
        /// Whether to answer in direct messages. Off by default; `None` means only when the help is longer
        /// than [`dm_help_threshold`](Self::dm_help_threshold).
        dm_help: Option<bool> = Some(false),
        /// The length above which `dm_help` set to `None` uses direct messages. 1000 by default.
        dm_help_threshold: usize = 1000,
        /// How many spaces are before each command. 2 by default.
        indent: usize = 2,
        /// The line above the parameters of a command. `Arguments:` by default.
        arguments_heading: String = "Arguments:".to_owned(),
        /// The line above the commands of a cog or group. `Commands:` by default.
        commands_heading: String = "Commands:".to_owned(),
        /// The text for parameters without a description. `No description given` by default.
        default_argument_description: String = "No description given".to_owned(),
        /// The heading of commands without a cog. `No Category` by default.
        no_category: String = "No Category".to_owned(),
        /// Whether to list the parameters of a command. On by default.
        show_parameter_descriptions: bool = true,
        /// Where the lines are collected.
        paginator: Paginator = Paginator::new(),
    }
}

/// The part that both built-in help commands share.
macro_rules! add_help {
    ($paginator:expr, $command:expr) => {
        let help = $command.help().unwrap_or_default();
        if !help.is_empty() {
            if let Ok(line) = $paginator.add_line(&help) {
                line.empty(true);
            } else {
                for line in help.lines() {
                    $paginator.add_line(line)?;
                }
                $paginator.add_line("")?;
            }
        }
    };
}

macro_rules! destination {
    ($this:expr) => {{
        let ctx = $this.context();
        let options = $this.parent();
        if options.dm_help.unwrap_or(options.paginator.len() > options.dm_help_threshold) {
            HelpDestination::Author(ctx.author)
        } else {
            HelpDestination::Channel(ctx.channel)
        }
    }};
}

overrides! {
    DefaultHelpCommand;
    async {
        fn prepare_help_command(this, ctx: Context, command: Option<String>) {
            this.parent().paginator.clear();
            BaseHelpCommand::prepare_help_command(this, ctx, command).await
        }

        fn send_pages(this) {
            let destination = this.get_destination();
            for page in this.parent().paginator.pages() {
                destination.send(page).await?;
            }
            Ok(())
        }

        fn send_bot_help(this, _mapping: BotMapping) {
            let bot = this.context().bot;
            let description = bot.get_description();
            if !description.is_empty() {
                this.parent().paginator.add_line(&description)?.empty(true);
            }
            let no_category = format!("\u{200b}{}:", this.parent().no_category);
            let sort = this.parent().sort_commands;
            let commands = this.filter_commands(bot.commands(), sort).await?;
            let max_size = this.get_max_size(&commands);
            let mut categories = std::collections::BTreeMap::<String, Vec<Command>>::new();
            for command in commands {
                let category = command.cog_name().map_or_else(|| no_category.clone(), |name| format!("{name}:"));
                categories.entry(category).or_default().push(command);
            }
            for (category, commands) in categories {
                this.add_indented_commands(&commands, &category, Some(max_size))?;
            }
            let note = this.get_ending_note();
            if !note.is_empty() {
                this.parent().paginator.add_line("")?;
                this.parent().paginator.add_line(&note)?;
            }
            this.send_pages().await
        }

        fn send_command_help(this, command: Command) {
            this.add_command_formatting(&command)?;
            this.parent().paginator.close_page();
            this.send_pages().await
        }

        fn send_group_help(this, group: Group) {
            this.add_command_formatting(&group)?;
            let (sort, heading) = (this.parent().sort_commands, this.parent().commands_heading.clone());
            let commands = this.filter_commands(group.commands(), sort).await?;
            this.add_indented_commands(&commands, &heading, None)?;
            if !commands.is_empty() {
                let note = this.get_ending_note();
                if !note.is_empty() {
                    this.parent().paginator.add_line("")?;
                    this.parent().paginator.add_line(&note)?;
                }
            }
            this.send_pages().await
        }

        fn send_cog_help(this, cog: AnyCog) {
            let description = cog.description();
            if !description.is_empty() {
                this.parent().paginator.add_line(&description)?.empty(true);
            }
            let (sort, heading) = (this.parent().sort_commands, this.parent().commands_heading.clone());
            let commands = this.filter_commands(cog.get_commands(), sort).await?;
            this.add_indented_commands(&commands, &heading, None)?;
            let note = this.get_ending_note();
            if !note.is_empty() {
                this.parent().paginator.add_line("")?;
                this.parent().paginator.add_line(&note)?;
            }
            this.send_pages().await
        }
    }
    sync {
        fn shorten_text(this, text: &str) -> String {
            let width = this.parent().width;
            if length(text) <= width {
                return text.to_owned();
            }
            let short: String = text.chars().take(width.saturating_sub(3)).collect();
            format!("{}...", short.trim_end())
        }

        fn get_ending_note(this) -> String {
            let command = this.context().clean_prefix() + &this.invoked_with();
            format!(
                "Type {command} command for more info on a command.\n\
                 You can also type {command} category for more info on a category."
            )
        }

        fn get_command_signature(this, command: &Command) -> String {
            if !this.parent().show_parameter_descriptions {
                return BaseHelpCommand::get_command_signature(this, command);
            }
            let (prefix, name, aliases) = (this.context().clean_prefix(), command.name(), command.aliases());
            if aliases.is_empty() {
                prefix + &name
            } else {
                format!("{prefix}[{name}|{}]", aliases.join("|"))
            }
        }

        fn add_indented_commands(this, commands: &[Command], heading: &str, max_size: Option<usize>) -> Result<()> {
            if commands.is_empty() {
                return Ok(());
            }
            this.parent().paginator.add_line(heading)?;
            let max_size = max_size.unwrap_or_else(|| this.get_max_size(commands));
            let indent = " ".repeat(this.parent().indent);
            for command in commands {
                let entry = format!("{indent}{} {}", padded(&command.name(), max_size), command.short_doc());
                let entry = this.shorten_text(&entry);
                this.parent().paginator.add_line(&entry)?;
            }
            Ok(())
        }

        fn add_command_arguments(this, command: &Command) -> Result<()> {
            let params = command.clean_params();
            if params.is_empty() {
                return Ok(());
            }
            let options = this.parent();
            options.paginator.add_line(&options.arguments_heading)?;
            let indent = " ".repeat(options.indent);
            let no_description = options.default_argument_description.clone();
            let max_size = widest(params.iter().map(Parameter::name));
            for param in params {
                let name = padded(param.displayed_name(), max_size);
                let description = param.get_description().unwrap_or(&no_description);
                let mut entry = this.shorten_text(&format!("{indent}{name} {description}"));
                if let Some(default) = param.displayed_default() {
                    entry += &format!(" (default: {default})");
                }
                this.parent().paginator.add_line(&entry)?;
            }
            Ok(())
        }

        fn get_destination(this) -> HelpDestination {
            destination!(this)
        }

        fn add_command_formatting(this, command: &Command) -> Result<()> {
            let description = command.description();
            if !description.is_empty() {
                this.parent().paginator.add_line(&description)?.empty(true);
            }
            let signature = this.get_command_signature(command);
            let options = this.parent();
            options.paginator.add_line(&signature)?.empty(true);
            add_help!(options.paginator, command);
            if options.show_parameter_descriptions {
                this.add_command_arguments(command)?;
            }
            Ok(())
        }
    }
}

help_command! {
    /// A help command with little text and no code blocks.
    MinimalHelpCommand {
        /// Whether commands are sorted by name. On by default.
        sort_commands: bool = true,
        /// The heading of a list of commands. `Commands` by default.
        commands_heading: String = "Commands".to_owned(),
        /// The heading of the aliases. `Aliases:` by default.
        aliases_heading: String = "Aliases:".to_owned(),
        /// Whether to answer in direct messages. Off by default; `None` means only when the help is longer
        /// than [`dm_help_threshold`](Self::dm_help_threshold).
        dm_help: Option<bool> = Some(false),
        /// The length above which `dm_help` set to `None` uses direct messages. 1000 by default.
        dm_help_threshold: usize = 1000,
        /// The heading of commands without a cog. `No Category` by default.
        no_category: String = "No Category".to_owned(),
        /// Where the lines are collected.
        paginator: Paginator = Paginator::new().prefix(None).suffix(None),
    }
}

/// Adds a line and an empty one, unless there is no text.
fn add_paragraph(paginator: &mut Paginator, text: &str) -> Result<()> {
    if !text.is_empty() {
        paginator.add_line(text)?.empty(true);
    }
    Ok(())
}

overrides! {
    MinimalHelpCommand;
    async {
        fn prepare_help_command(this, ctx: Context, command: Option<String>) {
            this.parent().paginator.clear();
            BaseHelpCommand::prepare_help_command(this, ctx, command).await
        }

        fn send_pages(this) {
            let destination = this.get_destination();
            for page in this.parent().paginator.pages() {
                destination.send(page).await?;
            }
            Ok(())
        }

        fn send_bot_help(this, _mapping: BotMapping) {
            let bot = this.context().bot;
            let note = this.get_opening_note();
            add_paragraph(&mut this.parent().paginator, &bot.get_description())?;
            add_paragraph(&mut this.parent().paginator, &note)?;
            let no_category = format!("\u{200b}{}", this.parent().no_category);
            let sort = this.parent().sort_commands;
            let mut categories = std::collections::BTreeMap::<String, Vec<Command>>::new();
            for command in this.filter_commands(bot.commands(), sort).await? {
                let category = command.cog_name().unwrap_or_else(|| no_category.clone());
                categories.entry(category).or_default().push(command);
            }
            for (category, commands) in categories {
                this.add_bot_commands_formatting(&commands, &category)?;
            }
            let note = this.get_ending_note();
            if !note.is_empty() {
                this.parent().paginator.add_line("")?;
                this.parent().paginator.add_line(&note)?;
            }
            this.send_pages().await
        }

        fn send_cog_help(this, cog: AnyCog) {
            let bot = this.context().bot;
            let note = this.get_opening_note();
            add_paragraph(&mut this.parent().paginator, &bot.get_description())?;
            add_paragraph(&mut this.parent().paginator, &note)?;
            add_paragraph(&mut this.parent().paginator, &cog.description())?;
            let sort = this.parent().sort_commands;
            let commands = this.filter_commands(cog.get_commands(), sort).await?;
            if !commands.is_empty() {
                let options = this.parent();
                let heading = format!("**{} {}**", cog.qualified_name(), options.commands_heading);
                options.paginator.add_line(&heading)?;
                for command in &commands {
                    this.add_subcommand_formatting(command)?;
                }
                let note = this.get_ending_note();
                if !note.is_empty() {
                    this.parent().paginator.add_line("")?;
                    this.parent().paginator.add_line(&note)?;
                }
            }
            this.send_pages().await
        }

        fn send_group_help(this, group: Group) {
            this.add_command_formatting(&group)?;
            let sort = this.parent().sort_commands;
            let commands = this.filter_commands(group.commands(), sort).await?;
            if !commands.is_empty() {
                let note = this.get_opening_note();
                let options = this.parent();
                add_paragraph(&mut options.paginator, &note)?;
                options.paginator.add_line(&format!("**{}**", options.commands_heading))?;
                for command in &commands {
                    this.add_subcommand_formatting(command)?;
                }
                let note = this.get_ending_note();
                if !note.is_empty() {
                    this.parent().paginator.add_line("")?;
                    this.parent().paginator.add_line(&note)?;
                }
            }
            this.send_pages().await
        }

        fn send_command_help(this, command: Command) {
            this.add_command_formatting(&command)?;
            this.parent().paginator.close_page();
            this.send_pages().await
        }
    }
    sync {
        fn get_opening_note(this) -> String {
            let command = this.context().clean_prefix() + &this.invoked_with();
            format!(
                "Use `{command} [command]` for more info on a command.\n\
                 You can also use `{command} [category]` for more info on a category."
            )
        }

        fn get_command_signature(this, command: &Command) -> String {
            format!("{}{} {}", this.context().clean_prefix(), command.qualified_name(), command.signature())
        }

        fn add_bot_commands_formatting(this, commands: &[Command], heading: &str) -> Result<()> {
            if commands.is_empty() {
                return Ok(());
            }
            let names: Vec<_> = commands.iter().map(Command::name).collect();
            let paginator = &mut this.parent().paginator;
            paginator.add_line(&format!("__**{heading}**__"))?;
            paginator.add_line(&names.join("\u{2002}"))?;
            Ok(())
        }

        fn add_subcommand_formatting(this, command: &Command) -> Result<()> {
            let mut line = this.context().clean_prefix() + &command.qualified_name();
            let short_doc = command.short_doc();
            if !short_doc.is_empty() {
                line = line + " \u{2013} " + &short_doc;
            }
            this.parent().paginator.add_line(&line)?;
            Ok(())
        }

        fn add_aliases_formatting(this, aliases: &[String]) -> Result<()> {
            let options = this.parent();
            let line = format!("**{}** {}", options.aliases_heading, aliases.join(", "));
            options.paginator.add_line(&line)?.empty(true);
            Ok(())
        }

        fn add_command_formatting(this, command: &Command) -> Result<()> {
            let (signature, aliases) = (this.get_command_signature(command), command.aliases());
            let paginator = &mut this.parent().paginator;
            add_paragraph(paginator, &command.description())?;
            paginator.add_line(&signature)?.empty(aliases.is_empty());
            if !aliases.is_empty() {
                this.add_aliases_formatting(&aliases)?;
            }
            add_help!(this.parent().paginator, command);
            Ok(())
        }

        fn get_destination(this) -> HelpDestination {
            destination!(this)
        }
    }
}

/// What [`Context::send_help`] shows help for. Made from `()` for the whole bot, the name of a cog or
/// command, or a cog, command or group.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub enum HelpEntity {
    /// The whole bot.
    Bot,
    /// The cog or command with this name.
    Name(String),
    /// A cog.
    Cog(AnyCog),
    /// A command or group.
    Command(Command),
}

impl From<()> for HelpEntity {
    fn from((): ()) -> Self {
        Self::Bot
    }
}

impl From<&str> for HelpEntity {
    fn from(name: &str) -> Self {
        Self::Name(name.to_owned())
    }
}

impl From<String> for HelpEntity {
    fn from(name: String) -> Self {
        Self::Name(name)
    }
}

impl From<AnyCog> for HelpEntity {
    fn from(cog: AnyCog) -> Self {
        Self::Cog(cog)
    }
}

impl From<Command> for HelpEntity {
    fn from(command: Command) -> Self {
        Self::Command(command)
    }
}

impl From<Group> for HelpEntity {
    fn from(group: Group) -> Self {
        Self::Command((*group).clone())
    }
}

trait Erased: Send + Sync {
    fn callback(&self, ctx: Context, command: Option<String>) -> BoxFuture<'static, Result<()>>;
    fn send(&self, ctx: Context, entity: HelpEntity) -> BoxFuture<'static, Result<()>>;
    /// Returns whether the error was handled.
    fn error(&self, ctx: Context, error: CommandError) -> BoxFuture<'static, Result<bool>>;
}

struct Object<H>(H);

impl<H: HelpCommand> Object<H> {
    fn copy(&self, ctx: &Context) -> H {
        let mut object = self.0.clone();
        object.parent().base().context = Some(ctx.clone());
        object
    }
}

impl<H: HelpCommand> Erased for Object<H> {
    fn callback(&self, ctx: Context, command: Option<String>) -> BoxFuture<'static, Result<()>> {
        let mut object = self.copy(&ctx);
        Box::pin(async move { object.command_callback(ctx, command).await })
    }

    fn send(&self, ctx: Context, entity: HelpEntity) -> BoxFuture<'static, Result<()>> {
        let mut object = self.copy(&ctx);
        Box::pin(async move {
            let name = match &entity {
                HelpEntity::Bot => None,
                HelpEntity::Name(_) => return Ok(()),
                HelpEntity::Cog(cog) => Some(cog.qualified_name()),
                HelpEntity::Command(command) => Some(command.qualified_name()),
            };
            object.prepare_help_command(ctx.clone(), name).await?;
            let result = match entity {
                HelpEntity::Bot => {
                    let mapping = object.get_bot_mapping();
                    object.send_bot_help(mapping).await
                }
                HelpEntity::Name(_) => Ok(()),
                HelpEntity::Cog(cog) => object.send_cog_help(cog).await,
                HelpEntity::Command(command) => match command.as_group() {
                    Some(group) => object.send_group_help(group).await,
                    None => object.send_command_help(command).await,
                },
            };
            let Err(error) = result else { return Ok(()) };
            object.on_help_command_error(ctx, super::core::invoke_error(error)).await
        })
    }

    fn error(&self, ctx: Context, error: CommandError) -> BoxFuture<'static, Result<bool>> {
        let mut object = self.copy(&ctx);
        Box::pin(async move {
            object.on_help_command_error(ctx, error).await?;
            Ok(!object.parent().base().error_unhandled)
        })
    }
}

/// A help command that belongs to a bot, whatever its type. Cheap to clone.
///
/// ```
/// # use discord::prelude::*;
/// # fn example(bot: Bot) {
/// if let Some(help) = bot.get_help_command() {
///     help.set_cog(bot.get_cog("Utilities").as_ref());
/// }
/// # }
/// ```
#[derive(Clone)]
pub struct AnyHelpCommand {
    command: Command,
    object: Arc<dyn Erased>,
}

impl AnyHelpCommand {
    fn new<H: HelpCommand>(mut help: H) -> Self {
        let base = help.parent().base();
        let attrs = base.command_attrs.clone();
        let slot = Arc::new(std::sync::OnceLock::<Arc<dyn Erased>>::new());
        let objects = slot.clone();
        let command = Command::__new(
            "help",
            None,
            module_path!(),
            move |ctx, mut args: Arguments| {
                let object = objects.get().cloned();
                async move {
                    match object {
                        Some(object) => object.callback(ctx, args.take::<Option<String>>()?).await,
                        None => Ok(()),
                    }
                }
            },
            vec![Parameter::new::<Option<String>>("command").rest()],
            Some("Shows this message"),
        );
        if let Some(attrs) = attrs {
            attrs(&command);
        }
        base.command_name = command.name();
        let object: Arc<dyn Erased> = Arc::new(Object(help));
        let _ = slot.set(object.clone());
        let handler = object.clone();
        if !command.has_error_handler() {
            command.set_error_handler(Arc::new(move |ctx, error| {
                let handling = handler.error(ctx.clone(), error);
                Box::pin(async move {
                    // Not overridden: forget this handler, so that the error is logged as usual.
                    if !handling.await?
                        && let Some(command) = ctx.command()
                    {
                        command.clear_error_handler();
                    }
                    Ok(())
                })
            }));
        }
        Self { command, object }
    }

    /// The command that runs it.
    pub fn command(&self) -> &Command {
        &self.command
    }

    /// Adds a check to the command.
    pub fn add_check<M>(&self, check: impl IntoCheck<M>) {
        self.command.add_check(check);
    }

    /// Removes a check from the command.
    pub fn remove_check(&self, check: &Check) {
        self.command.remove_check(check);
    }

    /// The cog that the command is shown in.
    pub fn cog(&self) -> Option<AnyCog> {
        self.command.cog()
    }

    /// Shows the command in a cog, or in none. The checks and hooks of the cog then apply to it. Removing
    /// the cog leaves the help command in the bot.
    pub fn set_cog(&self, cog: Option<&AnyCog>) {
        if let Some(old) = self.command.cog() {
            old.set_help_command(None);
        }
        match cog {
            Some(cog) => {
                self.command.set_cog(cog);
                cog.set_help_command(Some(self.command.clone()));
            }
            None => self.command.unset_cog(),
        }
    }

    pub(crate) async fn send(&self, ctx: &Context, entity: HelpEntity) -> Result<()> {
        self.object.send(ctx.clone(), entity).await
    }
}

impl fmt::Debug for AnyHelpCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HelpCommand").field("command", &self.command.name()).finish_non_exhaustive()
    }
}

/// What can be given as the help command of a bot: a [`HelpCommand`] or `None`.
pub trait IntoHelpCommand {
    #[doc(hidden)]
    fn into_help_command(self) -> Option<AnyHelpCommand>;
}

impl<H: HelpCommand> IntoHelpCommand for H {
    fn into_help_command(self) -> Option<AnyHelpCommand> {
        Some(AnyHelpCommand::new(self))
    }
}

impl IntoHelpCommand for Option<AnyHelpCommand> {
    fn into_help_command(self) -> Option<AnyHelpCommand> {
        self
    }
}

impl Bot {
    /// The help command, if the bot has one.
    pub fn get_help_command(&self) -> Option<AnyHelpCommand> {
        self.inner.help_command.read().clone()
    }

    /// Replaces the help command. `None` removes it.
    ///
    /// Fails if there is another command with the same name; then the bot has no help command.
    pub fn set_help_command(&self, help: impl IntoHelpCommand) -> Result<()> {
        let old = self.inner.help_command.write().take();
        if let Some(old) = old {
            self.remove_command(&old.command.name());
            old.set_cog(None);
        }
        if let Some(help) = help.into_help_command() {
            self.add_command(help.command.clone())?;
            *self.inner.help_command.write() = Some(help);
        }
        Ok(())
    }
}
