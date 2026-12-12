use serenity::all::{
    ChannelId, ChannelType, CommandInteraction, CommandOptionType, Context, CreateActionRow,
    CreateChannel, CreateCommand, CreateCommandOption, CreateEmbed, CreateEmbedFooter,
    CreateMessage, CreateSelectMenu, CreateSelectMenuKind, CreateSelectMenuOption,
    PermissionOverwrite, PermissionOverwriteType, Permissions, ReactionType, RoleId,
};

use crate::commands::{get_channel, get_role, get_subcommand, get_user};
use crate::state::get_state;
use crate::utils::embed_utils::{edit_cmd_embed, fixed_embed, reply_cmd_embed};

/// Returns `(emoji, display_label, channel_slug)` for a ticket category key.
pub fn ticket_category_info(key: &str) -> (&'static str, &'static str, &'static str) {
    match key {
        "support" => ("🛠️", "General Support", "support"),
        "report" => ("🚨", "Report User / Issue", "report"),
        "partnership" => ("🤝", "Partnership / Promo", "partner"),
        "other" => ("💬", "Other Inquiry", "other"),
        _ => ("🎫", "General Support", "support"),
    }
}

pub fn build_ticket_panel_embed() -> CreateEmbed {
    CreateEmbed::new()
        .color(0x5865F2)
        .title("🎫 Support Tickets")
        .description(
            "Select a **category** from the dropdown menu below to open a private support ticket.\n\n\
            🛠️ **General Support** — Questions, server help, or technical issues\n\
            🚨 **Report User / Issue** — Report rule breakers, scams, or bugs\n\
            🤝 **Partnership / Promo** — Server partnerships & collaborations\n\
            💬 **Other Inquiry** — Anything else you need staff assistance with",
        )
        .footer(CreateEmbedFooter::new(
            "Our support team will claim and assist your ticket shortly.",
        ))
}

pub fn build_ticket_panel_components() -> Vec<CreateActionRow> {
    let options = vec![
        CreateSelectMenuOption::new("General Support", "support")
            .description("Questions, server help, or technical issues")
            .emoji(ReactionType::Unicode("🛠️".to_string())),
        CreateSelectMenuOption::new("Report User / Issue", "report")
            .description("Report rule breakers, scams, or bugs")
            .emoji(ReactionType::Unicode("🚨".to_string())),
        CreateSelectMenuOption::new("Partnership / Promo", "partnership")
            .description("Collaborations, sponsorships, or promotions")
            .emoji(ReactionType::Unicode("🤝".to_string())),
        CreateSelectMenuOption::new("Other Inquiry", "other")
            .description("Anything else you need help with")
            .emoji(ReactionType::Unicode("💬".to_string())),
    ];

    let select = CreateSelectMenu::new(
        "ticket_category_select",
        CreateSelectMenuKind::String { options },
    )
    .placeholder("🎫 Select a ticket category...");

    vec![CreateActionRow::SelectMenu(select)]
}

pub fn build_ticket_panel_message() -> CreateMessage {
    CreateMessage::new()
        .embed(build_ticket_panel_embed())
        .components(build_ticket_panel_components())
}

