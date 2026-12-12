use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use rand::seq::SliceRandom;
use rand::Rng;
use regex::Regex;
use serenity::all::{
    ButtonStyle, ChannelId, CommandInteraction, CommandOptionType, Context, CreateActionRow,
    CreateAllowedMentions, CreateAutocompleteResponse, CreateButton, CreateCommand,
    CreateCommandOption, CreateEmbed, CreateEmbedFooter, CreateInteractionResponse, CreateMessage,
    EditMessage, GuildId, Http, MessageId, Permissions, Timestamp, UserId,
};

use crate::commands::{get_int, get_role, get_str, get_subcommand};
use crate::db::Giveaway;
use crate::state::{get_state, BotState};
use crate::utils::embed_utils::{fixed_embed, random_color, reply_cmd_embed, truncate_chars};

// ── Helpers ──────────────────────────────────────────────────────────────────

pub fn generate_giveaway_id(existing: &HashMap<String, Giveaway>) -> String {
    const CHARS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let mut rng = rand::thread_rng();
    loop {
        let code: String = (0..4)
            .map(|_| CHARS[rng.gen_range(0..CHARS.len())] as char)
            .collect();
        let id = format!("ID-{code}");
        if !existing.contains_key(&id) {
            return id;
        }
    }
}

/// Parse a duration string like `"1d12h30m"` into milliseconds.
pub fn parse_duration_ms(input: &str) -> i64 {
    let re = Regex::new(r"(?i)(\d+)\s*(d|h|m|s)").expect("valid regex");
    let mut total = 0_i64;
    for caps in re.captures_iter(input) {
        let val: i64 = caps[1].parse().unwrap_or(0);
        let unit = caps[2].to_ascii_lowercase();
        match unit.as_str() {
            "d" => total = total.saturating_add(val.saturating_mul(86_400_000)),
            "h" => total = total.saturating_add(val.saturating_mul(3_600_000)),
            "m" => total = total.saturating_add(val.saturating_mul(60_000)),
            "s" => total = total.saturating_add(val.saturating_mul(1_000)),
            _ => {}
        }
    }
    total
}

/// Format milliseconds into a readable string like `"1d 12h 30m"`.
pub fn format_duration(mut ms: i64) -> String {
    let d = ms / 86_400_000;
    ms %= 86_400_000;
    let h = ms / 3_600_000;
    ms %= 3_600_000;
    let m = ms / 60_000;
    ms %= 60_000;
    let s = ms / 1_000;

    let mut parts = Vec::new();
    if d > 0 {
        parts.push(format!("{d}d"));
    }
    if h > 0 {
        parts.push(format!("{h}h"));
    }
    if m > 0 {
        parts.push(format!("{m}m"));
    }
    if s > 0 && d == 0 && h == 0 {
        parts.push(format!("{s}s"));
    }
    if parts.is_empty() {
        "0s".to_string()
    } else {
        parts.join(" ")
    }
}

pub fn replace_nl(input: &str) -> String {
    let re = Regex::new(r"(?i)\{nl\}").expect("valid regex");
    re.replace_all(input, "\n").into_owned()
}

