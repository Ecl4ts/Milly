//! What an application is, owns and sells: its information, team, shop items and invites.

mod common;

use discord::prelude::*;
use discord::{
    AppInfo, AppInstallParams, ApplicationFlags, ChannelType, Entitlement, IntegrationTypeConfig, Invite,
    InviteChannel, InviteGuild, InviteTarget, NSFWLevel, PartialAppInfo, PartialInviteChannel,
    PartialInviteGuild, SKU, SKUType, Subscription, SubscriptionStatus, Team, TeamMember, TeamMemberRole,
    TeamMembershipState, VerificationLevel, Widget, WidgetChannel,
};
use discord_mock::{Reply, data};
use serde_json::{Value, json};

fn app() -> Value {
    json!({
        "id": "1000", "name": "Crab", "description": "A crab", "icon": "ic", "cover_image": "co",
        "rpc_origins": ["https://rpc"], "bot_public": true, "bot_require_code_grant": false,
        "owner": data::user(2000, "alice"), "verify_key": "key", "guild_id": "3000", "primary_sku_id": "30",
        "slug": "crab", "flags": 1 << 18, "terms_of_service_url": "https://tos", "privacy_policy_url": "https://privacy",
        "tags": ["fun"], "custom_install_url": "https://install", "role_connections_verification_url": "https://roles",
        "install_params": { "scopes": ["bot"], "permissions": "8" }, "interactions_endpoint_url": "https://interactions",
        "redirect_uris": ["https://redirect"], "approximate_guild_count": 12, "approximate_user_install_count": 3,
        "integration_types_config": {
            "0": { "oauth2_install_params": { "scopes": ["bot", "applications.commands"], "permissions": "2048" } },
            "1": {},
        },
        "team": { "id": "90", "name": "Crabs", "icon": "ti", "owner_user_id": "2000", "members": [
            { "user": data::user(2000, "alice"), "membership_state": 2, "permissions": ["*"], "role": "admin" },
            { "user": data::user(2001, "bob"), "membership_state": 1, "permissions": ["*"], "role": "read_only" },
        ] },
    })
}

#[tokio::test]
async fn application_info() {
    let world = common::world(vec![data::guild()]).await;
    let mock = &world.mock;
    mock.on("GET", "/oauth2/applications/@me", |_| Reply::json(app()));
    let info: AppInfo = world.bot.application_info().await.unwrap();
    assert_eq!((info.id(), info.name.as_str(), info.description.as_str()), (1000, "Crab", "A crab"));
    assert_eq!(info.icon().unwrap().url(), "https://cdn.discordapp.com/app-icons/1000/ic.png?size=1024");
    assert!(info.cover_image().unwrap().url().contains("/app-assets/1000/store/co."));
    assert_eq!((info.bot_public, info.bot_require_code_grant, info.owner.id), (true, false, 2000));
    assert_eq!((info.verify_key.as_str(), info.slug.as_deref()), ("key", Some("crab")));
    assert_eq!(
        (info.guild_id, info.guild(), info.primary_sku_id),
        (Some(3000), Some(world.guild()), Some(30))
    );
    assert!(info.flags().gateway_message_content);
    assert_eq!(info.rpc_origins.as_deref(), Some(&["https://rpc".to_owned()][..]));
    assert_eq!(info.terms_of_service_url.as_deref(), Some("https://tos"));
    assert_eq!(info.privacy_policy_url.as_deref(), Some("https://privacy"));
    assert_eq!(info.custom_install_url.as_deref(), Some("https://install"));
    assert_eq!(info.role_connections_verification_url.as_deref(), Some("https://roles"));
    assert_eq!(info.interactions_endpoint_url.as_deref(), Some("https://interactions"));
    assert_eq!(
        (&info.tags[..], &info.redirect_uris[..]),
        (&["fun".to_owned()][..], &["https://redirect".to_owned()][..])
    );
    assert_eq!((info.approximate_guild_count, info.approximate_user_install_count), (12, Some(3)));
    let params: &AppInstallParams = info.install_params.as_ref().unwrap();
    assert!(params.scopes == ["bot"] && params.permissions.administrator);
    let config: &IntegrationTypeConfig = info.guild_integration_config().unwrap();
    assert!(config.oauth2_install_params.as_ref().unwrap().permissions.send_messages);
    assert!(info.user_integration_config().unwrap().oauth2_install_params.is_none());

    let team: &Team = info.team.as_ref().unwrap();
    assert_eq!(
        (team.id, team.name.as_str(), team.owner_id, team.members.len()),
        (90, "Crabs", Some(2000), 2)
    );
    assert!(team.icon().unwrap().url().contains("/team-icons/90/ti."));
    assert_eq!(team.owner().unwrap().name, "alice");
    let bob: &TeamMember = &team.members[1];
    assert_eq!((bob.id, bob.team_id, bob.role.clone()), (2001, 90, TeamMemberRole::ReadOnly));
    assert_eq!(bob.membership_state, TeamMembershipState::Invited);

    mock.on("PATCH", "/applications/@me", |_| Reply::json(app()));
    let edit = info.edit().description("New").tags(vec!["a".to_owned()]).icon(b"\x89PNG\r\n\x1a\n".to_vec());
    let flags = ApplicationFlags::default().gateway_presence_limited(true);
    let scopes = || vec!["bot".to_owned()];
    edit.custom_install_url(None)
        .flags(flags)
        .install_params_scopes(scopes())
        .guild_install_scopes(scopes())
        .guild_install_permissions(Permissions::none().administrator(true))
        .reason("tidy")
        .await
        .unwrap();
    let request = mock.requests_to("PATCH", "/applications/@me").remove(0);
    assert_eq!(request.header("x-audit-log-reason"), Some("tidy"));
    let body = request.json();
    assert!(body["icon"].as_str().unwrap().starts_with("data:image/png;base64,"));
    assert_eq!(
        (&body["description"], &body["tags"], &body["flags"]),
        (&json!("New"), &json!(["a"]), &json!(1 << 13))
    );
    assert_eq!(body.get("custom_install_url"), Some(&Value::Null));
    assert_eq!(body["install_params"], json!({ "scopes": ["bot"], "permissions": 0 }));
    assert_eq!(
        body["integration_types_config"],
        json!({ "0": { "oauth2_install_params": { "scopes": ["bot"], "permissions": 8 } } })
    );
    let missing_bot =
        info.edit().user_install_scopes(vec![]).user_install_permissions(Permissions::none()).await;
    assert!(matches!(missing_bot, Err(discord::Error::ValueError(_))));
}

