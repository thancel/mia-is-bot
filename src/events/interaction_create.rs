use regex::Regex;
use serenity::all::{
    ActionRowComponent, ButtonStyle, ChannelId, ChannelType, ComponentInteraction,
    ComponentInteractionDataKind, Context, CreateActionRow, CreateAttachment, CreateButton,
    CreateChannel, CreateEmbed, CreateEmbedFooter, CreateInputText, CreateInteractionResponse,
    CreateInteractionResponseFollowup, CreateInteractionResponseMessage, CreateInvite,
    CreateMessage, CreateModal, CreateSelectMenu, CreateSelectMenuKind, CreateSelectMenuOption,
    EditChannel, EditInteractionResponse, EditMessage, GetMessages, GuildChannel, GuildId,
    InputTextStyle, Interaction, ModalInteraction, PermissionOverwrite, PermissionOverwriteType,
    Permissions, ReactionType, RoleId, Timestamp, User, UserId,
};

use crate::commands;
use crate::commands::get_guild_meta;
use crate::commands::moderation::giveaway::{build_giveaway_button, build_giveaway_embed};
use crate::commands::tickets::ticket::ticket_category_info;
use crate::commands::voice::tempvoice::guild_max_bitrate;
use crate::db::GuildConfig;
use crate::state::get_state;
use crate::utils::embed_utils::{
    edit_modal_embed, fixed_embed, followup_component_embed, reply_component_embed, send_log,
    truncate_chars,
};
use crate::utils::ticket_transcript::{generate_html_transcript, TranscriptMetadata};

// ── Ticket topic parsing helpers ─────────────────────────────────────────────

fn parse_topic_user_id(topic: &str, key: &str) -> Option<UserId> {
    let pattern = format!(r"{key}:\s*(\d+)");
    let re = Regex::new(&pattern).ok()?;
    re.captures(topic)
        .and_then(|c| c[1].parse::<u64>().ok())
        .filter(|&v| v > 0)
        .map(UserId::new)
}

fn parse_topic_category(topic: &str) -> String {
    let re = Regex::new(r"Category:\s*([^|]+)").expect("valid regex");
    re.captures(topic)
        .map(|c| c[1].trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "General Support".to_string())
}

// ── Ticket close + HTML transcript helper ────────────────────────────────────

pub async fn handle_ticket_close(
    ctx: &Context,
    guild_id: GuildId,
    channel_id: ChannelId,
    closed_by: &User,
    close_reason: &str,
    cfg: &GuildConfig,
) {
    let guild_ch = resolve_guild_channel(ctx, guild_id, channel_id).await;
    let channel_name = guild_ch
        .as_ref()
        .map(|c| c.name.clone())
        .unwrap_or_else(|| format!("ticket-{channel_id}"));
    let topic = guild_ch
        .as_ref()
        .and_then(|c| c.topic.as_deref())
        .unwrap_or("");

    let owner_id = parse_topic_user_id(topic, "Ticket Owner");
    let claimed_id = parse_topic_user_id(topic, "Claimed By");
    let category_label = parse_topic_category(topic);

    let owner_label = match owner_id {
        Some(uid) => match guild_id.member(&ctx.http, uid).await {
            Ok(m) => format!("{} ({uid})", m.user.tag()),
            Err(_) => uid.to_string(),
        },
        None => "Unknown".to_string(),
    };
    let claimed_label = match claimed_id {
        Some(uid) => match guild_id.member(&ctx.http, uid).await {
            Ok(m) => format!("{} ({uid})", m.user.tag()),
            Err(_) => uid.to_string(),
        },
        None => "Unclaimed".to_string(),
    };

    let _ = channel_id
        .send_message(
            &ctx.http,
            CreateMessage::new().embed(fixed_embed(
                0xFFA500,
                "⏳ Ticket is closing. Generating HTML transcript...",
            )),
        )
        .await;

    let (guild_name, _, _) = get_guild_meta(ctx, guild_id).await;

    // Fetch messages and generate styled Discord-Dark HTML transcript
    match channel_id
        .messages(&ctx.http, GetMessages::new().limit(100))
        .await
    {
        Ok(mut messages) => {
            messages.sort_by_key(|m| (m.timestamp, m.id));
            let msg_count = messages.len();

            let closed_by_str = format!("{} ({})", closed_by.tag(), closed_by.id);
            let meta = TranscriptMetadata {
                guild_name: guild_name.as_str(),
                channel_name: channel_name.as_str(),
                category: category_label.as_str(),
                owner_label: owner_label.as_str(),
                claimed_by: claimed_label.as_str(),
                closed_by: closed_by_str.as_str(),
                close_reason,
            };
            let html = generate_html_transcript(&meta, &messages);
            let html_bytes = html.into_bytes();
            let filename = format!("{channel_name}-transcript.html");

            let owner_field = owner_id
                .map(|id| format!("<@{id}>"))
                .unwrap_or_else(|| "Unknown".to_string());
            let claimed_field = claimed_id
                .map(|id| format!("<@{id}>"))
                .unwrap_or_else(|| "Unclaimed".to_string());

            let log_embed = CreateEmbed::new()
                .color(0x5865F2)
                .title("🎫 Ticket Closed")
                .fields([
                    ("Channel", format!("#{channel_name}"), true),
                    ("Category", category_label.clone(), true),
                    ("Messages", msg_count.to_string(), true),
                    ("Opened By", owner_field, true),
                    ("Claimed By", claimed_field, true),
                    (
                        "Closed By",
                        format!("<@{}> ({})", closed_by.id, closed_by.tag()),
                        true,
                    ),
                    ("Reason", close_reason.to_string(), false),
                ])
                .footer(CreateEmbedFooter::new(
                    "Open the attached .html file in any browser to view the full transcript.",
                ))
                .timestamp(Timestamp::now());

            // Send HTML transcript to ticket log channel
            if let Some(ref log_id_str) = cfg.ticket_log_channel_id {
                if let Ok(log_u64) = log_id_str.parse::<u64>() {
                    if log_u64 > 0 {
                        let attachment =
                            CreateAttachment::bytes(html_bytes.clone(), filename.as_str());
                        let _ = ChannelId::new(log_u64)
                            .send_message(
                                &ctx.http,
                                CreateMessage::new()
                                    .embed(log_embed.clone())
                                    .add_file(attachment),
                            )
                            .await;
                    }
                }
            }

            // Also DM transcript copy to ticket owner if their DMs are open
            if let Some(oid) = owner_id {
                let dm_attachment = CreateAttachment::bytes(html_bytes, filename.as_str());
                let dm_embed = CreateEmbed::new()
                    .color(0x5865F2)
                    .title(format!("🎫 Your Ticket in {guild_name} Was Closed"))
                    .fields([
                        ("Ticket", format!("#{channel_name}"), true),
                        ("Category", category_label, true),
                        ("Reason", close_reason.to_string(), false),
                    ])
                    .footer(CreateEmbedFooter::new(
                        "A copy of your HTML transcript is attached.",
                    ))
                    .timestamp(Timestamp::now());

                let _ = oid
                    .direct_message(
                        &ctx.http,
                        CreateMessage::new().embed(dm_embed).add_file(dm_attachment),
                    )
                    .await;
            }
        }
        Err(err) => {
            eprintln!("Failed to generate transcript: {err}");
        }
    }

    let _ = ctx
        .http
        .delete_channel(channel_id, Some("Ticket closed"))
        .await;
}

// ── Top-level Interaction Dispatcher ─────────────────────────────────────────

