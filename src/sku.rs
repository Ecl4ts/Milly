//! Premium apps: what a bot sells, who has access to it, and subscriptions.

use std::sync::Arc;

use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::abc::{Snowflake, SnowflakeTime};
use crate::emoji::application_id;
use crate::enums::{EntitlementOwnerType, EntitlementType, SKUType, SubscriptionStatus};
use crate::errors::{Error, Result};
use crate::flags::SKUFlags;
use crate::http::Request;
use crate::internal::{self, JsonMap};
use crate::state::State;
use crate::user::User;
use crate::utils::{AsyncIterator, DateTime, utcnow};
use crate::{Client, Guild};

/// The data of a [`SKU`].
#[derive(Clone, Debug, Deserialize)]
pub struct SKUData {
    /// The ID of the SKU.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The type of the SKU.
    #[serde(rename = "type")]
    pub type_: SKUType,
    /// The ID of the application that the SKU belongs to.
    #[serde(deserialize_with = "internal::id")]
    pub application_id: u64,
    /// The name that customers see.
    pub name: String,
    /// A part of a URL that Discord made from the name.
    #[serde(default)]
    pub slug: String,
    #[serde(default, deserialize_with = "internal::bits")]
    flags: u64,
}

impl SKUData {
    /// The flags of the SKU.
    pub fn flags(&self) -> SKUFlags {
        SKUFlags::from_value(self.flags)
    }
}

/// Something that a bot sells: a stock-keeping unit.
#[derive(Clone)]
pub struct SKU {
    state: State,
    data: Arc<SKUData>,
}
handle!(SKU => SKUData);

macro_rules! debug {
    ($($name:ident),*) => { $( impl std::fmt::Debug for $name {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { self.data.fmt(f) }
    } )* };
}
debug!(SKU, Entitlement, Subscription);

impl SKU {
    /// Fetches one subscription to this SKU.
    pub async fn fetch_subscription(&self, subscription_id: u64) -> Result<Subscription> {
        let route = route!(GET "/skus/{sku_id}/subscriptions/{subscription_id}",
            sku_id = self.id, subscription_id = subscription_id);
        Ok(Subscription::new(&self.state, self.state.http.request(route).await?))
    }

    /// Fetches the subscriptions that a user has to this SKU, 50 unless a
    /// [`limit`](SKUSubscriptions::limit) is set.
    ///
    /// ```no_run
    /// # async fn f(sku: discord::SKU, user: discord::User) -> discord::Result<()> {
    /// for subscription in sku.subscriptions(&user).limit(100).await? {
    ///     println!("{} until {}", subscription.user_id, subscription.current_period_end);
    /// }
    /// # Ok(()) }
    /// ```
    pub fn subscriptions(&self, user: impl Snowflake) -> SKUSubscriptions {
        SKUSubscriptions::new(self.state.clone(), self.id, user.id())
    }
}

/// The data of an [`Entitlement`].
#[derive(Clone, Debug, Deserialize)]
pub struct EntitlementData {
    /// The ID of the entitlement.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The ID of the SKU that the entitlement gives access to.
    #[serde(deserialize_with = "internal::id")]
    pub sku_id: u64,
    /// The ID of the application that the entitlement belongs to.
    #[serde(deserialize_with = "internal::id")]
    pub application_id: u64,
    /// The ID of the user who has access.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub user_id: Option<u64>,
    /// The type of the entitlement.
    #[serde(rename = "type")]
    pub type_: EntitlementType,
    /// Whether the entitlement was deleted.
    #[serde(default)]
    pub deleted: bool,
    /// When the entitlement starts to be valid. `None` for test entitlements.
    #[serde(default)]
    pub starts_at: Option<DateTime>,
    /// When the entitlement stops being valid. `None` for test entitlements.
    #[serde(default)]
    pub ends_at: Option<DateTime>,
    /// The ID of the guild that has access.
    #[serde(default, deserialize_with = "internal::opt_id")]
    pub guild_id: Option<u64>,
    /// Whether it was used up, for things that can be bought again and again.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub consumed: bool,
}

impl EntitlementData {
    /// Whether the entitlement is over. Always `false` for test entitlements.
    pub fn is_expired(&self) -> bool {
        self.ends_at.is_some_and(|ends_at| utcnow() >= ends_at)
    }
}

/// The access of a user or guild to something that the bot sells.
#[derive(Clone)]
pub struct Entitlement {
    state: State,
    data: Arc<EntitlementData>,
}
handle!(Entitlement => EntitlementData);