#[tokio::test]
async fn shop() {
    let world = common::world(vec![data::guild()]).await;
    let mock = &world.mock;
    mock.on("GET", "/applications/{id}/skus", |_| {
        Reply::json(json!([{ "id": "30", "type": 5, "application_id": "1000", "name": "Gold", "slug": "gold", "flags": 128 }]))
    });
    mock.on("GET", "/skus/{id}/subscriptions/{subscription}", |_| {
        Reply::json(json!({ "id": "5", "user_id": "2000", "sku_ids": ["30"], "entitlement_ids": ["1"],
            "renewal_sku_ids": ["31"], "status": 2, "canceled_at": "2024-01-15T00:00:00+00:00",
            "current_period_start": "2024-01-01T00:00:00+00:00", "current_period_end": "2024-02-01T00:00:00+00:00" }))
    });
    mock.on("GET", "/applications/{id}/entitlements/{entitlement}", |_| {
        Reply::json(
            json!({ "id": "7", "sku_id": "30", "application_id": "1000", "type": 8, "user_id": "2000",
            "deleted": false, "consumed": true, "starts_at": "2020-01-01T00:00:00+00:00", "ends_at": null }),
        )
    });
    mock.on("POST", "/applications/{id}/entitlements/{entitlement}/consume", |_| Reply::empty());

    let sku: SKU = world.bot.fetch_skus().await.unwrap().remove(0);
    assert_eq!(
        (sku.id(), sku.application_id, sku.name.as_str(), sku.slug.as_str()),
        (30, 1000, "Gold", "gold")
    );
    assert_eq!((sku.type_, sku.created_at()), (SKUType::Subscription, discord::utils::snowflake_time(30)));
    assert!(sku.flags().guild_subscription && !sku.flags().user_subscription);

    mock.on("GET", "/skus/{id}/subscriptions", |request| {
        assert!(request.query.contains("user_id=2000"), "{}", request.query);
        let page = if request.query.contains("before=") { vec![] } else { vec![json!({ "id": "5", "user_id": "2000",
            "sku_ids": ["30"], "entitlement_ids": [], "renewal_sku_ids": null, "status": 0, "canceled_at": null,
            "current_period_start": "2024-01-01T00:00:00+00:00", "current_period_end": "2024-02-01T00:00:00+00:00" })] };
        Reply::json(json!(page))
    });
    let subscriptions = sku.subscriptions(discord::Object::new(2000)).await.unwrap();
    assert_eq!(subscriptions.iter().map(|s| s.id).collect::<Vec<_>>(), [5]);

    let subscription: Subscription = sku.fetch_subscription(5).await.unwrap();
    assert_eq!(
        (subscription.id, subscription.user_id, subscription.status),
        (5, 2000, SubscriptionStatus::Inactive)
    );
    assert_eq!((&subscription.sku_ids[..], &subscription.entitlement_ids[..]), (&[30][..], &[1][..]));
    assert_eq!(subscription.renewal_sku_ids, [31]);
    assert_eq!(subscription.current_period_start.to_rfc3339(), "2024-01-01T00:00:00+00:00");
    assert_eq!(subscription.current_period_end.to_rfc3339(), "2024-02-01T00:00:00+00:00");
    assert_eq!(subscription.canceled_at.unwrap().to_rfc3339(), "2024-01-15T00:00:00+00:00");
    assert_eq!(subscription.created_at(), discord::utils::snowflake_time(5));

    let entitlement: Entitlement = world.bot.fetch_entitlement(7).await.unwrap();
    assert_eq!((entitlement.id, entitlement.sku_id, entitlement.consumed), (7, 30, true));
    assert_eq!(entitlement.starts_at.unwrap().to_rfc3339(), "2020-01-01T00:00:00+00:00");
    assert!(entitlement.ends_at.is_none() && !entitlement.is_expired());
    assert_eq!(entitlement.created_at(), discord::utils::snowflake_time(7));
    entitlement.consume().await.unwrap();
    assert_eq!(mock.requests_to("POST", "/applications/{id}/entitlements/{entitlement}/consume").len(), 1);
}