pub async fn handle(ctx: &Context, interaction: Interaction) {
    match interaction {
        Interaction::Command(cmd) => {
            if let Err(err) = commands::dispatch_command(ctx, &cmd).await {
                eprintln!("❌ Error in /{}: {err:?}", cmd.data.name);
                let err_embed = fixed_embed(
                    0xED4245,
                    "❌ An error occurred while running this command!",
                );
                let initial_res = cmd
                    .create_response(
                        &ctx.http,
                        CreateInteractionResponse::Message(
                            CreateInteractionResponseMessage::new()
                                .embed(err_embed.clone())
                                .ephemeral(true),
                        ),
                    )
                    .await;
                if initial_res.is_err() {
                    let _ = cmd
                        .create_followup(
                            &ctx.http,
                            CreateInteractionResponseFollowup::new()
                                .embed(err_embed)
                                .ephemeral(true),
                        )
                        .await;
                }
            }
        }
        Interaction::Autocomplete(cmd) => {
            if let Err(err) = commands::dispatch_autocomplete(ctx, &cmd).await {
                eprintln!("❌ Autocomplete error in /{}: {err:?}", cmd.data.name);
            }
        }
        Interaction::Component(comp) => {
            if let Err(err) = handle_component(ctx, &comp).await {
                eprintln!("❌ Component error ({}): {err:?}", comp.data.custom_id);
            }
        }
        Interaction::Modal(modal) => {
            if let Err(err) = handle_modal(ctx, &modal).await {
                eprintln!("❌ Modal error ({}): {err:?}", modal.data.custom_id);
            }
        }
        _ => {}
    }
}

// ── Helper utilities for voice/ticket interactions ───────────────────────────

fn member_voice_channel_id(ctx: &Context, guild_id: GuildId, user_id: UserId) -> Option<ChannelId> {
    ctx.cache
        .guild(guild_id)
        .and_then(|g| g.voice_states.get(&user_id).and_then(|vs| vs.channel_id))
}

async fn resolve_guild_channel(
    ctx: &Context,
    guild_id: GuildId,
    channel_id: ChannelId,
) -> Option<GuildChannel> {
    if let Some(ch) = ctx
        .cache
        .guild(guild_id)
        .and_then(|g| g.channels.get(&channel_id).cloned())
    {
        return Some(ch);
    }
    channel_id
        .to_channel(&ctx.http)
        .await
        .ok()
        .and_then(|c| c.guild())
}

fn is_user_in_voice_channel(
    ctx: &Context,
    guild_id: GuildId,
    channel_id: ChannelId,
    user_id: UserId,
) -> bool {
    ctx.cache
        .guild(guild_id)
        .and_then(|g| g.voice_states.get(&user_id).map(|vs| vs.channel_id))
        == Some(Some(channel_id))
}

fn get_overwrite_for_role(ch: &GuildChannel, role_id: RoleId) -> (Permissions, Permissions) {
    ch.permission_overwrites
        .iter()
        .find(|po| po.kind == PermissionOverwriteType::Role(role_id))
        .map(|po| (po.allow, po.deny))
        .unwrap_or((Permissions::empty(), Permissions::empty()))
}

fn get_overwrite_for_member(ch: &GuildChannel, user_id: UserId) -> (Permissions, Permissions) {
    ch.permission_overwrites
        .iter()
        .find(|po| po.kind == PermissionOverwriteType::Member(user_id))
        .map(|po| (po.allow, po.deny))
        .unwrap_or((Permissions::empty(), Permissions::empty()))
}

fn is_ticket_admin(comp: &ComponentInteraction, cfg: &GuildConfig) -> bool {
    let has_admin = comp
        .member
        .as_ref()
        .and_then(|m| m.permissions)
        .map(|p| p.administrator())
        .unwrap_or(false);
    let has_role = cfg
        .ticket_admin_role_id
        .as_deref()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&v| v > 0)
        .map(RoleId::new)
        .map(|rid| {
            comp.member
                .as_ref()
                .map(|m| m.roles.contains(&rid))
                .unwrap_or(false)
        })
        .unwrap_or(false);
    has_admin || has_role
}

/// Find an existing open ticket channel owned by `user_id` inside the guild's ticket category.
fn find_existing_user_ticket(
    ctx: &Context,
    guild_id: GuildId,
    cfg: &GuildConfig,
    user_id: UserId,
) -> Option<ChannelId> {
    let cat_id = cfg
        .ticket_category_id
        .as_deref()
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|&v| v > 0)
        .map(ChannelId::new)?;
    let needle = format!("Ticket Owner: {user_id}");

    ctx.cache.guild(guild_id).and_then(|g| {
        g.channels
            .values()
            .find(|c| {
                c.parent_id == Some(cat_id)
                    && c.name.starts_with("ticket-")
                    && c.topic.as_deref().map(|t| t.contains(&needle)).unwrap_or(false)
            })
            .map(|c| c.id)
    })
}

async fn open_ticket_modal(
    ctx: &Context,
    comp: &ComponentInteraction,
    guild_id: GuildId,
    category_key: &str,
) -> anyhow::Result<()> {
    let state = get_state(ctx).await;
    let cfg = state.db.get_guild_config(&guild_id.to_string()).await?;
    if cfg.ticket_category_id.is_none() {
        reply_component_embed(
            ctx,
            comp,
            fixed_embed(
                0xED4245,
                "❌ Ticket system incomplete. Missing category in config.",
            ),
            true,
        )
        .await?;
        return Ok(());
    }

    // Prevent opening duplicate simultaneous tickets
    if let Some(existing_ch) = find_existing_user_ticket(ctx, guild_id, &cfg, comp.user.id) {
        reply_component_embed(
            ctx,
            comp,
            fixed_embed(
                0xED4245,
                format!("❌ You already have an open ticket: <#{existing_ch}>."),
            ),
            true,
        )
        .await?;
        return Ok(());
    }

    let (emoji, label, _) = ticket_category_info(category_key);
    let modal_title = truncate_chars(&format!("{emoji} {label} Ticket"), 45);
    let subject_input = CreateInputText::new(InputTextStyle::Short, "Subject", "ticket_subject")
        .placeholder("Short summary of your request")
        .min_length(2)
        .max_length(100)
        .required(true);
    let reason_input = CreateInputText::new(
        InputTextStyle::Paragraph,
        "Description / Details",
        "ticket_reason",
    )
    .placeholder("Please provide all relevant details so staff can help you quickly...")
    .min_length(5)
    .max_length(1000)
    .required(true);

    let modal = CreateModal::new(
        format!("ticket_modal_create_{category_key}"),
        modal_title,
    )
    .components(vec![
        CreateActionRow::InputText(subject_input),
        CreateActionRow::InputText(reason_input),
    ]);

    comp.create_response(&ctx.http, CreateInteractionResponse::Modal(modal))
        .await?;
    Ok(())
}

// ── Component Interactions (Buttons, String Select & User Select Menus) ──────

async fn handle_component(ctx: &Context, comp: &ComponentInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = comp.guild_id else {
        return Ok(());
    };

    match &comp.data.kind {
        ComponentInteractionDataKind::Button => handle_button(ctx, comp, guild_id).await,
        ComponentInteractionDataKind::UserSelect { values } => {
            handle_user_select(ctx, comp, guild_id, values).await
        }
        ComponentInteractionDataKind::StringSelect { values } => {
            handle_string_select(ctx, comp, guild_id, values).await
        }
        _ => Ok(()),
    }
}

