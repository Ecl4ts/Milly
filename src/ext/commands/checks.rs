//! Checks: conditions a command only runs under.

use std::fmt;
use std::sync::Arc;

use super::{CheckFailure, CommandError, Context, RoleRef};
use crate::errors::{Error, Result};
use crate::internal::BoxFuture;
use crate::registry::CheckResult;
use crate::{Member, MessageableChannel, PermissionOverwrite, Permissions};

type Predicate = Arc<dyn Fn(Context) -> BoxFuture<'static, Result<bool>> + Send + Sync>;

/// A condition for running a command. See [`check`].
///
/// Two checks are equal if one is a clone of the other.
#[derive(Clone)]
pub struct Check(Predicate);

impl Check {
    fn new<Fut>(predicate: impl Fn(Context) -> Fut + Send + Sync + 'static) -> Self
    where
        Fut: Future<Output = Result<bool>> + Send + 'static,
    {
        Self(Arc::new(move |ctx| Box::pin(predicate(ctx))))
    }

    fn sync(predicate: impl Fn(&Context) -> Result<(), CheckFailure> + Send + Sync + 'static) -> Self {
        Self::new(move |ctx| {
            let result = predicate(&ctx);
            async move { result.map(|()| true).map_err(Into::into) }
        })
    }

    /// Runs the check on its own.
    pub async fn predicate(&self, ctx: &Context) -> Result<bool> {
        (self.0)(ctx.clone()).await
    }
}

impl PartialEq for Check {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Check {}

impl fmt::Debug for Check {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<Check>")
    }
}

/// Things that work as a check: a [`Check`], or a function of the [`Context`] that gives a `bool`
/// or a `Result` with one. The function may be async.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be used as a check",
    note = "a check is a function that takes a `Context` and returns `bool` or `Result<bool, _>`"
)]
pub trait IntoCheck<Marker> {
    #[doc(hidden)]
    fn into_check(self) -> Check;
}

impl IntoCheck<()> for Check {
    fn into_check(self) -> Check {
        self
    }
}

#[doc(hidden)]
pub struct Sync_;
#[doc(hidden)]
pub struct Async_;

impl<F, R> IntoCheck<(Sync_, R)> for F
where
    F: Fn(Context) -> R + Send + Sync + 'static,
    R: Into<CheckResult>,
{
    fn into_check(self) -> Check {
        Check::new(move |ctx| {
            let result = self(ctx).into().0;
            async move { result }
        })
    }
}

impl<F, Fut, R> IntoCheck<(Async_, Fut, R)> for F
where
    F: Fn(Context) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: Into<CheckResult>,
{
    fn into_check(self) -> Check {
        Check::new(move |ctx| {
            let result = self(ctx);
            async move { result.await.into().0 }
        })
    }
}

/// Makes a check from a function. If it gives `false`, the command fails with
/// [`CheckFailure`]; an error is passed on.
///
/// To put a check on a command, write it as an attribute, below the one that makes the command:
///
/// ```no_run
/// use discord::prelude::*;
///
/// fn is_me(ctx: Context) -> bool {
///     ctx.author.id == 85309593344815104
/// }
///
/// #[bot::command]
/// #[commands::check(is_me)]
/// async fn only_for_me(ctx: Context) {
///     ctx.send("I know you!").await?;
/// }
/// ```
pub fn check<M>(predicate: impl IntoCheck<M>) -> Check {
    predicate.into_check()
}

/// Passes if any of the checks passes. If none does, the error is
/// [`CheckFailure::CheckAnyFailure`] with all their errors.
///
/// As an attribute: `#[commands::check_any(commands::is_owner(), is_guild_owner)]`.
pub fn check_any(checks: impl IntoIterator<Item = Check>) -> Check {
    let checks: Arc<[Check]> = checks.into_iter().collect();
    Check::new(move |ctx| {
        let checks = checks.clone();
        async move {
            let mut errors = Vec::new();
            for check in checks.iter() {
                match check.predicate(&ctx).await {
                    Ok(true) => return Ok(true),
                    Ok(false) => {}
                    Err(Error::CommandError(error)) => match *error {
                        CommandError::CheckFailure(failure) => errors.push(failure),
                        other => return Err(other.into()),
                    },
                    Err(other) => return Err(other),
                }
            }
            Err(CheckFailure::CheckAnyFailure { errors }.into())
        }
    })
}

fn has(member: &Member, role: &RoleRef) -> bool {
    match role {
        RoleRef::Id(id) => member.get_role(*id).is_some(),
        RoleRef::Name(name) => member.roles().iter().any(|role| role.name == *name),
    }
}

fn author(ctx: &Context) -> Result<&Member, CheckFailure> {
    ctx.author.as_member().filter(|_| ctx.guild.is_some()).ok_or(CheckFailure::NoPrivateMessage)
}

fn me(ctx: &Context) -> Result<Member, CheckFailure> {
    ctx.guild.as_ref().and_then(crate::Guild::me).ok_or(CheckFailure::NoPrivateMessage)
}

fn roles<R: Into<RoleRef>>(items: impl IntoIterator<Item = R>) -> Vec<RoleRef> {
    items.into_iter().map(Into::into).collect()
}

/// Passes if the author has the role with this name or ID. Fails with
/// [`CheckFailure::MissingRole`], or [`CheckFailure::NoPrivateMessage`] outside of guilds.
pub fn has_role(item: impl Into<RoleRef>) -> Check {
    let role = item.into();
    Check::sync(move |ctx| {
        if has(author(ctx)?, &role) {
            return Ok(());
        }
        Err(CheckFailure::MissingRole { missing_role: role.clone() })
    })
}

