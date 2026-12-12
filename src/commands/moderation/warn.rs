use serenity::all::{
    CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption,
    CreateEmbed, CreateEmbedFooter, CreateMessage, Permissions, Timestamp,
};

use crate::commands::{get_guild_meta, get_int, get_str, get_subcommand, get_user};
use crate::state::get_state;
use crate::utils::embed_utils::{fixed_embed, random_color, reply_cmd_embed, send_log};

pub fn register() -> CreateCommand {
    CreateCommand::new("warn")
        .description("⚠️ Manage user warnings")
        .default_member_permissions(Permissions::MODERATE_MEMBERS)
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "add",
                "➕ Add a warning to a user",
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::User, "user", "User to warn")
                    .required(true),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "reason",
                    "Reason for the warning",
                )
                .required(true)
                .min_length(1)
                .max_length(500),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "list",
                "📋 List all warnings of a user",
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::User, "user", "User to check")
                    .required(true),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "remove",
                "🗑️ Remove a specific warning by number",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::User,
                    "user",
                    "User whose warning to remove",
                )
                .required(true),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Integer,
                    "number",
                    "Warning number to remove (see /warn list)",
                )
                .required(true)
                .min_int_value(1),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "clear",
                "🧹 Clear all warnings for a user",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::User,
                    "user",
                    "User to clear warnings for",
                )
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

    let Some((target_user, _)) = get_user(sub_opts, "user") else {
        reply_cmd_embed(
            ctx,
            interaction,
            fixed_embed(0xED4245, "❌ User not found in this server."),
            true,
        )
        .await?;
        return Ok(());
    };

    let Ok(target) = guild_id.member(&ctx.http, target_user.id).await else {
        reply_cmd_embed(
            ctx,
            interaction,
            fixed_embed(0xED4245, "❌ User not found in this server."),
            true,
        )
        .await?;
        return Ok(());
    };

    let state = get_state(ctx).await;
    let guild_id_str = guild_id.to_string();
    let target_id_str = target.user.id.to_string();

    // ── add ──────────────────────────────────────────────────────────────────
    if sub == "add" {
        let reason = get_str(sub_opts, "reason").unwrap_or("No reason provided");
        if target.user.bot {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, "❌ You cannot warn a bot."),
                true,
            )
            .await?;
            return Ok(());
        }
        if target.user.id == interaction.user.id {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, "❌ You cannot warn yourself."),
                true,
            )
            .await?;
            return Ok(());
        }

        state
            .db
            .add_warning(
                &guild_id_str,
                &target_id_str,
                reason,
                &interaction.user.id.to_string(),
                &interaction.user.tag(),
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
                ("🛡️ Moderator", format!("<@{}>", interaction.user.id), false),
                ("📊 Total Warnings", warnings.len().to_string(), false),
                ("📝 Reason", reason.to_string(), false),
            ])
            .timestamp(Timestamp::now());

        send_log(ctx, guild_id, embed.clone()).await;

        let (guild_name, _, _) = get_guild_meta(ctx, guild_id).await;
        let _ = target
            .user
            .direct_message(
                &ctx.http,
                CreateMessage::new().content(format!(
                    "⚠️ You received a warning in **{guild_name}**!\n📝 Reason: {reason}\n📊 Total warnings: {}",
                    warnings.len()
                )),
            )
            .await;

        reply_cmd_embed(ctx, interaction, embed, false).await?;
        return Ok(());
    }

    // ── list ─────────────────────────────────────────────────────────────────
    if sub == "list" {
        let list = state.db.get_warnings(&guild_id_str, &target_id_str).await?;
        if list.is_empty() {
            reply_cmd_embed(
                ctx,
                interaction,
                CreateEmbed::new()
                    .color(random_color())
                    .description(format!("✅ **{}** has no warnings.", target.display_name())),
                true,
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

        let embed = CreateEmbed::new()
            .color(0xFEE75C)
            .title(format!("📋 Warnings — {}", target.user.tag()))
            .thumbnail(target.user.face())
            .description(desc)
            .footer(CreateEmbedFooter::new(format!(
                "Total: {} warning(s)",
                list.len()
            )));

        reply_cmd_embed(ctx, interaction, embed, true).await?;
        return Ok(());
    }

    // ── remove ───────────────────────────────────────────────────────────────
    if sub == "remove" {
        let number = get_int(sub_opts, "number").unwrap_or(1);
        let list = state.db.get_warnings(&guild_id_str, &target_id_str).await?;
        if list.is_empty() {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0xED4245,
                    format!("❌ **{}** has no warnings.", target.display_name()),
                ),
                true,
            )
            .await?;
            return Ok(());
        }

        let index = (number - 1) as usize;
        if number < 1 || index >= list.len() {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0xED4245,
                    format!(
                        "❌ Warning #{number} does not exist. This user has **{}** warning(s).",
                        list.len()
                    ),
                ),
                true,
            )
            .await?;
            return Ok(());
        }

        let removed = &list[index];
        state
            .db
            .remove_warning(&guild_id_str, &target_id_str, index)
            .await?;

        let remaining = list.len() - 1;
        let log_embed = CreateEmbed::new()
            .color(0x57F287)
            .title("🗑️ Warning Removed")
            .thumbnail(target.user.face())
            .fields([
                (
                    "👤 User",
                    format!("<@{}> ({})", target.user.id, target.user.tag()),
                    false,
                ),
                ("🛡️ Moderator", format!("<@{}>", interaction.user.id), false),
                ("📝 Removed", removed.reason.clone(), false),
                ("📊 Remaining", format!("{remaining} warning(s)"), false),
            ])
            .timestamp(Timestamp::now());
        send_log(ctx, guild_id, log_embed).await;

        reply_cmd_embed(
            ctx,
            interaction,
            CreateEmbed::new().color(random_color()).description(format!(
                "✅ Removed warning **#{number}** from **{}**.\n📝 \"{}\"\nThey now have **{remaining}** warning(s).",
                target.display_name(),
                removed.reason
            )),
            true,
        )
        .await?;
        return Ok(());
    }

    // ── clear ────────────────────────────────────────────────────────────────
    if sub == "clear" {
        let had = state
            .db
            .clear_warnings(&guild_id_str, &target_id_str)
            .await?;

        let log_embed = CreateEmbed::new()
            .color(0xED4245)
            .title("🧹 All Warnings Cleared")
            .thumbnail(target.user.face())
            .fields([
                (
                    "👤 User",
                    format!("<@{}> ({})", target.user.id, target.user.tag()),
                    false,
                ),
                ("🛡️ Moderator", format!("<@{}>", interaction.user.id), false),
                ("🗑️ Removed", format!("{had} warning(s)"), false),
            ])
            .timestamp(Timestamp::now());
        send_log(ctx, guild_id, log_embed).await;

        reply_cmd_embed(
            ctx,
            interaction,
            CreateEmbed::new().color(random_color()).description(format!(
                "✅ Cleared **{had}** warning(s) from **{}**.",
                target.display_name()
            )),
            true,
        )
        .await?;
    }

    Ok(())
}
