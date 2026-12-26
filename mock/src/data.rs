//! Sample objects, shaped like the ones Discord sends.

use serde_json::{Value, json};

pub const BOT_ID: u64 = 1000;
pub const USER_ID: u64 = 2000;
pub const GUILD_ID: u64 = 3000;
pub const CHANNEL_ID: u64 = 4000;
pub const VOICE_ID: u64 = 4001;
pub const ROLE_ID: u64 = 5000;

pub fn user(id: u64, name: &str) -> Value {
    json!({
        "id": id.to_string(), "username": name, "global_name": null, "discriminator": "0",
        "avatar": null, "bot": false, "public_flags": 0,
    })
}

pub fn bot_user() -> Value {
    let mut user = user(BOT_ID, "mockbot");
    user["bot"] = true.into();
    user["verified"] = true.into();
    user["mfa_enabled"] = false.into();
    user
}

pub fn application() -> Value {
    json!({
        "id": BOT_ID.to_string(), "name": "mockbot", "icon": null, "description": "A bot", "rpc_origins": [],
        "bot_public": true, "bot_require_code_grant": false, "owner": user(USER_ID, "alice"),
        "summary": "", "verify_key": "ab".repeat(32), "team": null, "flags": 0, "bot": bot_user(),
        "approximate_guild_count": 1, "interactions_endpoint_url": null,
    })
}

pub fn role(id: u64, name: &str, position: i32, permissions: u64) -> Value {
    json!({
        "id": id.to_string(), "name": name, "position": position, "permissions": permissions.to_string(),
        "color": 0, "colors": { "primary_color": 0, "secondary_color": null, "tertiary_color": null },
        "hoist": false, "managed": false, "mentionable": false, "flags": 0,
    })
}

pub fn member(id: u64, name: &str, roles: &[u64]) -> Value {
    json!({
        "user": user(id, name), "nick": null, "roles": roles.iter().map(u64::to_string).collect::<Vec<_>>(),
        "joined_at": "2020-01-02T03:04:05.678000+00:00", "premium_since": null, "deaf": false, "mute": false,
        "pending": false, "flags": 0, "communication_disabled_until": null,
    })
}

pub fn channel(id: u64, name: &str, kind: u8) -> Value {
    json!({
        "id": id.to_string(), "guild_id": GUILD_ID.to_string(), "name": name, "type": kind, "position": 0,
        "permission_overwrites": [], "parent_id": null, "nsfw": false, "topic": null, "last_message_id": null,
        "rate_limit_per_user": 0,
    })
}

/// A guild with the bot, the user `alice`, an `@everyone` and an `admin` role, a text and a voice channel.
pub fn guild() -> Value {
    json!({
        "id": GUILD_ID.to_string(), "name": "Mock Guild", "icon": null, "owner_id": USER_ID.to_string(),
        "afk_timeout": 300, "verification_level": 0, "default_message_notifications": 0,
        "explicit_content_filter": 0, "features": ["COMMUNITY"], "mfa_level": 0, "system_channel_flags": 0,
        "premium_tier": 0, "preferred_locale": "en-US", "nsfw_level": 0, "large": false, "unavailable": false,
        "member_count": 2, "joined_at": "2020-01-01T00:00:00+00:00",
        // @everyone: view, send, read history, connect, speak
        "roles": [role(GUILD_ID, "@everyone", 0, 0x311C00), role(ROLE_ID, "admin", 1, 8)],
        "channels": [channel(CHANNEL_ID, "general", 0), channel(VOICE_ID, "voice", 2)],
        "members": [member(BOT_ID, "mockbot", &[ROLE_ID]), member(USER_ID, "alice", &[])],
        "threads": [], "emojis": [], "stickers": [], "presences": [], "voice_states": [],
        "stage_instances": [], "guild_scheduled_events": [], "soundboard_sounds": [],
    })
}

/// A message as the gateway sends it: in the text channel, from `alice`.
pub fn message(id: u64, content: &str) -> Value {
    let mut member = member(USER_ID, "alice", &[]);
    member.as_object_mut().unwrap().remove("user");
    json!({
        "id": id.to_string(), "channel_id": CHANNEL_ID.to_string(), "guild_id": GUILD_ID.to_string(),
        "author": user(USER_ID, "alice"), "member": member, "content": content, "type": 0, "flags": 0,
        "timestamp": "2024-01-02T03:04:05.678000+00:00", "edited_timestamp": null, "tts": false,
        "mention_everyone": false, "mentions": [], "mention_roles": [], "attachments": [], "embeds": [],
        "pinned": false, "components": [],
    })
}

/// A message as the REST API returns it: from the bot, with whatever was requested.
pub fn sent_message(id: u64, channel_id: &str, request: &Value) -> Value {
    json!({
        "id": id.to_string(), "channel_id": channel_id, "author": bot_user(),
        "content": request["content"].as_str().unwrap_or_default(), "type": 0,
        "embeds": request.get("embeds").cloned().unwrap_or(json!([])),
        "components": request.get("components").cloned().unwrap_or(json!([])),
        "flags": request["flags"].as_u64().unwrap_or(0),
        "timestamp": "2024-01-02T03:04:05.678000+00:00", "edited_timestamp": null, "tts": request["tts"],
        "mention_everyone": false, "mentions": [], "mention_roles": [], "attachments": [], "pinned": false,
    })
}

/// The parts that every interaction from the text channel has. `kind` is the interaction type.
pub fn interaction(id: u64, kind: u8, data: Value) -> Value {
    json!({
        "id": id.to_string(), "application_id": BOT_ID.to_string(), "type": kind, "token": format!("token-{id}"),
        "version": 1, "guild_id": GUILD_ID.to_string(), "guild": { "id": GUILD_ID.to_string(), "features": [], "locale": "en-US" },
        "channel": channel(CHANNEL_ID, "general", 0), "channel_id": CHANNEL_ID.to_string(),
        "member": {
            "user": user(USER_ID, "alice"), "nick": null, "roles": [], "joined_at": "2020-01-02T03:04:05.678000+00:00",
            "flags": 0, "permissions": "2147483647",
        },
        "app_permissions": "8", "locale": "en-GB", "guild_locale": "en-US", "entitlements": [],
        "entitlement_sku_ids": [], "attachment_size_limit": 10485760, "context": 0,
        "authorizing_integration_owners": { "0": GUILD_ID.to_string() }, "data": data,
    })
}

/// A press of the button with this custom ID under a message.
pub fn button_press(id: u64, message: &Value, custom_id: &str) -> Value {
    let mut interaction = interaction(id, 3, json!({ "custom_id": custom_id, "component_type": 2 }));
    interaction["message"] = message.clone();
    interaction
}

/// The reply to an interaction callback with `with_response=true`.
pub fn callback(interaction_id: &str, message_id: u64) -> Value {
    json!({
        "interaction": {
            "id": interaction_id, "type": 3, "response_message_id": message_id.to_string(),
            "response_message_loading": false, "response_message_ephemeral": false,
        },
    })
}