/// Build the giveaway embed.
pub fn build_giveaway_embed(gw: &Giveaway, ended: bool) -> CreateEmbed {
    let mut desc = String::new();
    if let Some(ref msg) = gw.message {
        if !msg.is_empty() {
            desc.push_str(msg);
            desc.push_str("\n\n");
        }
    }

    if ended {
        if !gw.winners.is_empty() {
            let mentions = gw
                .winners
                .iter()
                .map(|id| format!("<@{id}>"))
                .collect::<Vec<_>>()
                .join(", ");
            desc.push_str(&format!("🏆 **Winner(s):** {mentions}"));
        } else {
            desc.push_str("❌ No valid entries — no winner could be picked.");
        }
    } else {
        let end_secs = gw.end_time / 1000;
        desc.push_str(&format!(
            "🎯 React with the button below to enter!\n⏰ Ends: <t:{end_secs}:R> (<t:{end_secs}:F>)"
        ));
    }

    let ts = if ended {
        Timestamp::now()
    } else {
        Timestamp::from_unix_timestamp(gw.end_time / 1000).unwrap_or_else(|_| Timestamp::now())
    };

    CreateEmbed::new()
        .color(if ended { 0x99AAB5 } else { 0x5865F2 })
        .title(if ended {
            format!("🎉 Giveaway Ended — {}", gw.prize)
        } else {
            format!("🎉 {}", gw.prize)
        })
        .description(desc)
        .fields([
            ("🏆 Winners", gw.winner_count.to_string(), true),
            ("🎟️ Entries", gw.entries.len().to_string(), true),
            ("🎗️ Hosted by", format!("<@{}>", gw.host_id), true),
        ])
        .footer(CreateEmbedFooter::new(gw.giveaway_id.as_str()))
        .timestamp(ts)
}

/// Build the Enter button action row.
pub fn build_giveaway_button(gw: &Giveaway, disabled: bool) -> CreateActionRow {
    CreateActionRow::Buttons(vec![CreateButton::new(format!("gw_enter_{}", gw.giveaway_id))
        .label(format!("🎉 Enter ({})", gw.entries.len()))
        .style(ButtonStyle::Primary)
        .disabled(disabled)])
}

/// Pick unique random winners from entries.
pub fn pick_winners(entries: &[String], count: usize) -> Vec<String> {
    let mut shuffled = entries.to_vec();
    let mut rng = rand::thread_rng();
    shuffled.shuffle(&mut rng);
    shuffled.truncate(count.min(shuffled.len()));
    shuffled
}

fn parse_user_ids(ids: &[String]) -> Vec<UserId> {
    ids.iter()
        .filter_map(|s| s.parse::<u64>().ok().filter(|&v| v > 0).map(UserId::new))
        .collect()
}

