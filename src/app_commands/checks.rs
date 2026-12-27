//! Checks for application commands.
//!
//! Every function here is also an attribute with the same name, which is the usual way to use it:
//!
//! ```
//! use discord::prelude::*;
//!
//! /// Delete the last messages.
//! #[bot::tree::command]
//! #[app_commands::checks::has_permissions(manage_messages)]
//! #[app_commands::checks::cooldown(1, 5.0)]
//! async fn purge(interaction: Interaction) {
//!     interaction.response.send_message("Done").await?;
//! }
//! ```

use std::collections::HashMap;
use std::fmt;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;

use super::CheckFailure;
use crate::errors::Result;
pub use crate::ext::commands::Cooldown;
use crate::ext::commands::RoleRef;
use crate::internal::{BoxFuture, Mutex};
use crate::registry::CheckResult;
use crate::utils::DateTime;
use crate::{Interaction, PermissionOverwrite, Permissions};
pub use discordpy_rs_macros::{
    app_bot_has_permissions as bot_has_permissions, app_cooldown as cooldown,
    app_dynamic_cooldown as dynamic_cooldown, app_has_any_role as has_any_role,
    app_has_permissions as has_permissions, app_has_role as has_role,
};

type Predicate = Arc<dyn Fn(Interaction) -> BoxFuture<'static, Result<bool>> + Send + Sync>;

/// Decides whether an application command may run. Made by [`check`](super::check()) and the functions in
/// this module.
#[derive(Clone)]
pub struct Check(Predicate);

