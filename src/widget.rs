//! Guild widgets and previews.

use std::fmt;
use std::ops::Deref;
use std::sync::Arc;

use serde::Deserialize;

use crate::activity::ActivityTypes;
use crate::asset::{Asset, AssetHash};
use crate::emoji::{Emoji, EmojiData};
use crate::internal;
use crate::state::State;
use crate::sticker::{GuildSticker, GuildStickerData};
use crate::user::{User, UserData};
use crate::utils::{DateTime, resolve_invite, snowflake_time};
use crate::{Client, Guild, Invite, Result, Status};

/// A voice channel shown in a [`Widget`].
#[derive(Clone, Debug, Deserialize)]
#[non_exhaustive]
pub struct WidgetChannel {
    /// The channel's ID.
    #[serde(deserialize_with = "internal::id")]
    pub id: u64,
    /// The channel's name.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub name: String,
    /// The channel's position.
    #[serde(default, deserialize_with = "internal::nullable")]
    pub position: i32,
}
handle!(@id WidgetChannel);

impl WidgetChannel {
    /// Text that mentions the channel.
    pub fn mention(&self) -> String {
        format!("<#{}>", self.id)
    }

    /// When the channel was created.
    pub fn created_at(&self) -> DateTime {
        snowflake_time(self.id)
    }
}

impl fmt::Display for WidgetChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

/// Someone shown in a [`Widget`]. Dereferences to their [`User`]; Discord makes up the IDs.
#[derive(Clone)]
#[non_exhaustive]
pub struct WidgetMember {
    user: User,
    /// The member's nickname in the guild.
    pub nick: Option<String>,
    /// The member's status.
    pub status: Status,
    /// Whether the member is deafened, by themselves or by the guild.
    pub deafened: bool,
    /// Whether the member is muted, by themselves or by the guild.
    pub muted: bool,
    /// Whether the member is suppressed.
    pub suppress: bool,
    /// What the member is doing.
    pub activity: Option<ActivityTypes>,
    /// The voice channel the member is in.
    pub connected_channel: Option<WidgetChannel>,
}

impl Deref for WidgetMember {
    type Target = User;
    fn deref(&self) -> &User {
        &self.user
    }
}
handle!(@id WidgetMember);

impl WidgetMember {
    /// The name shown in the widget: the nickname, or else the username.
    pub fn display_name(&self) -> &str {
        self.nick.as_deref().unwrap_or(&self.name)
    }
}

impl fmt::Display for WidgetMember {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.user.fmt(f)
    }
}

/// The public widget of a guild. Get it with [`Guild::widget`] or [`Client::fetch_widget`].
#[derive(Clone)]
#[non_exhaustive]
pub struct Widget {
    state: State,
    invite: Option<String>,
    /// The guild's ID.
    pub id: u64,
    /// The guild's name.
    pub name: String,
    /// The voice channels that everyone can access.
    pub channels: Vec<WidgetChannel>,
    /// Online members, at most 100.
    pub members: Vec<WidgetMember>,
    /// About how many members are online.
    pub presence_count: u32,
}
handle!(@id Widget);

#[derive(Deserialize)]
struct WidgetPayload {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    #[serde(default, deserialize_with = "internal::nullable")]
    name: String,
    #[serde(default)]
    instant_invite: Option<String>,
    #[serde(default, deserialize_with = "internal::lenient")]
    channels: Vec<WidgetChannel>,
    #[serde(default, deserialize_with = "internal::lenient")]
    members: Vec<WidgetMemberPayload>,
    #[serde(default, deserialize_with = "internal::nullable")]
    presence_count: u32,
}

struct WidgetMemberPayload {
    user: UserData,
    extra: WidgetMemberExtra,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct WidgetMemberExtra {
    nick: Option<String>,
    status: Option<Status>,
    #[serde(deserialize_with = "internal::nullable")]
    deaf: bool,
    #[serde(deserialize_with = "internal::nullable")]
    self_deaf: bool,
    #[serde(deserialize_with = "internal::nullable")]
    mute: bool,
    #[serde(deserialize_with = "internal::nullable")]
    self_mute: bool,
    #[serde(deserialize_with = "internal::nullable")]
    suppress: bool,
    #[serde(deserialize_with = "internal::lenient_opt")]
    game: Option<ActivityTypes>,
    #[serde(deserialize_with = "internal::opt_id")]
    channel_id: Option<u64>,
}

impl<'de> Deserialize<'de> for WidgetMemberPayload {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = <&serde_json::value::RawValue>::deserialize(deserializer)?.get();
        let error = serde::de::Error::custom;
        Ok(Self {
            user: serde_json::from_str(raw).map_err(error)?,
            extra: serde_json::from_str(raw).map_err(error)?,
        })
    }
}

impl Widget {
    fn new(state: &State, data: WidgetPayload) -> Self {
        let member = |member: WidgetMemberPayload| {
            let extra = member.extra;
            WidgetMember {
                user: User::new(state, Arc::new(member.user)),
                nick: extra.nick,
                status: extra.status.unwrap_or(Status::Online),
                deafened: extra.deaf || extra.self_deaf,
                muted: extra.mute || extra.self_mute,
                suppress: extra.suppress,
                activity: extra.game,
                connected_channel: extra.channel_id.map(|id| {
                    let known = data.channels.iter().find(|channel| channel.id == id).cloned();
                    known.unwrap_or(WidgetChannel { id, name: String::new(), position: 0 })
                }),
            }
        };
        let members = data.members.into_iter().map(member).collect();
        Self {
            state: state.clone(),
            invite: data.instant_invite,
            id: data.id,
            name: data.name,
            channels: data.channels,
            members,
            presence_count: data.presence_count,
        }
    }