/// End a giveaway: pick winners, persist to DB, edit the original message, and announce winners.
pub async fn end_giveaway(
    http: Arc<Http>,
    state: Arc<BotState>,
    guild_id: GuildId,
    giveaway_id: String,
) {
    let guild_id_str = guild_id.to_string();

    let updated_gw = {
        let _guard = state.giveaway_lock.lock().await;
        let Ok(mut cfg) = state.db.get_guild_config(&guild_id_str).await else {
            return;
        };
        let Some(gw) = cfg.giveaways.get_mut(&giveaway_id) else {
            return;
        };
        if gw.ended {
            return;
        }

        let winners = pick_winners(&gw.entries, gw.winner_count);
        gw.winners = winners;
        gw.ended = true;
        let cloned = gw.clone();

        if let Err(err) = state.db.set_guild_config(&guild_id_str, cfg).await {
            eprintln!("❌ Failed to persist ended giveaway {giveaway_id}: {err}");
            return;
        }
        cloned
    };

    // Edit original message and announce winners
    if let Ok(ch_u64) = updated_gw.channel_id.parse::<u64>() {
        if ch_u64 > 0 {
            let channel_id = ChannelId::new(ch_u64);
            if let Some(ref msg_str) = updated_gw.message_id {
                if let Ok(msg_u64) = msg_str.parse::<u64>() {
                    if msg_u64 > 0 {
                        let embed = build_giveaway_embed(&updated_gw, true);
                        let row = build_giveaway_button(&updated_gw, true);
                        let _ = channel_id
                            .edit_message(
                                &http,
                                MessageId::new(msg_u64),
                                EditMessage::new().embed(embed).components(vec![row]),
                            )
                            .await;
                    }
                }
            }

            if !updated_gw.winners.is_empty() {
                let mentions = updated_gw
                    .winners
                    .iter()
                    .map(|id| format!("<@{id}>"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let allowed = CreateAllowedMentions::new().users(parse_user_ids(&updated_gw.winners));
                let _ = channel_id
                    .send_message(
                        &http,
                        CreateMessage::new()
                            .content(format!(
                                "🎉 Congratulations {mentions}! You won **{}**!",
                                updated_gw.prize
                            ))
                            .allowed_mentions(allowed),
                    )
                    .await;
            } else {
                let _ = channel_id
                    .send_message(
                        &http,
                        CreateMessage::new().content(format!(
                            "😢 Giveaway for **{}** ended but there were no entries.",
                            updated_gw.prize
                        )),
                    )
                    .await;
            }
        }
    }

    // Remove timer entry
    {
        let mut timers = state.giveaway_timers.lock().await;
        timers.remove(&giveaway_id);
    }

    println!(
        "🎉 Giveaway {giveaway_id} ended — {} winner(s)",
        updated_gw.winners.len()
    );
}

/// Schedule a background Tokio task to end a giveaway when `end_time` elapses.
pub async fn schedule_giveaway(
    http: Arc<Http>,
    state: Arc<BotState>,
    guild_id: GuildId,
    gw: &Giveaway,
) {
    if gw.ended {
        return;
    }

    let giveaway_id = gw.giveaway_id.clone();
    let remaining_ms = gw.end_time - Utc::now().timestamp_millis();

    let state_for_task = Arc::clone(&state);
    let gw_id_for_task = giveaway_id.clone();

    let handle = tokio::spawn(async move {
        if remaining_ms > 0 {
            tokio::time::sleep(Duration::from_millis(remaining_ms as u64)).await;
        }
        end_giveaway(http, state_for_task, guild_id, gw_id_for_task).await;
    });

    let mut timers = state.giveaway_timers.lock().await;
    if let Some(old_handle) = timers.insert(giveaway_id, handle) {
        old_handle.abort();
    }
}

/// Cancel an active giveaway timer if one exists.
pub async fn cancel_giveaway_timer(state: &BotState, giveaway_id: &str) {
    let mut timers = state.giveaway_timers.lock().await;
    if let Some(handle) = timers.remove(giveaway_id) {
        handle.abort();
    }
}

// ── Command definition ───────────────────────────────────────────────────────

pub fn register() -> CreateCommand {
    CreateCommand::new("giveaway")
        .description("🎉 Manage giveaways")
        .default_member_permissions(Permissions::MANAGE_GUILD)
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "start",
                "🎁 Start a new giveaway",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "prize",
                    "What are you giving away?",
                )
                .required(true)
                .max_length(256),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "duration",
                    "Duration (e.g. 1h, 30m, 1d12h, 2d)",
                )
                .required(true),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "winners",
                    "Number of winners (default: 1)",
                )
                .min_int_value(1)
                .max_int_value(20),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "message",
                    "Custom message for the giveaway (supports {nl} for new line)",
                )
                .max_length(1024),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "ping",
                    "Notify everyone or here",
                )
                .add_string_choice("@everyone", "everyone")
                .add_string_choice("@here", "here"),
            )
            .add_sub_option(CreateCommandOption::new(
                CommandOptionType::Role,
                "role",
                "Role to ping",
            )),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "end",
                "⏹️ End a giveaway early",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "giveaway_id",
                    "Giveaway ID (e.g. ID-ABCD)",
                )
                .required(true)
                .set_autocomplete(true),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "reroll",
                "🔄 Reroll winner(s) for an ended giveaway",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "giveaway_id",
                    "Giveaway ID (e.g. ID-ABCD)",
                )
                .required(true)
                .set_autocomplete(true),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "delete",
                "🗑️ Cancel and delete a giveaway",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "giveaway_id",
                    "Giveaway ID (e.g. ID-ABCD)",
                )
                .required(true)
                .set_autocomplete(true),
            ),
        )
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "list",
            "📋 List all giveaways in this server",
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

    // ── start ────────────────────────────────────────────────────────────────
    if sub == "start" {
        let prize = get_str(sub_opts, "prize").unwrap_or_default().to_string();
        let duration_str = get_str(sub_opts, "duration").unwrap_or_default();
        let winner_count = get_int(sub_opts, "winners").unwrap_or(1).clamp(1, 20) as usize;
        let message = get_str(sub_opts, "message").map(replace_nl);
        let ping = get_str(sub_opts, "ping");
        let role = get_role(sub_opts, "role");

        let mut mentions = Vec::new();
        if ping == Some("everyone") {
            mentions.push("@everyone".to_string());
        } else if ping == Some("here") {
            mentions.push("@here".to_string());
        }
        if let Some(r) = role {
            mentions.push(format!("<@&{}>", r.id));
        }

        let duration_ms = parse_duration_ms(duration_str);
        if duration_ms < 10_000 {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0xED4245,
                    "❌ Duration too short. Minimum is **10s**.\nFormat: `1h`, `30m`, `1d12h`, `2d`",
                ),
                true,
            )
            .await?;
            return Ok(());
        }
        if duration_ms > 30 * 86_400_000 {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, "❌ Duration too long. Maximum is **30 days**."),
                true,
            )
            .await?;
            return Ok(());
        }

        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let giveaway_id = generate_giveaway_id(&cfg.giveaways);
        let end_time = Utc::now().timestamp_millis() + duration_ms;

        let mut gw = Giveaway {
            giveaway_id: giveaway_id.clone(),
            channel_id: interaction.channel_id.to_string(),
            message_id: None,
            prize: prize.clone(),
            end_time,
            winner_count,
            entries: Vec::new(),
            ended: false,
            host_id: interaction.user.id.to_string(),
            host_tag: interaction.user.tag(),
            message,
            winners: Vec::new(),
        };

        let embed = build_giveaway_embed(&gw, false);
        let row = build_giveaway_button(&gw, false);

        let mut msg_builder = CreateMessage::new().embed(embed).components(vec![row]);
        if !mentions.is_empty() {
            msg_builder = msg_builder.content(mentions.join(" "));
        }
        let sent = interaction
            .channel_id
            .send_message(&ctx.http, msg_builder)
            .await?;
        gw.message_id = Some(sent.id.to_string());

        {
            let _guard = state.giveaway_lock.lock().await;
            let gw_clone = gw.clone();
            state
                .db
                .update_guild_config(&guild_id_str, |c| {
                    c.giveaways.insert(giveaway_id.clone(), gw_clone);
                })
                .await?;
        }

        schedule_giveaway(Arc::clone(&ctx.http), Arc::clone(&state), guild_id, &gw).await;

        let reply_embed = CreateEmbed::new()
            .color(0x57F287)
            .title("✅ Giveaway Started")
            .description(format!(
                "Giveaway has been created in <#{}>!\n\n**ID:** `{giveaway_id}`\n**Prize:** {prize}\n**Duration:** {}\n**Winners:** {winner_count}\n**Ends:** <t:{}:R>",
                interaction.channel_id,
                format_duration(duration_ms),
                end_time / 1000
            ))
            .timestamp(Timestamp::now());
        reply_cmd_embed(ctx, interaction, reply_embed, true).await?;
        return Ok(());
    }

    // ── end ──────────────────────────────────────────────────────────────────
    if sub == "end" {
        let id = get_str(sub_opts, "giveaway_id")
            .unwrap_or_default()
            .to_uppercase();
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let Some(gw) = cfg.giveaways.get(&id) else {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, format!("❌ Giveaway `{id}` not found.")),
                true,
            )
            .await?;
            return Ok(());
        };
        if gw.ended {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, format!("❌ Giveaway `{id}` has already ended.")),
                true,
            )
            .await?;
            return Ok(());
        }

        cancel_giveaway_timer(&state, &id).await;
        end_giveaway(Arc::clone(&ctx.http), Arc::clone(&state), guild_id, id.clone()).await;

        reply_cmd_embed(
            ctx,
            interaction,
            CreateEmbed::new()
                .color(0x57F287)
                .description(format!("✅ Giveaway `{id}` has been ended early."))
                .timestamp(Timestamp::now()),
            true,
        )
        .await?;
        return Ok(());
    }

    // ── reroll ───────────────────────────────────────────────────────────────
    if sub == "reroll" {
        let id = get_str(sub_opts, "giveaway_id")
            .unwrap_or_default()
            .to_uppercase();

        let rerolled_gw = {
            let _guard = state.giveaway_lock.lock().await;
            let mut cfg = state.db.get_guild_config(&guild_id_str).await?;
            let Some(gw) = cfg.giveaways.get_mut(&id) else {
                reply_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(0xED4245, format!("❌ Giveaway `{id}` not found.")),
                    true,
                )
                .await?;
                return Ok(());
            };
            if !gw.ended {
                reply_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(
                        0xED4245,
                        format!("❌ Giveaway `{id}` hasn't ended yet. Use `/giveaway end` first."),
                    ),
                    true,
                )
                .await?;
                return Ok(());
            }
            if gw.entries.is_empty() {
                reply_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(0xED4245, "❌ No entries to reroll from."),
                    true,
                )
                .await?;
                return Ok(());
            }

            let new_winners = pick_winners(&gw.entries, gw.winner_count);
            gw.winners = new_winners;
            let cloned = gw.clone();
            state.db.set_guild_config(&guild_id_str, cfg).await?;
            cloned
        };

        let mentions = rerolled_gw
            .winners
            .iter()
            .map(|w| format!("<@{w}>"))
            .collect::<Vec<_>>()
            .join(", ");

        if let Ok(ch_u64) = rerolled_gw.channel_id.parse::<u64>() {
            if ch_u64 > 0 {
                let channel_id = ChannelId::new(ch_u64);
                if let Some(ref msg_str) = rerolled_gw.message_id {
                    if let Ok(msg_u64) = msg_str.parse::<u64>() {
                        if msg_u64 > 0 {
                            let embed = build_giveaway_embed(&rerolled_gw, true);
                            let row = build_giveaway_button(&rerolled_gw, true);
                            let _ = channel_id
                                .edit_message(
                                    &ctx.http,
                                    MessageId::new(msg_u64),
                                    EditMessage::new().embed(embed).components(vec![row]),
                                )
                                .await;
                        }
                    }
                }

                let allowed =
                    CreateAllowedMentions::new().users(parse_user_ids(&rerolled_gw.winners));
                let _ = channel_id
                    .send_message(
                        &ctx.http,
                        CreateMessage::new()
                            .content(format!(
                                "🔄 Giveaway rerolled! New winner(s): {mentions} for **{}**!",
                                rerolled_gw.prize
                            ))
                            .allowed_mentions(allowed),
                    )
                    .await;
            }
        }

        reply_cmd_embed(
            ctx,
            interaction,
            CreateEmbed::new()
                .color(0x57F287)
                .description(format!(
                    "✅ Rerolled giveaway `{id}`.\n🏆 New winner(s): {mentions}"
                ))
                .timestamp(Timestamp::now()),
            true,
        )
        .await?;
        return Ok(());
    }

    // ── delete ───────────────────────────────────────────────────────────────
    if sub == "delete" {
        let id = get_str(sub_opts, "giveaway_id")
            .unwrap_or_default()
            .to_uppercase();

        let removed_gw = {
            let _guard = state.giveaway_lock.lock().await;
            let mut cfg = state.db.get_guild_config(&guild_id_str).await?;
            let Some(gw) = cfg.giveaways.remove(&id) else {
                reply_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(0xED4245, format!("❌ Giveaway `{id}` not found.")),
                    true,
                )
                .await?;
                return Ok(());
            };
            state.db.set_guild_config(&guild_id_str, cfg).await?;
            gw
        };

        cancel_giveaway_timer(&state, &id).await;

        if let (Ok(ch_u64), Some(msg_str)) =
            (removed_gw.channel_id.parse::<u64>(), removed_gw.message_id)
        {
            if let Ok(msg_u64) = msg_str.parse::<u64>() {
                if ch_u64 > 0 && msg_u64 > 0 {
                    let _ = ChannelId::new(ch_u64)
                        .delete_message(&ctx.http, MessageId::new(msg_u64))
                        .await;
                }
            }
        }

        reply_cmd_embed(
            ctx,
            interaction,
            CreateEmbed::new()
                .color(0xED4245)
                .title("🗑️ Giveaway Deleted")
                .description(format!("Giveaway `{id}` has been cancelled and deleted."))
                .timestamp(Timestamp::now()),
            true,
        )
        .await?;
        return Ok(());
    }

    // ── list ─────────────────────────────────────────────────────────────────
    if sub == "list" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        if cfg.giveaways.is_empty() {
            reply_cmd_embed(
                ctx,
                interaction,
                CreateEmbed::new()
                    .color(random_color())
                    .title("📋 Giveaways")
                    .description("No giveaways yet.\n\nUse `/giveaway start` to create one!")
                    .timestamp(Timestamp::now()),
                true,
            )
            .await?;
            return Ok(());
        }

        let mut active: Vec<_> = cfg.giveaways.iter().filter(|(_, g)| !g.ended).collect();
        let mut ended: Vec<_> = cfg.giveaways.iter().filter(|(_, g)| g.ended).collect();
        active.sort_by_key(|(_, g)| g.end_time);
        ended.sort_by_key(|(_, g)| g.end_time);

        let mut desc = String::new();
        if !active.is_empty() {
            desc.push_str("**🟢 Active**\n");
            let lines: Vec<_> = active
                .iter()
                .map(|(id, g)| {
                    format!(
                        "`{id}` — **{}** • {} entries • Ends <t:{}:R>",
                        g.prize,
                        g.entries.len(),
                        g.end_time / 1000
                    )
                })
                .collect();
            desc.push_str(&lines.join("\n"));
            desc.push_str("\n\n");
        }
        if !ended.is_empty() {
            desc.push_str("**⚫ Ended**\n");
            let start_idx = ended.len().saturating_sub(5);
            let lines: Vec<_> = ended[start_idx..]
                .iter()
                .map(|(id, g)| {
                    let winners_str = if g.winners.is_empty() {
                        "None".to_string()
                    } else {
                        g.winners
                            .iter()
                            .map(|w| format!("<@{w}>"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    format!("`{id}` — **{}** • 🏆 {winners_str}", g.prize)
                })
                .collect();
            desc.push_str(&lines.join("\n"));
        }

        reply_cmd_embed(
            ctx,
            interaction,
            CreateEmbed::new()
                .color(random_color())
                .title("📋 Giveaways")
                .description(desc)
                .footer(CreateEmbedFooter::new(format!(
                    "{} active • {} ended",
                    active.len(),
                    ended.len()
                )))
                .timestamp(Timestamp::now()),
            true,
        )
        .await?;
    }

    Ok(())
}

pub async fn autocomplete(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = interaction.guild_id else {
        return Ok(());
    };

    let options = interaction.data.options();
    let sub = get_subcommand(&options).map(|(name, _)| name).unwrap_or("");
    let focused = interaction
        .data
        .autocomplete()
        .map(|a| a.value.to_uppercase())
        .unwrap_or_default();

    let state = get_state(ctx).await;
    let cfg = state.db.get_guild_config(&guild_id.to_string()).await?;

    let mut resp = CreateAutocompleteResponse::new();
    let mut count = 0usize;
    for (id, gw) in &cfg.giveaways {
        let matches_sub = match sub {
            "end" => !gw.ended,
            "reroll" => gw.ended,
            _ => true,
        };
        if !matches_sub {
            continue;
        }
        let suffix = if gw.ended { " (ended)" } else { "" };
        let name = truncate_chars(&format!("{id} — {}{suffix}", gw.prize), 100);
        if name.to_uppercase().contains(&focused) || id.to_uppercase().contains(&focused) {
            resp = resp.add_string_choice(name, id.clone());
            count += 1;
            if count >= 25 {
                break;
            }
        }
    }

    interaction
        .create_response(&ctx.http, CreateInteractionResponse::Autocomplete(resp))
        .await?;
    Ok(())
}
