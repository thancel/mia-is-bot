use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serenity::all::{
    Colour, CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption,
    CreateEmbed, CreateEmbedFooter, CreateMessage, EditMember, GetMessages, Member, Permissions,
    Timestamp, User, UserId,
};

use crate::commands::{bot_can_manage_member, get_guild_meta, get_int, get_str, get_user};
use crate::utils::embed_utils::{
    edit_cmd_embed, fixed_embed, random_color, reply_cmd_embed, send_log,
};

fn mod_embed(
    action: &str,
    target: &Member,
    moderator: &User,
    reason: &str,
    color: Colour,
    extra: Vec<(&str, String, bool)>,
) -> CreateEmbed {
    let mut embed = CreateEmbed::new()
        .color(color)
        .title(format!("🔨 {action}"))
        .thumbnail(target.user.face())
        .fields([
            (
                "👤 Target",
                format!("<@{}> ({})", target.user.id, target.user.tag()),
                true,
            ),
            ("🛡️ Moderator", format!("<@{}>", moderator.id), true),
            (
                "📝 Reason",
                if reason.is_empty() {
                    "No reason provided".to_string()
                } else {
                    reason.to_string()
                },
                false,
            ),
        ])
        .timestamp(Timestamp::now())
        .footer(CreateEmbedFooter::new(format!("ID: {}", target.user.id)));

    for (name, value, inline) in extra {
        embed = embed.field(name, value, inline);
    }
    embed
}

async fn err_reply(
    ctx: &Context,
    interaction: &CommandInteraction,
    msg: impl std::fmt::Display,
) -> anyhow::Result<()> {
    reply_cmd_embed(ctx, interaction, fixed_embed(0xED4245, format!("❌ {msg}")), true).await?;
    Ok(())
}

// ── /ban ─────────────────────────────────────────────────────────────────────

pub fn register_ban() -> CreateCommand {
    CreateCommand::new("ban")
        .description("🔨 Ban a user from the server")
        .default_member_permissions(Permissions::BAN_MEMBERS)
        .add_option(
            CreateCommandOption::new(CommandOptionType::User, "user", "User to ban").required(true),
        )
        .add_option(
            CreateCommandOption::new(CommandOptionType::String, "reason", "Reason for the ban")
                .required(true),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::Integer,
                "duration",
                "Temp-ban duration in hours (omit for permanent)",
            )
            .min_int_value(1),
        )
}

pub async fn run_ban(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = interaction.guild_id else {
        return err_reply(ctx, interaction, "This command can only be used inside a server.").await;
    };
    let options = interaction.data.options();
    let Some((target_user, _)) = get_user(&options, "user") else {
        return err_reply(ctx, interaction, "User not found.").await;
    };
    let reason = get_str(&options, "reason").unwrap_or("No reason provided");
    let hours = get_int(&options, "duration").filter(|&h| h > 0);

    let Ok(target) = guild_id.member(&ctx.http, target_user.id).await else {
        return err_reply(ctx, interaction, "User not found.").await;
    };

    if target.user.id == interaction.user.id {
        return err_reply(ctx, interaction, "You cannot ban yourself.").await;
    }
    if !bot_can_manage_member(ctx, guild_id, &target, Permissions::BAN_MEMBERS).await {
        return err_reply(ctx, interaction, "I cannot ban this user.").await;
    }

    let dur_text = match hours {
        Some(h) => format!("Temporary: **{h}h**"),
        None => "Permanent".to_string(),
    };
    let (guild_name, _, _) = get_guild_meta(ctx, guild_id).await;

    let _ = target
        .user
        .direct_message(
            &ctx.http,
            CreateMessage::new().content(format!(
                "🔨 You have been **banned** from **{guild_name}**.\n📝 Reason: {reason}\n⏱️ Duration: {dur_text}"
            )),
        )
        .await;

    if let Err(err) = target.ban_with_reason(&ctx.http, 0, reason).await {
        return err_reply(ctx, interaction, format!("Ban failed: {err}")).await;
    }

    if let Some(h) = hours {
        let http = Arc::clone(&ctx.http);
        let target_id = target.user.id;
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs((h as u64).saturating_mul(3600))).await;
            let _ = http
                .remove_ban(guild_id, target_id, Some("Temp-ban expired"))
                .await;
        });
    }

    let embed = mod_embed(
        "Ban",
        &target,
        &interaction.user,
        reason,
        Colour::new(0xED4245),
        vec![("⏱️ Duration", dur_text, true)],
    );
    send_log(ctx, guild_id, embed.clone()).await;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

