pub mod economy;
pub mod features;
pub mod general;
pub mod moderation;

use serenity::all::{
    ChannelId, Context, CreateEmbed, CreateMessage, GuildId, Message, Permissions, RoleId, UserId,
};

use crate::utils::embed_utils::fixed_embed;

/// Dispatch a parsed prefix command.
pub async fn dispatch(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    prefix: &str,
    cmd: &str,
    args: &str,
) -> anyhow::Result<()> {
    match cmd {
        // Prefix & Info
        "prefix" => general::cmd_prefix(ctx, msg, guild_id, prefix, args).await,
        "help" | "h" | "commands" => general::cmd_help(ctx, msg, prefix).await,
        "ping" => general::cmd_ping(ctx, msg).await,
        "serverinfo" | "si" | "server" => general::cmd_serverinfo(ctx, msg, guild_id).await,
        "userinfo" | "ui" | "whois" | "user" => {
            general::cmd_userinfo(ctx, msg, guild_id, args).await
        }
        "say" => general::cmd_say(ctx, msg, guild_id, prefix, args).await,
        // Anime & Manga
        "anime" => general::cmd_anime(ctx, msg, prefix, args).await,
        "manga" => general::cmd_manga(ctx, msg, prefix, args).await,
        // Economy (Rupiah)
        "balance" | "bal" | "uang" | "dompet" | "saldo" => {
            economy::cmd_balance(ctx, msg, guild_id, args).await
        }
        "daily" => economy::cmd_daily(ctx, msg, guild_id).await,
        "weekly" => economy::cmd_weekly(ctx, msg, guild_id).await,
        "work" | "kerja" => economy::cmd_work(ctx, msg, guild_id).await,
        "beg" | "ngemis" => economy::cmd_beg(ctx, msg, guild_id).await,
        "deposit" | "dep" | "setor" => economy::cmd_deposit(ctx, msg, guild_id, prefix, args).await,
        "withdraw" | "wd" | "tarik" => {
            economy::cmd_withdraw(ctx, msg, guild_id, prefix, args).await
        }
        "pay" | "tf" | "transfer" => economy::cmd_pay(ctx, msg, guild_id, prefix, args).await,
        "rob" | "rampok" | "maling" => economy::cmd_rob(ctx, msg, guild_id, prefix, args).await,
        "leaderboard" | "lb" | "rich" | "sultan" => {
            economy::cmd_leaderboard(ctx, msg, guild_id).await
        }
        "pajak" | "banknegara" | "kas" => economy::cmd_pajak(ctx, msg, guild_id).await,
        "coinflip" | "cf" => economy::cmd_coinflip(ctx, msg, guild_id, prefix, args).await,
        "slots" | "slot" => economy::cmd_slots(ctx, msg, guild_id, prefix, args).await,
        "blackjack" | "bj" => economy::cmd_blackjack(ctx, msg, guild_id, prefix, args).await,
        "eco" => economy::cmd_eco(ctx, msg, guild_id, prefix, args).await,
        // Moderation
        "ban" => moderation::cmd_ban(ctx, msg, guild_id, prefix, args).await,
        "unban" => moderation::cmd_unban(ctx, msg, guild_id, prefix, args).await,
        "kick" => moderation::cmd_kick(ctx, msg, guild_id, prefix, args).await,
        "mute" | "timeout" => moderation::cmd_mute(ctx, msg, guild_id, prefix, args).await,
        "unmute" | "untimeout" => moderation::cmd_unmute(ctx, msg, guild_id, prefix, args).await,
        "purge" | "clear" => moderation::cmd_purge(ctx, msg, guild_id, prefix, args).await,
        "warn" => moderation::cmd_warn(ctx, msg, guild_id, prefix, args).await,
        "warnings" => {
            let synthetic = if args.is_empty() {
                "list".to_string()
            } else {
                format!("list {args}")
            };
            moderation::cmd_warn(ctx, msg, guild_id, prefix, synthetic.as_str()).await
        }
        "log" => moderation::cmd_log(ctx, msg, guild_id, prefix, args).await,
        "autorole" => moderation::cmd_autorole(ctx, msg, guild_id, prefix, args).await,
        // Welcome, Goodbye, Giveaway, Reaction Role, Tickets, Temp Voice
        "welcome" => features::cmd_welcome(ctx, msg, guild_id, prefix, args).await,
        "goodbye" => features::cmd_goodbye(ctx, msg, guild_id, prefix, args).await,
        "giveaway" | "gw" => features::cmd_giveaway(ctx, msg, guild_id, prefix, args).await,
        "reactionrole" | "rr" => {
            features::cmd_reactionrole(ctx, msg, guild_id, prefix, args).await
        }
        "ticket" => features::cmd_ticket(ctx, msg, guild_id, prefix, args).await,
        "voice" | "tv" => features::cmd_voice(ctx, msg, guild_id, prefix, args).await,
        _ => Ok(()),
    }
}

