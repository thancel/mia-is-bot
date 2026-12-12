use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serenity::all::{
    Colour, Context, CreateEmbed, CreateEmbedFooter, CreateMessage, EditMember, GetMessages,
    GuildId, Member, Message, Permissions, RoleId, Timestamp, User,
};

use crate::commands::moderation::giveaway::parse_duration_ms;
use crate::commands::prefix::{
    check_perm, parse_channel_id, parse_role_id, parse_user_id, reply_embed, reply_err,
    split_first,
};
use crate::commands::{
    bot_can_manage_member, bot_has_channel_perm, bot_highest_role_position, get_guild_meta,
};
use crate::state::get_state;
use crate::utils::embed_utils::{fixed_embed, random_color, send_log};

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

// ── ban ──────────────────────────────────────────────────────────────────────

pub async fn cmd_ban(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    p: &str,
    args: &str,
) -> anyhow::Result<()> {
    if !check_perm(ctx, msg, guild_id, Permissions::BAN_MEMBERS, "Ban Members").await? {
        return Ok(());
    }

    let (user_tok, rest) = split_first(args);
    let Some(target_uid) = parse_user_id(user_tok) else {
        return reply_err(
            ctx,
            msg,
            format!("❌ Usage: `{p}ban <@user|id> [duration e.g. 24h] <reason>`"),
        )
        .await;
    };

    let Ok(target) = guild_id.member(&ctx.http, target_uid).await else {
        return reply_err(ctx, msg, "❌ User not found.").await;
    };
    if target.user.id == msg.author.id {
        return reply_err(ctx, msg, "❌ You cannot ban yourself.").await;
    }
    if !bot_can_manage_member(ctx, guild_id, &target, Permissions::BAN_MEMBERS).await {
        return reply_err(ctx, msg, "❌ I cannot ban this user.").await;
    }

    // Optional duration token like "24h" or "3d"
    let (maybe_dur, after_dur) = split_first(rest);
    let (hours, reason): (Option<u64>, &str) =
        if !maybe_dur.is_empty()
            && (maybe_dur.ends_with('h')
                || maybe_dur.ends_with('H')
                || maybe_dur.ends_with('d')
                || maybe_dur.ends_with('D'))
            && parse_duration_ms(maybe_dur) >= 3_600_000
        {
            let h = (parse_duration_ms(maybe_dur) / 3_600_000) as u64;
            let r = if after_dur.is_empty() {
                "No reason provided"
            } else {
                after_dur
            };
            (Some(h), r)
        } else {
            let r = if rest.is_empty() {
                "No reason provided"
            } else {
                rest
            };
            (None, r)
        };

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
        return reply_err(ctx, msg, format!("❌ Ban failed: {err}")).await;
    }

    if let Some(h) = hours {
        let http = Arc::clone(&ctx.http);
        let tid = target.user.id;
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(h.saturating_mul(3600))).await;
            let _ = http
                .remove_ban(guild_id, tid, Some("Temp-ban expired"))
                .await;
        });
    }

    let embed = mod_embed(
        "Ban",
        &target,
        &msg.author,
        reason,
        Colour::new(0xED4245),
        vec![("⏱️ Duration", dur_text, true)],
    );
    send_log(ctx, guild_id, embed.clone()).await;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

// ── unban ────────────────────────────────────────────────────────────────────