impl Entitlement {
    pub(crate) fn new(state: &State, data: EntitlementData) -> Self {
        Self { state: state.clone(), data: data.into() }
    }

    /// The user who has access, if they are in the cache.
    pub fn user(&self) -> Option<User> {
        self.state.get_user(self.user_id?)
    }

    /// The guild that has access.
    pub fn guild(&self) -> Option<Guild> {
        self.state.get_guild(self.guild_id?)
    }

    /// Marks a one-time purchase as used up, so that it can be bought again.
    pub async fn consume(&self) -> Result<()> {
        let route = route!(POST "/applications/{application_id}/entitlements/{entitlement_id}/consume",
            application_id = self.application_id, entitlement_id = self.id);
        self.state.http.execute(route).await
    }

    /// Deletes a test entitlement.
    pub async fn delete(&self) -> Result<()> {
        let route = route!(DELETE "/applications/{application_id}/entitlements/{entitlement_id}",
            application_id = self.application_id, entitlement_id = self.id);
        self.state.http.execute(route).await
    }
}

/// The data of a [`Subscription`].
#[derive(Clone, Debug, Deserialize)]
pub struct SubscriptionData {
    /// The ID of the subscription.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The ID of the user who is subscribed.
    #[serde(deserialize_with = "internal::id")]
    pub user_id: u64,
    /// The IDs of the SKUs that the user is subscribed to.
    #[serde(default, deserialize_with = "internal::ids")]
    pub sku_ids: Vec<u64>,
    /// The IDs of the entitlements that the subscription gives.
    #[serde(default, deserialize_with = "internal::ids")]
    pub entitlement_ids: Vec<u64>,
    /// When the current billing period started.
    pub current_period_start: DateTime,
    /// When the current billing period ends.
    pub current_period_end: DateTime,
    /// The status of the subscription.
    pub status: SubscriptionStatus,
    /// When the subscription was cancelled. Only for [`SubscriptionStatus::Inactive`].
    #[serde(default)]
    pub canceled_at: Option<DateTime>,
    /// The IDs of the SKUs that the user will be subscribed to after the current period.
    #[serde(default, deserialize_with = "internal::ids")]
    pub renewal_sku_ids: Vec<u64>,
}

/// A subscription of a user to something that the bot sells.
#[derive(Clone)]
pub struct Subscription {
    state: State,
    data: Arc<SubscriptionData>,
}
handle!(Subscription => SubscriptionData);

impl Subscription {
    pub(crate) fn new(state: &State, data: SubscriptionData) -> Self {
        Self { state: state.clone(), data: data.into() }
    }

    /// The user who is subscribed, if they are in the cache.
    pub fn user(&self) -> Option<User> {
        self.state.get_user(self.user_id)
    }
}

/// Goes through a list that Discord sorts by ascending ID, in pages of 100.
fn pages<D, T>(
    state: State,
    limit: Option<usize>,
    before: Option<SnowflakeTime>,
    after: Option<SnowflakeTime>,
    request: impl Fn() -> Result<Request> + Clone + Send + 'static,
    model: fn(&State, D) -> T,
    id: fn(&D) -> u64,
) -> AsyncIterator<T>
where
    D: DeserializeOwned + Send + 'static,
    T: Send + 'static,
{
    let descending = before.is_some();
    let both = descending && after.is_some();
    let start = before.map(|before| before.to_id(false)).or(after.map(|after| after.to_id(true)));
    AsyncIterator::pages((start, limit), move |(cursor, limit)| {
        let retrieve = limit.map_or(100, |limit| limit.min(100));
        let request = request();
        let state = state.clone();
        async move {
            if both {
                return Err(Error::type_("pagination does not support both before and after"));
            }
            if retrieve == 0 {
                return Ok((Vec::new(), None));
            }
            let bound = if descending { "before" } else { "after" };
            let request = request?.query("limit", retrieve).opt_query(bound, cursor);
            let page: Vec<D> = state.http.request(request).await?;
            let cursor = if descending { page.first() } else { page.last() }.map(id);
            let limit = limit.map(|limit| limit.saturating_sub(page.len()));
            let more = page.len() >= 100;
            let models = page.into_iter().map(|data| model(&state, data)).collect();
            Ok((models, more.then_some((cursor, limit))))
        }
    })
}