async fn handle_string_select(
    ctx: &Context,
    comp: &ComponentInteraction,
    guild_id: GuildId,
    values: &[String],
) -> anyhow::Result<()> {
    let custom_id = comp.data.custom_id.as_str();

    // ── Ticket Category Select Menu ──────────────────────────────────────────
    if custom_id == "ticket_category_select" {
        let category_key = values.first().map(|s| s.as_str()).unwrap_or("support");
        return open_ticket_modal(ctx, comp, guild_id, category_key).await;
    }

    // ── Temp Voice Bitrate Select Menu ───────────────────────────────────────
    if custom_id == "tv_select_bitrate" {
        comp.defer(&ctx.http).await?;

        let state = get_state(ctx).await;
        let voice_channel_id = member_voice_channel_id(ctx, guild_id, comp.user.id);
        let is_valid_owner = match voice_channel_id {
            Some(vc_id) => {
                state.temp_voice_channels.read().await.get(&vc_id) == Some(&comp.user.id)
            }
            None => false,
        };

        if !is_valid_owner {
            followup_component_embed(
                ctx,
                comp,
                fixed_embed(
                    0xED4245,
                    "❌ Action failed: You must be the owner and inside the channel.",
                ),
                true,
            )
            .await?;
            return Ok(());
        }

        let vc_id = voice_channel_id.expect("checked");
        let max_bps = guild_max_bitrate(ctx, guild_id);
        let raw_bps = values
            .first()
            .and_then(|v| v.parse::<u32>().ok())
            .unwrap_or(64_000)
            .clamp(8_000, max_bps);

        if let Err(err) = vc_id
            .edit(&ctx.http, EditChannel::new().bitrate(raw_bps))
            .await
        {
            followup_component_embed(
                ctx,
                comp,
                fixed_embed(0xED4245, format!("❌ Failed to change bitrate: {err}")),
                true,
            )
            .await?;
            return Ok(());
        }

        // Save to user's room preset
        let uid_str = comp.user.id.to_string();
        let _ = state
            .db
            .update_guild_config(&guild_id.to_string(), |c| {
                let preset = c.voice_presets.entry(uid_str).or_default();
                preset.bitrate = Some(raw_bps);
            })
            .await;

        let kbps = raw_bps / 1000;
        comp.edit_response(
            &ctx.http,
            EditInteractionResponse::new()
                .content("")
                .components(vec![])
                .embed(fixed_embed(
                    0x57F287,
                    format!(
                        "🎧 Audio bitrate set to **{kbps} kbps** *(saved to your room preset)*."
                    ),
                )),
        )
        .await?;
    }

    Ok(())
}