pub fn register() -> CreateCommand {
    CreateCommand::new("ticket")
        .description("🎫 Management commands for the ticket system")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "setup",
                "[Admin] Set up the ticket system",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Channel,
                    "logs",
                    "Channel to log closed tickets (HTML Transcripts)",
                )
                .channel_types(vec![ChannelType::Text])
                .required(false),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Role,
                    "role",
                    "Role that manages tickets (Support team)",
                )
                .required(false),
            ),
        )
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "panel",
            "[Admin] Resend the ticket opening panel",
        ))
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "add",
                "Add a user to the current ticket",
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::User, "user", "User to add")
                    .required(true),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "remove",
                "Remove a user from the current ticket",
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::User, "user", "User to remove")
                    .required(true),
            ),
        )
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

    let member = interaction.member.as_deref();
    let is_guild_admin = member
        .and_then(|m| m.permissions)
        .map(|p| p.administrator())
        .unwrap_or(false);

    let state = get_state(ctx).await;
    let guild_id_str = guild_id.to_string();

    // ── /ticket setup ────────────────────────────────────────────────────────
    if sub == "setup" {
        interaction.defer_ephemeral(&ctx.http).await?;

        if !is_guild_admin {
            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, "❌ **Admin Only:** You lack permission."),
            )
            .await?;
            return Ok(());
        }

        let log_ch = get_channel(sub_opts, "logs");
        let admin_role = get_role(sub_opts, "role");

        let cfg = state.db.get_guild_config(&guild_id_str).await?;

        // Cleanup old panel channel if it exists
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

        // Reuse existing category if still present, else create a new one
        let existing_category_id = cfg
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

        let category_id = match existing_category_id {
            Some(cid) => cid,
            None => {
                match guild_id
                    .create_channel(
                        &ctx.http,
                        CreateChannel::new("🎫 Support Tickets").kind(ChannelType::Category),
                    )
                    .await
                {
                    Ok(cat) => cat.id,
                    Err(err) => {
                        edit_cmd_embed(
                            ctx,
                            interaction,
                            fixed_embed(0xED4245, format!("❌ Failed to run setup: {err}")),
                        )
                        .await?;
                        return Ok(());
                    }
                }
            }
        };

        let bot_id = ctx.cache.current_user().id;
        let overwrites = vec![
            PermissionOverwrite {
                allow: Permissions::VIEW_CHANNEL | Permissions::READ_MESSAGE_HISTORY,
                deny: Permissions::SEND_MESSAGES,
                kind: PermissionOverwriteType::Role(guild_id.everyone_role()),
            },
            PermissionOverwrite {
                allow: Permissions::VIEW_CHANNEL
                    | Permissions::SEND_MESSAGES
                    | Permissions::EMBED_LINKS
                    | Permissions::ATTACH_FILES
                    | Permissions::READ_MESSAGE_HISTORY,
                deny: Permissions::empty(),
                kind: PermissionOverwriteType::Member(bot_id),
            },
        ];

        let panel_ch = match guild_id
            .create_channel(
                &ctx.http,
                CreateChannel::new("🎫・ticket")
                    .kind(ChannelType::Text)
                    .category(category_id)
                    .permissions(overwrites),
            )
            .await
        {
            Ok(ch) => ch,
            Err(err) => {
                edit_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(0xED4245, format!("❌ Failed to run setup: {err}")),
                )
                .await?;
                return Ok(());
            }
        };

        let panel_id_str = panel_ch.id.to_string();
        let cat_id_str = category_id.to_string();
        let log_id_opt = log_ch.map(|c| c.id.to_string());
        let role_id_opt = admin_role.map(|r| r.id.to_string());

        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.ticket_panel_channel_id = Some(panel_id_str);
                c.ticket_category_id = Some(cat_id_str);
                c.ticket_log_channel_id = log_id_opt;
                c.ticket_admin_role_id = role_id_opt;
            })
            .await?;

        if let Err(err) = panel_ch
            .id
            .send_message(&ctx.http, build_ticket_panel_message())
            .await
        {
            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, format!("❌ Failed to run setup: {err}")),
            )
            .await?;
            return Ok(());
        }

        let summary_embed = CreateEmbed::new()
            .color(0x57F287)
            .title("✅ Ticket System Set Up!")
            .fields([
                ("💬 Panel Channel", format!("<#{}>", panel_ch.id), true),
                ("📁 Category", format!("<#{category_id}>"), true),
                (
                    "📜 Log Channel",
                    log_ch
                        .map(|c| format!("<#{}>", c.id))
                        .unwrap_or_else(|| "None".to_string()),
                    true,
                ),
                (
                    "🛡️ Role",
                    admin_role
                        .map(|r| format!("<@&{}>", r.id))
                        .unwrap_or_else(|| "None".to_string()),
                    true,
                ),
            ]);

        let _ = edit_cmd_embed(ctx, interaction, summary_embed).await;
        return Ok(());
    }

    // ── /ticket panel ────────────────────────────────────────────────────────
    if sub == "panel" {
        interaction.defer_ephemeral(&ctx.http).await?;

        if !is_guild_admin {
            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, "❌ **Admin Only:** You lack permission."),
            )
            .await?;
            return Ok(());
        }

        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let Some(ref panel_id_str) = cfg.ticket_panel_channel_id else {
            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0xED4245,
                    "❌ Ticket system has not been set up. Use `/ticket setup` first.",
                ),
            )
            .await?;
            return Ok(());
        };

        let panel_channel_id = panel_id_str
            .parse::<u64>()
            .ok()
            .filter(|&v| v > 0)
            .map(ChannelId::new);

        let exists = panel_channel_id
            .and_then(|cid| ctx.cache.guild(guild_id).map(|g| g.channels.contains_key(&cid)))
            .unwrap_or(false);

        let Some(panel_cid) = panel_channel_id.filter(|_| exists) else {
            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0xED4245,
                    "❌ The configured panel channel no longer exists. Please run `/ticket setup` again.",
                ),
            )
            .await?;
            return Ok(());
        };

        match panel_cid
            .send_message(&ctx.http, build_ticket_panel_message())
            .await
        {
            Ok(_) => {
                edit_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(0x57F287, "✅ Panel resent successfully!"),
                )
                .await?;
            }
            Err(err) => {
                edit_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(0xED4245, format!("❌ Failed to resend panel: {err}")),
                )
                .await?;
            }
        }
        return Ok(());
    }

    // ── /ticket add & /ticket remove ─────────────────────────────────────────
    if sub == "add" || sub == "remove" {
        interaction.defer_ephemeral(&ctx.http).await?;

        let cfg = state.db.get_guild_config(&guild_id_str).await?;

        let guild_ch = match ctx
            .cache
            .guild(guild_id)
            .and_then(|g| g.channels.get(&interaction.channel_id).cloned())
        {
            Some(ch) => Some(ch),
            None => interaction
                .channel_id
                .to_channel(&ctx.http)
                .await
                .ok()
                .and_then(|c| c.guild()),
        };

        let Some(channel) = guild_ch else {
            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, "❌ Could not resolve this channel."),
            )
            .await?;
            return Ok(());
        };

        let expected_cat_id = cfg
            .ticket_category_id
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&v| v > 0)
            .map(ChannelId::new);

        let is_ticket =
            channel.name.starts_with("ticket-") && channel.parent_id == expected_cat_id;
        if !is_ticket {
            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0xED4245,
                    "❌ This command can only be used inside a ticket channel.",
                ),
            )
            .await?;
            return Ok(());
        }

        let has_admin_role = cfg
            .ticket_admin_role_id
            .as_deref()
            .and_then(|s| s.parse::<u64>().ok())
            .filter(|&v| v > 0)
            .map(RoleId::new)
            .map(|rid| member.map(|m| m.roles.contains(&rid)).unwrap_or(false))
            .unwrap_or(false);
        let is_admin = is_guild_admin || has_admin_role;

        let channel_topic = channel.topic.as_deref().unwrap_or("");
        let is_owner = channel_topic.contains(&format!("Ticket Owner: {}", interaction.user.id));

        if !is_admin && !is_owner {
            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0xED4245,
                    "❌ You do not have permission to manage this ticket.",
                ),
            )
            .await?;
            return Ok(());
        }

        let Some((target_user, _)) = get_user(sub_opts, "user") else {
            return Ok(());
        };

        if sub == "add" {
            let overwrite = PermissionOverwrite {
                allow: Permissions::VIEW_CHANNEL
                    | Permissions::SEND_MESSAGES
                    | Permissions::READ_MESSAGE_HISTORY
                    | Permissions::ATTACH_FILES
                    | Permissions::EMBED_LINKS,
                deny: Permissions::empty(),
                kind: PermissionOverwriteType::Member(target_user.id),
            };
            match channel.create_permission(&ctx.http, overwrite).await {
                Ok(_) => {
                    let _ = channel
                        .id
                        .send_message(
                            &ctx.http,
                            CreateMessage::new().embed(fixed_embed(
                                0x57F287,
                                format!(
                                    "✅ <@{}> has been added to the ticket by <@{}>.",
                                    target_user.id, interaction.user.id
                                ),
                            )),
                        )
                        .await;
                    edit_cmd_embed(ctx, interaction, fixed_embed(0x57F287, "User added.")).await?;
                }
                Err(err) => {
                    edit_cmd_embed(
                        ctx,
                        interaction,
                        fixed_embed(0xED4245, format!("❌ Failed to add user: {err}")),
                    )
                    .await?;
                }
            }
            return Ok(());
        }

        if sub == "remove" {
            if channel_topic.contains(&format!("Ticket Owner: {}", target_user.id)) {
                edit_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(0xED4245, "❌ You cannot remove the ticket owner."),
                )
                .await?;
                return Ok(());
            }
            match channel
                .delete_permission(&ctx.http, PermissionOverwriteType::Member(target_user.id))
                .await
            {
                Ok(_) => {
                    let _ = channel
                        .id
                        .send_message(
                            &ctx.http,
                            CreateMessage::new().embed(fixed_embed(
                                0xFFA500,
                                format!(
                                    "🗑️ <@{}> has been removed from the ticket by <@{}>.",
                                    target_user.id, interaction.user.id
                                ),
                            )),
                        )
                        .await;
                    edit_cmd_embed(ctx, interaction, fixed_embed(0x57F287, "User removed.")).await?;
                }
                Err(err) => {
                    edit_cmd_embed(
                        ctx,
                        interaction,
                        fixed_embed(0xED4245, format!("❌ Failed to remove user: {err}")),
                    )
                    .await?;
                }
            }
        }
    }

    Ok(())
}