#[tokio::test]
async fn invites() {
    let world = common::world(vec![data::guild()]).await;
    let mock = &world.mock;
    mock.on("GET", "/invites/{code}", |_| {
        Reply::json(json!({
            "code": "abc", "type": 0, "expires_at": "2030-01-01T00:00:00+00:00", "approximate_member_count": 9,
            "approximate_presence_count": 4, "inviter": data::user(2000, "alice"), "target_type": 2,
            "target_user": data::user(2001, "bob"), "revoked": false,
            "target_application": { "id": "70", "name": "Chess", "description": "Play", "icon": "i", "cover_image": "c",
                "rpc_origins": ["https://rpc"], "verify_key": "key", "terms_of_service_url": "https://tos",
                "privacy_policy_url": "https://privacy", "approximate_guild_count": 6, "redirect_uris": ["https://r"],
                "interactions_endpoint_url": "https://i", "role_connections_verification_url": "https://v", "flags": 0 },
            "guild_scheduled_event": { "id": "74", "guild_id": "4500", "name": "party", "channel_id": "4600",
                "scheduled_start_time": "2030-01-01T00:00:00+00:00", "privacy_level": 2, "status": 1, "entity_type": 2 },
            "guild": { "id": "4500", "name": "Elsewhere", "icon": "gi", "banner": "gb", "splash": "gs",
                "description": "Far away", "features": ["COMMUNITY"], "verification_level": 2, "nsfw_level": 3,
                "vanity_url_code": "far", "premium_subscription_count": 14 },
            "channel": { "id": "4600", "name": "lobby", "type": 0 },
        }))
    });
    let mut invite: Invite = world.bot.fetch_invite("https://discord.gg/abc").await.unwrap();
    assert_eq!((invite.code.as_str(), invite.revoked), ("abc", Some(false)));
    assert_eq!((invite.approximate_member_count, invite.approximate_presence_count), (Some(9), Some(4)));
    assert_eq!(invite.expires_at.unwrap().to_rfc3339(), "2030-01-01T00:00:00+00:00");
    assert_eq!(
        (invite.target_type, invite.target_user.as_ref().unwrap().id),
        (InviteTarget::EmbeddedApplication, 2001)
    );
    assert_eq!(
        (invite.scheduled_event.as_ref().unwrap().name.as_str(), invite.scheduled_event_id),
        ("party", Some(74))
    );

    let app: &PartialAppInfo = invite.target_application.as_ref().unwrap();
    assert_eq!((app.id, app.name.as_str(), app.description.as_str()), (70, "Chess", "Play"));
    assert!(app.icon().unwrap().url().contains("/app-icons/70/i."));
    assert!(app.cover_image().unwrap().url().contains("/app-assets/70/store/c."));
    assert_eq!((app.verify_key.as_str(), app.approximate_guild_count), ("key", 6));
    assert_eq!(app.rpc_origins.as_deref(), Some(&["https://rpc".to_owned()][..]));
    assert_eq!(app.redirect_uris, ["https://r"]);
    assert_eq!(app.terms_of_service_url.as_deref(), Some("https://tos"));
    assert_eq!(app.privacy_policy_url.as_deref(), Some("https://privacy"));
    assert_eq!(app.interactions_endpoint_url.as_deref(), Some("https://i"));
    assert_eq!(app.role_connections_verification_url.as_deref(), Some("https://v"));

    // The bot is not in that guild, so little is known about it.
    let Some(InviteGuild::Partial(guild)) = &invite.guild else { panic!("{:?}", invite.guild) };
    let guild: &PartialInviteGuild = guild;
    assert_eq!(
        (guild.id, guild.name.as_str(), guild.description.as_deref()),
        (4500, "Elsewhere", Some("Far away"))
    );
    assert!(guild.icon().unwrap().url().contains("/icons/4500/gi."));
    assert!(guild.banner().unwrap().url().contains("/banners/4500/gb."));
    assert!(guild.splash().unwrap().url().contains("/splashes/4500/gs."));
    assert_eq!(
        (guild.verification_level, guild.nsfw_level),
        (VerificationLevel::Medium, NSFWLevel::AgeRestricted)
    );
    assert_eq!(
        (guild.vanity_url_code.as_deref(), guild.vanity_url().as_deref()),
        (Some("far"), Some("https://discord.gg/far"))
    );
    assert_eq!((guild.premium_subscription_count, guild.features.len()), (14, 1));
    assert_eq!(guild.created_at(), discord::utils::snowflake_time(4500));
    let Some(InviteChannel::Partial(channel)) = &invite.channel else { panic!("{:?}", invite.channel) };
    let channel: &PartialInviteChannel = channel;
    assert_eq!((channel.id, channel.name.as_str(), channel.type_), (4600, "lobby", ChannelType::Text));
    assert_eq!(
        (channel.mention(), channel.created_at()),
        ("<#4600>".to_owned(), discord::utils::snowflake_time(4600))
    );

    invite.set_scheduled_event(Object::new(88));
    assert_eq!(
        (invite.scheduled_event_id, invite.url()),
        (Some(88), "https://discord.gg/abc?event=88".to_owned())
    );
}