// ── /unban ───────────────────────────────────────────────────────────────────

pub fn register_unban() -> CreateCommand {
    CreateCommand::new("unban")
        .description("🔓 Unban a user from the server")
        .default_member_permissions(Permissions::BAN_MEMBERS)
        .add_option(
            CreateCommandOption::new(CommandOptionType::String, "userid", "User ID to unban")
                .required(true),
        )
        .add_option(
            CreateCommandOption::new(CommandOptionType::String, "reason", "Reason for unban")
                .required(true),
        )
}

pub async fn run_unban(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = interaction.guild_id else {
        return err_reply(ctx, interaction, "This command can only be used inside a server.").await;
    };
    let options = interaction.data.options();
    let user_id_str = get_str(&options, "userid").unwrap_or_default().trim();
    let reason = get_str(&options, "reason").unwrap_or("No reason provided");

    let Ok(uid_num) = user_id_str.parse::<u64>() else {
        return err_reply(ctx, interaction, "Invalid User ID.").await;
    };
    if uid_num == 0 {
        return err_reply(ctx, interaction, "Invalid User ID.").await;
    }
    let user_id = UserId::new(uid_num);

    let ban_info = match ctx.http.get_ban(guild_id, user_id).await {
        Ok(Some(ban)) => ban,
        Ok(None) => return err_reply(ctx, interaction, "Unban failed: User is not banned.").await,
        Err(err) => return err_reply(ctx, interaction, format!("Unban failed: {err}")).await,
    };

    if let Err(err) = ctx.http.remove_ban(guild_id, user_id, Some(reason)).await {
        return err_reply(ctx, interaction, format!("Unban failed: {err}")).await;
    }

    let embed = CreateEmbed::new()
        .color(random_color())
        .title("🔓 Unban")
        .fields([
            (
                "👤 User",
                format!("{} ({})", ban_info.user.tag(), user_id_str),
                true,
            ),
            ("🛡️ Moderator", format!("<@{}>", interaction.user.id), true),
            ("📝 Reason", reason.to_string(), false),
        ])
        .timestamp(Timestamp::now());

    send_log(ctx, guild_id, embed.clone()).await;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

// ── /kick ────────────────────────────────────────────────────────────────────

pub fn register_kick() -> CreateCommand {
    CreateCommand::new("kick")
        .description("👢 Kick a user from the server")
        .default_member_permissions(Permissions::KICK_MEMBERS)
        .add_option(
            CreateCommandOption::new(CommandOptionType::User, "user", "User to kick")
                .required(true),
        )
        .add_option(
            CreateCommandOption::new(CommandOptionType::String, "reason", "Reason for the kick")
                .required(true),
        )
}

pub async fn run_kick(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = interaction.guild_id else {
        return err_reply(ctx, interaction, "This command can only be used inside a server.").await;
    };
    let options = interaction.data.options();
    let Some((target_user, _)) = get_user(&options, "user") else {
        return err_reply(ctx, interaction, "User not found.").await;
    };
    let reason = get_str(&options, "reason").unwrap_or("No reason provided");

    let Ok(target) = guild_id.member(&ctx.http, target_user.id).await else {
        return err_reply(ctx, interaction, "User not found.").await;
    };

    if target.user.id == interaction.user.id {
        return err_reply(ctx, interaction, "You cannot kick yourself.").await;
    }
    if !bot_can_manage_member(ctx, guild_id, &target, Permissions::KICK_MEMBERS).await {
        return err_reply(ctx, interaction, "I cannot kick this user.").await;
    }

    let (guild_name, _, _) = get_guild_meta(ctx, guild_id).await;
    let _ = target
        .user
        .direct_message(
            &ctx.http,
            CreateMessage::new().content(format!(
                "👢 You have been **kicked** from **{guild_name}**.\n📝 Reason: {reason}"
            )),
        )
        .await;

    if let Err(err) = target.kick_with_reason(&ctx.http, reason).await {
        return err_reply(ctx, interaction, format!("Kick failed: {err}")).await;
    }

    let embed = mod_embed(
        "Kick",
        &target,
        &interaction.user,
        reason,
        Colour::new(0xFFA500),
        vec![],
    );
    send_log(ctx, guild_id, embed.clone()).await;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

// ── /mute ────────────────────────────────────────────────────────────────────

pub fn register_mute() -> CreateCommand {
    CreateCommand::new("mute")
        .description("🔇 Timeout (mute) a user")
        .default_member_permissions(Permissions::MODERATE_MEMBERS)
        .add_option(
            CreateCommandOption::new(CommandOptionType::User, "user", "User to mute")
                .required(true),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::Integer,
                "duration",
                "Duration in minutes",
            )
            .required(true)
            .min_int_value(1)
            .max_int_value(40320),
        )
        .add_option(
            CreateCommandOption::new(CommandOptionType::String, "reason", "Reason for the mute")
                .required(true),
        )
}

pub async fn run_mute(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = interaction.guild_id else {
        return err_reply(ctx, interaction, "This command can only be used inside a server.").await;
    };
    let options = interaction.data.options();
    let Some((target_user, _)) = get_user(&options, "user") else {
        return err_reply(ctx, interaction, "User not found.").await;
    };
    let duration = get_int(&options, "duration").unwrap_or(1);
    let reason = get_str(&options, "reason").unwrap_or("No reason provided");

    let Ok(target) = guild_id.member(&ctx.http, target_user.id).await else {
        return err_reply(ctx, interaction, "User not found.").await;
    };

    if !bot_can_manage_member(ctx, guild_id, &target, Permissions::MODERATE_MEMBERS).await {
        return err_reply(ctx, interaction, "I cannot mute this user.").await;
    }

    let until_secs = Utc::now().timestamp() + duration * 60;
    let Ok(until_ts) = Timestamp::from_unix_timestamp(until_secs) else {
        return err_reply(ctx, interaction, "Invalid timeout duration.").await;
    };

    let edit = EditMember::new()
        .disable_communication_until_datetime(until_ts)
        .audit_log_reason(reason);
    if let Err(err) = guild_id.edit_member(&ctx.http, target.user.id, edit).await {
        return err_reply(ctx, interaction, format!("Mute failed: {err}")).await;
    }

    let embed = mod_embed(
        "Mute",
        &target,
        &interaction.user,
        reason,
        Colour::new(0xFEE75C),
        vec![(
            "⏱️ Duration",
            format!("{duration} min (until <t:{until_secs}:R>)"),
            true,
        )],
    );
    send_log(ctx, guild_id, embed.clone()).await;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

// ── /unmute ──────────────────────────────────────────────────────────────────

pub fn register_unmute() -> CreateCommand {
    CreateCommand::new("unmute")
        .description("🔊 Remove timeout from a user")
        .default_member_permissions(Permissions::MODERATE_MEMBERS)
        .add_option(
            CreateCommandOption::new(CommandOptionType::User, "user", "User to unmute")
                .required(true),
        )
        .add_option(
            CreateCommandOption::new(CommandOptionType::String, "reason", "Reason for unmute")
                .required(true),
        )
}

pub async fn run_unmute(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = interaction.guild_id else {
        return err_reply(ctx, interaction, "This command can only be used inside a server.").await;
    };
    let options = interaction.data.options();
    let Some((target_user, _)) = get_user(&options, "user") else {
        return err_reply(ctx, interaction, "User not found.").await;
    };
    let reason = get_str(&options, "reason").unwrap_or("No reason provided");

    let Ok(target) = guild_id.member(&ctx.http, target_user.id).await else {
        return err_reply(ctx, interaction, "User not found.").await;
    };

    let edit = EditMember::new()
        .enable_communication()
        .audit_log_reason(reason);
    if let Err(err) = guild_id.edit_member(&ctx.http, target.user.id, edit).await {
        return err_reply(ctx, interaction, format!("Unmute failed: {err}")).await;
    }

    let embed = mod_embed(
        "Unmute",
        &target,
        &interaction.user,
        reason,
        Colour::new(0x57F287),
        vec![],
    );
    send_log(ctx, guild_id, embed.clone()).await;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

// ── /purge ───────────────────────────────────────────────────────────────────

pub fn register_purge() -> CreateCommand {
    CreateCommand::new("purge")
        .description("🗑️ Bulk delete messages in this channel")
        .default_member_permissions(Permissions::MANAGE_MESSAGES)
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::Integer,
                "amount",
                "Number of messages to delete (1–100)",
            )
            .required(true)
            .min_int_value(1)
            .max_int_value(100),
        )
        .add_option(CreateCommandOption::new(
            CommandOptionType::User,
            "user",
            "Only delete messages from this user",
        ))
}

pub async fn run_purge(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = interaction.guild_id else {
        return err_reply(ctx, interaction, "This command can only be used inside a server.").await;
    };
    let options = interaction.data.options();
    let amount = get_int(&options, "amount").unwrap_or(1).clamp(1, 100) as usize;
    let filter_user = get_user(&options, "user").map(|(u, _)| u.clone());

    interaction.defer_ephemeral(&ctx.http).await?;

    let messages = match interaction
        .channel_id
        .messages(&ctx.http, GetMessages::new().limit(100))
        .await
    {
        Ok(m) => m,
        Err(err) => {
            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, format!("❌ Failed: {err}")),
            )
            .await?;
            return Ok(());
        }
    };

    let two_weeks_ago = Utc::now().timestamp() - 14 * 24 * 3600;
    let to_delete: Vec<_> = messages
        .into_iter()
        .filter(|m| m.timestamp.unix_timestamp() > two_weeks_ago)
        .filter(|m| match &filter_user {
            Some(u) => m.author.id == u.id,
            None => true,
        })
        .take(amount)
        .map(|m| m.id)
        .collect();

    let deleted_count = to_delete.len();
    let delete_res = match deleted_count {
        0 => Ok(()),
        1 => {
            interaction
                .channel_id
                .delete_message(&ctx.http, to_delete[0])
                .await
        }
        _ => {
            interaction
                .channel_id
                .delete_messages(&ctx.http, &to_delete)
                .await
        }
    };

    if let Err(err) = delete_res {
        edit_cmd_embed(
            ctx,
            interaction,
            fixed_embed(0xED4245, format!("❌ Failed: {err}")),
        )
        .await?;
        return Ok(());
    }

    let log_embed = CreateEmbed::new()
        .color(0xED4245)
        .title("🗑️ Purge")
        .fields([
            ("🛡️ Moderator", format!("<@{}>", interaction.user.id), false),
            ("📢 Channel", format!("<#{}>", interaction.channel_id), false),
            ("🗑️ Deleted", format!("{deleted_count} message(s)"), false),
            (
                "👤 Filter",
                filter_user
                    .as_ref()
                    .map(|u| u.tag())
                    .unwrap_or_else(|| "None".to_string()),
                false,
            ),
        ])
        .timestamp(Timestamp::now());
    send_log(ctx, guild_id, log_embed).await;

    edit_cmd_embed(
        ctx,
        interaction,
        CreateEmbed::new()
            .color(random_color())
            .description(format!("✅ Deleted **{deleted_count}** message(s).")),
    )
    .await?;
    Ok(())
}