pub async fn cmd_unban(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    p: &str,
    args: &str,
) -> anyhow::Result<()> {
    if !check_perm(ctx, msg, guild_id, Permissions::BAN_MEMBERS, "Ban Members").await? {
        return Ok(());
    }

    let (id_tok, rest) = split_first(args);
    let Some(user_id) = parse_user_id(id_tok) else {
        return reply_err(ctx, msg, format!("❌ Usage: `{p}unban <user_id> [reason]`")).await;
    };
    let reason = if rest.is_empty() {
        "No reason provided"
    } else {
        rest
    };

    let ban_info = match ctx.http.get_ban(guild_id, user_id).await {
        Ok(Some(b)) => b,
        Ok(None) => return reply_err(ctx, msg, "❌ Unban failed: User is not banned.").await,
        Err(err) => return reply_err(ctx, msg, format!("❌ Unban failed: {err}")).await,
    };

    if let Err(err) = ctx.http.remove_ban(guild_id, user_id, Some(reason)).await {
        return reply_err(ctx, msg, format!("❌ Unban failed: {err}")).await;
    }

    let embed = CreateEmbed::new()
        .color(random_color())
        .title("🔓 Unban")
        .fields([
            (
                "👤 User",
                format!("{} ({})", ban_info.user.tag(), user_id),
                true,
            ),
            ("🛡️ Moderator", format!("<@{}>", msg.author.id), true),
            ("📝 Reason", reason.to_string(), false),
        ])
        .timestamp(Timestamp::now());
    send_log(ctx, guild_id, embed.clone()).await;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

// ── kick ─────────────────────────────────────────────────────────────────────

pub async fn cmd_kick(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    p: &str,
    args: &str,
) -> anyhow::Result<()> {
    if !check_perm(ctx, msg, guild_id, Permissions::KICK_MEMBERS, "Kick Members").await? {
        return Ok(());
    }

    let (user_tok, rest) = split_first(args);
    let Some(target_uid) = parse_user_id(user_tok) else {
        return reply_err(ctx, msg, format!("❌ Usage: `{p}kick <@user|id> [reason]`")).await;
    };
    let reason = if rest.is_empty() {
        "No reason provided"
    } else {
        rest
    };

    let Ok(target) = guild_id.member(&ctx.http, target_uid).await else {
        return reply_err(ctx, msg, "❌ User not found.").await;
    };
    if target.user.id == msg.author.id {
        return reply_err(ctx, msg, "❌ You cannot kick yourself.").await;
    }
    if !bot_can_manage_member(ctx, guild_id, &target, Permissions::KICK_MEMBERS).await {
        return reply_err(ctx, msg, "❌ I cannot kick this user.").await;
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
        return reply_err(ctx, msg, format!("❌ Kick failed: {err}")).await;
    }

    let embed = mod_embed(
        "Kick",
        &target,
        &msg.author,
        reason,
        Colour::new(0xFFA500),
        vec![],
    );
    send_log(ctx, guild_id, embed.clone()).await;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

// ── mute / timeout ───────────────────────────────────────────────────────────

pub async fn cmd_mute(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    p: &str,
    args: &str,
) -> anyhow::Result<()> {
    if !check_perm(
        ctx,
        msg,
        guild_id,
        Permissions::MODERATE_MEMBERS,
        "Moderate Members",
    )
    .await?
    {
        return Ok(());
    }

    let (user_tok, rest1) = split_first(args);
    let (dur_tok, rest2) = split_first(rest1);
    let Some(target_uid) = parse_user_id(user_tok) else {
        return reply_err(
            ctx,
            msg,
            format!("❌ Usage: `{p}mute <@user|id> <duration e.g. 10m, 1h, or minutes> [reason]`"),
        )
        .await;
    };
    if dur_tok.is_empty() {
        return reply_err(
            ctx,
            msg,
            format!("❌ Usage: `{p}mute <@user|id> <duration e.g. 10m, 1h, or minutes> [reason]`"),
        )
        .await;
    }

    let duration_mins: i64 = if let Ok(raw_mins) = dur_tok.parse::<i64>() {
        raw_mins
    } else {
        let ms = parse_duration_ms(dur_tok);
        if ms < 60_000 {
            return reply_err(
                ctx,
                msg,
                "❌ Invalid duration. Use minutes (e.g. `10`) or format like `10m`, `2h`, `1d` (max 28 days).",
            )
            .await;
        }
        ms / 60_000
    };

    if !(1..=40320).contains(&duration_mins) {
        return reply_err(
            ctx,
            msg,
            "❌ Duration must be between **1 minute** and **28 days (40320 minutes)**.",
        )
        .await;
    }

    let reason = if rest2.is_empty() {
        "No reason provided"
    } else {
        rest2
    };

    let Ok(target) = guild_id.member(&ctx.http, target_uid).await else {
        return reply_err(ctx, msg, "❌ User not found.").await;
    };
    if !bot_can_manage_member(ctx, guild_id, &target, Permissions::MODERATE_MEMBERS).await {
        return reply_err(ctx, msg, "❌ I cannot mute this user.").await;
    }

    let until_secs = Utc::now().timestamp() + duration_mins * 60;
    let Ok(until_ts) = Timestamp::from_unix_timestamp(until_secs) else {
        return reply_err(ctx, msg, "❌ Invalid timeout duration.").await;
    };

    let edit = EditMember::new()
        .disable_communication_until_datetime(until_ts)
        .audit_log_reason(reason);
    if let Err(err) = guild_id.edit_member(&ctx.http, target.user.id, edit).await {
        return reply_err(ctx, msg, format!("❌ Mute failed: {err}")).await;
    }

    let embed = mod_embed(
        "Mute",
        &target,
        &msg.author,
        reason,
        Colour::new(0xFEE75C),
        vec![(
            "⏱️ Duration",
            format!("{duration_mins} min (until <t:{until_secs}:R>)"),
            true,
        )],
    );
    send_log(ctx, guild_id, embed.clone()).await;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

// ── unmute ───────────────────────────────────────────────────────────────────

pub async fn cmd_unmute(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    p: &str,
    args: &str,
) -> anyhow::Result<()> {
    if !check_perm(
        ctx,
        msg,
        guild_id,
        Permissions::MODERATE_MEMBERS,
        "Moderate Members",
    )
    .await?
    {
        return Ok(());
    }

    let (user_tok, rest) = split_first(args);
    let Some(target_uid) = parse_user_id(user_tok) else {
        return reply_err(ctx, msg, format!("❌ Usage: `{p}unmute <@user|id> [reason]`")).await;
    };
    let reason = if rest.is_empty() {
        "No reason provided"
    } else {
        rest
    };

    let Ok(target) = guild_id.member(&ctx.http, target_uid).await else {
        return reply_err(ctx, msg, "❌ User not found.").await;
    };

    let edit = EditMember::new()
        .enable_communication()
        .audit_log_reason(reason);
    if let Err(err) = guild_id.edit_member(&ctx.http, target.user.id, edit).await {
        return reply_err(ctx, msg, format!("❌ Unmute failed: {err}")).await;
    }

    let embed = mod_embed(
        "Unmute",
        &target,
        &msg.author,
        reason,
        Colour::new(0x57F287),
        vec![],
    );
    send_log(ctx, guild_id, embed.clone()).await;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

// ── purge ────────────────────────────────────────────────────────────────────

pub async fn cmd_purge(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    p: &str,
    args: &str,
) -> anyhow::Result<()> {
    if !check_perm(ctx, msg, guild_id, Permissions::MANAGE_MESSAGES, "Manage Messages").await? {
        return Ok(());
    }

    let (amt_tok, rest) = split_first(args);
    let Ok(amount) = amt_tok.parse::<usize>() else {
        return reply_err(ctx, msg, format!("❌ Usage: `{p}purge <1-100> [@user]`")).await;
    };
    if !(1..=100).contains(&amount) {
        return reply_err(ctx, msg, "❌ Amount must be between **1** and **100**.").await;
    }

    let filter_uid = if rest.is_empty() {
        None
    } else {
        parse_user_id(split_first(rest).0)
    };

    // Delete the command message first
    let _ = msg.delete(&ctx.http).await;

    let messages = match msg
        .channel_id
        .messages(&ctx.http, GetMessages::new().limit(100))
        .await
    {
        Ok(m) => m,
        Err(err) => {
            let _ = msg
                .channel_id
                .send_message(
                    &ctx.http,
                    CreateMessage::new().embed(fixed_embed(0xED4245, format!("❌ Failed: {err}"))),
                )
                .await;
            return Ok(());
        }
    };

    let two_weeks_ago = Utc::now().timestamp() - 14 * 24 * 3600;
    let to_delete: Vec<_> = messages
        .into_iter()
        .filter(|m| m.id != msg.id && m.timestamp.unix_timestamp() > two_weeks_ago)
        .filter(|m| match filter_uid {
            Some(uid) => m.author.id == uid,
            None => true,
        })
        .take(amount)
        .map(|m| m.id)
        .collect();

    let deleted_count = to_delete.len();
    let delete_res = match deleted_count {
        0 => Ok(()),
        1 => msg.channel_id.delete_message(&ctx.http, to_delete[0]).await,
        _ => msg.channel_id.delete_messages(&ctx.http, &to_delete).await,
    };

    if let Err(err) = delete_res {
        let _ = msg
            .channel_id
            .send_message(
                &ctx.http,
                CreateMessage::new().embed(fixed_embed(0xED4245, format!("❌ Failed: {err}"))),
            )
            .await;
        return Ok(());
    }

    let filter_label = match filter_uid {
        Some(uid) => format!("<@{uid}>"),
        None => "None".to_string(),
    };

    send_log(
        ctx,
        guild_id,
        CreateEmbed::new()
            .color(0xED4245)
            .title("🗑️ Purge")
            .fields([
                ("🛡️ Moderator", format!("<@{}>", msg.author.id), false),
                ("📢 Channel", format!("<#{}>", msg.channel_id), false),
                ("🗑️ Deleted", format!("{deleted_count} message(s)"), false),
                ("👤 Filter", filter_label, false),
            ])
            .timestamp(Timestamp::now()),
    )
    .await;

    if let Ok(confirm) = msg
        .channel_id
        .send_message(
            &ctx.http,
            CreateMessage::new().embed(
                CreateEmbed::new()
                    .color(random_color())
                    .description(format!("✅ Deleted **{deleted_count}** message(s).")),
            ),
        )
        .await
    {
        let http = Arc::clone(&ctx.http);
        let cid = msg.channel_id;
        let mid = confirm.id;
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let _ = cid.delete_message(&http, mid).await;
        });
    }

    Ok(())
}

// ── warn ─────────────────────────────────────────────────────────────────────

pub async fn cmd_warn(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    p: &str,
    args: &str,
) -> anyhow::Result<()> {
    if !check_perm(
        ctx,
        msg,
        guild_id,
        Permissions::MODERATE_MEMBERS,
        "Moderate Members",
    )
    .await?
    {
        return Ok(());
    }

    let (first, rest) = split_first(args);
    let sub_lower = first.to_ascii_lowercase();

    // Support shorthand `!warn @user <reason>` as `add`
    let (sub, sub_args) = if matches!(sub_lower.as_str(), "add" | "list" | "remove" | "clear") {
        (sub_lower.as_str(), rest)
    } else if parse_user_id(first).is_some() {
        ("add", args)
    } else {
        return reply_err(
            ctx,
            msg,
            format!(
                "❌ Usage:\n\
                • `{p}warn add <@user> <reason>`\n\
                • `{p}warn list <@user>`\n\
                • `{p}warn remove <@user> <number>`\n\
                • `{p}warn clear <@user>`"
            ),
        )
        .await;
    };

    let (user_tok, tail) = split_first(sub_args);
    let Some(target_uid) = parse_user_id(user_tok) else {
        return reply_err(ctx, msg, "❌ Please mention a valid user or provide a User ID.").await;
    };
    let Ok(target) = guild_id.member(&ctx.http, target_uid).await else {
        return reply_err(ctx, msg, "❌ User not found in this server.").await;
    };

    let state = get_state(ctx).await;
    let guild_id_str = guild_id.to_string();
    let target_id_str = target.user.id.to_string();

    if sub == "add" {
        if tail.is_empty() {
            return reply_err(ctx, msg, format!("❌ Usage: `{p}warn add <@user> <reason>`")).await;
        }
        if target.user.bot {
            return reply_err(ctx, msg, "❌ You cannot warn a bot.").await;
        }
        if target.user.id == msg.author.id {
            return reply_err(ctx, msg, "❌ You cannot warn yourself.").await;
        }

        state
            .db
            .add_warning(
                &guild_id_str,
                &target_id_str,
                tail,
                &msg.author.id.to_string(),
                &msg.author.tag(),
            )
            .await?;

        let warnings = state.db.get_warnings(&guild_id_str, &target_id_str).await?;
        let embed = CreateEmbed::new()
            .color(0xFEE75C)
            .title("⚠️ Warning Added")
            .thumbnail(target.user.face())
            .fields([
                (
                    "👤 User",
                    format!("<@{}> ({})", target.user.id, target.user.tag()),
                    false,
                ),
                ("🛡️ Moderator", format!("<@{}>", msg.author.id), false),
                ("📊 Total Warnings", warnings.len().to_string(), false),
                ("📝 Reason", tail.to_string(), false),
            ])
            .timestamp(Timestamp::now());

        send_log(ctx, guild_id, embed.clone()).await;

        let (guild_name, _, _) = get_guild_meta(ctx, guild_id).await;
        let _ = target
            .user
            .direct_message(
                &ctx.http,
                CreateMessage::new().content(format!(
                    "⚠️ You received a warning in **{guild_name}**!\n📝 Reason: {tail}\n📊 Total warnings: {}",
                    warnings.len()
                )),
            )
            .await;

        reply_embed(ctx, msg, embed).await?;
        return Ok(());
    }

    if sub == "list" {
        let list = state.db.get_warnings(&guild_id_str, &target_id_str).await?;
        if list.is_empty() {
            reply_embed(
                ctx,
                msg,
                CreateEmbed::new()
                    .color(random_color())
                    .description(format!("✅ **{}** has no warnings.", target.display_name())),
            )
            .await?;
            return Ok(());
        }

        let desc = list
            .iter()
            .enumerate()
            .map(|(i, w)| {
                format!(
                    "**#{}** — {}\n🛡️ {} • <t:{}:R>",
                    i + 1,
                    w.reason,
                    w.mod_tag,
                    w.timestamp / 1000
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");

        reply_embed(
            ctx,
            msg,
            CreateEmbed::new()
                .color(0xFEE75C)
                .title(format!("📋 Warnings — {}", target.user.tag()))
                .thumbnail(target.user.face())
                .description(desc)
                .footer(CreateEmbedFooter::new(format!(
                    "Total: {} warning(s)",
                    list.len()
                ))),
        )
        .await?;
        return Ok(());
    }

    if sub == "remove" {
        let Ok(number) = split_first(tail).0.parse::<usize>() else {
            return reply_err(
                ctx,
                msg,
                format!("❌ Usage: `{p}warn remove <@user> <number>`"),
            )
            .await;
        };
        let list = state.db.get_warnings(&guild_id_str, &target_id_str).await?;
        if list.is_empty() {
            return reply_err(
                ctx,
                msg,
                format!("❌ **{}** has no warnings.", target.display_name()),
            )
            .await;
        }
        if number == 0 || number > list.len() {
            return reply_err(
                ctx,
                msg,
                format!(
                    "❌ Warning #{number} does not exist. This user has **{}** warning(s).",
                    list.len()
                ),
            )
            .await;
        }
        let index = number - 1;
        let removed = &list[index];
        state
            .db
            .remove_warning(&guild_id_str, &target_id_str, index)
            .await?;

        let remaining = list.len() - 1;
        send_log(
            ctx,
            guild_id,
            CreateEmbed::new()
                .color(0x57F287)
                .title("🗑️ Warning Removed")
                .thumbnail(target.user.face())
                .fields([
                    (
                        "👤 User",
                        format!("<@{}> ({})", target.user.id, target.user.tag()),
                        false,
                    ),
                    ("🛡️ Moderator", format!("<@{}>", msg.author.id), false),
                    ("📝 Removed", removed.reason.clone(), false),
                    ("📊 Remaining", format!("{remaining} warning(s)"), false),
                ])
                .timestamp(Timestamp::now()),
        )
        .await;

        reply_embed(
            ctx,
            msg,
            CreateEmbed::new().color(random_color()).description(format!(
                "✅ Removed warning **#{number}** from **{}**.\n📝 \"{}\"\nThey now have **{remaining}** warning(s).",
                target.display_name(),
                removed.reason
            )),
        )
        .await?;
        return Ok(());
    }

    if sub == "clear" {
        let had = state
            .db
            .clear_warnings(&guild_id_str, &target_id_str)
            .await?;

        send_log(
            ctx,
            guild_id,
            CreateEmbed::new()
                .color(0xED4245)
                .title("🧹 All Warnings Cleared")
                .thumbnail(target.user.face())
                .fields([
                    (
                        "👤 User",
                        format!("<@{}> ({})", target.user.id, target.user.tag()),
                        false,
                    ),
                    ("🛡️ Moderator", format!("<@{}>", msg.author.id), false),
                    ("🗑️ Removed", format!("{had} warning(s)"), false),
                ])
                .timestamp(Timestamp::now()),
        )
        .await;

        reply_embed(
            ctx,
            msg,
            CreateEmbed::new().color(random_color()).description(format!(
                "✅ Cleared **{had}** warning(s) from **{}**.",
                target.display_name()
            )),
        )
        .await?;
    }

    Ok(())
}

// ── log ──────────────────────────────────────────────────────────────────────

pub async fn cmd_log(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    p: &str,
    args: &str,
) -> anyhow::Result<()> {
    if !check_perm(ctx, msg, guild_id, Permissions::ADMINISTRATOR, "Administrator").await? {
        return Ok(());
    }

    let (sub_raw, rest) = split_first(args);
    let sub = sub_raw.to_ascii_lowercase();
    let state = get_state(ctx).await;
    let guild_id_str = guild_id.to_string();

    if sub == "set" {
        let Some(ch_id) = parse_channel_id(split_first(rest).0) else {
            return reply_err(ctx, msg, format!("❌ Usage: `{p}log set <#channel>`")).await;
        };
        if !bot_has_channel_perm(ctx, guild_id, ch_id, Permissions::SEND_MESSAGES).await {
            return reply_err(
                ctx,
                msg,
                format!("❌ I don't have permission to send messages in <#{ch_id}>."),
            )
            .await;
        }

        let ch_str = ch_id.to_string();
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.log_channel_id = Some(ch_str);
            })
            .await?;

        let (guild_name, guild_icon, _) = get_guild_meta(ctx, guild_id).await;
        let mut footer = CreateEmbedFooter::new(guild_name);
        if let Some(icon) = guild_icon {
            footer = footer.icon_url(icon);
        }

        let _ = ch_id
            .send_message(
                &ctx.http,
                CreateMessage::new().embed(
                    CreateEmbed::new()
                        .color(0x57F287)
                        .title("📋 Moderation Log Enabled")
                        .description("This channel has been set as the moderation log channel.")
                        .fields([
                            ("📌 Configured by", format!("<@{}>", msg.author.id), true),
                            ("📅 Date", format!("<t:{}:F>", Utc::now().timestamp()), true),
                        ])
                        .footer(footer)
                        .timestamp(Timestamp::now()),
                ),
            )
            .await;

        reply_embed(
            ctx,
            msg,
            CreateEmbed::new()
                .color(random_color())
                .title("✅ Log Channel Set")
                .description(format!("Moderation actions will now be logged in <#{ch_id}>.")),
        )
        .await?;
        return Ok(());
    }

    if sub == "remove" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        if cfg.log_channel_id.is_none() {
            return reply_err(ctx, msg, "❌ No log channel is currently configured.").await;
        }
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.log_channel_id = None;
            })
            .await?;
        reply_embed(
            ctx,
            msg,
            CreateEmbed::new()
                .color(random_color())
                .description("🗑️ Moderation logging has been **disabled**."),
        )
        .await?;
        return Ok(());
    }

    if sub == "status" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let is_active = cfg.log_channel_id.is_some();
        let ch_val = cfg
            .log_channel_id
            .as_ref()
            .map(|id| format!("<#{id}>"))
            .unwrap_or_else(|| "`Not configured`".to_string());
        reply_embed(
            ctx,
            msg,
            CreateEmbed::new()
                .color(if is_active {
                    random_color()
                } else {
                    Colour::new(0x99AAB5)
                })
                .title("📋 Log Channel Status")
                .description(format!(
                    "**Status:** {}",
                    if is_active { "🟢 Active" } else { "🔴 Disabled" }
                ))
                .field("📌 Log Channel", ch_val, false),
        )
        .await?;
        return Ok(());
    }

    reply_err(
        ctx,
        msg,
        format!("❌ Usage: `{p}log set <#channel>` | `{p}log remove` | `{p}log status`"),
    )
    .await
}

