use serenity::all::{
    CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption,
    CreateEmbed, Permissions, RoleId, Timestamp,
};

use crate::commands::{bot_highest_role_position, get_role, get_subcommand};
use crate::state::get_state;
use crate::utils::embed_utils::{fixed_embed, random_color, reply_cmd_embed, send_log};

pub fn register() -> CreateCommand {
    CreateCommand::new("autorole")
        .description("🏷️ Manage auto-role for new members")
        .default_member_permissions(Permissions::MANAGE_ROLES)
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "set",
                "🔧 Set a role to be automatically assigned to new members",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Role,
                    "role",
                    "The role to assign automatically",
                )
                .required(true),
            ),
        )
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "remove",
            "🗑️ Remove the auto-role configuration",
        ))
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "status",
            "📋 Show the current auto-role configuration",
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

    // ── set ──────────────────────────────────────────────────────────────────
    if sub == "set" {
        let Some(role) = get_role(sub_opts, "role") else {
            return Ok(());
        };

        if role.id == guild_id.everyone_role() {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, "❌ You cannot set `@everyone` as auto-role."),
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
                    "❌ That role is managed by an integration and cannot be assigned as auto-role.",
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
                        "❌ I cannot assign **{}** because it is at or above my highest role.\nMove my role higher in **Server Settings → Roles**.",
                        role.name
                    ),
                ),
                true,
            )
            .await?;
            return Ok(());
        }

        let role_id_str = role.id.to_string();
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.auto_role_id = Some(role_id_str.clone());
            })
            .await?;

        let embed = CreateEmbed::new()
            .color(0x57F287)
            .title("🏷️ Auto-Role Configured")
            .description(format!(
                "New members will now automatically receive <@&{}>.",
                role.id
            ))
            .fields([
                ("🎯 Role", format!("<@&{}> (`{}`)", role.id, role.id), true),
                ("🛡️ Set by", format!("<@{}>", interaction.user.id), true),
            ])
            .timestamp(Timestamp::now());

        send_log(ctx, guild_id, embed.clone()).await;
        reply_cmd_embed(ctx, interaction, embed, false).await?;
        return Ok(());
    }

    // ── remove ───────────────────────────────────────────────────────────────
    if sub == "remove" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let Some(old_role_id) = cfg.auto_role_id else {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, "❌ No auto-role is currently configured."),
                true,
            )
            .await?;
            return Ok(());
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
            .field("🛡️ Removed by", format!("<@{}>", interaction.user.id), true)
            .timestamp(Timestamp::now());

        send_log(ctx, guild_id, embed.clone()).await;
        reply_cmd_embed(ctx, interaction, embed, false).await?;
        return Ok(());
    }

    // ── status ───────────────────────────────────────────────────────────────
    if sub == "status" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let Some(role_id_str) = cfg.auto_role_id else {
            let embed = CreateEmbed::new()
                .color(random_color())
                .title("📋 Auto-Role Status")
                .description(
                    "⚠️ No auto-role is currently configured.\n\nUse `/autorole set <role>` to set one.",
                )
                .timestamp(Timestamp::now());
            reply_cmd_embed(ctx, interaction, embed, true).await?;
            return Ok(());
        };

        let parsed_role_id = role_id_str.parse::<u64>().ok().filter(|&v| v > 0).map(RoleId::new);
        let role_info = parsed_role_id.and_then(|rid| {
            ctx.cache.guild(guild_id).and_then(|g| {
                g.roles.get(&rid).map(|r| {
                    let member_count = g
                        .members
                        .values()
                        .filter(|m| m.roles.contains(&rid))
                        .count();
                    (r.clone(), member_count)
                })
            })
        });

        let bot_pos = bot_highest_role_position(ctx, guild_id).await;
        let can_assign = role_info
            .as_ref()
            .map(|(r, _)| bot_pos > r.position && !r.managed)
            .unwrap_or(false);

        let role_field = match &role_info {
            Some((r, _)) => format!("<@&{}> (`{}`)", r.id, r.id),
            None => format!("`{role_id_str}` *(deleted)*"),
        };

        let mut embed = CreateEmbed::new()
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
            .timestamp(Timestamp::now());

        if let Some((role, count)) = role_info {
            let color = if role.colour.0 != 0 {
                role.colour
            } else {
                random_color()
            };
            let hex_color = format!("#{:06x}", role.colour.0);
            embed = embed.color(color).fields([
                ("👥 Members", format!("`{count}` member(s) have this role"), true),
                ("🎨 Color", hex_color, true),
                ("📊 Position", format!("`{}`", role.position), true),
            ]);
        }

        reply_cmd_embed(ctx, interaction, embed, true).await?;
    }

    Ok(())
}
