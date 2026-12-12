use serenity::all::{
    CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption,
    CreateEmbed, Timestamp,
};

use crate::commands::{get_str, get_subcommand};
use crate::db::DEFAULT_PREFIX;
use crate::state::get_state;
use crate::utils::embed_utils::{fixed_embed, random_color, reply_cmd_embed, send_log};

pub fn validate_prefix(raw: &str) -> Result<String, &'static str> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("❌ Prefix cannot be empty.");
    }
    if trimmed.chars().count() > 10 {
        return Err("❌ Prefix must be **10 characters** or fewer.");
    }
    if trimmed.chars().any(char::is_whitespace) {
        return Err("❌ Prefix cannot contain spaces.");
    }
    Ok(trimmed.to_string())
}

pub fn register() -> CreateCommand {
    CreateCommand::new("prefix")
        .description("⚙️ View or change the bot's prefix for this server")
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "show",
            "📋 Show the current server prefix",
        ))
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "set",
                "✏️ [Manage Server] Set a custom prefix for this server",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "new_prefix",
                    "New prefix (e.g. ?, ., m! — max 10 chars, no spaces)",
                )
                .required(true)
                .min_length(1)
                .max_length(10),
            ),
        )
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "reset",
            "♻️ [Manage Server] Reset server prefix back to default (!)",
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
    let bot_id = ctx.cache.current_user().id;

    if sub == "show" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let current = cfg.effective_prefix();
        let embed = CreateEmbed::new()
            .color(random_color())
            .title("⚙️ Server Prefix")
            .description(format!(
                "Current prefix for this server is `{current}`.\n\n**Examples:** `{current}help`, `<@{bot_id}> prefix ?`, `<@{bot_id}> prefix reset`"
            ))
            .timestamp(Timestamp::now());
        reply_cmd_embed(ctx, interaction, embed, true).await?;
        return Ok(());
    }

    // set & reset require Manage Server or Administrator
    let can_manage = interaction
        .member
        .as_deref()
        .and_then(|m| m.permissions)
        .map(|p| p.manage_guild() || p.administrator())
        .unwrap_or(false);

    if !can_manage {
        reply_cmd_embed(
            ctx,
            interaction,
            fixed_embed(
                0xED4245,
                "❌ You need the **Manage Server** permission to change the prefix.",
            ),
            true,
        )
        .await?;
        return Ok(());
    }

    if sub == "set" {
        let raw = get_str(sub_opts, "new_prefix").unwrap_or_default();
        let new_prefix = match validate_prefix(raw) {
            Ok(p) => p,
            Err(msg) => {
                reply_cmd_embed(ctx, interaction, fixed_embed(0xED4245, msg), true).await?;
                return Ok(());
            }
        };

        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.prefix = Some(new_prefix.clone());
            })
            .await?;

        let embed = CreateEmbed::new()
            .color(0x57F287)
            .title("✅ Prefix Updated")
            .description(format!(
                "Server prefix has been changed to `{new_prefix}`.\nTry `{new_prefix}help` or `<@{bot_id}> prefix reset` to restore default."
            ))
            .fields([
                ("✏️ New Prefix", format!("`{new_prefix}`"), true),
                ("🛡️ Changed by", format!("<@{}>", interaction.user.id), true),
            ])
            .timestamp(Timestamp::now());

        send_log(ctx, guild_id, embed.clone()).await;
        reply_cmd_embed(ctx, interaction, embed, false).await?;
        return Ok(());
    }

    if sub == "reset" {
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.prefix = None;
            })
            .await?;

        let embed = CreateEmbed::new()
            .color(0x57F287)
            .title("♻️ Prefix Reset")
            .description(format!(
                "Server prefix has been reset to default `{DEFAULT_PREFIX}`."
            ))
            .field("🛡️ Reset by", format!("<@{}>", interaction.user.id), true)
            .timestamp(Timestamp::now());

        send_log(ctx, guild_id, embed.clone()).await;
        reply_cmd_embed(ctx, interaction, embed, false).await?;
    }

    Ok(())
}