// ── autorole ─────────────────────────────────────────────────────────────────

pub async fn cmd_autorole(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    p: &str,
    args: &str,
) -> anyhow::Result<()> {
    if !check_perm(ctx, msg, guild_id, Permissions::MANAGE_ROLES, "Manage Roles").await? {
        return Ok(());
    }

    let (sub_raw, rest) = split_first(args);
    let sub = sub_raw.to_ascii_lowercase();
    let state = get_state(ctx).await;
    let guild_id_str = guild_id.to_string();

    if sub == "set" {
        let Some(role_id) = parse_role_id(split_first(rest).0) else {
            return reply_err(ctx, msg, format!("❌ Usage: `{p}autorole set <@role|role_id>`"))
                .await;
        };
        if role_id == guild_id.everyone_role() {
            return reply_err(ctx, msg, "❌ You cannot set `@everyone` as auto-role.").await;
        }
        let roles = match ctx.cache.guild(guild_id).map(|g| g.roles.clone()) {
            Some(r) => r,
            None => guild_id.roles(&ctx.http).await.unwrap_or_default(),
        };
        let Some(role) = roles.get(&role_id) else {
            return reply_err(ctx, msg, "❌ Role not found.").await;
        };
        if role.managed {
            return reply_err(
                ctx,
                msg,
                "❌ That role is managed by an integration and cannot be assigned as auto-role.",
            )
            .await;
        }
        let bot_pos = bot_highest_role_position(ctx, guild_id).await;
        if bot_pos <= role.position {
            return reply_err(
                ctx,
                msg,
                format!(
                    "❌ I cannot assign **{}** because it is at or above my highest role.",
                    role.name
                ),
            )
            .await;
        }

        let rid_str = role_id.to_string();
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.auto_role_id = Some(rid_str);
            })
            .await?;

        let embed = CreateEmbed::new()
            .color(0x57F287)
            .title("🏷️ Auto-Role Configured")
            .description(format!(
                "New members will now automatically receive <@&{role_id}>."
            ))
            .fields([
                ("🎯 Role", format!("<@&{role_id}> (`{role_id}`)"), true),
                ("🛡️ Set by", format!("<@{}>", msg.author.id), true),
            ])
            .timestamp(Timestamp::now());
        send_log(ctx, guild_id, embed.clone()).await;
        reply_embed(ctx, msg, embed).await?;
        return Ok(());
    }

    if sub == "remove" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let Some(old_role_id) = cfg.auto_role_id else {
            return reply_err(ctx, msg, "❌ No auto-role is currently configured.").await;
        };
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.auto_role_id = None;
            })
            .await?;

        let embed = CreateEmbed::new()
            .color(0xED4245)
            .title("🗑️ Auto-Role Removed")
            .description(format!(
                "Auto-role has been disabled. New members will no longer receive <@&{old_role_id}> automatically."
            ))
            .field("🛡️ Removed by", format!("<@{}>", msg.author.id), true)
            .timestamp(Timestamp::now());
        send_log(ctx, guild_id, embed.clone()).await;
        reply_embed(ctx, msg, embed).await?;
        return Ok(());
    }

    if sub == "status" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let Some(role_id_str) = cfg.auto_role_id else {
            reply_embed(
                ctx,
                msg,
                CreateEmbed::new()
                    .color(random_color())
                    .title("📋 Auto-Role Status")
                    .description(format!(
                        "⚠️ No auto-role is currently configured.\n\nUse `{p}autorole set <@role>` to set one."
                    )),
            )
            .await?;
            return Ok(());
        };

        let rid = role_id_str
            .parse::<u64>()
            .ok()
            .filter(|&v| v > 0)
            .map(RoleId::new);
        let role_opt = rid.and_then(|r| {
            ctx.cache
                .guild(guild_id)
                .and_then(|g| g.roles.get(&r).cloned())
        });
        let bot_pos = bot_highest_role_position(ctx, guild_id).await;
        let can_assign = role_opt
            .as_ref()
            .map(|r| bot_pos > r.position && !r.managed)
            .unwrap_or(false);

        let role_field = match &role_opt {
            Some(r) => format!("<@&{}> (`{}`)", r.id, r.id),
            None => format!("`{role_id_str}` *(deleted)*"),
        };

        reply_embed(
            ctx,
            msg,
            CreateEmbed::new()
                .color(random_color())
                .title("📋 Auto-Role Status")
                .fields([
                    ("🎯 Role", role_field, false),
                    (
                        "✅ Can Assign",
                        if can_assign {
                            "`Yes` — working correctly".to_string()
                        } else {
                            "`No` — check role hierarchy or if the role still exists".to_string()
                        },
                        false,
                    ),
                ])
                .timestamp(Timestamp::now()),
        )
        .await?;
        return Ok(());
    }

    reply_err(
        ctx,
        msg,
        format!("❌ Usage: `{p}autorole set <@role>` | `{p}autorole remove` | `{p}autorole status`"),
    )
    .await
}