impl Check {
    fn new<Fut>(predicate: impl Fn(Interaction) -> Fut + Send + Sync + 'static) -> Self
    where
        Fut: Future<Output = Result<bool>> + Send + 'static,
    {
        Self(Arc::new(move |interaction| Box::pin(predicate(interaction))))
    }

    fn sync(predicate: impl Fn(&Interaction) -> Result<(), CheckFailure> + Send + Sync + 'static) -> Self {
        Self::new(move |interaction| {
            let result = predicate(&interaction);
            async move { result.map(|()| true).map_err(Into::into) }
        })
    }

    /// Runs the check.
    pub async fn predicate(&self, interaction: &Interaction) -> Result<bool> {
        (self.0)(interaction.clone()).await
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

/// Anything that can be used as a [`Check`]: a check, or a function or closure (`async` or not) that takes
/// an [`Interaction`] and returns `bool` or `Result<bool, _>`.
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be used as a check",
    note = "a check is a function that takes an `Interaction` and returns `bool` or `Result<bool, _>`"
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

impl IntoCheck<()> for CooldownCheck {
    fn into_check(self) -> Check {
        self.build()
    }
}

#[doc(hidden)]
pub struct Sync_;
#[doc(hidden)]
pub struct Async_;

impl<F, R> IntoCheck<(Sync_, R)> for F
where
    F: Fn(Interaction) -> R + Send + Sync + 'static,
    R: Into<CheckResult>,
{
    fn into_check(self) -> Check {
        Check::new(move |interaction| {
            let result = self(interaction).into().0;
            async move { result }
        })
    }
}

impl<F, Fut, R> IntoCheck<(Async_, Fut, R)> for F
where
    F: Fn(Interaction) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = R> + Send + 'static,
    R: Into<CheckResult>,
{
    fn into_check(self) -> Check {
        Check::new(move |interaction| {
            let result = self(interaction);
            async move { result.await.into().0 }
        })
    }
}

/// A check from a function, for [`Command::add_check`](super::Command::add_check) and as an attribute.
///
/// ```
/// use discord::prelude::*;
///
/// fn is_me(interaction: Interaction) -> bool {
///     interaction.user.id == 85309593344815104
/// }
///
/// /// Only for me.
/// #[bot::tree::command]
/// #[app_commands::check(is_me)]
/// async fn only_for_me(interaction: Interaction) {
///     interaction.response.send_message("I know you!").ephemeral(true).await?;
/// }
/// ```
pub fn check<M>(predicate: impl IntoCheck<M>) -> Check {
    predicate.into_check()
}

fn holds(interaction: &Interaction, role: &RoleRef) -> Result<bool, CheckFailure> {
    let member = interaction.user.as_member().ok_or(CheckFailure::NoPrivateMessage)?;
    Ok(match role {
        RoleRef::Id(id) => member.get_role(*id).is_some(),
        RoleRef::Name(name) => member.roles().iter().any(|role| role.name == *name),
    })
}

/// The user must have the role, given by ID or by name. Names are case sensitive.
///
/// Fails with [`CheckFailure::MissingRole`], or [`CheckFailure::NoPrivateMessage`] in a private message.
pub fn has_role(item: impl Into<RoleRef>) -> Check {
    let item = item.into();
    Check::sync(move |interaction| match holds(interaction, &item)? {
        true => Ok(()),
        false => Err(CheckFailure::MissingRole { missing_role: item.clone() }),
    })
}

/// The user must have one of the roles, each given by ID or by name.
///
/// Fails with [`CheckFailure::MissingAnyRole`], or [`CheckFailure::NoPrivateMessage`] in a private message.
pub fn has_any_role<R: Into<RoleRef>>(items: impl IntoIterator<Item = R>) -> Check {
    let items: Vec<RoleRef> = items.into_iter().map(Into::into).collect();
    Check::sync(move |interaction| {
        for item in &items {
            if holds(interaction, item)? {
                return Ok(());
            }
        }
        // Without this an empty list would hide that there is no member to look at.
        interaction.user.as_member().ok_or(CheckFailure::NoPrivateMessage)?;
        Err(CheckFailure::MissingAnyRole { missing_roles: items.clone() })
    })
}

fn missing(wanted: &PermissionOverwrite, permissions: Permissions) -> Vec<&'static str> {
    let has: HashMap<_, _> = permissions.iter().collect();
    wanted
        .iter()
        .filter(|(name, value)| value.is_some_and(|value| has.get(name).is_some_and(|has| *has != value)))
        .map(|(name, _)| name)
        .collect()
}

/// The user must have the permissions in the channel of the command.
///
/// Discord works these out and sends them along, so the check works without any intent. It is different
/// from [`default_permissions`](super::default_permissions), which Discord enforces and which server owners
/// can change. Fails with [`CheckFailure::MissingPermissions`].
pub fn has_permissions(permissions: impl Into<PermissionOverwrite>) -> Check {
    let wanted = permissions.into();
    Check::sync(move |interaction| match missing(&wanted, interaction.permissions()) {
        missing if missing.is_empty() => Ok(()),
        missing_permissions => Err(CheckFailure::MissingPermissions { missing_permissions }),
    })
}

/// Like [`has_permissions`](fn@has_permissions), for the bot itself. Fails with [`CheckFailure::BotMissingPermissions`].
pub fn bot_has_permissions(permissions: impl Into<PermissionOverwrite>) -> Check {
    let wanted = permissions.into();
    Check::sync(move |interaction| match missing(&wanted, interaction.app_permissions()) {
        missing if missing.is_empty() => Ok(()),
        missing_permissions => Err(CheckFailure::BotMissingPermissions { missing_permissions }),
    })
}

type Factory = Box<dyn Fn(&Interaction) -> Option<Cooldown> + Send + Sync>;
type Key = Box<dyn Fn(&Interaction) -> u64 + Send + Sync>;

/// A cooldown as a check, made by [`cooldown`](cooldown()) and [`dynamic_cooldown`](dynamic_cooldown()).
#[must_use = "a cooldown does nothing until it is added to a command"]
pub struct CooldownCheck {
    factory: Factory,
    key: Key,
}

impl CooldownCheck {
    /// Who shares a cooldown: uses with an equal key count together. Without it every user has a cooldown of
    /// their own. `|_| ()` is one cooldown for everybody, which is `key = None` in the attribute.
    pub fn key<K: Hash>(mut self, key: impl Fn(&Interaction) -> K + Send + Sync + 'static) -> Self {
        self.key = Box::new(move |interaction| {
            let mut hasher = DefaultHasher::new();
            key(interaction).hash(&mut hasher);
            hasher.finish()
        });
        self
    }

    fn build(self) -> Check {
        let Self { factory, key } = self;
        let buckets = Mutex::new(HashMap::<u64, Cooldown>::new());
        Check::sync(move |interaction| {
            let key = key(interaction);
            let now = seconds(interaction.created_at());
            let mut buckets = buckets.lock();
            buckets.retain(|_, bucket| now <= bucket.last + bucket.per);
            let bucket = match buckets.entry(key) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => match factory(interaction) {
                    Some(cooldown) => entry.insert(cooldown),
                    None => return Ok(()),
                },
            };
            match bucket.update_rate_limit(Some(now), 1) {
                Some(retry_after) => Err(CheckFailure::CommandOnCooldown { cooldown: *bucket, retry_after }),
                None => Ok(()),
            }
        })
    }
}

fn seconds(time: DateTime) -> f64 {
    time.timestamp_micros() as f64 / 1e6
}

/// Lets a command be used `rate` times every `per` seconds.
///
/// Every user has a cooldown of their own; change that with [`CooldownCheck::key`], or with `key = ...` in
/// the attribute. Fails with [`CheckFailure::CommandOnCooldown`].
///
/// ```
/// use discord::prelude::*;
///
/// /// Once every ten seconds for a user in a server.
/// #[bot::tree::command]
/// #[app_commands::checks::cooldown(1, 10.0, key = |i: &Interaction| (i.guild_id, i.user.id))]
/// async fn test(interaction: Interaction) {
///     interaction.response.send_message("Hello").await?;
/// }
///
/// #[bot::tree::error(test)]
/// async fn on_test_error(interaction: Interaction, error: app_commands::AppCommandError) {
///     interaction.response.send_message(error).ephemeral(true).await?;
/// }
/// ```
pub fn cooldown(rate: u32, per: f64) -> CooldownCheck {
    dynamic_cooldown(move |_: &Interaction| Cooldown::new(rate, per))
}

/// A [`cooldown`](cooldown()) that `factory` decides for each new key. `None` means no cooldown.
pub fn dynamic_cooldown<R: Into<Option<Cooldown>>>(
    factory: impl Fn(&Interaction) -> R + Send + Sync + 'static,
) -> CooldownCheck {
    CooldownCheck {
        factory: Box::new(move |interaction| factory(interaction).into()),
        key: Box::new(|interaction| interaction.user.id),
    }
}
