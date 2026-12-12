use std::collections::HashMap;

use rand::Rng;
use regex::Regex;
use serenity::all::{
    ButtonStyle, ChannelId, ChannelType, Colour, CommandInteraction, CommandOptionType, Context,
    CreateActionRow, CreateAutocompleteResponse, CreateButton, CreateCommand, CreateCommandOption,
    CreateEmbed, CreateEmbedFooter, CreateInteractionResponse, CreateMessage, EditMessage,
    MessageId, Permissions, Timestamp,
};

use crate::commands::{
    bot_highest_role_position, get_channel, get_role, get_str, get_subcommand,
};
use crate::db::{ReactionRoleItem, ReactionRolePanel};
use crate::state::get_state;
use crate::utils::embed_utils::{
    fixed_embed, parse_emoji, parse_hex_u32, random_color, reply_cmd_embed, truncate_chars,
};

pub fn style_str_to_u8(s: &str) -> u8 {
    match s {
        "blurple" => 1,
        "grey" => 2,
        "green" => 3,
        "red" => 4,
        _ => 2,
    }
}

fn style_from_u8(s: u8) -> ButtonStyle {
    match s {
        1 => ButtonStyle::Primary,
        3 => ButtonStyle::Success,
        4 => ButtonStyle::Danger,
        _ => ButtonStyle::Secondary,
    }
}

pub fn generate_panel_id(existing: &HashMap<String, ReactionRolePanel>) -> String {
    let mut rng = rand::thread_rng();
    loop {
        let num: u16 = rng.gen_range(1000..=9999);
        let id = format!("ID-{num}");
        if !existing.contains_key(&id) {
            return id;
        }
    }
}

pub fn replace_nl(input: &str) -> String {
    let re = Regex::new(r"(?i)\{nl\}").expect("valid regex");
    re.replace_all(input, "\n").into_owned()
}

pub fn build_button_rows(roles: &[ReactionRoleItem]) -> Vec<CreateActionRow> {
    let mut rows = Vec::new();
    for chunk in roles.chunks(5) {
        let mut buttons = Vec::with_capacity(chunk.len());
        for r in chunk {
            let mut btn = CreateButton::new(format!("rr_{}", r.role_id))
                .label(r.label.as_str())
                .style(style_from_u8(r.style));
            if let Some(ref emoji_str) = r.emoji {
                if let Some(reaction) = parse_emoji(emoji_str) {
                    btn = btn.emoji(reaction);
                }
            }
            buttons.push(btn);
        }
        rows.push(CreateActionRow::Buttons(buttons));
    }
    rows
}

pub fn build_panel_embed(panel: &ReactionRolePanel) -> CreateEmbed {
    let desc = if panel.description.is_empty() {
        "Click a button below to get or remove a role.".to_string()
    } else {
        panel.description.clone()
    };
    let color = if panel.color == 0 {
        0x5865F2
    } else {
        panel.color
    };

    CreateEmbed::new()
        .title(panel.title.as_str())
        .description(desc)
        .color(Colour::new(color))
        .footer(CreateEmbedFooter::new(format!(
            "🏷️ Click to toggle a role • {}",
            panel.panel_id
        )))
        .timestamp(Timestamp::now())
}

pub async fn refresh_panel(ctx: &Context, panel: &ReactionRolePanel) -> bool {
    let Ok(ch_u64) = panel.channel_id.parse::<u64>() else {
        return false;
    };
    let Some(ref msg_str) = panel.message_id else {
        return false;
    };
    let Ok(msg_u64) = msg_str.parse::<u64>() else {
        return false;
    };
    if ch_u64 == 0 || msg_u64 == 0 {
        return false;
    }

    let embed = build_panel_embed(panel);
    let rows = build_button_rows(&panel.roles);
    ChannelId::new(ch_u64)
        .edit_message(
            &ctx.http,
            MessageId::new(msg_u64),
            EditMessage::new().embed(embed).components(rows),
        )
        .await
        .is_ok()
}