// ── Shared Prefix Command Helpers ────────────────────────────────────────────

pub async fn reply_embed(
    ctx: &Context,
    msg: &Message,
    embed: CreateEmbed,
) -> serenity::Result<Message> {
    msg.channel_id
        .send_message(
            &ctx.http,
            CreateMessage::new().embed(embed).reference_message(msg),
        )
        .await
}

pub async fn reply_err(
    ctx: &Context,
    msg: &Message,
    text: impl Into<String>,
) -> anyhow::Result<()> {
    reply_embed(ctx, msg, fixed_embed(0xED4245, text)).await?;
    Ok(())
}

/// Parse `<@123>`, `<@!123>`, or raw `123` into a `UserId`.
pub fn parse_user_id(token: &str) -> Option<UserId> {
    let trimmed = token
        .trim()
        .trim_start_matches("<@!")
        .trim_start_matches("<@")
        .trim_end_matches('>');
    trimmed.parse::<u64>().ok().filter(|&v| v > 0).map(UserId::new)
}

/// Parse `<#123>` or raw `123` into a `ChannelId`.
pub fn parse_channel_id(token: &str) -> Option<ChannelId> {
    let trimmed = token.trim().trim_start_matches("<#").trim_end_matches('>');
    trimmed
        .parse::<u64>()
        .ok()
        .filter(|&v| v > 0)
        .map(ChannelId::new)
}

/// Parse `<@&123>` or raw `123` into a `RoleId`.
pub fn parse_role_id(token: &str) -> Option<RoleId> {
    let trimmed = token.trim().trim_start_matches("<@&").trim_end_matches('>');
    trimmed.parse::<u64>().ok().filter(|&v| v > 0).map(RoleId::new)
}

/// Split off the first whitespace-delimited token and the trimmed remainder.
pub fn split_first(input: &str) -> (&str, &str) {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return ("", "");
    }
    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let first = parts.next().unwrap_or("");
    let rest = parts.next().unwrap_or("").trim();
    (first, rest)
}

/// Compute guild-level permissions for a user (checks cache first, falls back to HTTP).
pub async fn member_guild_permissions(
    ctx: &Context,
    guild_id: GuildId,
    user_id: UserId,
) -> Permissions {
    if let Some(guild) = ctx.cache.guild(guild_id) {
        if guild.owner_id == user_id {
            return Permissions::all();
        }
        if let Some(member) = guild.members.get(&user_id) {
            let mut perms = guild
                .roles
                .get(&guild_id.everyone_role())
                .map(|r| r.permissions)
                .unwrap_or(Permissions::empty());
            for rid in &member.roles {
                if let Some(role) = guild.roles.get(rid) {
                    perms |= role.permissions;
                }
            }
            if perms.administrator() {
                return Permissions::all();
            }
            return perms;
        }
    }

    // HTTP fallback if member or guild is not cached
    if let Ok(pg) = guild_id.to_partial_guild(&ctx.http).await {
        if pg.owner_id == user_id {
            return Permissions::all();
        }
        if let Ok(member) = guild_id.member(&ctx.http, user_id).await {
            let mut perms = pg
                .roles
                .get(&guild_id.everyone_role())
                .map(|r| r.permissions)
                .unwrap_or(Permissions::empty());
            for rid in &member.roles {
                if let Some(role) = pg.roles.get(rid) {
                    perms |= role.permissions;
                }
            }
            if perms.administrator() {
                return Permissions::all();
            }
            return perms;
        }
    }

    Permissions::empty()
}

/// Check if the message author holds `required` (or Administrator); replies with an error if not.
pub async fn check_perm(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    required: Permissions,
    perm_label: &str,
) -> anyhow::Result<bool> {
    let perms = member_guild_permissions(ctx, guild_id, msg.author.id).await;
    if perms.administrator() || perms.contains(required) {
        Ok(true)
    } else {
        reply_err(
            ctx,
            msg,
            format!("❌ You need the **{perm_label}** permission to use this command."),
        )
        .await?;
        Ok(false)
    }
}