async fn handle_button(
    ctx: &Context,
    comp: &ComponentInteraction,
    guild_id: GuildId,
) -> anyhow::Result<()> {
    let custom_id = comp.data.custom_id.as_str();
    let state = get_state(ctx).await;
    let guild_id_str = guild_id.to_string();

    // ── Economy Blackjack Buttons ────────────────────────────────────────────
    if custom_id.starts_with("bj_") {
        return crate::commands::economy::minigames::handle_blackjack_button(ctx, comp, guild_id)
            .await;
    }

    // ── Giveaway Entry Button ────────────────────────────────────────────────
    if let Some(giveaway_id) = custom_id.strip_prefix("gw_enter_") {
        comp.defer(&ctx.http).await?;

        let updated_gw = {
            let _guard = state.giveaway_lock.lock().await;
            let mut cfg = state.db.get_guild_config(&guild_id_str).await?;
            let Some(gw) = cfg.giveaways.get_mut(giveaway_id) else {
                followup_component_embed(
                    ctx,
                    comp,
                    fixed_embed(0xED4245, "❌ This giveaway has ended."),
                    true,
                )
                .await?;
                return Ok(());
            };
            if gw.ended {
                followup_component_embed(
                    ctx,
                    comp,
                    fixed_embed(0xED4245, "❌ This giveaway has ended."),
                    true,
                )
                .await?;
                return Ok(());
            }

            let uid_str = comp.user.id.to_string();
            if let Some(pos) = gw.entries.iter().position(|id| id == &uid_str) {
                gw.entries.remove(pos);
            } else {
                gw.entries.push(uid_str);
            }
            let cloned = gw.clone();
            state.db.set_guild_config(&guild_id_str, cfg).await?;
            cloned
        };

        let row = build_giveaway_button(&updated_gw, false);
        let embed = build_giveaway_embed(&updated_gw, false);
        if let Err(err) = comp
            .edit_response(
                &ctx.http,
                EditInteractionResponse::new()
                    .embed(embed)
                    .components(vec![row]),
            )
            .await
        {
            eprintln!("❌ Failed to update giveaway message: {err}");
        }
        return Ok(());
    }

    // ── Reaction Role Buttons ────────────────────────────────────────────────
    if let Some(role_id_str) = custom_id.strip_prefix("rr_") {
        let Ok(rid_u64) = role_id_str.parse::<u64>() else {
            reply_component_embed(
                ctx,
                comp,
                fixed_embed(
                    0xED4245,
                    "❌ This role no longer exists. Please contact an admin.",
                ),
                true,
            )
            .await?;
            return Ok(());
        };
        if rid_u64 == 0 {
            return Ok(());
        }
        let role_id = RoleId::new(rid_u64);

        let role_exists = ctx
            .cache
            .guild(guild_id)
            .map(|g| g.roles.contains_key(&role_id))
            .unwrap_or(true);
        if !role_exists {
            reply_component_embed(
                ctx,
                comp,
                fixed_embed(
                    0xED4245,
                    "❌ This role no longer exists. Please contact an admin.",
                ),
                true,
            )
            .await?;
            return Ok(());
        }

        let has_role = comp
            .member
            .as_ref()
            .map(|m| m.roles.contains(&role_id))
            .unwrap_or(false);

        if has_role {
            match ctx
                .http
                .remove_member_role(
                    guild_id,
                    comp.user.id,
                    role_id,
                    Some("Reaction role toggle"),
                )
                .await
            {
                Ok(_) => {
                    reply_component_embed(
                        ctx,
                        comp,
                        fixed_embed(0xED4245, format!("❌ Removed role <@&{role_id}> from you.")),
                        true,
                    )
                    .await?;
                }
                Err(err) => {
                    eprintln!("❌ Reaction role error: {err}");
                    reply_component_embed(
                        ctx,
                        comp,
                        fixed_embed(
                            0xED4245,
                            "❌ Failed to update your role. The bot may lack permissions.",
                        ),
                        true,
                    )
                    .await?;
                }
            }
        } else {
            match ctx
                .http
                .add_member_role(
                    guild_id,
                    comp.user.id,
                    role_id,
                    Some("Reaction role toggle"),
                )
                .await
            {
                Ok(_) => {
                    reply_component_embed(
                        ctx,
                        comp,
                        fixed_embed(0x57F287, format!("✅ You now have the <@&{role_id}> role!")),
                        true,
                    )
                    .await?;
                }
                Err(err) => {
                    eprintln!("❌ Reaction role error: {err}");
                    reply_component_embed(
                        ctx,
                        comp,
                        fixed_embed(
                            0xED4245,
                            "❌ Failed to update your role. The bot may lack permissions.",
                        ),
                        true,
                    )
                    .await?;
                }
            }
        }
        return Ok(());
    }

    // ── Ticket Buttons ───────────────────────────────────────────────────────
    // Backward compatibility with legacy "Create Ticket" button panels
    if custom_id == "ticket_create" {
        return open_ticket_modal(ctx, comp, guild_id, "support").await;
    }

    if custom_id == "ticket_accept" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        if !is_ticket_admin(comp, &cfg) {
            reply_component_embed(ctx, comp, fixed_embed(0xED4245, "❌ Admin only."), true).await?;
            return Ok(());
        }

        let guild_ch = resolve_guild_channel(ctx, guild_id, comp.channel_id).await;
        let topic = guild_ch
            .as_ref()
            .and_then(|ch| ch.topic.as_deref())
            .unwrap_or("");
        let owner_id = parse_topic_user_id(topic, "Ticket Owner");
        let existing_claimer = parse_topic_user_id(topic, "Claimed By");

        if let Some(oid) = owner_id {
            let overwrite = PermissionOverwrite {
                allow: Permissions::VIEW_CHANNEL
                    | Permissions::SEND_MESSAGES
                    | Permissions::READ_MESSAGE_HISTORY
                    | Permissions::ATTACH_FILES,
                deny: Permissions::empty(),
                kind: PermissionOverwriteType::Member(oid),
            };
            let _ = comp.channel_id.create_permission(&ctx.http, overwrite).await;
        }

        let claim_btn = if existing_claimer.is_some() {
            CreateButton::new("ticket_claim")
                .emoji(ReactionType::Unicode("✋".to_string()))
                .label("Claimed")
                .style(ButtonStyle::Success)
                .disabled(true)
        } else {
            CreateButton::new("ticket_claim")
                .emoji(ReactionType::Unicode("✋".to_string()))
                .label("Claim Ticket")
                .style(ButtonStyle::Primary)
        };
        let close_btn = CreateButton::new("ticket_close_btn")
            .emoji(ReactionType::Unicode("🔒".to_string()))
            .label("Close Ticket")
            .style(ButtonStyle::Danger);

        let _ = comp
            .channel_id
            .edit_message(
                &ctx.http,
                comp.message.id,
                EditMessage::new().components(vec![CreateActionRow::Buttons(vec![
                    claim_btn, close_btn,
                ])]),
            )
            .await;

        let mut msg = CreateInteractionResponseMessage::new().embed(fixed_embed(
            0x57F287,
            "✅ **Ticket Accepted!** Staff will assist you shortly. You may now send messages.",
        ));
        if let Some(oid) = owner_id {
            msg = msg.content(format!("<@{oid}>"));
        }
        comp.create_response(&ctx.http, CreateInteractionResponse::Message(msg))
            .await?;
        return Ok(());
    }

    if custom_id == "ticket_claim" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        if !is_ticket_admin(comp, &cfg) {
            reply_component_embed(
                ctx,
                comp,
                fixed_embed(0xED4245, "❌ Only staff/admins can claim tickets."),
                true,
            )
            .await?;
            return Ok(());
        }

        let guild_ch = resolve_guild_channel(ctx, guild_id, comp.channel_id).await;
        let current_topic = guild_ch
            .as_ref()
            .and_then(|ch| ch.topic.as_deref())
            .unwrap_or("");

        if let Some(already) = parse_topic_user_id(current_topic, "Claimed By") {
            reply_component_embed(
                ctx,
                comp,
                fixed_embed(
                    0xED4245,
                    format!("❌ This ticket has already been claimed by <@{already}>."),
                ),
                true,
            )
            .await?;
            return Ok(());
        }

        let owner_id = parse_topic_user_id(current_topic, "Ticket Owner");

        // Ensure ticket owner can send messages when a staff member claims the ticket directly
        if let Some(oid) = owner_id {
            let overwrite = PermissionOverwrite {
                allow: Permissions::VIEW_CHANNEL
                    | Permissions::SEND_MESSAGES
                    | Permissions::READ_MESSAGE_HISTORY
                    | Permissions::ATTACH_FILES,
                deny: Permissions::empty(),
                kind: PermissionOverwriteType::Member(oid),
            };
            let _ = comp.channel_id.create_permission(&ctx.http, overwrite).await;
        }

        // Persist claimer in channel topic for transcript metadata & duplicate checks
        let new_topic = if current_topic.is_empty() {
            format!("Claimed By: {}", comp.user.id)
        } else {
            format!("{current_topic} | Claimed By: {}", comp.user.id)
        };
        let _ = comp
            .channel_id
            .edit(&ctx.http, EditChannel::new().topic(new_topic.as_str()))
            .await;

        let staff_display = comp
            .member
            .as_ref()
            .map(|m| m.display_name().to_string())
            .unwrap_or_else(|| comp.user.name.clone());
        let claim_label = truncate_chars(&format!("Claimed by {staff_display}"), 80);

        let updated_row = CreateActionRow::Buttons(vec![
            CreateButton::new("ticket_claim")
                .emoji(ReactionType::Unicode("✋".to_string()))
                .label(claim_label)
                .style(ButtonStyle::Success)
                .disabled(true),
            CreateButton::new("ticket_close_btn")
                .emoji(ReactionType::Unicode("🔒".to_string()))
                .label("Close Ticket")
                .style(ButtonStyle::Danger),
        ]);

        let _ = comp
            .channel_id
            .edit_message(
                &ctx.http,
                comp.message.id,
                EditMessage::new().components(vec![updated_row]),
            )
            .await;

        let mut msg = CreateInteractionResponseMessage::new().embed(fixed_embed(
            0x5865F2,
            format!(
                "✋ **Ticket Claimed!** <@{}> will be assisting you. Feel free to send messages now.",
                comp.user.id
            ),
        ));
        if let Some(oid) = owner_id {
            msg = msg.content(format!("<@{oid}>"));
        }
        comp.create_response(&ctx.http, CreateInteractionResponse::Message(msg))
            .await?;
        return Ok(());
    }

    if custom_id == "ticket_reject" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        if !is_ticket_admin(comp, &cfg) {
            reply_component_embed(ctx, comp, fixed_embed(0xED4245, "❌ Admin only."), true).await?;
            return Ok(());
        }

        let reason = format!("Rejected by {}", comp.user.tag());
        reply_component_embed(
            ctx,
            comp,
            fixed_embed(0xED4245, "❌ Rejecting and closing ticket..."),
            true,
        )
        .await?;
        handle_ticket_close(ctx, guild_id, comp.channel_id, &comp.user, &reason, &cfg).await;
        return Ok(());
    }

    if custom_id == "ticket_close_btn" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let is_admin = is_ticket_admin(comp, &cfg);
        let guild_ch = resolve_guild_channel(ctx, guild_id, comp.channel_id).await;
        let is_owner = guild_ch
            .as_ref()
            .and_then(|ch| ch.topic.as_deref())
            .map(|t| t.contains(&format!("Ticket Owner: {}", comp.user.id)))
            .unwrap_or(false);

        if !is_admin && !is_owner {
            reply_component_embed(
                ctx,
                comp,
                fixed_embed(
                    0xED4245,
                    "❌ You do not have permission to close this ticket.",
                ),
                true,
            )
            .await?;
            return Ok(());
        }

        let reason = format!("Closed via button by {}", comp.user.tag());
        reply_component_embed(ctx, comp, fixed_embed(0x57F287, "🔒 Closing ticket..."), true)
            .await?;
        handle_ticket_close(ctx, guild_id, comp.channel_id, &comp.user, &reason, &cfg).await;
        return Ok(());
    }

    // ── Temp Voice Buttons ───────────────────────────────────────────────────
    const TV_BUTTONS: &[&str] = &[
        "tv_rename",
        "tv_limit",
        "tv_privacy",
        "tv_waitingroom",
        "tv_trust",
        "tv_untrust",
        "tv_kick",
        "tv_block",
        "tv_unblock",
        "tv_claim",
        "tv_transfer",
        "tv_delete",
        "tv_invite",
        "tv_bitrate",
        "tv_reset_preset",
    ];
    if !TV_BUTTONS.contains(&custom_id) {
        return Ok(());
    }

    // Reset preset can be used anytime (even outside a voice channel)
    if custom_id == "tv_reset_preset" {
        let uid_str = comp.user.id.to_string();
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.voice_presets.remove(&uid_str);
            })
            .await?;
        reply_component_embed(
            ctx,
            comp,
            fixed_embed(
                0x57F287,
                "♻️ Your saved Temp Voice preset (room name, user limit & bitrate) has been reset to default.",
            ),
            true,
        )
        .await?;
        return Ok(());
    }

    let voice_channel_id = member_voice_channel_id(ctx, guild_id, comp.user.id);

    // Claim doesn't require being the current owner
    if custom_id == "tv_claim" {
        let Some(vc_id) = voice_channel_id else {
            reply_component_embed(
                ctx,
                comp,
                fixed_embed(0xED4245, "❌ You must be in a voice channel first!"),
                true,
            )
            .await?;
            return Ok(());
        };

        let current_owner_id = state.temp_voice_channels.read().await.get(&vc_id).copied();
        let Some(owner_id) = current_owner_id else {
            reply_component_embed(
                ctx,
                comp,
                fixed_embed(0xED4245, "❌ This is not a temporary voice channel!"),
                true,
            )
            .await?;
            return Ok(());
        };

        if is_user_in_voice_channel(ctx, guild_id, vc_id, owner_id) {
            reply_component_embed(
                ctx,
                comp,
                fixed_embed(
                    0xED4245,
                    "❌ The current owner is still in the channel! You can only claim when the owner has left.",
                ),
                true,
            )
            .await?;
            return Ok(());
        }

        let new_owner_id = comp.user.id;
        state
            .db
            .update_temp_voice_owner(&vc_id.to_string(), &new_owner_id.to_string())
            .await?;
        state
            .temp_voice_channels
            .write()
            .await
            .insert(vc_id, new_owner_id);

        let perms = PermissionOverwrite {
            allow: Permissions::MANAGE_CHANNELS
                | Permissions::MOVE_MEMBERS
                | Permissions::MUTE_MEMBERS
                | Permissions::CONNECT
                | Permissions::SPEAK
                | Permissions::STREAM,
            deny: Permissions::empty(),
            kind: PermissionOverwriteType::Member(new_owner_id),
        };
        let _ = vc_id.create_permission(&ctx.http, perms).await;

        let vc_name = resolve_guild_channel(ctx, guild_id, vc_id)
            .await
            .map(|c| c.name)
            .unwrap_or_else(|| format!("<#{vc_id}>"));

        send_log(
            ctx,
            guild_id,
            CreateEmbed::new()
                .color(0xFFA500)
                .title("👑 Voice Channel Claimed")
                .fields([
                    (
                        "👤 New Owner",
                        format!("<@{}> ({})", comp.user.id, comp.user.tag()),
                        false,
                    ),
                    ("🔊 Channel", vc_name, false),
                ])
                .timestamp(Timestamp::now()),
        )
        .await;

        reply_component_embed(
            ctx,
            comp,
            fixed_embed(0x57F287, "👑 You have claimed ownership of this channel!"),
            true,
        )
        .await?;
        return Ok(());
    }

    let Some(vc_id) = voice_channel_id else {
        reply_component_embed(
            ctx,
            comp,
            fixed_embed(0xED4245, "❌ You must be in a voice channel first!"),
            true,
        )
        .await?;
        return Ok(());
    };

    let stored_owner = state.temp_voice_channels.read().await.get(&vc_id).copied();
    if stored_owner != Some(comp.user.id) {
        reply_component_embed(
            ctx,
            comp,
            fixed_embed(
                0xED4245,
                "❌ You are not the owner of this temporary channel!",
            ),
            true,
        )
        .await?;
        return Ok(());
    }

    let Some(vc) = resolve_guild_channel(ctx, guild_id, vc_id).await else {
        reply_component_embed(
            ctx,
            comp,
            fixed_embed(0xED4245, "❌ Could not resolve your voice channel."),
            true,
        )
        .await?;
        return Ok(());
    };

    // User select menu actions
    let action_name = custom_id.trim_start_matches("tv_");
    if matches!(
        action_name,
        "trust" | "kick" | "block" | "transfer" | "invite"
    ) {
        let label = match action_name {
            "trust" => "👤 Select a user to Trust / Untrust",
            "kick" => "🦶 Select a user to Kick",
            "block" => "🚫 Select a user to Block / Unblock",
            "transfer" => "🔄 Select user for Ownership Transfer",
            "invite" => "📩 Select a user to Invite via DM",
            _ => "Select a user",
        };

        let select = CreateSelectMenu::new(
            format!("tv_select_{action_name}"),
            CreateSelectMenuKind::User {
                default_users: None,
            },
        )
        .placeholder(label)
        .min_values(1)
        .max_values(1);

        comp.create_response(
            &ctx.http,
            CreateInteractionResponse::Message(
                CreateInteractionResponseMessage::new()
                    .content(format!("**{label}**"))
                    .components(vec![CreateActionRow::SelectMenu(select)])
                    .ephemeral(true),
            ),
        )
        .await?;
        return Ok(());
    }

    match custom_id {
        "tv_bitrate" => {
            let max_bps = guild_max_bitrate(ctx, guild_id);
            let presets: &[(u32, &str, &str)] = &[
                (32_000, "32 kbps — Low Bandwidth", "Save data / slow connection"),
                (64_000, "64 kbps — Standard", "Default Discord voice quality"),
                (96_000, "96 kbps — High", "Clear voice & casual music"),
                (128_000, "128 kbps — Boost Lv.1", "Crisp high-definition audio"),
                (256_000, "256 kbps — Boost Lv.2", "Studio quality audio"),
                (384_000, "384 kbps — Boost Lv.3", "Maximum Discord audio quality"),
            ];

            let options: Vec<CreateSelectMenuOption> = presets
                .iter()
                .filter(|(bps, _, _)| *bps <= max_bps)
                .map(|(bps, label, desc)| {
                    CreateSelectMenuOption::new(*label, bps.to_string()).description(*desc)
                })
                .collect();

            let select = CreateSelectMenu::new(
                "tv_select_bitrate",
                CreateSelectMenuKind::String { options },
            )
            .placeholder("🎧 Choose audio bitrate...");

            comp.create_response(
                &ctx.http,
                CreateInteractionResponse::Message(
                    CreateInteractionResponseMessage::new()
                        .content(format!(
                            "**🎧 Select Audio Bitrate** *(Server max: {} kbps)*",
                            max_bps / 1000
                        ))
                        .components(vec![CreateActionRow::SelectMenu(select)])
                        .ephemeral(true),
                ),
            )
            .await?;
        }

        "tv_rename" => {
            let input =
                CreateInputText::new(InputTextStyle::Short, "New Channel Name", "input_rename")
                    .placeholder(vc.name.as_str())
                    .min_length(1)
                    .max_length(50)
                    .required(true);
            let modal = CreateModal::new("tv_modal_rename", "✏️ Rename Channel")
                .components(vec![CreateActionRow::InputText(input)]);
            comp.create_response(&ctx.http, CreateInteractionResponse::Modal(modal))
                .await?;
        }

        "tv_limit" => {
            let current_limit = vc.user_limit.unwrap_or(0);
            let input = CreateInputText::new(
                InputTextStyle::Short,
                "Limit (0 = unlimited, max 99)",
                "input_limit",
            )
            .placeholder("0")
            .value(current_limit.to_string())
            .min_length(1)
            .max_length(2)
            .required(true);
            let modal = CreateModal::new("tv_modal_limit", "🔒 Set User Limit")
                .components(vec![CreateActionRow::InputText(input)]);
            comp.create_response(&ctx.http, CreateInteractionResponse::Modal(modal))
                .await?;
        }

        "tv_privacy" => {
            let everyone = guild_id.everyone_role();
            let (mut allow, mut deny) = get_overwrite_for_role(&vc, everyone);
            let is_locked = deny.contains(Permissions::CONNECT);

            if is_locked {
                deny.remove(Permissions::CONNECT);
                let overwrite = PermissionOverwrite {
                    allow,
                    deny,
                    kind: PermissionOverwriteType::Role(everyone),
                };
                vc_id.create_permission(&ctx.http, overwrite).await?;
                reply_component_embed(
                    ctx,
                    comp,
                    fixed_embed(0x57F287, "🔓 **Channel unlocked!** Everyone can join now."),
                    true,
                )
                .await?;
            } else {
                allow.remove(Permissions::CONNECT);
                deny.insert(Permissions::CONNECT);
                let overwrite = PermissionOverwrite {
                    allow,
                    deny,
                    kind: PermissionOverwriteType::Role(everyone),
                };
                vc_id.create_permission(&ctx.http, overwrite).await?;
                reply_component_embed(
                    ctx,
                    comp,
                    fixed_embed(0xED4245, "🔒 **Channel locked!** No new users can join."),
                    true,
                )
                .await?;
            }
        }

        "tv_waitingroom" => {
            let everyone = guild_id.everyone_role();
            let (mut allow, mut deny) = get_overwrite_for_role(&vc, everyone);
            let speak_denied = deny.contains(Permissions::SPEAK);

            if speak_denied {
                deny.remove(Permissions::SPEAK);
                let overwrite = PermissionOverwrite {
                    allow,
                    deny,
                    kind: PermissionOverwriteType::Role(everyone),
                };
                vc_id.create_permission(&ctx.http, overwrite).await?;
                reply_component_embed(
                    ctx,
                    comp,
                    fixed_embed(
                        0x57F287,
                        "⏳ **Waiting room disabled.** Users can speak when they join.",
                    ),
                    true,
                )
                .await?;
            } else {
                allow.remove(Permissions::SPEAK);
                deny.insert(Permissions::SPEAK);
                let overwrite = PermissionOverwrite {
                    allow,
                    deny,
                    kind: PermissionOverwriteType::Role(everyone),
                };
                vc_id.create_permission(&ctx.http, overwrite).await?;
                reply_component_embed(
                    ctx,
                    comp,
                    fixed_embed(
                        0xFFA500,
                        "⏳ **Waiting room enabled!** New users will be muted until you unmute them.",
                    ),
                    true,
                )
                .await?;
            }
        }

        "tv_delete" => {
            let _ = state.db.delete_temp_voice(&vc_id.to_string()).await;
            state.temp_voice_channels.write().await.remove(&vc_id);

            if let Err(err) = ctx.http.delete_channel(vc_id, Some("Deleted by owner")).await {
                reply_component_embed(
                    ctx,
                    comp,
                    fixed_embed(0xED4245, format!("❌ Failed to delete channel: {err}")),
                    true,
                )
                .await?;
                return Ok(());
            }

            send_log(
                ctx,
                guild_id,
                CreateEmbed::new()
                    .color(0xED4245)
                    .title("🗑️ Temp Voice Deleted by Owner")
                    .fields([
                        (
                            "👤 Owner",
                            format!("<@{}> ({})", comp.user.id, comp.user.tag()),
                            false,
                        ),
                        ("🔊 Channel", vc.name.clone(), false),
                    ])
                    .timestamp(Timestamp::now()),
            )
            .await;

            let _ = reply_component_embed(
                ctx,
                comp,
                fixed_embed(0x57F287, "🗑️ Your voice channel has been deleted."),
                true,
            )
            .await;
        }

        _ => {}
    }

    Ok(())
}