pub fn register() -> CreateCommand {
    CreateCommand::new("reactionrole")
        .description("🏷️ Create button-based role panels")
        .default_member_permissions(Permissions::MANAGE_ROLES)
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "create",
                "📝 Create a new reaction-role panel",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Channel,
                    "channel",
                    "Channel to send the panel in",
                )
                .channel_types(vec![ChannelType::Text])
                .required(true),
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::String, "title", "Panel title")
                    .required(true)
                    .max_length(256),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "description",
                    "Panel description (supports {nl} for new line)",
                )
                .max_length(2048),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "color",
                    "Embed hex color (e.g. #5865F2)",
                )
                .max_length(7),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "add",
                "➕ Add a role button to an existing panel",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "panel_id",
                    "Panel ID (e.g. ID-1234)",
                )
                .required(true)
                .set_autocomplete(true),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Role,
                    "role",
                    "Role to assign/remove on click",
                )
                .required(true),
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::String, "label", "Button label text")
                    .required(true)
                    .max_length(80),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "emoji",
                    "Button emoji (e.g. 🎮 or custom emoji)",
                )
                .max_length(50),
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::String, "style", "Button color style")
                    .add_string_choice("🔵 Blurple", "blurple")
                    .add_string_choice("⚪ Grey", "grey")
                    .add_string_choice("🟢 Green", "green")
                    .add_string_choice("🔴 Red", "red"),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "remove",
                "➖ Remove a role button from a panel",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "panel_id",
                    "Panel ID (e.g. ID-1234)",
                )
                .required(true)
                .set_autocomplete(true),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Role,
                    "role",
                    "Role to remove from the panel",
                )
                .required(true),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "edit",
                "✏️ Edit a panel's title, description, or color",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "panel_id",
                    "Panel ID (e.g. ID-1234)",
                )
                .required(true)
                .set_autocomplete(true),
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::String, "title", "New title")
                    .max_length(256),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "description",
                    "New description (supports {nl} for new line)",
                )
                .max_length(2048),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "color",
                    "New embed hex color (e.g. #FF5733)",
                )
                .max_length(7),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "delete",
                "🗑️ Delete an entire reaction-role panel",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "panel_id",
                    "Panel ID (e.g. ID-1234)",
                )
                .required(true)
                .set_autocomplete(true),
            ),
        )
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "list",
            "📋 List all reaction-role panels in this server",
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
    let cfg = state.db.get_guild_config(&guild_id_str).await?;
    let mut panels = cfg.reaction_role_panels;

    // ── create ───────────────────────────────────────────────────────────────
    if sub == "create" {
        let Some(channel) = get_channel(sub_opts, "channel") else {
            return Ok(());
        };
        let title = get_str(sub_opts, "title").unwrap_or_default().to_string();
        let raw_desc = get_str(sub_opts, "description")
            .unwrap_or("Click a button below to get or remove a role.");
        let description = replace_nl(raw_desc);
        let color_str = get_str(sub_opts, "color");

        let color = if let Some(cs) = color_str {
            match parse_hex_u32(cs) {
                Some(parsed) => parsed,
                None => {
                    reply_cmd_embed(
                        ctx,
                        interaction,
                        fixed_embed(
                            0xED4245,
                            "❌ Invalid hex color. Use format like `#5865F2`.",
                        ),
                        true,
                    )
                    .await?;
                    return Ok(());
                }
            }
        } else {
            0x5865F2
        };

        let panel_id = generate_panel_id(&panels);
        let mut panel_data = ReactionRolePanel {
            panel_id: panel_id.clone(),
            channel_id: channel.id.to_string(),
            message_id: None,
            title,
            description,
            color,
            roles: Vec::new(),
        };

        let embed = build_panel_embed(&panel_data);
        let sent = channel
            .id
            .send_message(&ctx.http, CreateMessage::new().embed(embed).components(vec![]))
            .await?;

        panel_data.message_id = Some(sent.id.to_string());
        panels.insert(panel_id.clone(), panel_data);
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.reaction_role_panels = panels;
            })
            .await?;

        let reply_embed = CreateEmbed::new()
            .color(0x57F287)
            .title("✅ Panel Created")
            .description(format!(
                "Reaction-role panel has been created in <#{}>!\n\n**Panel ID:** `{panel_id}`\n\n**Next step:** Add roles using:\n`/reactionrole add panel_id:{panel_id} role:@Role label:ButtonText`",
                channel.id
            ))
            .timestamp(Timestamp::now());
        reply_cmd_embed(ctx, interaction, reply_embed, true).await?;
        return Ok(());
    }

    // ── add ──────────────────────────────────────────────────────────────────
    if sub == "add" {
        let panel_id_input = get_str(sub_opts, "panel_id").unwrap_or_default();
        let Some(role) = get_role(sub_opts, "role") else {
            return Ok(());
        };
        let label = get_str(sub_opts, "label").unwrap_or_default().to_string();
        let emoji = get_str(sub_opts, "emoji").map(|s| s.to_string());
        let style_str = get_str(sub_opts, "style").unwrap_or("grey");
        let style = style_str_to_u8(style_str);

        let key = panel_id_input.to_uppercase();
        if !panels.contains_key(&key) {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0xED4245,
                    format!(
                        "❌ Panel `{panel_id_input}` not found. Use `/reactionrole list` to see all panels."
                    ),
                ),
                true,
            )
            .await?;
            return Ok(());
        }

        if role.id == guild_id.everyone_role() {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0xED4245,
                    "❌ You cannot add `@everyone` as a reaction role.",
                ),
                true,
            )
            .await?;
            return Ok(());
        }
        if role.managed {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0xED4245,
                    "❌ That role is managed by an integration and cannot be used.",
                ),
                true,
            )
            .await?;
            return Ok(());
        }

        let bot_pos = bot_highest_role_position(ctx, guild_id).await;
        if bot_pos <= role.position {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0xED4245,
                    format!(
                        "❌ I cannot assign **{}** because it is at or above my highest role.",
                        role.name
                    ),
                ),
                true,
            )
            .await?;
            return Ok(());
        }

        let role_id_str = role.id.to_string();
        {
            let panel = panels.get_mut(&key).expect("checked exists");
            if panel.roles.len() >= 25 {
                reply_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(
                        0xED4245,
                        "❌ This panel already has the maximum of 25 role buttons.",
                    ),
                    true,
                )
                .await?;
                return Ok(());
            }
            if panel.roles.iter().any(|r| r.role_id == role_id_str) {
                reply_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(0xED4245, format!("❌ <@&{}> is already on this panel.", role.id)),
                    true,
                )
                .await?;
                return Ok(());
            }

            panel.roles.push(ReactionRoleItem {
                role_id: role_id_str,
                label: label.clone(),
                emoji: emoji.clone(),
                style,
            });
        }

        let panel_snapshot = panels.get(&key).cloned().expect("checked exists");
        let total_roles = panel_snapshot.roles.len();
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.reaction_role_panels = panels;
            })
            .await?;

        let refreshed = refresh_panel(ctx, &panel_snapshot).await;

        let embed = CreateEmbed::new()
            .color(0x57F287)
            .title("➕ Role Button Added")
            .description(format!(
                "{} **{}** → <@&{}>",
                emoji.as_deref().unwrap_or("🏷️"),
                label,
                role.id
            ))
            .fields([
                ("📝 Panel", format!("`{key}`"), true),
                ("🎯 Total Roles", format!("`{total_roles}` / 25"), true),
                (
                    "🔄 Refreshed",
                    if refreshed {
                        "`Yes`".to_string()
                    } else {
                        "`Failed — check if the message still exists`".to_string()
                    },
                    false,
                ),
            ])
            .timestamp(Timestamp::now());
        reply_cmd_embed(ctx, interaction, embed, true).await?;
        return Ok(());
    }

    // ── remove ───────────────────────────────────────────────────────────────
    if sub == "remove" {
        let panel_id_input = get_str(sub_opts, "panel_id").unwrap_or_default();
        let Some(role) = get_role(sub_opts, "role") else {
            return Ok(());
        };
        let key = panel_id_input.to_uppercase();
        let role_id_str = role.id.to_string();

        let Some(panel) = panels.get_mut(&key) else {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, format!("❌ Panel `{panel_id_input}` not found.")),
                true,
            )
            .await?;
            return Ok(());
        };

        let Some(idx) = panel.roles.iter().position(|r| r.role_id == role_id_str) else {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, format!("❌ <@&{}> is not on this panel.", role.id)),
                true,
            )
            .await?;
            return Ok(());
        };

        panel.roles.remove(idx);
        let remaining = panel.roles.len();
        let panel_snapshot = panel.clone();

        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.reaction_role_panels = panels;
            })
            .await?;

        let refreshed = refresh_panel(ctx, &panel_snapshot).await;

        let embed = CreateEmbed::new()
            .color(random_color())
            .title("➖ Role Button Removed")
            .description(format!("Removed <@&{}> from panel `{key}`.", role.id))
            .fields([
                ("🎯 Remaining", format!("`{remaining}` role(s)"), true),
                (
                    "🔄 Refreshed",
                    if refreshed { "`Yes`" } else { "`Failed`" }.to_string(),
                    true,
                ),
            ])
            .timestamp(Timestamp::now());
        reply_cmd_embed(ctx, interaction, embed, true).await?;
        return Ok(());
    }

    // ── edit ─────────────────────────────────────────────────────────────────
    if sub == "edit" {
        let panel_id_input = get_str(sub_opts, "panel_id").unwrap_or_default();
        let new_title = get_str(sub_opts, "title").map(|s| s.to_string());
        let new_desc = get_str(sub_opts, "description").map(replace_nl);
        let color_str = get_str(sub_opts, "color");
        let key = panel_id_input.to_uppercase();

        let Some(panel) = panels.get_mut(&key) else {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, format!("❌ Panel `{panel_id_input}` not found.")),
                true,
            )
            .await?;
            return Ok(());
        };

        if new_title.is_none() && new_desc.is_none() && color_str.is_none() {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0xED4245,
                    "❌ Please provide at least one field to edit (`title`, `description`, or `color`).",
                ),
                true,
            )
            .await?;
            return Ok(());
        }

        let mut changes = Vec::new();
        if let Some(t) = new_title {
            panel.title = t.clone();
            changes.push(format!("📝 **Title** → {t}"));
        }
        if let Some(d) = new_desc {
            panel.description = d;
            changes.push("📄 **Description** → updated".to_string());
        }
        if let Some(cs) = color_str {
            let Some(parsed) = parse_hex_u32(cs) else {
                reply_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(
                        0xED4245,
                        "❌ Invalid hex color. Use format like `#FF5733`.",
                    ),
                    true,
                )
                .await?;
                return Ok(());
            };
            panel.color = parsed;
            changes.push(format!("🎨 **Color** → `{cs}`"));
        }

        let panel_snapshot = panel.clone();
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.reaction_role_panels = panels;
            })
            .await?;

        let refreshed = refresh_panel(ctx, &panel_snapshot).await;

        let embed_color = if panel_snapshot.color != 0 {
            Colour::new(panel_snapshot.color)
        } else {
            random_color()
        };

        let embed = CreateEmbed::new()
            .color(embed_color)
            .title("✏️ Panel Updated")
            .description(format!(
                "Panel `{key}` has been updated:\n\n{}",
                changes.join("\n")
            ))
            .field(
                "🔄 Refreshed",
                if refreshed {
                    "`Yes`"
                } else {
                    "`Failed — check if the message still exists`"
                },
                false,
            )
            .timestamp(Timestamp::now());
        reply_cmd_embed(ctx, interaction, embed, true).await?;
        return Ok(());
    }

    // ── delete ───────────────────────────────────────────────────────────────
    if sub == "delete" {
        let panel_id_input = get_str(sub_opts, "panel_id").unwrap_or_default();
        let key = panel_id_input.to_uppercase();

        let Some(panel) = panels.remove(&key) else {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, format!("❌ Panel `{panel_id_input}` not found.")),
                true,
            )
            .await?;
            return Ok(());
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

        let embed = CreateEmbed::new()
            .color(0xED4245)
            .title("🗑️ Panel Deleted")
            .description(format!("Panel `{key}` has been deleted."))
            .timestamp(Timestamp::now());
        reply_cmd_embed(ctx, interaction, embed, true).await?;
        return Ok(());
    }

    // ── list ─────────────────────────────────────────────────────────────────
    if sub == "list" {
        if panels.is_empty() {
            let embed = CreateEmbed::new()
                .color(random_color())
                .title("📋 Reaction-Role Panels")
                .description(
                    "No panels configured yet.\n\nUse `/reactionrole create` to get started!",
                )
                .timestamp(Timestamp::now());
            reply_cmd_embed(ctx, interaction, embed, true).await?;
            return Ok(());
        }

        let mut entries: Vec<_> = panels.iter().collect();
        entries.sort_by(|(a, _), (b, _)| a.cmp(b));

        let desc = entries
            .iter()
            .enumerate()
            .map(|(i, (panel_id, panel))| {
                let roles_list = if panel.roles.is_empty() {
                    "*No roles added yet*".to_string()
                } else {
                    panel
                        .roles
                        .iter()
                        .map(|r| {
                            format!(
                                "{} {} → <@&{}>",
                                r.emoji.as_deref().unwrap_or("🏷️"),
                                r.label,
                                r.role_id
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                let color_hex = if panel.color == 0 {
                    0x5865F2
                } else {
                    panel.color
                };
                format!(
                    "**{}. {}** — `{panel_id}`\n📺 <#{}> • 🎨 `#{:06x}`\n{}",
                    i + 1,
                    panel.title,
                    panel.channel_id,
                    color_hex,
                    roles_list
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n");

        let embed = CreateEmbed::new()
            .color(random_color())
            .title("📋 Reaction-Role Panels")
            .description(desc)
            .footer(CreateEmbedFooter::new(format!("{} panel(s)", entries.len())))
            .timestamp(Timestamp::now());
        reply_cmd_embed(ctx, interaction, embed, true).await?;
    }

    Ok(())
}

pub async fn autocomplete(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = interaction.guild_id else {
        return Ok(());
    };
    let focused = interaction
        .data
        .autocomplete()
        .map(|a| a.value.to_uppercase())
        .unwrap_or_default();

    let state = get_state(ctx).await;
    let cfg = state.db.get_guild_config(&guild_id.to_string()).await?;

    let mut resp = CreateAutocompleteResponse::new();
    let mut count = 0usize;
    for (id, panel) in &cfg.reaction_role_panels {
        let name = truncate_chars(&format!("{id} — {}", panel.title), 100);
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
