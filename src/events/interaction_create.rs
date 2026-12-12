use regex::Regex;
use serenity::all::{
    ActionRowComponent, ButtonStyle, ChannelId, ChannelType, ComponentInteraction,
    ComponentInteractionDataKind, Context, CreateActionRow, CreateAttachment, CreateButton,
    CreateChannel, CreateEmbed, CreateEmbedFooter, CreateInputText, CreateInteractionResponse,
    CreateInteractionResponseFollowup, CreateInteractionResponseMessage, CreateMessage,
    CreateModal, CreateSelectMenu, CreateSelectMenuKind, EditChannel, EditInteractionResponse,
    EditMessage, GetMessages, GuildChannel, GuildId, InputTextStyle, Interaction, ModalInteraction,
    PermissionOverwrite, PermissionOverwriteType, Permissions, ReactionType, RoleId, Timestamp,
    User, UserId,
};

use crate::commands;
use crate::commands::moderation::giveaway::{build_giveaway_button, build_giveaway_embed};
use crate::db::GuildConfig;
use crate::state::get_state;
use crate::utils::embed_utils::{
    edit_modal_embed, fixed_embed, followup_component_embed, format_timestamp_ms,
    reply_component_embed, send_log,
};

// ── Ticket close + transcript helper ─────────────────────────────────────────