#[tokio::test]
async fn widget_channels() {
    let world = common::world(vec![data::guild()]).await;
    world.mock.on("GET", "/guilds/{id}/widget.json", |_| {
        Reply::json(
            json!({ "id": "3000", "name": "Home", "instant_invite": null, "presence_count": 0, "members": [],
            "channels": [{ "id": "4001", "name": "voice", "position": 1 }] }),
        )
    });
    let widget: Widget = world.guild().widget().await.unwrap();
    assert_eq!(widget.json_url(), "https://discord.com/api/guilds/3000/widget.json");
    let channel: &WidgetChannel = &widget.channels[0];
    assert_eq!((channel.id(), channel.name.as_str(), channel.position), (4001, "voice", 1));
    assert_eq!(
        (channel.mention(), channel.created_at()),
        ("<#4001>".to_owned(), discord::utils::snowflake_time(4001))
    );
}

#[test]
fn permission_sets() {
    let text = Permissions::text();
    assert!(text.is_subset(&Permissions::all_channel()) && Permissions::all_channel().is_superset(&text));
    assert!(
        text.is_strict_subset(&Permissions::all()) && !text.is_strict_subset(&text) && text.is_subset(&text)
    );
    assert!(Permissions::all().is_strict_superset(&Permissions::general()));
    assert!(Permissions::general().manage_guild && !Permissions::general().send_messages);
    assert!(Permissions::membership().ban_members && Permissions::apps().use_application_commands);
    assert!(Permissions::stage_moderator().mute_members && !Permissions::stage_moderator().stream);
}