/// Passes if the author has at least one of the roles. Fails with
/// [`CheckFailure::MissingAnyRole`], or [`CheckFailure::NoPrivateMessage`] outside of guilds.
pub fn has_any_role<R: Into<RoleRef>>(items: impl IntoIterator<Item = R>) -> Check {
    let roles = roles(items);
    Check::sync(move |ctx| {
        let author = author(ctx)?;
        if roles.iter().any(|role| has(author, role)) {
            return Ok(());
        }
        Err(CheckFailure::MissingAnyRole { missing_roles: roles.clone() })
    })
}

/// Like [`has_role`], for the bot itself. Fails with [`CheckFailure::BotMissingRole`].
pub fn bot_has_role(item: impl Into<RoleRef>) -> Check {
    let role = item.into();
    Check::sync(move |ctx| {
        if has(&me(ctx)?, &role) {
            return Ok(());
        }
        Err(CheckFailure::BotMissingRole { missing_role: role.clone() })
    })
}

/// Like [`has_any_role`], for the bot itself. Fails with [`CheckFailure::BotMissingAnyRole`].
pub fn bot_has_any_role<R: Into<RoleRef>>(items: impl IntoIterator<Item = R>) -> Check {
    let roles = roles(items);
    Check::sync(move |ctx| {
        let me = me(ctx)?;
        if roles.iter().any(|role| has(&me, role)) {
            return Ok(());
        }
        Err(CheckFailure::BotMissingAnyRole { missing_roles: roles.clone() })
    })
}

/// The names of the wanted permissions that differ from the actual ones.
pub(crate) fn missing(wanted: &PermissionOverwrite, actual: &Permissions) -> Vec<&'static str> {
    let actual: std::collections::HashMap<_, _> = actual.iter().collect();
    wanted
        .iter()
        .filter(|(name, value)| value.is_some_and(|value| actual.get(name) != Some(&value)))
        .map(|(name, _)| name)
        .collect()
}

fn author_permissions(missing: Vec<&'static str>) -> Result<(), CheckFailure> {
    if missing.is_empty() {
        return Ok(());
    }
    Err(CheckFailure::MissingPermissions { missing_permissions: missing })
}

fn bot_permissions(missing: Vec<&'static str>) -> Result<(), CheckFailure> {
    if missing.is_empty() {
        return Ok(());
    }
    Err(CheckFailure::BotMissingPermissions { missing_permissions: missing })
}

/// Passes if the author has these permissions in the current channel. Fails with
/// [`CheckFailure::MissingPermissions`].
///
/// As an attribute: `#[commands::has_permissions(manage_messages, kick_members = false)]`.
pub fn has_permissions(perms: impl Into<PermissionOverwrite>) -> Check {
    let perms = perms.into();
    Check::sync(move |ctx| author_permissions(missing(&perms, &ctx.permissions())))
}

/// Like [`has_permissions`], for the bot itself. Fails with
/// [`CheckFailure::BotMissingPermissions`].
pub fn bot_has_permissions(perms: impl Into<PermissionOverwrite>) -> Check {
    let perms = perms.into();
    Check::sync(move |ctx| bot_permissions(missing(&perms, &ctx.bot_permissions())))
}

/// Like [`has_permissions`], but for the permissions in the whole guild. Fails with
/// [`CheckFailure::NoPrivateMessage`] outside of guilds.
pub fn has_guild_permissions(perms: impl Into<PermissionOverwrite>) -> Check {
    let perms = perms.into();
    Check::sync(move |ctx| author_permissions(missing(&perms, &author(ctx)?.guild_permissions())))
}

/// Like [`has_guild_permissions`], for the bot itself.
pub fn bot_has_guild_permissions(perms: impl Into<PermissionOverwrite>) -> Check {
    let perms = perms.into();
    Check::sync(move |ctx| bot_permissions(missing(&perms, &me(ctx)?.guild_permissions())))
}

/// Passes in private messages only. Fails with [`CheckFailure::PrivateMessageOnly`].
pub fn dm_only() -> Check {
    Check::sync(|ctx| if ctx.guild.is_some() { Err(CheckFailure::PrivateMessageOnly) } else { Ok(()) })
}

/// Passes in guilds only. Fails with [`CheckFailure::NoPrivateMessage`].
pub fn guild_only() -> Check {
    Check::sync(|ctx| if ctx.guild.is_none() { Err(CheckFailure::NoPrivateMessage) } else { Ok(()) })
}

/// Passes if the author owns the bot, see [`Bot::is_owner`](super::Bot::is_owner). Fails with
/// [`CheckFailure::NotOwner`].
pub fn is_owner() -> Check {
    Check::new(|ctx| async move {
        if ctx.bot.is_owner(ctx.author.id).await? {
            return Ok(true);
        }
        Err(CheckFailure::NotOwner("You do not own this bot.".into()).into())
    })
}

/// Passes in age-restricted channels and private messages. Fails with
/// [`CheckFailure::NSFWChannelRequired`].
pub fn is_nsfw() -> Check {
    Check::sync(|ctx| {
        let nsfw = match &ctx.channel {
            _ if ctx.guild.is_none() => true,
            MessageableChannel::Text(channel) => channel.is_nsfw(),
            MessageableChannel::Voice(channel) => channel.is_nsfw(),
            MessageableChannel::Stage(channel) => channel.is_nsfw(),
            MessageableChannel::Thread(thread) => thread.is_nsfw(),
            _ => false,
        };
        if nsfw {
            return Ok(());
        }
        Err(CheckFailure::NSFWChannelRequired { channel: ctx.channel.clone() })
    })
}
