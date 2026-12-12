use std::fs;
use std::sync::Arc;

use chrono::Utc;
use serenity::all::{
    ButtonStyle, ChannelId, ChannelType, Colour, Context, CreateActionRow, CreateAllowedMentions,
    CreateAttachment, CreateButton, CreateChannel, CreateEmbed, CreateEmbedFooter, CreateMessage,
    EditMessage, GuildId, Message, MessageId, PermissionOverwrite, PermissionOverwriteType,
    Permissions, ReactionType, RoleId, Timestamp, UserId,
};

use crate::commands::moderation::giveaway::{
    build_giveaway_button, build_giveaway_embed, cancel_giveaway_timer, end_giveaway,
    format_duration, generate_giveaway_id, parse_duration_ms, pick_winners,
    replace_nl as gw_replace_nl, schedule_giveaway,
};
use crate::commands::moderation::reactionrole::{
    build_panel_embed as rr_build_panel_embed, generate_panel_id, refresh_panel as rr_refresh_panel,
    replace_nl as rr_replace_nl, style_str_to_u8,
};
use crate::commands::prefix::{
    check_perm, member_guild_permissions, parse_channel_id, parse_role_id, parse_user_id,
    reply_embed, reply_err, split_first,
};
use crate::commands::voice::tempvoice::{
    build_control_panel, build_panel_embed as tv_build_panel_embed, panel_permissions,
    refresh_panel as tv_refresh_panel, TEMP_VOICE_PANEL_NAME, TEMP_VOICE_TRIGGER_NAME,
};
use crate::commands::{bot_highest_role_position, get_guild_meta};
use crate::db::{Giveaway, ReactionRoleItem, ReactionRolePanel};
use crate::state::get_state;
use crate::utils::embed_utils::{
    color_from_hex_or, fixed_embed, parse_hex, parse_hex_u32, random_color, send_log,
};
use crate::utils::welcome_image::{
    ensure_bg_dirs, generate_goodbye_image, generate_welcome_image, get_goodbye_bg_path,
    get_welcome_bg_path, CardOptions,
};

// ── welcome / goodbye ────────────────────────────────────────────────────────

pub async fn cmd_welcome(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    p: &str,
    args: &str,
) -> anyhow::Result<()> {
    handle_greeting(ctx, msg, guild_id, p, args, false).await
}

pub async fn cmd_goodbye(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    p: &str,
    args: &str,
) -> anyhow::Result<()> {
    handle_greeting(ctx, msg, guild_id, p, args, true).await
}