// ── User Select Menu Interactions ────────────────────────────────────────────

async fn handle_user_select(
    ctx: &Context,
    comp: &ComponentInteraction,
    guild_id: GuildId,
    values: &[UserId],
) -> anyhow::Result<()> {
    let Some(action) = comp.data.custom_id.strip_prefix("tv_select_") else {
        return Ok(());
    };

    comp.defer(&ctx.http).await?;

    let state = get_state(ctx).await;
    let voice_channel_id = member_voice_channel_id(ctx, guild_id, comp.user.id);
    let is_valid_owner = match voice_channel_id {
        Some(vc_id) => state.temp_voice_channels.read().await.get(&vc_id) == Some(&comp.user.id),
        None => false,
    };

    if !is_valid_owner {
        followup_component_embed(
            ctx,
            comp,
            fixed_embed(
                0xED4245,
                "❌ Action failed: You must be the owner and inside the channel.",
            ),
            true,
        )
        .await?;
        return Ok(());
    }

    let vc_id = voice_channel_id.expect("checked");
    let Some(vc) = resolve_guild_channel(ctx, guild_id, vc_id).await else {
        return Ok(());
    };

    let Some(&target_user_id) = values.first() else {
        return Ok(());
    };

    let Ok(target_member) = guild_id.member(&ctx.http, target_user_id).await else {
        followup_component_embed(ctx, comp, fixed_embed(0xED4245, "❌ User not found."), true)
            .await?;
        return Ok(());
    };

    if action == "invite" {
        if target_user_id == comp.user.id {
            comp.edit_response(
                &ctx.http,
                EditInteractionResponse::new()
                    .content("")
                    .components(vec![])
                    .embed(fixed_embed(0xED4245, "❌ You cannot invite yourself!")),
            )
            .await?;
            return Ok(());
        }
        if target_member.user.bot {
            comp.edit_response(
                &ctx.http,
                EditInteractionResponse::new()
                    .content("")
                    .components(vec![])
                    .embed(fixed_embed(0xED4245, "❌ You cannot invite a bot via DM.")),
            )
            .await?;
            return Ok(());
        }

        // Grant join access so they can join even if the room is locked
        let overwrite = PermissionOverwrite {
            allow: Permissions::CONNECT | Permissions::SPEAK | Permissions::STREAM,
            deny: Permissions::empty(),
            kind: PermissionOverwriteType::Member(target_user_id),
        };
        let _ = vc_id.create_permission(&ctx.http, overwrite).await;

        let invite_url = vc_id
            .create_invite(
                &ctx.http,
                CreateInvite::new().max_age(300).max_uses(1).unique(true),
            )
            .await
            .map(|inv| inv.url())
            .ok();

        let (guild_name, _, _) = get_guild_meta(ctx, guild_id).await;
        let dm_desc = match &invite_url {
            Some(url) => format!(
                "<@{}> invited you to join **{}** in **{}**!\n\n🔗 **Click to join:** {url}\n*(Invite expires in 5 minutes)*",
                comp.user.id, vc.name, guild_name
            ),
            None => format!(
                "<@{}> invited you to join <#{vc_id}> (**{}**) in **{}**!",
                comp.user.id, vc.name, guild_name
            ),
        };

        let dm_sent = target_member
            .user
            .direct_message(
                &ctx.http,
                CreateMessage::new().embed(
                    CreateEmbed::new()
                        .color(0x5865F2)
                        .title("📩 Voice Room Invitation")
                        .description(dm_desc)
                        .timestamp(Timestamp::now()),
                ),
            )
            .await
            .is_ok();

        let reply_msg = if dm_sent {
            format!(
                "📩 Sent a DM invite to **{}** and granted them access to **{}**!",
                target_member.display_name(),
                vc.name
            )
        } else {
            format!(
                "⚠️ **{}** has DMs closed, so I couldn't DM them — however they have been **granted access** to join **{}** directly.",
                target_member.display_name(),
                vc.name
            )
        };

        comp.edit_response(
            &ctx.http,
            EditInteractionResponse::new()
                .content("")
                .components(vec![])
                .embed(fixed_embed(if dm_sent { 0x57F287 } else { 0xFFA500 }, reply_msg)),
        )
        .await?;
        return Ok(());
    }

    if action == "trust" {
        let (allow, _) = get_overwrite_for_member(&vc, target_user_id);
        let has_trust = allow.contains(Permissions::CONNECT);

        if has_trust {
            match vc_id
                .delete_permission(&ctx.http, PermissionOverwriteType::Member(target_user_id))
                .await
            {
                Ok(_) => {
                    comp.edit_response(
                        &ctx.http,
                        EditInteractionResponse::new()
                            .content("")
                            .components(vec![])
                            .embed(fixed_embed(
                                0x57F287,
                                format!(
                                    "✅ **{}** has been **untrusted**.",
                                    target_member.display_name()
                                ),
                            )),
                    )
                    .await?;
                }
                Err(err) => {
                    followup_component_embed(
                        ctx,
                        comp,
                        fixed_embed(0xED4245, format!("❌ Failed to untrust user: {err}")),
                        true,
                    )
                    .await?;
                }
            }
        } else {
            let overwrite = PermissionOverwrite {
                allow: Permissions::CONNECT | Permissions::SPEAK | Permissions::STREAM,
                deny: Permissions::empty(),
                kind: PermissionOverwriteType::Member(target_user_id),
            };
            match vc_id.create_permission(&ctx.http, overwrite).await {
                Ok(_) => {
                    comp.edit_response(
                        &ctx.http,
                        EditInteractionResponse::new()
                            .content("")
                            .components(vec![])
                            .embed(fixed_embed(
                                0x57F287,
                                format!(
                                    "✅ **{}** is now **trusted** and can always join your channel.",
                                    target_member.display_name()
                                ),
                            )),
                    )
                    .await?;
                }
                Err(err) => {
                    followup_component_embed(
                        ctx,
                        comp,
                        fixed_embed(0xED4245, format!("❌ Failed to trust user: {err}")),
                        true,
                    )
                    .await?;
                }
            }
        }
        return Ok(());
    }

    if action == "kick" {
        if !is_user_in_voice_channel(ctx, guild_id, vc_id, target_user_id) {
            comp.edit_response(
                &ctx.http,
                EditInteractionResponse::new()
                    .content("")
                    .components(vec![])
                    .embed(fixed_embed(
                        0xED4245,
                        "❌ That user is not in your voice channel.",
                    )),
            )
            .await?;
            return Ok(());
        }
        if target_user_id == comp.user.id {
            comp.edit_response(
                &ctx.http,
                EditInteractionResponse::new()
                    .content("")
                    .components(vec![])
                    .embed(fixed_embed(0xED4245, "❌ You cannot kick yourself!")),
            )
            .await?;
            return Ok(());
        }

        match guild_id.disconnect_member(&ctx.http, target_user_id).await {
            Ok(_) => {
                send_log(
                    ctx,
                    guild_id,
                    CreateEmbed::new()
                        .color(0xFFA500)
                        .title("🦶 Voice Kick")
                        .fields([
                            (
                                "👑 Channel Owner",
                                format!("<@{}> ({})", comp.user.id, comp.user.tag()),
                                false,
                            ),
                            (
                                "👤 Kicked User",
                                format!(
                                    "<@{}> ({})",
                                    target_member.user.id,
                                    target_member.user.tag()
                                ),
                                false,
                            ),
                            ("🎙️ Channel", vc.name.clone(), false),
                        ])
                        .timestamp(Timestamp::now()),
                )
                .await;

                comp.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new()
                        .content("")
                        .components(vec![])
                        .embed(fixed_embed(
                            0x57F287,
                            format!(
                                "✅ **{}** has been kicked from the channel.",
                                target_member.display_name()
                            ),
                        )),
                )
                .await?;
            }
            Err(err) => {
                followup_component_embed(
                    ctx,
                    comp,
                    fixed_embed(0xED4245, format!("❌ Failed to kick user: {err}")),
                    true,
                )
                .await?;
            }
        }
        return Ok(());
    }

    if action == "block" {
        let (_, deny) = get_overwrite_for_member(&vc, target_user_id);
        let is_blocked = deny.contains(Permissions::CONNECT);

        if is_blocked {
            match vc_id
                .delete_permission(&ctx.http, PermissionOverwriteType::Member(target_user_id))
                .await
            {
                Ok(_) => {
                    comp.edit_response(
                        &ctx.http,
                        EditInteractionResponse::new()
                            .content("")
                            .components(vec![])
                            .embed(fixed_embed(
                                0x57F287,
                                format!(
                                    "✅ **{}** has been **unblocked**.",
                                    target_member.display_name()
                                ),
                            )),
                    )
                    .await?;
                }
                Err(err) => {
                    followup_component_embed(
                        ctx,
                        comp,
                        fixed_embed(0xED4245, format!("❌ Failed to unblock user: {err}")),
                        true,
                    )
                    .await?;
                }
            }
        } else {
            let overwrite = PermissionOverwrite {
                allow: Permissions::empty(),
                deny: Permissions::CONNECT,
                kind: PermissionOverwriteType::Member(target_user_id),
            };
            match vc_id.create_permission(&ctx.http, overwrite).await {
                Ok(_) => {
                    if is_user_in_voice_channel(ctx, guild_id, vc_id, target_user_id) {
                        let _ = guild_id.disconnect_member(&ctx.http, target_user_id).await;
                    }
                    comp.edit_response(
                        &ctx.http,
                        EditInteractionResponse::new()
                            .content("")
                            .components(vec![])
                            .embed(fixed_embed(
                                0x57F287,
                                format!(
                                    "✅ **{}** has been **blocked** from your channel.",
                                    target_member.display_name()
                                ),
                            )),
                    )
                    .await?;
                }
                Err(err) => {
                    followup_component_embed(
                        ctx,
                        comp,
                        fixed_embed(0xED4245, format!("❌ Failed to block user: {err}")),
                        true,
                    )
                    .await?;
                }
            }
        }
        return Ok(());
    }

    if action == "transfer" {
        if !is_user_in_voice_channel(ctx, guild_id, vc_id, target_user_id) {
            comp.edit_response(
                &ctx.http,
                EditInteractionResponse::new()
                    .content("")
                    .components(vec![])
                    .embed(fixed_embed(
                        0xED4245,
                        "❌ That user must be in your voice channel to transfer ownership.",
                    )),
            )
            .await?;
            return Ok(());
        }
        if target_user_id == comp.user.id {
            comp.edit_response(
                &ctx.http,
                EditInteractionResponse::new()
                    .content("")
                    .components(vec![])
                    .embed(fixed_embed(0xED4245, "❌ You already own this channel!")),
            )
            .await?;
            return Ok(());
        }

        let _ = vc_id
            .delete_permission(&ctx.http, PermissionOverwriteType::Member(comp.user.id))
            .await;

        let new_perms = PermissionOverwrite {
            allow: Permissions::MANAGE_CHANNELS
                | Permissions::MOVE_MEMBERS
                | Permissions::MUTE_MEMBERS
                | Permissions::CONNECT
                | Permissions::SPEAK
                | Permissions::STREAM,
            deny: Permissions::empty(),
            kind: PermissionOverwriteType::Member(target_user_id),
        };
        if let Err(err) = vc_id.create_permission(&ctx.http, new_perms).await {
            followup_component_embed(
                ctx,
                comp,
                fixed_embed(0xED4245, format!("❌ Failed to transfer ownership: {err}")),
                true,
            )
            .await?;
            return Ok(());
        }

        state
            .db
            .update_temp_voice_owner(&vc_id.to_string(), &target_user_id.to_string())
            .await?;
        state
            .temp_voice_channels
            .write()
            .await
            .insert(vc_id, target_user_id);

        send_log(
            ctx,
            guild_id,
            CreateEmbed::new()
                .color(0xFFA500)
                .title("🔄 Voice Ownership Transferred")
                .fields([
                    (
                        "⬅️ Old Owner",
                        format!("<@{}> ({})", comp.user.id, comp.user.tag()),
                        false,
                    ),
                    (
                        "➡️ New Owner",
                        format!(
                            "<@{}> ({})",
                            target_member.user.id,
                            target_member.user.tag()
                        ),
                        false,
                    ),
                    ("🔊 Channel", vc.name.clone(), false),
                ])
                .timestamp(Timestamp::now()),
        )
        .await;

        comp.edit_response(
            &ctx.http,
            EditInteractionResponse::new()
                .content("")
                .components(vec![])
                .embed(fixed_embed(
                    0x57F287,
                    format!(
                        "✅ Ownership transferred to **{}**!",
                        target_member.display_name()
                    ),
                )),
        )
        .await?;
    }

    Ok(())
}

