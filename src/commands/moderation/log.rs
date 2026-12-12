use chrono::Utc;
use serenity::all::{
    ChannelId, ChannelType, CommandInteraction, CommandOptionType, Context, CreateCommand,
    CreateCommandOption, CreateEmbed, CreateEmbedFooter, CreateMessage, Permissions, Timestamp,
};

use crate::commands::{bot_has_channel_perm, get_channel, get_guild_meta, get_subcommand};
use crate::state::get_state;
use crate::utils::embed_utils::{fixed_embed, random_color, reply_cmd_embed};

const LOG_EVENTS: &[(&str, &str, &str)] = &[
    ("🔨", "Ban", "User banned (permanent or temporary)"),
    ("🔓", "Unban", "User unbanned"),
    ("👢", "Kick", "User kicked from server"),
    ("🔇", "Mute", "User timed out"),
    ("🔊", "Unmute", "Timeout removed"),
    ("🗑️", "Purge", "Messages bulk deleted"),
    ("⚠️", "Warn Add", "Warning added to a user"),
    ("🗑️", "Warn Remove", "A warning removed from a user"),
    ("🧹", "Warn Clear", "All warnings cleared for a user"),
    ("🎙️", "Voice Created", "Temp voice room created"),
    ("🗑️", "Voice Deleted", "Temp voice room deleted (empty)"),
    ("👑", "Voice Ownership Transfer", "Temp voice ownership changed"),
    ("🦵", "Voice Kick", "User kicked from temp voice"),
    ("🎛️", "Panel Refresh", "Voice panel refreshed by admin"),
    ("🎙️", "Voice Setup", "Temp voice system configured"),
    ("👋", "Welcome Setup/Change", "Welcome settings changed by admin"),
    ("👋", "Goodbye Setup/Change", "Goodbye settings changed by admin"),
];

fn events_list_text() -> String {
    LOG_EVENTS
        .iter()
        .map(|(emoji, name, desc)| format!("{emoji} **{name}** — {desc}"))
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn register() -> CreateCommand {
    CreateCommand::new("log")
        .description("📋 Configure the moderation log channel")
        .default_member_permissions(Permissions::ADMINISTRATOR)
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "set",
                "✅ Set the channel where moderation actions are logged",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Channel,
                    "channel",
                    "Text channel to send logs to",
                )
                .channel_types(vec![ChannelType::Text, ChannelType::News])
                .required(true),
            ),
        )
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "remove",
            "🗑️ Disable moderation logging",
        ))
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "status",
            "👁️ Show the current log channel configuration",
        ))
}

pub async fn run(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = interaction.guild_id else {
        reply_cmd_embed(
            ctx,
            interaction,
            fixed_embed(0xED4245, "❌ This command can only be used inside a server."),
            true,
        )
        .await?;
        return Ok(());
    };

    let options = interaction.data.options();
    let Some((sub, sub_opts)) = get_subcommand(&options) else {
        return Ok(());
    };

    let state = get_state(ctx).await;
    let guild_id_str = guild_id.to_string();

    // ── /log set ─────────────────────────────────────────────────────────────
    if sub == "set" {
        let Some(channel) = get_channel(sub_opts, "channel") else {
            return Ok(());
        };

        if !bot_has_channel_perm(ctx, guild_id, channel.id, Permissions::SEND_MESSAGES).await {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0xED4245,
                    format!(
                        "❌ I don't have permission to send messages in <#{}>.\nPlease adjust the channel permissions and try again.",
                        channel.id
                    ),
                ),
                true,
            )
            .await?;
            return Ok(());
        }

        let ch_id_str = channel.id.to_string();
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.log_channel_id = Some(ch_id_str.clone());
            })
            .await?;

        let (guild_name, guild_icon, _) = get_guild_meta(ctx, guild_id).await;
        let mut footer = CreateEmbedFooter::new(guild_name);
        if let Some(icon) = guild_icon {
            footer = footer.icon_url(icon);
        }

        let test_embed = CreateEmbed::new()
            .color(0x57F287)
            .title("📋 Moderation Log Enabled")
            .description("This channel has been set as the moderation log channel.\nAll moderation actions will be recorded here.")
            .fields([
                ("📌 Configured by", format!("<@{}>", interaction.user.id), true),
                ("📅 Date", format!("<t:{}:F>", Utc::now().timestamp()), true),
            ])
            .footer(footer)
            .timestamp(Timestamp::now());

        let _ = channel
            .id
            .send_message(&ctx.http, CreateMessage::new().embed(test_embed))
            .await;

        let reply_embed = CreateEmbed::new()
            .color(random_color())
            .title("✅ Log Channel Set")
            .description(format!(
                "Moderation actions will now be logged in <#{}>.",
                channel.id
            ))
            .field("📋 Events logged", events_list_text(), false)
            .footer(CreateEmbedFooter::new(
                "Use /log remove to disable logging.",
            ));

        reply_cmd_embed(ctx, interaction, reply_embed, true).await?;
        return Ok(());
    }

    // ── /log remove ──────────────────────────────────────────────────────────
    if sub == "remove" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        if cfg.log_channel_id.is_none() {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, "❌ No log channel is currently configured."),
                true,
            )
            .await?;
            return Ok(());
        }

        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.log_channel_id = None;
            })
            .await?;

        reply_cmd_embed(
            ctx,
            interaction,
            CreateEmbed::new().color(random_color()).description(
                "🗑️ Moderation logging has been **disabled**.\nNo moderation actions will be logged until you run `/log set` again.",
            ),
            true,
        )
        .await?;
        return Ok(());
    }

    // ── /log status ──────────────────────────────────────────────────────────
    if sub == "status" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let is_active = cfg.log_channel_id.is_some();
        let channel_value = cfg
            .log_channel_id
            .as_ref()
            .map(|id| format!("<#{id}>"))
            .unwrap_or_else(|| "`Not configured`".to_string());

        let mut channel_note = "";
        if let Some(ref id_str) = cfg.log_channel_id {
            let exists = id_str
                .parse::<u64>()
                .ok()
                .filter(|&v| v > 0)
                .map(ChannelId::new)
                .and_then(|cid| ctx.cache.guild(guild_id).map(|g| g.channels.contains_key(&cid)))
                .unwrap_or(false);
            if !exists {
                channel_note = "\n⚠️ **Warning:** The configured channel no longer exists. Run `/log set` to update it.";
            }
        }

        let embed = CreateEmbed::new()
            .color(if is_active {
                random_color()
            } else {
                serenity::all::Colour::new(0x99AAB5)
            })
            .title("📋 Log Channel Status")
            .description(format!(
                "**Status:** {}{}",
                if is_active { "🟢 Active" } else { "🔴 Disabled" },
                channel_note
            ))
            .fields([
                ("📌 Log Channel", channel_value, false),
                ("📋 Events logged", events_list_text(), false),
            ])
            .footer(CreateEmbedFooter::new(if is_active {
                "Use /log remove to disable."
            } else {
                "Use /log set to enable."
            }));

        reply_cmd_embed(ctx, interaction, embed, true).await?;
    }

    Ok(())
}