builder! {
    /// The request made by [`SKU::subscriptions`].
    pub struct SKUSubscriptions => stream Subscription {
        [state: State, sku_id: u64, user_id: u64],
        /// How many subscriptions to fetch: 50 by default, and all of them with `None`.
        limit: [nullable] usize,
        /// Only subscriptions before this one, or from before this time. Cannot be used together with
        /// `after`.
        before: [into] SnowflakeTime,
        /// Only subscriptions after this one, or from after this time.
        after: [into] SnowflakeTime,
    }
}
impl SKUSubscriptions {
    /// Fetches the subscriptions one page of 100 at a time.
    pub fn stream(self) -> AsyncIterator<Subscription> {
        let Self { state, sku_id, user_id, limit, before, after } = self;
        let request =
            move || Ok(route!(GET "/skus/{sku_id}/subscriptions", sku_id = sku_id).query("user_id", user_id));
        pages(state, limit.unwrap_or(Some(50)), before, after, request, Subscription::new, |data| data.id)
    }
}

builder! {
    /// The request made by [`Client::entitlements`].
    pub struct Entitlements => stream Entitlement {
        [state: State],
        /// How many entitlements to fetch: 100 by default, and all of them with `None`.
        limit: [nullable] usize,
        /// Only entitlements before this one, or from before this time. Cannot be used together with
        /// `after`.
        before: [into] SnowflakeTime,
        /// Only entitlements after this one, or from after this time.
        after: [into] SnowflakeTime,
        /// Only entitlements for these SKUs.
        skus: [ids] u64,
        /// Only entitlements of this user.
        user: [id] u64,
        /// Only entitlements of this guild.
        guild: [id] u64,
        /// Whether to leave out entitlements that are over. Off by default.
        exclude_ended: [set] bool,
        /// Whether to leave out entitlements that were deleted. On by default.
        exclude_deleted: [set] bool,
    }
}
impl Entitlements {
    /// Fetches the entitlements one page of 100 at a time.
    pub fn stream(self) -> AsyncIterator<Entitlement> {
        let Self { state, limit, before, after, skus, user, guild, exclude_ended, exclude_deleted } = self;
        let skus = skus.filter(|skus| !skus.is_empty());
        let skus = skus.map(|skus| skus.iter().map(u64::to_string).collect::<Vec<_>>().join(","));
        let of = state.clone();
        let request = move || {
            let application_id = application_id(&of)?;
            Ok(route!(GET "/applications/{application_id}/entitlements", application_id = application_id)
                .query("exclude_ended", u8::from(exclude_ended.unwrap_or(false)))
                .query("exclude_deleted", u8::from(exclude_deleted.unwrap_or(true)))
                .opt_query("sku_ids", skus.as_ref())
                .opt_query("user_id", user)
                .opt_query("guild_id", guild))
        };
        pages(state, limit.unwrap_or(Some(100)), before, after, request, Entitlement::new, |data| data.id)
    }
}

impl Client {
    /// Fetches everything that the bot sells.
    pub async fn fetch_skus(&self) -> Result<Vec<SKU>> {
        let state = &self.state;
        let route =
            route!(GET "/applications/{application_id}/skus", application_id = application_id(state)?);
        let skus: Vec<Arc<SKUData>> = state.http.request(route).await?;
        Ok(skus.into_iter().map(|data| SKU { state: state.clone(), data }).collect())
    }

    /// Fetches one entitlement.
    pub async fn fetch_entitlement(&self, entitlement_id: u64) -> Result<Entitlement> {
        let route = route!(GET "/applications/{application_id}/entitlements/{entitlement_id}",
            application_id = application_id(&self.state)?, entitlement_id = entitlement_id);
        Ok(Entitlement::new(&self.state, self.state.http.request(route).await?))
    }

    /// Fetches the entitlements to what the bot sells, 100 unless a [`limit`](Entitlements::limit) is set.
    ///
    /// ```no_run
    /// # async fn f(client: discord::Client, user: discord::User) -> discord::Result<()> {
    /// let entitlements = client.entitlements().user(&user).exclude_ended(true).await?;
    /// # Ok(()) }
    /// ```
    pub fn entitlements(&self) -> Entitlements {
        Entitlements::new(self.state.clone())
    }

    /// Creates a test entitlement, which gives a user or guild access without paying.
    pub async fn create_entitlement(
        &self,
        sku: impl Snowflake,
        owner: impl Snowflake,
        owner_type: EntitlementOwnerType,
    ) -> Result<()> {
        let mut body = JsonMap::new();
        body.put("sku_id", sku.id().to_string())
            .put("owner_id", owner.id().to_string())
            .put("owner_type", owner_type.value());
        let route = route!(POST "/applications/{application_id}/entitlements",
            application_id = application_id(&self.state)?);
        self.state.http.execute(route.body(body)).await
    }
}
