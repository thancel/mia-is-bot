//! Handles incoming guild messages for prefix commands (`!` or custom per-guild prefix),
//! `@Bot` mention invocations (including `@Bot prefix <new_prefix>`), and passive chat Rupiah rewards.

use std::time::{Duration, Instant};

use chrono::Utc;
use serenity::all::{Context, CreateEmbed, CreateMessage, GuildId, Message, Timestamp, UserId};

use crate::commands::prefix;
use crate::state::{get_state, BotState};
use crate::utils::economy::{jail_remaining_ms, roll_chat_income, CHAT_COOLDOWN_SECS};
use crate::utils::embed_utils::random_color;

pub async fn handle(ctx: &Context, msg: Message) {
    if msg.author.bot {
        return;
    }
    let Some(guild_id) = msg.guild_id else {
        return;
    };

    let content = msg.content.trim();
    if content.is_empty() {
        return;
    }

    let bot_id = ctx.cache.current_user().id;
    let mention_a = format!("<@{bot_id}>");
    let mention_b = format!("<@!{bot_id}>");

    let state = get_state(ctx).await;
    let cfg = match state.db.get_guild_config(&guild_id.to_string()).await {
        Ok(c) => c,
        Err(_) => return,
    };
    let current_prefix = cfg.effective_prefix().to_string();

    // 1. Mentioned bot alone -> show current prefix & quick help
    if content == mention_a || content == mention_b {
        let embed = CreateEmbed::new()
            .color(random_color())
            .title("👋 Hello! I'm Mia Bot")
            .description(format!(
                "My prefix in this server is `{current_prefix}`.\n\n\
                • View commands: `{current_prefix}help` or `/help`\n\
                • Change prefix: `<@{bot_id}> prefix <new_prefix>` (e.g. `<@{bot_id}> prefix ?`)\n\
                • Reset prefix: `<@{bot_id}> prefix reset`"
            ))
            .timestamp(Timestamp::now());
        let _ = msg
            .channel_id
            .send_message(
                &ctx.http,
                CreateMessage::new().embed(embed).reference_message(&msg),
            )
            .await;
        return;
    }

    // 2. Starts with `@Bot ...` -> allow `@Bot prefix ?`, `@Bot help`, etc.
    let remainder = if let Some(rest) = content
        .strip_prefix(mention_a.as_str())
        .or_else(|| content.strip_prefix(mention_b.as_str()))
    {
        let trimmed = rest.trim_start();
        if trimmed.is_empty() {
            return;
        }
        trimmed
    } else if let Some(rest) = content.strip_prefix(current_prefix.as_str()) {
        // 3. Starts with guild prefix (ignore repeated prefix like "!!!" or leading space "! hi")
        if rest.is_empty()
            || rest.starts_with(char::is_whitespace)
            || rest.starts_with(current_prefix.as_str())
        {
            return;
        }
        rest
    } else {
        // Non-command regular guild message -> grant passive chat Rupiah income (60s cooldown)
        maybe_award_chat_income(&state, guild_id, msg.author.id).await;
        return;
    };

    // Split into command name and raw trailing arguments
    let mut split = remainder.splitn(2, char::is_whitespace);
    let cmd_name = split.next().unwrap_or("").to_ascii_lowercase();
    let args_str = split.next().unwrap_or("").trim();

    if cmd_name.is_empty() {
        return;
    }

    if let Err(err) = prefix::dispatch(ctx, &msg, guild_id, &current_prefix, &cmd_name, args_str).await {
        eprintln!("❌ Error in prefix command `{current_prefix}{cmd_name}`: {err:?}");
    }
}

/// Award passive chat income (`Rp 500 – Rp 1.500`) once every `CHAT_COOLDOWN_SECS` per user per guild.
async fn maybe_award_chat_income(state: &BotState, guild_id: GuildId, user_id: UserId) {
    let now = Instant::now();
    let cooldown = Duration::from_secs(CHAT_COOLDOWN_SECS);
    let key = (guild_id, user_id);

    let eligible = {
        let mut map = state.chat_income_cooldowns.lock().await;
        match map.get(&key) {
            Some(&last) if now.duration_since(last) < cooldown => false,
            _ => {
                map.insert(key, now);
                true
            }
        }
    };

    if !eligible {
        return;
    }

    let reward = roll_chat_income();
    let uid = user_id.to_string();
    let now_ms = Utc::now().timestamp_millis();
    let _ = state
        .db
        .update_guild_config(&guild_id.to_string(), |c| {
            let acc = c.economy_accounts.entry(uid.clone()).or_default();
            if jail_remaining_ms(acc, now_ms).is_none() {
                acc.cash = acc.cash.saturating_add(reward);
            }
        })
        .await;
}