async fn handle_greeting(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    p: &str,
    args: &str,
    is_goodbye: bool,
) -> anyhow::Result<()> {
    if !check_perm(ctx, msg, guild_id, Permissions::ADMINISTRATOR, "Administrator").await? {
        return Ok(());
    }

    let name = if is_goodbye { "goodbye" } else { "welcome" };
    let title_name = if is_goodbye { "Goodbye" } else { "Welcome" };
    let default_col = if is_goodbye { 0xED4245 } else { 0x57F287 };

    let (sub_raw, rest) = split_first(args);
    let sub = sub_raw.to_ascii_lowercase();
    let state = get_state(ctx).await;
    let guild_id_str = guild_id.to_string();
    let (guild_name, guild_icon, member_count) = get_guild_meta(ctx, guild_id).await;

    if sub == "setup" {
        let Some(ch_id) = parse_channel_id(split_first(rest).0) else {
            return reply_err(ctx, msg, format!("❌ Usage: `{p}{name} setup <#channel>`")).await;
        };
        let ch_str = ch_id.to_string();
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                if is_goodbye {
                    c.goodbye_channel_id = Some(ch_str);
                } else {
                    c.welcome_channel_id = Some(ch_str);
                }
            })
            .await?;

        send_log(
            ctx,
            guild_id,
            CreateEmbed::new()
                .color(default_col)
                .title(format!("⚙️ {title_name} Setup"))
                .fields([
                    ("👋 Channel", format!("<#{ch_id}>"), true),
                    ("🛡️ Admin", format!("<@{}>", msg.author.id), true),
                ])
                .timestamp(Timestamp::now()),
        )
        .await;

        reply_embed(
            ctx,
            msg,
            fixed_embed(
                default_col,
                format!("✅ {title_name} channel set to <#{ch_id}>."),
            ),
        )
        .await?;
        return Ok(());
    }

    if sub == "remove" {
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                if is_goodbye {
                    c.goodbye_channel_id = None;
                } else {
                    c.welcome_channel_id = None;
                }
            })
            .await?;
        reply_embed(
            ctx,
            msg,
            fixed_embed(0xED4245, format!("🗑️ {title_name} channel has been cleared.")),
        )
        .await?;
        return Ok(());
    }

    if sub == "background" {
        let Some(attachment) = msg.attachments.first() else {
            return reply_err(
                ctx,
                msg,
                format!("❌ Please attach a PNG/JPG/WEBP image (max 8 MB) with `{p}{name} background`."),
            )
            .await;
        };
        let ct = attachment
            .content_type
            .as_deref()
            .and_then(|s| s.split(';').next())
            .unwrap_or("");
        if !matches!(ct, "image/png" | "image/jpeg" | "image/webp") {
            return reply_err(ctx, msg, "❌ File must be an image (PNG/JPG/WEBP).").await;
        }
        if attachment.size > 8 * 1024 * 1024 {
            return reply_err(ctx, msg, "❌ File size must not exceed 8 MB.").await;
        }

        match state.http_client.get(attachment.url.as_str()).send().await {
            Ok(resp) if resp.status().is_success() => {
                let bytes = resp.bytes().await?;
                let _ = ensure_bg_dirs();
                let path = if is_goodbye {
                    get_goodbye_bg_path(&guild_id_str)
                } else {
                    get_welcome_bg_path(&guild_id_str)
                };
                fs::write(path, &bytes)?;
                reply_embed(
                    ctx,
                    msg,
                    fixed_embed(
                        0x57F287,
                        format!(
                            "✅ **{title_name}** background updated!\nUse `{p}{name} preview` to see the result."
                        ),
                    ),
                )
                .await?;
            }
            _ => {
                reply_err(ctx, msg, "❌ Failed to download attached image.").await?;
            }
        }
        return Ok(());
    }

    if sub == "text" {
        let (target_raw, text_msg) = split_first(rest);
        let target = target_raw.to_ascii_lowercase();
        if !matches!(target.as_str(), "text" | "imgtext") || text_msg.is_empty() {
            return reply_err(
                ctx,
                msg,
                format!("❌ Usage: `{p}{name} text <text|imgtext> <message>`\nVariables: `{{user}}`, `{{server}}`, `{{count}}`"),
            )
            .await;
        }
        let val = text_msg.to_string();
        state
            .db
            .update_guild_config(&guild_id_str, |c| match (is_goodbye, target.as_str()) {
                (false, "text") => c.welcome_embed_text = Some(val.clone()),
                (false, _) => c.welcome_img_text = Some(val.clone()),
                (true, "text") => c.goodbye_embed_text = Some(val.clone()),
                (true, _) => c.goodbye_img_text = Some(val.clone()),
            })
            .await?;

        reply_embed(
            ctx,
            msg,
            fixed_embed(
                0x57F287,
                format!(
                    "✅ **{title_name} {} text** updated:\n> {text_msg}",
                    if target == "text" { "embed" } else { "image" }
                ),
            ),
        )
        .await?;
        return Ok(());
    }

    if sub == "color" {
        let (kind_raw, hex_raw) = split_first(rest);
        let kind = kind_raw.to_ascii_lowercase();
        if !matches!(kind.as_str(), "text" | "embed") || hex_raw.is_empty() {
            return reply_err(
                ctx,
                msg,
                format!("❌ Usage: `{p}{name} color <text|embed> <#hex>`"),
            )
            .await;
        }
        let Some(normalized) = parse_hex(split_first(hex_raw).0) else {
            return reply_err(
                ctx,
                msg,
                "❌ Invalid hex color. Use format like `#ffffff` or `#fff`.",
            )
            .await;
        };
        let col = color_from_hex_or(Some(normalized.as_str()), Colour::new(default_col));

        state
            .db
            .update_guild_config(&guild_id_str, |c| match (is_goodbye, kind.as_str()) {
                (false, "text") => c.welcome_text_color = Some(normalized.clone()),
                (false, _) => c.welcome_embed_color = Some(normalized.clone()),
                (true, "text") => c.goodbye_text_color = Some(normalized.clone()),
                (true, _) => c.goodbye_embed_color = Some(normalized.clone()),
            })
            .await?;

        reply_embed(
            ctx,
            msg,
            fixed_embed(
                col,
                format!("✅ **{title_name} {kind} color** set to **{normalized}**."),
            ),
        )
        .await?;
        return Ok(());
    }

    if sub == "preview" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let display_name = guild_id
            .member(&ctx.http, msg.author.id)
            .await
            .map(|m| m.display_name().to_string())
            .unwrap_or_else(|_| {
                msg.author
                    .global_name
                    .clone()
                    .unwrap_or_else(|| msg.author.name.clone())
            });

        let (img_text, text_color, embed_color_opt, embed_text) = if is_goodbye {
            (
                cfg.goodbye_img_text.clone(),
                cfg.goodbye_text_color
                    .clone()
                    .unwrap_or_else(|| "#ffffff".to_string()),
                cfg.goodbye_embed_color.clone(),
                cfg.goodbye_embed_text.clone(),
            )
        } else {
            (
                cfg.welcome_img_text.clone(),
                cfg.welcome_text_color
                    .clone()
                    .unwrap_or_else(|| "#ffffff".to_string()),
                cfg.welcome_embed_color.clone(),
                cfg.welcome_embed_text.clone(),
            )
        };

        let opts = CardOptions {
            is_goodbye,
            avatar_url: msg.author.face(),
            username: display_name.clone(),
            guild_id: guild_id_str,
            custom_text: img_text,
            text_color,
            guild_name: guild_name.clone(),
            member_count,
        };

        let img_res = if is_goodbye {
            generate_goodbye_image(&state.http_client, Arc::clone(&state.fonts), opts).await
        } else {
            generate_welcome_image(&state.http_client, Arc::clone(&state.fonts), opts).await
        };

        match img_res {
            Ok(buffer) => {
                let filename = format!("{name}_preview.png");
                let attachment = CreateAttachment::bytes(buffer, filename.as_str());
                let embed_col =
                    color_from_hex_or(embed_color_opt.as_deref(), Colour::new(default_col));

                let mut footer = CreateEmbedFooter::new(guild_name.clone());
                if let Some(icon) = guild_icon {
                    footer = footer.icon_url(icon);
                }

                let mut embed = CreateEmbed::new()
                    .color(embed_col)
                    .title(format!("👁️ {title_name} Preview"))
                    .image(format!("attachment://{filename}"))
                    .footer(footer);
                if let Some(tmpl) = embed_text {
                    embed = embed.description(
                        tmpl.replace("{user}", &display_name)
                            .replace("{server}", &guild_name)
                            .replace("{count}", &format!("#{member_count}")),
                    );
                }

                msg.channel_id
                    .send_message(
                        &ctx.http,
                        CreateMessage::new()
                            .embed(embed)
                            .add_file(attachment)
                            .reference_message(msg),
                    )
                    .await?;
            }
            Err(err) => {
                reply_err(ctx, msg, format!("❌ Preview failed: {err}")).await?;
            }
        }
        return Ok(());
    }

    if sub == "reset" {
        let path = if is_goodbye {
            get_goodbye_bg_path(&guild_id_str)
        } else {
            get_welcome_bg_path(&guild_id_str)
        };
        if path.exists() {
            let _ = fs::remove_file(path);
        }
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                if is_goodbye {
                    c.goodbye_embed_text = None;
                    c.goodbye_img_text = None;
                    c.goodbye_text_color = None;
                    c.goodbye_embed_color = None;
                } else {
                    c.welcome_embed_text = None;
                    c.welcome_img_text = None;
                    c.welcome_text_color = None;
                    c.welcome_embed_color = None;
                }
            })
            .await?;
        reply_embed(
            ctx,
            msg,
            fixed_embed(
                0x57F287,
                format!("✅ **{title_name}** settings have been reset to default."),
            ),
        )
        .await?;
        return Ok(());
    }

    reply_err(
        ctx,
        msg,
        format!(
            "❌ Usage:\n\
            • `{p}{name} setup <#channel>`\n\
            • `{p}{name} remove`\n\
            • `{p}{name} background` *(attach an image)*\n\
            • `{p}{name} text <text|imgtext> <message>`\n\
            • `{p}{name} color <text|embed> <#hex>`\n\
            • `{p}{name} preview` | `{p}{name} reset`"
        ),
    )
    .await
}

