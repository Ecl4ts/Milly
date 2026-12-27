//! The text that clients show for system messages.

use super::Message;
use crate::abc::Snowflake;
use crate::enums::{ChannelType, MessageType, PurchaseNotificationType};
use crate::utils::{format_call_duration, format_dt, parse_time};
use crate::{Channel, GuildChannel};

const WELCOME: [[&str; 2]; 13] = [
    ["", " joined the party."],
    ["", " is here."],
    ["Welcome, ", ". We hope you brought pizza."],
    ["A wild ", " appeared."],
    ["", " just landed."],
    ["", " just slid into the server."],
    ["", " just showed up!"],
    ["Welcome ", ". Say hi!"],
    ["", " hopped into the server."],
    ["Everyone welcome ", "!"],
    ["Glad you're here, ", "."],
    ["Good to see you, ", "."],
    ["Yay you made it, ", "!"],
];

impl Message {
    /// The text that a client shows for the message, in English. For normal messages and replies this is
    /// the same as [`content`](super::MessageData::content).
    ///
    /// Discord only sends the type of system messages and not their text, so this is close to what the
    /// client shows but not always the same.
    pub fn system_content(&self) -> String {
        let (name, content) = (&self.author.name, &self.content);
        let guild = || self.guild.as_ref().map_or("", |guild| guild.name.as_str());
        let boost = || match content.is_empty() {
            true => format!("{name} just boosted the server!"),
            false => format!("{name} just boosted the server **{content}** times!"),
        };
        let tier = |tier| format!("{} {} has achieved **Level {tier}!**", boost(), guild());
        let mentioned = || self.data.mentions.first().map_or("", |mention| mention.user.name.as_str());
        let in_group = matches!(self.channel, crate::MessageableChannel::Group(_));

        match self.type_ {
            MessageType::Default | MessageType::Reply => content.clone(),
            MessageType::RecipientAdd if in_group => format!("{name} added {} to the group.", mentioned()),
            MessageType::RecipientAdd => format!("{name} added {} to the thread.", mentioned()),
            MessageType::RecipientRemove if in_group => {
                format!("{name} removed {} from the group.", mentioned())
            }
            MessageType::RecipientRemove => format!("{name} removed {} from the thread.", mentioned()),
            MessageType::ChannelNameChange if self.is_in_forum() => {
                format!("{name} changed the post title: **{content}**")
            }
            MessageType::ChannelNameChange => format!("{name} changed the channel name: **{content}**"),
            MessageType::ChannelIconChange => format!("{name} changed the group icon."),
            MessageType::PinsAdd => format!("{name} pinned a message to this channel."),
            MessageType::NewMember => {
                let [before, after] =
                    WELCOME[self.created_at().timestamp_millis().rem_euclid(WELCOME.len() as i64) as usize];
                format!("{before}{name}{after}")
            }
            MessageType::PremiumGuildSubscription => boost(),
            MessageType::PremiumGuildTier1 => tier(1),
            MessageType::PremiumGuildTier2 => tier(2),
            MessageType::PremiumGuildTier3 => tier(3),
            MessageType::ChannelFollowAdd => format!(
                "{name} has added {content} to this channel. Its most important updates will show up here."
            ),
            MessageType::GuildStream => {
                let activity = self.author.as_member().and_then(|member| member.activity());
                let activity = activity.as_ref().and_then(|activity| activity.name()).unwrap_or("None");
                format!("{name} is live! Now streaming {activity}")
            }
            MessageType::GuildDiscoveryDisqualified => {
                "This server has been removed from Server Discovery because it no longer passes all the \
                 requirements. Check Server Settings for more details."
                    .into()
            }
            MessageType::GuildDiscoveryRequalified => {
                "This server is eligible for Server Discovery again and has been automatically relisted!"
                    .into()
            }
            MessageType::GuildDiscoveryGracePeriodInitialWarning => {
                "This server has failed Discovery activity requirements for 1 week. If this server fails for \
                 4 weeks in a row, it will be automatically removed from Discovery."
                    .into()
            }
            MessageType::GuildDiscoveryGracePeriodFinalWarning => {
                "This server has failed Discovery activity requirements for 3 weeks in a row. If this server \
                 fails for 1 more week, it will be removed from Discovery."
                    .into()
            }
            MessageType::ThreadCreated => {
                format!("{name} started a thread: **{content}**. See all **threads**.")
            }
            MessageType::ThreadStarterMessage => match self.data.referenced.iter().flatten().next() {
                Some(message) => message.content.clone(),
                None => "Sorry, we couldn't load the first message in this thread".into(),
            },
            MessageType::GuildInviteReminder => {
                "Wondering who to invite?\nStart by inviting anyone who can help you build the server!".into()
            }
            MessageType::RoleSubscriptionPurchase => {
                let Some(info) = &self.role_subscription else { return String::new() };
                let action = if info.is_renewal { "renewed" } else { "joined" };
                let months = match info.total_months_subscribed {
                    1 => "1 month".to_owned(),
                    months => format!("{months} months"),
                };
                let tier = &info.tier_name;
                format!("{name} {action} **{tier}** and has been a subscriber of {} for {months}!", guild())
            }
            MessageType::StageStart => format!("{name} started **{content}**."),
            MessageType::StageEnd => format!("{name} ended **{content}**."),
            MessageType::StageSpeaker => format!("{name} is now a speaker."),
            MessageType::StageRaiseHand => format!("{name} requested to speak."),
            MessageType::StageTopic => format!("{name} changed Stage topic: **{content}**."),
            MessageType::GuildIncidentAlertModeEnabled => {
                let until = parse_time(content.as_str()).ok().flatten();
                let until = until.map_or_else(|| content.clone(), |time| format_dt(time, None));
                format!("{name} enabled security actions until {until}.")
            }
            MessageType::GuildIncidentAlertModeDisabled => format!("{name} disabled security actions."),
            MessageType::GuildIncidentReportRaid => format!("{name} reported a raid in {}.", guild()),
            MessageType::GuildIncidentReportFalseAlarm => {
                format!("{name} reported a false alarm in {}.", guild())
            }
            MessageType::Call => {
                let Some(call) = self.call() else { return String::new() };
                let me = self.state.self_user().map(|user| user.id);
                let missed = me.is_none_or(|me| !call.participant_ids.contains(&me));
                match (call.is_ended(), missed) {
                    (true, true) => format!(
                        "You missed a call from {name} that lasted {}.",
                        format_call_duration(call.duration())
                    ),
                    (true, false) => {
                        format!(
                            "{name} started a call that lasted {}.",
                            format_call_duration(call.duration())
                        )
                    }
                    (false, true) => format!("{name} started a call. \u{2014} Join the call"),
                    (false, false) => format!("{name} started a call."),
                }
            }
            MessageType::PurchaseNotification => match &self.purchase_notification {
                Some(purchase) if purchase.type_ == PurchaseNotificationType::GuildProductPurchase => {
                    let product = purchase.guild_product_purchase.as_ref();
                    product.map_or_else(String::new, |product| {
                        format!("{name} has purchased {}!", product.product_name)
                    })
                }
                _ => String::new(),
            },
            MessageType::PollResult => {
                let fields = self.embeds.first().map_or(&[][..], |embed| &embed.fields);
                let title = fields.iter().find(|field| field.name == "poll_question_text");
                let title = title.map_or("", |field| field.value.as_str());
                format!("{}'s poll {title} has closed.", self.author.display_name())
            }
            MessageType::EmojiAdded => format!("{name} added a new emoji, {content}"),
            _ => String::new(),
        }
    }

    /// Whether the channel is a post in a forum or media channel.
    fn is_in_forum(&self) -> bool {
        let crate::MessageableChannel::Thread(thread) = &self.channel else { return false };
        let parent = thread.guild.get_channel_or_thread(thread.parent_id);
        let parent = parent.and_then(|parent: Channel| GuildChannel::try_from(parent).ok());
        parent.is_some_and(|parent| matches!(parent.type_(), ChannelType::Forum | ChannelType::Media))
    }
}