    /// When the guild was created.
    pub fn created_at(&self) -> DateTime {
        snowflake_time(self.id)
    }

    /// The address of the widget's JSON.
    pub fn json_url(&self) -> String {
        format!("https://discord.com/api/guilds/{}/widget.json", self.id)
    }

    /// The invite shown in the widget, if there is one.
    pub fn invite_url(&self) -> Option<&str> {
        self.invite.as_deref()
    }

    /// Fetches the invite shown in the widget. The result is `None` if there is none.
    pub fn fetch_invite(&self) -> FetchWidgetInvite {
        FetchWidgetInvite::new(self.state.clone(), self.invite.clone())
    }
}

/// The address of the widget's JSON.
impl fmt::Display for Widget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.json_url())
    }
}

builder! {
    /// The request made by [`Widget::fetch_invite`].
    pub struct FetchWidgetInvite => Option<Invite> {
        [state: State, invite: Option<String>],
        /// Whether to include how many members there are and how many are online. On by default.
        with_counts: [set] bool,
    }
}

impl FetchWidgetInvite {
    async fn run(self) -> Result<Option<Invite>> {
        let Some(invite) = self.invite else { return Ok(None) };
        let code = resolve_invite(&invite)?.code;
        crate::invite::fetch_invite(&self.state, &code, self.with_counts.unwrap_or(true), None)
            .await
            .map(Some)
    }
}

/// What anyone can see of a discoverable guild. Get it with [`Client::fetch_guild_preview`].
#[derive(Clone)]
#[non_exhaustive]
pub struct GuildPreview {
    state: State,
    icon: Option<AssetHash>,
    splash: Option<AssetHash>,
    discovery_splash: Option<AssetHash>,
    /// The guild's ID.
    pub id: u64,
    /// The guild's name.
    pub name: String,
    /// The guild's features, such as `COMMUNITY`.
    pub features: Vec<String>,
    /// The guild's description.
    pub description: Option<String>,
    /// The guild's custom emojis.
    pub emojis: Vec<Emoji>,
    /// The guild's stickers.
    pub stickers: Vec<GuildSticker>,
    /// About how many members the guild has.
    pub approximate_member_count: u32,
    /// About how many members are online.
    pub approximate_presence_count: u32,
}
handle!(@id GuildPreview);

#[derive(Deserialize)]
struct GuildPreviewPayload {
    #[serde(deserialize_with = "internal::id")]
    id: u64,
    #[serde(default, deserialize_with = "internal::nullable")]
    name: String,
    #[serde(default)]
    icon: Option<AssetHash>,
    #[serde(default)]
    splash: Option<AssetHash>,
    #[serde(default)]
    discovery_splash: Option<AssetHash>,
    #[serde(default, deserialize_with = "internal::lenient")]
    emojis: Vec<EmojiData>,
    #[serde(default, deserialize_with = "internal::lenient")]
    stickers: Vec<GuildStickerData>,
    #[serde(default, deserialize_with = "internal::nullable")]
    features: Vec<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default, deserialize_with = "internal::nullable")]
    approximate_member_count: u32,
    #[serde(default, deserialize_with = "internal::nullable")]
    approximate_presence_count: u32,
}

impl GuildPreview {
    fn new(state: &State, data: GuildPreviewPayload) -> Self {
        let emojis = data.emojis.into_iter().map(|emoji| Emoji::new(state, data.id, emoji)).collect();
        let stickers = data.stickers.into_iter().map(|sticker| GuildSticker::new(state, sticker)).collect();
        Self {
            state: state.clone(),
            icon: data.icon,
            splash: data.splash,
            discovery_splash: data.discovery_splash,
            id: data.id,
            name: data.name,
            features: data.features,
            description: data.description,
            emojis,
            stickers,
            approximate_member_count: data.approximate_member_count,
            approximate_presence_count: data.approximate_presence_count,
        }
    }

    /// When the guild was created.
    pub fn created_at(&self) -> DateTime {
        snowflake_time(self.id)
    }

    /// The guild's icon.
    pub fn icon(&self) -> Option<Asset> {
        self.icon.as_ref().map(|icon| Asset::from_guild_icon(&self.state.http, self.id, icon))
    }

    /// The guild's invite splash.
    pub fn splash(&self) -> Option<Asset> {
        self.splash
            .as_ref()
            .map(|splash| Asset::from_guild_image(&self.state.http, self.id, splash, "splashes"))
    }

    /// The guild's discovery splash.
    pub fn discovery_splash(&self) -> Option<Asset> {
        let splash = self.discovery_splash.as_ref()?;
        Some(Asset::from_guild_image(&self.state.http, self.id, splash, "discovery-splashes"))
    }
}

/// The guild's name.
impl fmt::Display for GuildPreview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.name)
    }
}

impl Guild {
    /// Fetches the guild's widget. The guild must have it enabled.
    pub async fn widget(&self) -> Result<Widget> {
        self.state.client().fetch_widget(self.id).await
    }
}

/// Widgets and previews.
impl Client {
    /// Fetches the widget of a guild, which must have it enabled. The bot does not have to be a member.
    pub async fn fetch_widget(&self, guild_id: u64) -> Result<Widget> {
        let route = route!(GET "/guilds/{guild_id}/widget.json", guild_id);
        Ok(Widget::new(&self.state, self.state.http.request(route).await?))
    }

    /// Fetches the preview of a guild. The bot must be a member, or the guild must be discoverable.
    pub async fn fetch_guild_preview(&self, guild_id: u64) -> Result<GuildPreview> {
        let route = route!(GET "/guilds/{guild_id}/preview", guild_id);
        Ok(GuildPreview::new(&self.state, self.state.http.request(route).await?))
    }
}