pub async fn handle_ticket_close(
    ctx: &Context,
    guild_id: GuildId,
    channel_id: ChannelId,
    closed_by: &User,
    close_reason: &str,
    cfg: &GuildConfig,
) {
    let channel_name = ctx
        .cache
        .guild(guild_id)
        .and_then(|g| g.channels.get(&channel_id).map(|c| c.name.clone()))
        .unwrap_or_else(|| format!("ticket-{channel_id}"));

    let _ = channel_id
        .send_message(
            &ctx.http,
            CreateMessage::new().embed(fixed_embed(
                0xFFA500,
                "⏳ Ticket is closing. Saving transcript...",
            )),
        )
        .await;

    // Generate plain text transcript
    match channel_id
        .messages(&ctx.http, GetMessages::new().limit(100))
        .await
    {
        Ok(mut messages) => {
            messages.sort_by_key(|m| (m.timestamp, m.id));

            let mut transcript = format!(
                "Transcript for {channel_name}\nClosed by: {}\nReason: {close_reason}\n\n",
                closed_by.tag()
            );

            for m in &messages {
                if m.author.bot {
                    continue;
                }
                let time = format_timestamp_ms(m.timestamp.unix_timestamp() * 1000);
                transcript.push_str(&format!("[{time}] {}: {}\n", m.author.tag(), m.content));
                if !m.attachments.is_empty() {
                    let urls: Vec<&str> = m.attachments.iter().map(|a| a.url.as_str()).collect();
                    transcript.push_str(&format!("  [Attachments: {}]\n", urls.join(", ")));
                }
            }

            if let Some(ref log_id_str) = cfg.ticket_log_channel_id {
                if let Ok(log_u64) = log_id_str.parse::<u64>() {
                    if log_u64 > 0 {
                        let attachment = CreateAttachment::bytes(
                            transcript.into_bytes(),
                            format!("{channel_name}-transcript.txt"),
                        );
                        let log_embed = CreateEmbed::new()
                            .color(0x5865F2)
                            .title("🎫 Ticket Closed")
                            .fields([
                                ("Channel", channel_name.clone(), true),
                                (
                                    "Closed By",
                                    format!("<@{}> ({})", closed_by.id, closed_by.tag()),
                                    true,
                                ),
                                ("Reason", close_reason.to_string(), false),
                            ])
                            .timestamp(Timestamp::now());

                        let _ = ChannelId::new(log_u64)
                            .send_message(
                                &ctx.http,
                                CreateMessage::new().embed(log_embed).add_file(attachment),
                            )
                            .await;
                    }
                }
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
                eprintln!(
                    "❌ Component error ({}): {err:?}",
                    comp.data.custom_id
                );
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

// ── Component Interactions (Buttons & User Select Menus) ─────────────────────

async fn handle_component(ctx: &Context, comp: &ComponentInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = comp.guild_id else {
        return Ok(());
    };

    match &comp.data.kind {
        ComponentInteractionDataKind::Button => handle_button(ctx, comp, guild_id).await,
        ComponentInteractionDataKind::UserSelect { values } => {
            handle_user_select(ctx, comp, guild_id, values).await
        }
        _ => Ok(()),
    }
}

async fn handle_button(
    ctx: &Context,
    comp: &ComponentInteraction,
    guild_id: GuildId,
) -> anyhow::Result<()> {
    let custom_id = comp.data.custom_id.as_str();
    let state = get_state(ctx).await;
    let guild_id_str = guild_id.to_string();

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
    if custom_id == "ticket_create" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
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

        let input = CreateInputText::new(InputTextStyle::Paragraph, "Reason", "ticket_reason")
            .placeholder("Why are you opening this ticket?")
            .required(true);
        let modal = CreateModal::new("ticket_modal_create", "🎫 Open Ticket")
            .components(vec![CreateActionRow::InputText(input)]);

        comp.create_response(&ctx.http, CreateInteractionResponse::Modal(modal))
            .await?;
        return Ok(());
    }

    if custom_id == "ticket_accept" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        if !is_ticket_admin(comp, &cfg) {
            reply_component_embed(ctx, comp, fixed_embed(0xED4245, "❌ Admin only."), true).await?;
            return Ok(());
        }

        let guild_ch = resolve_guild_channel(ctx, guild_id, comp.channel_id).await;
        let owner_re = Regex::new(r"Ticket Owner: (\d+)").expect("valid regex");
        let owner_id = guild_ch
            .as_ref()
            .and_then(|ch| ch.topic.as_deref())
            .and_then(|t| owner_re.captures(t))
            .and_then(|c| c[1].parse::<u64>().ok())
            .filter(|&v| v > 0)
            .map(UserId::new);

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

        let close_row = CreateActionRow::Buttons(vec![CreateButton::new("ticket_close_btn")
            .emoji(ReactionType::Unicode("🔒".to_string()))
            .label("Close Ticket")
            .style(ButtonStyle::Danger)]);

        let _ = comp
            .channel_id
            .edit_message(
                &ctx.http,
                comp.message.id,
                EditMessage::new().components(vec![close_row]),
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
    ];
    if !TV_BUTTONS.contains(&custom_id) {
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
    if matches!(action_name, "trust" | "kick" | "block" | "transfer") {
        let label = match action_name {
            "trust" => "👤 Select a user to Trust / Untrust",
            "kick" => "🦶 Select a user to Kick",
            "block" => "🚫 Select a user to Block / Unblock",
            "transfer" => "🔄 Select user for Ownership Transfer",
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
        "tv_rename" => {
            let input = CreateInputText::new(InputTextStyle::Short, "New Channel Name", "input_rename")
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
                                format!("✅ **{}** has been **untrusted**.", target_member.display_name()),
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
                                format!("✅ **{}** has been **unblocked**.", target_member.display_name()),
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

    // ── Ticket Create Modal ──────────────────────────────────────────────────
    if custom_id == "ticket_modal_create" {
        modal.defer_ephemeral(&ctx.http).await?;

        let reason = get_modal_input(modal, "ticket_reason")
            .unwrap_or("No reason provided")
            .to_string();

        let updated_cfg = state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.ticket_count += 1;
            })
            .await?;

        let ticket_name = format!("ticket-{:04}", updated_cfg.ticket_count);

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
        ];

        if let Some(ref role_id_str) = updated_cfg.ticket_admin_role_id {
            if let Ok(rid_u64) = role_id_str.parse::<u64>() {
                if rid_u64 > 0 {
                    overwrites.push(PermissionOverwrite {
                        allow: Permissions::VIEW_CHANNEL
                            | Permissions::SEND_MESSAGES
                            | Permissions::READ_MESSAGE_HISTORY,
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

        let mut ch_builder = CreateChannel::new(ticket_name.as_str())
            .kind(ChannelType::Text)
            .topic(format!("Ticket Owner: {}", modal.user.id))
            .permissions(overwrites);
        if let Some(pid) = parent_id {
            ch_builder = ch_builder.category(pid);
        }

        match guild_id.create_channel(&ctx.http, ch_builder).await {
            Ok(new_ticket_ch) => {
                let welcome_embed = CreateEmbed::new()
                    .color(0x5865F2)
                    .title(format!("🎫 {ticket_name}"))
                    .description(format!(
                        "**Ticket by** <@{}>\n\n**Reason:** {reason}\n\n*Please wait until a staff member accepts your ticket to start chatting.*",
                        modal.user.id
                    ))
                    .footer(CreateEmbedFooter::new(
                        "Staff can accept or reject this ticket below.",
                    ));

                let action_row = CreateActionRow::Buttons(vec![
                    CreateButton::new("ticket_accept")
                        .emoji(ReactionType::Unicode("✅".to_string()))
                        .label("Accept")
                        .style(ButtonStyle::Success),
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
        edit_modal_embed(
            ctx,
            modal,
            fixed_embed(0x57F287, format!("✅ Channel renamed to **{name}**!")),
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
        let display_limit = if limit == 0 {
            "Unlimited".to_string()
        } else {
            limit.to_string()
        };
        edit_modal_embed(
            ctx,
            modal,
            fixed_embed(0x57F287, format!("✅ User limit set to **{display_limit}**.")),
        )
        .await?;
    }

    Ok(())
}