// ── giveaway ─────────────────────────────────────────────────────────────────

pub async fn cmd_giveaway(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    p: &str,
    args: &str,
) -> anyhow::Result<()> {
    if !check_perm(ctx, msg, guild_id, Permissions::MANAGE_GUILD, "Manage Server").await? {
        return Ok(());
    }

    let (sub_raw, rest) = split_first(args);
    let sub = sub_raw.to_ascii_lowercase();
    let state = get_state(ctx).await;
    let guild_id_str = guild_id.to_string();

    if sub == "start" {
        let (dur_tok, rest1) = split_first(rest);
        if dur_tok.is_empty() || rest1.is_empty() {
            return reply_err(
                ctx,
                msg,
                format!("❌ Usage: `{p}giveaway start <duration e.g. 1h, 30m> [winners] <prize>`"),
            )
            .await;
        }
        let duration_ms = parse_duration_ms(dur_tok);
        if duration_ms < 10_000 {
            return reply_err(
                ctx,
                msg,
                "❌ Duration too short. Minimum is **10s**. Format: `1h`, `30m`, `1d12h`, `2d`",
            )
            .await;
        }
        if duration_ms > 30 * 86_400_000 {
            return reply_err(ctx, msg, "❌ Duration too long. Maximum is **30 days**.").await;
        }

        // Optional winner count if first token after duration is 1..=20 and there is still a prize after it
        let (maybe_w, after_w) = split_first(rest1);
        let (winner_count, prize_raw) = if !after_w.is_empty() {
            if let Ok(w) = maybe_w.parse::<usize>() {
                if (1..=20).contains(&w) {
                    (w, after_w)
                } else {
                    (1, rest1)
                }
            } else {
                (1, rest1)
            }
        } else {
            (1, rest1)
        };

        let prize = gw_replace_nl(prize_raw);
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let giveaway_id = generate_giveaway_id(&cfg.giveaways);
        let end_time = Utc::now().timestamp_millis() + duration_ms;

        let mut gw = Giveaway {
            giveaway_id: giveaway_id.clone(),
            channel_id: msg.channel_id.to_string(),
            message_id: None,
            prize: prize.clone(),
            end_time,
            winner_count,
            entries: Vec::new(),
            ended: false,
            host_id: msg.author.id.to_string(),
            host_tag: msg.author.tag(),
            message: None,
            winners: Vec::new(),
        };

        let sent = msg
            .channel_id
            .send_message(
                &ctx.http,
                CreateMessage::new()
                    .embed(build_giveaway_embed(&gw, false))
                    .components(vec![build_giveaway_button(&gw, false)]),
            )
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

        reply_embed(
            ctx,
            msg,
            CreateEmbed::new()
                .color(0x57F287)
                .title("✅ Giveaway Started")
                .description(format!(
                    "**ID:** `{giveaway_id}`\n**Prize:** {prize}\n**Duration:** {}\n**Winners:** {winner_count}\n**Ends:** <t:{}:R>",
                    format_duration(duration_ms),
                    end_time / 1000
                ))
                .timestamp(Timestamp::now()),
        )
        .await?;
        return Ok(());
    }

    if sub == "end" {
        let id = split_first(rest).0.to_uppercase();
        if id.is_empty() {
            return reply_err(ctx, msg, format!("❌ Usage: `{p}giveaway end <ID-XXXX>`")).await;
        }
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let Some(gw) = cfg.giveaways.get(&id) else {
            return reply_err(ctx, msg, format!("❌ Giveaway `{id}` not found.")).await;
        };
        if gw.ended {
            return reply_err(ctx, msg, format!("❌ Giveaway `{id}` has already ended.")).await;
        }
        cancel_giveaway_timer(&state, &id).await;
        end_giveaway(Arc::clone(&ctx.http), Arc::clone(&state), guild_id, id.clone()).await;
        reply_embed(
            ctx,
            msg,
            fixed_embed(0x57F287, format!("✅ Giveaway `{id}` has been ended early.")),
        )
        .await?;
        return Ok(());
    }

    if sub == "reroll" {
        let id = split_first(rest).0.to_uppercase();
        if id.is_empty() {
            return reply_err(ctx, msg, format!("❌ Usage: `{p}giveaway reroll <ID-XXXX>`")).await;
        }
        let rerolled_gw = {
            let _guard = state.giveaway_lock.lock().await;
            let mut cfg = state.db.get_guild_config(&guild_id_str).await?;
            let Some(gw) = cfg.giveaways.get_mut(&id) else {
                return reply_err(ctx, msg, format!("❌ Giveaway `{id}` not found.")).await;
            };
            if !gw.ended {
                return reply_err(
                    ctx,
                    msg,
                    format!("❌ Giveaway `{id}` hasn't ended yet. Use `{p}giveaway end {id}` first."),
                )
                .await;
            }
            if gw.entries.is_empty() {
                return reply_err(ctx, msg, "❌ No entries to reroll from.").await;
            }
            gw.winners = pick_winners(&gw.entries, gw.winner_count);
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
                            let _ = channel_id
                                .edit_message(
                                    &ctx.http,
                                    MessageId::new(msg_u64),
                                    EditMessage::new()
                                        .embed(build_giveaway_embed(&rerolled_gw, true))
                                        .components(vec![build_giveaway_button(&rerolled_gw, true)]),
                                )
                                .await;
                        }
                    }
                }
                let winner_uids: Vec<UserId> = rerolled_gw
                    .winners
                    .iter()
                    .filter_map(|s| s.parse::<u64>().ok().filter(|&v| v > 0).map(UserId::new))
                    .collect();
                let _ = channel_id
                    .send_message(
                        &ctx.http,
                        CreateMessage::new()
                            .content(format!(
                                "🔄 Giveaway rerolled! New winner(s): {mentions} for **{}**!",
                                rerolled_gw.prize
                            ))
                            .allowed_mentions(CreateAllowedMentions::new().users(winner_uids)),
                    )
                    .await;
            }
        }

        reply_embed(
            ctx,
            msg,
            fixed_embed(
                0x57F287,
                format!("✅ Rerolled giveaway `{id}`.\n🏆 New winner(s): {mentions}"),
            ),
        )
        .await?;
        return Ok(());
    }

    if sub == "delete" {
        let id = split_first(rest).0.to_uppercase();
        if id.is_empty() {
            return reply_err(ctx, msg, format!("❌ Usage: `{p}giveaway delete <ID-XXXX>`")).await;
        }
        let removed_gw = {
            let _guard = state.giveaway_lock.lock().await;
            let mut cfg = state.db.get_guild_config(&guild_id_str).await?;
            let Some(gw) = cfg.giveaways.remove(&id) else {
                return reply_err(ctx, msg, format!("❌ Giveaway `{id}` not found.")).await;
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
        reply_embed(
            ctx,
            msg,
            fixed_embed(
                0xED4245,
                format!("🗑️ Giveaway `{id}` has been cancelled and deleted."),
            ),
        )
        .await?;
        return Ok(());
    }

    if sub == "list" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        if cfg.giveaways.is_empty() {
            reply_embed(
                ctx,
                msg,
                CreateEmbed::new()
                    .color(random_color())
                    .title("📋 Giveaways")
                    .description(format!(
                        "No giveaways yet.\n\nUse `{p}giveaway start <duration> <prize>` to create one!"
                    )),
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
                    let w = if g.winners.is_empty() {
                        "None".to_string()
                    } else {
                        g.winners
                            .iter()
                            .map(|u| format!("<@{u}>"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    };
                    format!("`{id}` — **{}** • 🏆 {w}", g.prize)
                })
                .collect();
            desc.push_str(&lines.join("\n"));
        }

        reply_embed(
            ctx,
            msg,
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
        )
        .await?;
        return Ok(());
    }

    reply_err(
        ctx,
        msg,
        format!(
            "❌ Usage:\n\
            • `{p}giveaway start <duration> [winners] <prize>`\n\
            • `{p}giveaway end <ID-XXXX>`\n\
            • `{p}giveaway reroll <ID-XXXX>`\n\
            • `{p}giveaway delete <ID-XXXX>`\n\
            • `{p}giveaway list`"
        ),
    )
    .await
}

// ── reactionrole ─────────────────────────────────────────────────────────────

pub async fn cmd_reactionrole(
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
    let cfg = state.db.get_guild_config(&guild_id_str).await?;
    let mut panels = cfg.reaction_role_panels;

    if sub == "create" {
        let (ch_tok, title_raw) = split_first(rest);
        let Some(ch_id) = parse_channel_id(ch_tok) else {
            return reply_err(
                ctx,
                msg,
                format!("❌ Usage: `{p}rr create <#channel> <title>`"),
            )
            .await;
        };
        if title_raw.is_empty() {
            return reply_err(
                ctx,
                msg,
                format!("❌ Usage: `{p}rr create <#channel> <title>`"),
            )
            .await;
        }
        let panel_id = generate_panel_id(&panels);
        let mut panel = ReactionRolePanel {
            panel_id: panel_id.clone(),
            channel_id: ch_id.to_string(),
            message_id: None,
            title: title_raw.to_string(),
            description: "Click a button below to get or remove a role.".to_string(),
            color: 0x5865F2,
            roles: Vec::new(),
        };
        let sent = ch_id
            .send_message(
                &ctx.http,
                CreateMessage::new()
                    .embed(rr_build_panel_embed(&panel))
                    .components(vec![]),
            )
            .await?;
        panel.message_id = Some(sent.id.to_string());
        panels.insert(panel_id.clone(), panel);
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.reaction_role_panels = panels;
            })
            .await?;

        reply_embed(
            ctx,
            msg,
            fixed_embed(
                0x57F287,
                format!(
                    "✅ Panel `{panel_id}` created in <#{ch_id}>!\nAdd buttons with: `{p}rr add {panel_id} <@role> <label>`"
                ),
            ),
        )
        .await?;
        return Ok(());
    }

    if sub == "add" {
        let (pid_tok, r1) = split_first(rest);
        let (role_tok, label_and_opts) = split_first(r1);
        let key = pid_tok.to_uppercase();
        let Some(role_id) = parse_role_id(role_tok) else {
            return reply_err(
                ctx,
                msg,
                format!("❌ Usage: `{p}rr add <panel_id> <@role> <label> [blurple|grey|green|red]`"),
            )
            .await;
        };
        if label_and_opts.is_empty() {
            return reply_err(
                ctx,
                msg,
                format!("❌ Usage: `{p}rr add <panel_id> <@role> <label> [blurple|grey|green|red]`"),
            )
            .await;
        }
        if !panels.contains_key(&key) {
            return reply_err(ctx, msg, format!("❌ Panel `{pid_tok}` not found.")).await;
        }
        if role_id == guild_id.everyone_role() {
            return reply_err(ctx, msg, "❌ You cannot add `@everyone` as a reaction role.").await;
        }
        let roles_map = match ctx.cache.guild(guild_id).map(|g| g.roles.clone()) {
            Some(r) => r,
            None => guild_id.roles(&ctx.http).await.unwrap_or_default(),
        };
        let Some(role) = roles_map.get(&role_id) else {
            return reply_err(ctx, msg, "❌ Role not found.").await;
        };
        if role.managed {
            return reply_err(ctx, msg, "❌ That role is managed by an integration.").await;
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

        // Optional trailing style keyword
        let words: Vec<&str> = label_and_opts.split_whitespace().collect();
        let (label, style) = if words.len() >= 2
            && matches!(
                words.last().copied().unwrap_or("").to_ascii_lowercase().as_str(),
                "blurple" | "grey" | "green" | "red"
            ) {
            let st = style_str_to_u8(&words[words.len() - 1].to_ascii_lowercase());
            (words[..words.len() - 1].join(" "), st)
        } else {
            (label_and_opts.to_string(), 2)
        };

        let role_id_str = role_id.to_string();
        {
            let panel = panels.get_mut(&key).expect("checked");
            if panel.roles.len() >= 25 {
                return reply_err(ctx, msg, "❌ This panel already has 25 role buttons.").await;
            }
            if panel.roles.iter().any(|r| r.role_id == role_id_str) {
                return reply_err(ctx, msg, format!("❌ <@&{role_id}> is already on this panel."))
                    .await;
            }
            panel.roles.push(ReactionRoleItem {
                role_id: role_id_str,
                label: label.clone(),
                emoji: None,
                style,
            });
        }
        let snapshot = panels.get(&key).cloned().expect("checked");
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.reaction_role_panels = panels;
            })
            .await?;
        let refreshed = rr_refresh_panel(ctx, &snapshot).await;

        reply_embed(
            ctx,
            msg,
            fixed_embed(
                0x57F287,
                format!(
                    "➕ Added **{label}** → <@&{role_id}> to panel `{key}` (refreshed: `{}`).",
                    if refreshed { "Yes" } else { "Failed" }
                ),
            ),
        )
        .await?;
        return Ok(());
    }

    if sub == "remove" {
        let (pid_tok, r1) = split_first(rest);
        let key = pid_tok.to_uppercase();
        let Some(role_id) = parse_role_id(split_first(r1).0) else {
            return reply_err(ctx, msg, format!("❌ Usage: `{p}rr remove <panel_id> <@role>`"))
                .await;
        };
        let role_id_str = role_id.to_string();
        let Some(panel) = panels.get_mut(&key) else {
            return reply_err(ctx, msg, format!("❌ Panel `{pid_tok}` not found.")).await;
        };
        let Some(idx) = panel.roles.iter().position(|r| r.role_id == role_id_str) else {
            return reply_err(ctx, msg, format!("❌ <@&{role_id}> is not on this panel.")).await;
        };
        panel.roles.remove(idx);
        let snapshot = panel.clone();
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.reaction_role_panels = panels;
            })
            .await?;
        let _ = rr_refresh_panel(ctx, &snapshot).await;
        reply_embed(
            ctx,
            msg,
            fixed_embed(0x57F287, format!("➖ Removed <@&{role_id}> from panel `{key}`.")),
        )
        .await?;
        return Ok(());
    }

    if sub == "edit" {
        let (pid_tok, r1) = split_first(rest);
        let (field_raw, val) = split_first(r1);
        let key = pid_tok.to_uppercase();
        let field = field_raw.to_ascii_lowercase();
        if val.is_empty() || !matches!(field.as_str(), "title" | "desc" | "description" | "color") {
            return reply_err(
                ctx,
                msg,
                format!("❌ Usage: `{p}rr edit <panel_id> <title|description|color> <value>`"),
            )
            .await;
        }
        let Some(panel) = panels.get_mut(&key) else {
            return reply_err(ctx, msg, format!("❌ Panel `{pid_tok}` not found.")).await;
        };
        match field.as_str() {
            "title" => panel.title = val.to_string(),
            "desc" | "description" => panel.description = rr_replace_nl(val),
            "color" => {
                let Some(parsed) = parse_hex_u32(val) else {
                    return reply_err(ctx, msg, "❌ Invalid hex color (e.g. `#FF5733`).").await;
                };
                panel.color = parsed;
            }
            _ => {}
        }
        let snapshot = panel.clone();
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.reaction_role_panels = panels;
            })
            .await?;
        let _ = rr_refresh_panel(ctx, &snapshot).await;
        reply_embed(
            ctx,
            msg,
            fixed_embed(0x57F287, format!("✏️ Updated `{field}` on panel `{key}`.")),
        )
        .await?;
        return Ok(());
    }

    if sub == "delete" {
        let key = split_first(rest).0.to_uppercase();
        let Some(panel) = panels.remove(&key) else {
            return reply_err(ctx, msg, format!("❌ Panel `{key}` not found.")).await;
        };
        if let (Ok(ch_u64), Some(msg_str)) = (panel.channel_id.parse::<u64>(), panel.message_id) {
            if let Ok(msg_u64) = msg_str.parse::<u64>() {
                if ch_u64 > 0 && msg_u64 > 0 {
                    let _ = ChannelId::new(ch_u64)
                        .delete_message(&ctx.http, MessageId::new(msg_u64))
                        .await;
                }
            }
        }
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.reaction_role_panels = panels;
            })
            .await?;
        reply_embed(
            ctx,
            msg,
            fixed_embed(0xED4245, format!("🗑️ Panel `{key}` has been deleted.")),
        )
        .await?;
        return Ok(());
    }

    if sub == "list" {
        if panels.is_empty() {
            reply_embed(
                ctx,
                msg,
                CreateEmbed::new()
                    .color(random_color())
                    .title("📋 Reaction-Role Panels")
                    .description(format!(
                        "No panels configured yet. Use `{p}rr create <#channel> <title>`!"
                    )),
            )
            .await?;
            return Ok(());
        }
        let mut entries: Vec<_> = panels.iter().collect();
        entries.sort_by(|(a, _), (b, _)| a.cmp(b));
        let desc = entries
            .iter()
            .enumerate()
            .map(|(i, (id, panel))| {
                format!(
                    "**{}. {}** — `{id}` • <#{}> ({} roles)",
                    i + 1,
                    panel.title,
                    panel.channel_id,
                    panel.roles.len()
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        reply_embed(
            ctx,
            msg,
            CreateEmbed::new()
                .color(random_color())
                .title("📋 Reaction-Role Panels")
                .description(desc),
        )
        .await?;
        return Ok(());
    }

    reply_err(
        ctx,
        msg,
        format!(
            "❌ Usage:\n\
            • `{p}rr create <#channel> <title>`\n\
            • `{p}rr add <panel_id> <@role> <label> [blurple|grey|green|red]`\n\
            • `{p}rr remove <panel_id> <@role>`\n\
            • `{p}rr edit <panel_id> <title|description|color> <value>`\n\
            • `{p}rr delete <panel_id>` | `{p}rr list`"
        ),
    )
    .await
}

// ── ticket ───────────────────────────────────────────────────────────────────

pub async fn cmd_ticket(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    p: &str,
    args: &str,
) -> anyhow::Result<()> {
    let (sub_raw, rest) = split_first(args);
    let sub = sub_raw.to_ascii_lowercase();
    let state = get_state(ctx).await;
    let guild_id_str = guild_id.to_string();

    let perms = member_guild_permissions(ctx, guild_id, msg.author.id).await;
    let is_guild_admin = perms.administrator();

    let panel_embed = || {
        CreateEmbed::new()
            .color(0x5865F2)
            .title("🎫 Support Tickets")
            .description("Click the button below to open a private ticket for support.")
            .footer(CreateEmbedFooter::new(
                "Our support team will be with you shortly.",
            ))
    };
    let panel_row = || {
        CreateActionRow::Buttons(vec![CreateButton::new("ticket_create")
            .emoji(ReactionType::Unicode("📩".to_string()))
            .label("Create Ticket")
            .style(ButtonStyle::Primary)])
    };

    if sub == "setup" {
        if !is_guild_admin {
            return reply_err(ctx, msg, "❌ **Admin Only:** You lack permission.").await;
        }
        let mut log_ch: Option<ChannelId> = None;
        let mut admin_role: Option<RoleId> = None;
        for tok in rest.split_whitespace() {
            if tok.starts_with("<#") && log_ch.is_none() {
                log_ch = parse_channel_id(tok);
            } else if tok.starts_with("<@&") && admin_role.is_none() {
                admin_role = parse_role_id(tok);
            }
        }

        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        if let Some(ref old_panel_str) = cfg.ticket_panel_channel_id {
            if let Ok(old_id) = old_panel_str.parse::<u64>() {
                if old_id > 0 {
                    let _ = ctx
                        .http
                        .delete_channel(ChannelId::new(old_id), Some("Ticket system re-setup"))
                        .await;
                }
            }
        }

        let existing_cat = cfg
            .ticket_category_id
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&v| v > 0)
            .map(ChannelId::new)
            .filter(|cid| {
                ctx.cache
                    .guild(guild_id)
                    .map(|g| g.channels.contains_key(cid))
                    .unwrap_or(false)
            });

        let category_id = match existing_cat {
            Some(cid) => cid,
            None => {
                guild_id
                    .create_channel(
                        &ctx.http,
                        CreateChannel::new("🎫 Support Tickets").kind(ChannelType::Category),
                    )
                    .await?
                    .id
            }
        };

        let overwrites = vec![PermissionOverwrite {
            allow: Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY,
            deny: Permissions::SEND_MESSAGES,
            kind: PermissionOverwriteType::Role(guild_id.everyone_role()),
        }];

        let panel_ch = guild_id
            .create_channel(
                &ctx.http,
                CreateChannel::new("🎫・ticket")
                    .kind(ChannelType::Text)
                    .category(category_id)
                    .permissions(overwrites),
            )
            .await?;

        let panel_str = panel_ch.id.to_string();
        let cat_str = category_id.to_string();
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.ticket_panel_channel_id = Some(panel_str);
                c.ticket_category_id = Some(cat_str);
                c.ticket_log_channel_id = log_ch.map(|x| x.to_string());
                c.ticket_admin_role_id = admin_role.map(|x| x.to_string());
            })
            .await?;

        panel_ch
            .id
            .send_message(
                &ctx.http,
                CreateMessage::new()
                    .embed(panel_embed())
                    .components(vec![panel_row()]),
            )
            .await?;

        let _ = reply_embed(
            ctx,
            msg,
            CreateEmbed::new()
                .color(0x57F287)
                .title("✅ Ticket System Set Up!")
                .fields([
                    ("💬 Panel Channel", format!("<#{}>", panel_ch.id), true),
                    ("📁 Category", format!("<#{category_id}>"), true),
                    (
                        "📜 Log Channel",
                        log_ch
                            .map(|c| format!("<#{c}>"))
                            .unwrap_or_else(|| "None".to_string()),
                        true,
                    ),
                    (
                        "🛡️ Role",
                        admin_role
                            .map(|r| format!("<@&{r}>"))
                            .unwrap_or_else(|| "None".to_string()),
                        true,
                    ),
                ]),
        )
        .await;
        return Ok(());
    }

    if sub == "panel" {
        if !is_guild_admin {
            return reply_err(ctx, msg, "❌ **Admin Only:** You lack permission.").await;
        }
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let Some(ref panel_str) = cfg.ticket_panel_channel_id else {
            return reply_err(
                ctx,
                msg,
                format!("❌ Ticket system has not been set up. Use `{p}ticket setup` first."),
            )
            .await;
        };
        let Ok(pid) = panel_str.parse::<u64>() else {
            return Ok(());
        };
        if pid == 0 {
            return Ok(());
        }
        ChannelId::new(pid)
            .send_message(
                &ctx.http,
                CreateMessage::new()
                    .embed(panel_embed())
                    .components(vec![panel_row()]),
            )
            .await?;
        reply_embed(
            ctx,
            msg,
            fixed_embed(0x57F287, "✅ Panel resent successfully!"),
        )
        .await?;
        return Ok(());
    }

    if sub == "add" || sub == "remove" {
        let Some(target_uid) = parse_user_id(split_first(rest).0) else {
            return reply_err(ctx, msg, format!("❌ Usage: `{p}ticket {sub} <@user>`")).await;
        };
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let channel = match ctx
            .cache
            .guild(guild_id)
            .and_then(|g| g.channels.get(&msg.channel_id).cloned())
        {
            Some(c) => c,
            None => match msg
                .channel_id
                .to_channel(&ctx.http)
                .await
                .ok()
                .and_then(|c| c.guild())
            {
                Some(c) => c,
                None => return Ok(()),
            },
        };
        let expected_cat = cfg
            .ticket_category_id
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&v| v > 0)
            .map(ChannelId::new);
        if !channel.name.starts_with("ticket-") || channel.parent_id != expected_cat {
            return reply_err(
                ctx,
                msg,
                "❌ This command can only be used inside a ticket channel.",
            )
            .await;
        }

        let member = guild_id.member(&ctx.http, msg.author.id).await.ok();
        let has_admin_role = cfg
            .ticket_admin_role_id
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&v| v > 0)
            .map(RoleId::new)
            .map(|rid| member.as_ref().map(|m| m.roles.contains(&rid)).unwrap_or(false))
            .unwrap_or(false);
        let topic = channel.topic.as_deref().unwrap_or("");
        let is_owner = topic.contains(&format!("Ticket Owner: {}", msg.author.id));

        if !is_guild_admin && !has_admin_role && !is_owner {
            return reply_err(
                ctx,
                msg,
                "❌ You do not have permission to manage this ticket.",
            )
            .await;
        }

        if sub == "add" {
            let overwrite = PermissionOverwrite {
                allow: Permissions::VIEW_CHANNEL
                    | Permissions::SEND_MESSAGES
                    | Permissions::READ_MESSAGE_HISTORY
                    | Permissions::ATTACH_FILES
                    | Permissions::EMBED_LINKS,
                deny: Permissions::empty(),
                kind: PermissionOverwriteType::Member(target_uid),
            };
            channel.create_permission(&ctx.http, overwrite).await?;
            reply_embed(
                ctx,
                msg,
                fixed_embed(
                    0x57F287,
                    format!(
                        "✅ <@{target_uid}> has been added to the ticket by <@{}>.",
                        msg.author.id
                    ),
                ),
            )
            .await?;
        } else {
            if topic.contains(&format!("Ticket Owner: {target_uid}")) {
                return reply_err(ctx, msg, "❌ You cannot remove the ticket owner.").await;
            }
            channel
                .delete_permission(&ctx.http, PermissionOverwriteType::Member(target_uid))
                .await?;
            reply_embed(
                ctx,
                msg,
                fixed_embed(
                    0xFFA500,
                    format!(
                        "🗑️ <@{target_uid}> has been removed from the ticket by <@{}>.",
                        msg.author.id
                    ),
                ),
            )
            .await?;
        }
        return Ok(());
    }

    reply_err(
        ctx,
        msg,
        format!(
            "❌ Usage:\n\
            • `{p}ticket setup [#logs] [@role]`\n\
            • `{p}ticket panel`\n\
            • `{p}ticket add <@user>` | `{p}ticket remove <@user>`"
        ),
    )
    .await
}