// ── Modal Submissions ────────────────────────────────────────────────────────

fn get_modal_input<'a>(modal: &'a ModalInteraction, custom_id: &str) -> Option<&'a str> {
    for row in &modal.data.components {
        for component in &row.components {
            if let ActionRowComponent::InputText(input) = component {
                if input.custom_id == custom_id {
                    return input.value.as_deref();
                }
            }
        }
    }
    None
}

async fn handle_modal(ctx: &Context, modal: &ModalInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = modal.guild_id else {
        return Ok(());
    };
    let custom_id = modal.data.custom_id.as_str();
    let state = get_state(ctx).await;
    let guild_id_str = guild_id.to_string();

    // ── Ticket Create Modal (categorized & legacy) ───────────────────────────
    if custom_id == "ticket_modal_create" || custom_id.starts_with("ticket_modal_create_") {
        modal.defer_ephemeral(&ctx.http).await?;

        let category_key = custom_id
            .strip_prefix("ticket_modal_create_")
            .unwrap_or("support");
        let (cat_emoji, cat_label, cat_slug) = ticket_category_info(category_key);

        let subject = get_modal_input(modal, "ticket_subject")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Support Request")
            .to_string();
        let reason = get_modal_input(modal, "ticket_reason")
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("No reason provided")
            .to_string();

        let updated_cfg = state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.ticket_count += 1;
            })
            .await?;

        let ticket_name = format!("ticket-{cat_slug}-{:04}", updated_cfg.ticket_count);
        let bot_id = ctx.cache.current_user().id;

        let mut overwrites = vec![
            PermissionOverwrite {
                allow: Permissions::empty(),
                deny: Permissions::VIEW_CHANNEL,
                kind: PermissionOverwriteType::Role(guild_id.everyone_role()),
            },
            PermissionOverwrite {
                allow: Permissions::VIEW_CHANNEL
                    | Permissions::READ_MESSAGE_HISTORY
                    | Permissions::ATTACH_FILES,
                deny: Permissions::SEND_MESSAGES,
                kind: PermissionOverwriteType::Member(modal.user.id),
            },
            PermissionOverwrite {
                allow: Permissions::VIEW_CHANNEL
                    | Permissions::SEND_MESSAGES
                    | Permissions::EMBED_LINKS
                    | Permissions::ATTACH_FILES
                    | Permissions::MANAGE_CHANNELS
                    | Permissions::READ_MESSAGE_HISTORY,
                deny: Permissions::empty(),
                kind: PermissionOverwriteType::Member(bot_id),
            },
        ];

        if let Some(ref role_id_str) = updated_cfg.ticket_admin_role_id {
            if let Ok(rid_u64) = role_id_str.parse::<u64>() {
                if rid_u64 > 0 {
                    overwrites.push(PermissionOverwrite {
                        allow: Permissions::VIEW_CHANNEL
                            | Permissions::SEND_MESSAGES
                            | Permissions::READ_MESSAGE_HISTORY
                            | Permissions::ATTACH_FILES,
                        deny: Permissions::empty(),
                        kind: PermissionOverwriteType::Role(RoleId::new(rid_u64)),
                    });
                }
            }
        }

        let parent_id = updated_cfg
            .ticket_category_id
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&v| v > 0)
            .map(ChannelId::new)
            .filter(|cid| {
                ctx.cache
                    .guild(guild_id)
                    .and_then(|g| g.channels.get(cid).map(|c| c.kind == ChannelType::Category))
                    .unwrap_or(true)
            });

        let topic = format!("Ticket Owner: {} | Category: {cat_label}", modal.user.id);
        let mut ch_builder = CreateChannel::new(ticket_name.as_str())
            .kind(ChannelType::Text)
            .topic(topic)
            .permissions(overwrites);
        if let Some(pid) = parent_id {
            ch_builder = ch_builder.category(pid);
        }

        match guild_id.create_channel(&ctx.http, ch_builder).await {
            Ok(new_ticket_ch) => {
                let welcome_embed = CreateEmbed::new()
                    .color(0x5865F2)
                    .title(format!("{cat_emoji} {ticket_name}"))
                    .description(format!(
                        "**Opened by:** <@{}>\n*Please wait until a staff member accepts or claims your ticket to start chatting.*",
                        modal.user.id
                    ))
                    .fields([
                        ("📂 Category", format!("{cat_emoji} {cat_label}"), true),
                        ("📌 Subject", subject, true),
                        ("📝 Details", reason, false),
                    ])
                    .footer(CreateEmbedFooter::new(
                        "Staff can Accept, Claim, Reject, or Close this ticket below.",
                    ))
                    .timestamp(Timestamp::now());

                let action_row = CreateActionRow::Buttons(vec![
                    CreateButton::new("ticket_accept")
                        .emoji(ReactionType::Unicode("✅".to_string()))
                        .label("Accept")
                        .style(ButtonStyle::Success),
                    CreateButton::new("ticket_claim")
                        .emoji(ReactionType::Unicode("✋".to_string()))
                        .label("Claim")
                        .style(ButtonStyle::Primary),
                    CreateButton::new("ticket_reject")
                        .emoji(ReactionType::Unicode("❌".to_string()))
                        .label("Reject")
                        .style(ButtonStyle::Danger),
                    CreateButton::new("ticket_close_btn")
                        .emoji(ReactionType::Unicode("🔒".to_string()))
                        .label("Close")
                        .style(ButtonStyle::Secondary),
                ]);

                let ping_content = match updated_cfg.ticket_admin_role_id.as_deref() {
                    Some(rid) if !rid.is_empty() => format!("<@&{rid}>"),
                    _ => "Admin".to_string(),
                };

                let _ = new_ticket_ch
                    .id
                    .send_message(
                        &ctx.http,
                        CreateMessage::new()
                            .content(ping_content)
                            .embed(welcome_embed)
                            .components(vec![action_row]),
                    )
                    .await;

                edit_modal_embed(
                    ctx,
                    modal,
                    fixed_embed(
                        0x57F287,
                        format!("✅ Ticket created! Please go to <#{}>", new_ticket_ch.id),
                    ),
                )
                .await?;
            }
            Err(err) => {
                edit_modal_embed(
                    ctx,
                    modal,
                    fixed_embed(0xED4245, format!("❌ Failed to create ticket: {err}")),
                )
                .await?;
            }
        }
        return Ok(());
    }

    // ── Temp Voice Modals ────────────────────────────────────────────────────
    if !matches!(custom_id, "tv_modal_rename" | "tv_modal_limit") {
        return Ok(());
    }

    modal.defer_ephemeral(&ctx.http).await?;

    let voice_channel_id = member_voice_channel_id(ctx, guild_id, modal.user.id);
    let is_owner = match voice_channel_id {
        Some(vc_id) => state.temp_voice_channels.read().await.get(&vc_id) == Some(&modal.user.id),
        None => false,
    };

    if !is_owner {
        edit_modal_embed(
            ctx,
            modal,
            fixed_embed(
                0xED4245,
                "❌ Action failed: You must be the owner and inside the channel.",
            ),
        )
        .await?;
        return Ok(());
    }

    let vc_id = voice_channel_id.expect("checked");
    let uid_str = modal.user.id.to_string();

    if custom_id == "tv_modal_rename" {
        let name = get_modal_input(modal, "input_rename")
            .unwrap_or_default()
            .trim()
            .to_string();
        if name.is_empty() {
            edit_modal_embed(
                ctx,
                modal,
                fixed_embed(0xED4245, "❌ Channel name cannot be empty."),
            )
            .await?;
            return Ok(());
        }
        vc_id
            .edit(&ctx.http, EditChannel::new().name(name.as_str()))
            .await?;

        // Save room name to user's preset
        let saved_name = name.clone();
        let _ = state
            .db
            .update_guild_config(&guild_id_str, |c| {
                let preset = c.voice_presets.entry(uid_str).or_default();
                preset.name = Some(saved_name);
            })
            .await;

        edit_modal_embed(
            ctx,
            modal,
            fixed_embed(
                0x57F287,
                format!("✅ Channel renamed to **{name}** *(saved to your room preset)*!"),
            ),
        )
        .await?;
        return Ok(());
    }

    if custom_id == "tv_modal_limit" {
        let raw = get_modal_input(modal, "input_limit")
            .unwrap_or_default()
            .trim();
        let Ok(limit) = raw.parse::<u32>() else {
            edit_modal_embed(
                ctx,
                modal,
                fixed_embed(
                    0xED4245,
                    "❌ Please enter a valid number between **0 and 99**.",
                ),
            )
            .await?;
            return Ok(());
        };
        if limit > 99 {
            edit_modal_embed(
                ctx,
                modal,
                fixed_embed(
                    0xED4245,
                    "❌ Please enter a valid number between **0 and 99**.",
                ),
            )
            .await?;
            return Ok(());
        }

        vc_id
            .edit(&ctx.http, EditChannel::new().user_limit(limit))
            .await?;

        // Save user limit to user's preset
        let _ = state
            .db
            .update_guild_config(&guild_id_str, |c| {
                let preset = c.voice_presets.entry(uid_str).or_default();
                preset.user_limit = Some(limit);
            })
            .await;

        let display_limit = if limit == 0 {
            "Unlimited".to_string()
        } else {
            limit.to_string()
        };
        edit_modal_embed(
            ctx,
            modal,
            fixed_embed(
                0x57F287,
                format!(
                    "✅ User limit set to **{display_limit}** *(saved to your room preset)*."
                ),
            ),
        )
        .await?;
    }

    Ok(())
}