// ── voice (temp voice) ───────────────────────────────────────────────────────

pub async fn cmd_voice(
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

    if sub == "setup" {
        let Some(cat_id) = parse_channel_id(split_first(rest).0) else {
            return reply_err(ctx, msg, format!("❌ Usage: `{p}voice setup <category_id>`")).await;
        };

        let channels = match ctx.cache.guild(guild_id).map(|g| g.channels.clone()) {
            Some(c) => c,
            None => guild_id.channels(&ctx.http).await.unwrap_or_default(),
        };

        let Some(cat_ch) = channels.get(&cat_id) else {
            return reply_err(ctx, msg, "❌ Category not found.").await;
        };
        if cat_ch.kind != ChannelType::Category {
            return reply_err(ctx, msg, "❌ The specified channel ID is not a category.").await;
        }
        let category_name = cat_ch.name.clone();

        let found_voice = channels
            .values()
            .find(|c| c.name == TEMP_VOICE_TRIGGER_NAME && c.kind == ChannelType::Voice);
        let found_panel = channels
            .values()
            .find(|c| c.name == TEMP_VOICE_PANEL_NAME && c.kind == ChannelType::Text);

        if let (Some(v), Some(pan)) = (found_voice, found_panel) {
            return reply_err(
                ctx,
                msg,
                format!(
                    "❌ Temp Voice is already set up.\n🔊 **Trigger:** <#{}>\n💬 **Panel:** <#{}>",
                    v.id, pan.id
                ),
            )
            .await;
        }

        for ch in channels.values() {
            if ch.name == TEMP_VOICE_TRIGGER_NAME || ch.name == TEMP_VOICE_PANEL_NAME {
                let _ = ctx
                    .http
                    .delete_channel(ch.id, Some("Cleanup before new temp voice setup"))
                    .await;
            }
        }

        let trigger_ch = guild_id
            .create_channel(
                &ctx.http,
                CreateChannel::new(TEMP_VOICE_TRIGGER_NAME)
                    .kind(ChannelType::Voice)
                    .category(cat_id),
            )
            .await?;

        let panel_ch = guild_id
            .create_channel(
                &ctx.http,
                CreateChannel::new(TEMP_VOICE_PANEL_NAME)
                    .kind(ChannelType::Text)
                    .category(cat_id)
                    .permissions(panel_permissions(guild_id)),
            )
            .await?;

        let panel_str = panel_ch.id.to_string();
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.voice_panel_channel_id = Some(panel_str);
            })
            .await?;

        panel_ch
            .id
            .send_message(
                &ctx.http,
                CreateMessage::new()
                    .embed(tv_build_panel_embed())
                    .components(build_control_panel()),
            )
            .await?;

        send_log(
            ctx,
            guild_id,
            CreateEmbed::new()
                .color(0x5865F2)
                .title("🎙️ Temp Voice Setup")
                .fields([
                    ("🛡️ Admin", format!("<@{}>", msg.author.id), false),
                    ("🔊 Trigger Channel", format!("<#{}>", trigger_ch.id), true),
                    ("💬 Panel Channel", format!("<#{}>", panel_ch.id), true),
                    ("📁 Category", category_name, false),
                ])
                .timestamp(Timestamp::now()),
        )
        .await;

        reply_embed(
            ctx,
            msg,
            CreateEmbed::new()
                .color(0x57F287)
                .title("✅ Setup Complete!")
                .fields([
                    ("🔊 Trigger Channel", format!("<#{}>", trigger_ch.id), true),
                    ("💬 Panel Channel", format!("<#{}>", panel_ch.id), true),
                ]),
        )
        .await?;
        return Ok(());
    }

    if sub == "panel" {
        tv_refresh_panel(ctx, guild_id, msg.channel_id).await?;
        let _ = msg.delete(&ctx.http).await;
        send_log(
            ctx,
            guild_id,
            CreateEmbed::new()
                .color(0x5865F2)
                .title("🎛️ Voice Panel Refreshed")
                .fields([
                    ("🛡️ Admin", format!("<@{}>", msg.author.id), false),
                    ("💬 Channel", format!("<#{}>", msg.channel_id), false),
                ])
                .timestamp(Timestamp::now()),
        )
        .await;
        return Ok(());
    }

    reply_err(
        ctx,
        msg,
        format!("❌ Usage: `{p}voice setup <category_id>` | `{p}voice panel`"),
    )
    .await
}
