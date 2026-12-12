use std::fs;
use std::sync::Arc;

use serenity::all::{
    ChannelType, Colour, CommandInteraction, CommandOptionType, Context, CreateAttachment,
    CreateCommand, CreateCommandOption, CreateEmbed, CreateEmbedFooter, EditInteractionResponse,
    Permissions, Timestamp,
};

use crate::commands::{
    get_attachment, get_channel, get_guild_meta, get_str, get_subcommand,
};
use crate::db::GuildConfig;
use crate::state::get_state;
use crate::utils::embed_utils::{
    color_from_hex_or, display_channel, edit_cmd_embed, fixed_embed, parse_hex, reply_cmd_embed,
    send_log,
};
use crate::utils::welcome_image::{
    ensure_bg_dirs, generate_welcome_image, get_welcome_bg_path, CardOptions,
};

fn view_embed(guild_icon: Option<&str>, cfg: &GuildConfig) -> CreateEmbed {
    let color = color_from_hex_or(cfg.welcome_embed_color.as_deref(), Colour::new(0x57F287));
    let mut embed = CreateEmbed::new()
        .color(color)
        .title("⚙️ Welcome Settings")
        .fields([
            (
                "👋 Welcome Channel",
                display_channel(&cfg.welcome_channel_id),
                true,
            ),
            (
                "🎨 Text Color",
                cfg.welcome_text_color
                    .clone()
                    .unwrap_or_else(|| "`#ffffff` (default)".to_string()),
                true,
            ),
            (
                "🖼️ Embed Color",
                cfg.welcome_embed_color
                    .clone()
                    .unwrap_or_else(|| "`#57f287` (default)".to_string()),
                true,
            ),
            (
                "💬 Embed Text",
                cfg.welcome_embed_text
                    .clone()
                    .unwrap_or_else(|| "`Default`".to_string()),
                false,
            ),
            (
                "🖼️ Image Text",
                cfg.welcome_img_text
                    .clone()
                    .unwrap_or_else(|| "`Default`".to_string()),
                false,
            ),
        ]);
    if let Some(icon) = guild_icon {
        embed = embed.thumbnail(icon);
    }
    embed
}

pub fn register() -> CreateCommand {
    CreateCommand::new("welcome")
        .description("⚙️ Configure welcome greeting settings")
        .default_member_permissions(Permissions::ADMINISTRATOR)
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "setup",
                "✅ Set the welcome channel",
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::Channel, "channel", "Welcome channel")
                    .channel_types(vec![ChannelType::Text, ChannelType::News])
                    .required(true),
            ),
        )
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "remove",
            "🗑️ Clear the welcome channel configuration",
        ))
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "background",
                "🖼️ Set welcome background image (PNG/JPG/WEBP, max 8MB — any size, auto-resized)",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Attachment,
                    "image",
                    "Background image file",
                )
                .required(true),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "text",
                "✏️ Set welcome message. Variables: {user}, {server}, {count}",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "target",
                    "Where to show the text",
                )
                .required(true)
                .add_string_choice("💬 text — shown in embed description", "text")
                .add_string_choice("🖼️ imgtext — drawn on the image", "imgtext"),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "message",
                    "e.g. Welcome to {server}! You are member #{count}",
                )
                .required(true)
                .max_length(100),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "color",
                "🎨 Set a color for the welcome greeting",
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::String, "type", "Which color to set")
                    .required(true)
                    .add_string_choice("🎨 Text color (drawn on image)", "text")
                    .add_string_choice("🖼️ Embed color", "embed"),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "hex",
                    "Hex color code, e.g. #57f287",
                )
                .required(true)
                .min_length(4)
                .max_length(7),
            ),
        )
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "preview",
            "👁️ Preview the welcome image",
        ))
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "reset",
            "♻️ Reset all welcome settings to default",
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
    let (guild_name, guild_icon, member_count) = get_guild_meta(ctx, guild_id).await;

    if sub == "setup" {
        let Some(channel) = get_channel(sub_opts, "channel") else {
            return Ok(());
        };
        let ch_id_str = channel.id.to_string();
        let cfg = state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.welcome_channel_id = Some(ch_id_str.clone());
            })
            .await?;

        send_log(
            ctx,
            guild_id,
            CreateEmbed::new()
                .color(0x57F287)
                .title("⚙️ Welcome Setup")
                .fields([
                    ("👋 Channel", format!("<#{}>", channel.id), true),
                    ("🛡️ Admin", format!("<@{}>", interaction.user.id), true),
                ])
                .timestamp(Timestamp::now()),
        )
        .await;

        let embed = view_embed(guild_icon.as_deref(), &cfg)
            .description(format!("✅ Welcome channel set to <#{}>.", channel.id));
        reply_cmd_embed(ctx, interaction, embed, true).await?;
        return Ok(());
    }

    if sub == "remove" {
        let cfg = state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.welcome_channel_id = None;
            })
            .await?;

        send_log(
            ctx,
            guild_id,
            CreateEmbed::new()
                .color(0xED4245)
                .title("⚙️ Welcome Disabled")
                .field("🛡️ Admin", format!("<@{}>", interaction.user.id), true)
                .timestamp(Timestamp::now()),
        )
        .await;

        let embed = view_embed(guild_icon.as_deref(), &cfg)
            .description("🗑️ Welcome channel has been cleared.")
            .color(0xED4245);
        reply_cmd_embed(ctx, interaction, embed, true).await?;
        return Ok(());
    }

    // Defer ephemeral for longer operations
    interaction.defer_ephemeral(&ctx.http).await?;

    if sub == "background" {
        let Some(attachment) = get_attachment(sub_opts, "image") else {
            return Ok(());
        };
        let content_type = attachment
            .content_type
            .as_deref()
            .and_then(|ct| ct.split(';').next())
            .unwrap_or("");
        if !matches!(content_type, "image/png" | "image/jpeg" | "image/webp") {
            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, "❌ File must be an image (PNG/JPG/WEBP)."),
            )
            .await?;
            return Ok(());
        }
        if attachment.size > 8 * 1024 * 1024 {
            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, "❌ File size must not exceed 8 MB."),
            )
            .await?;
            return Ok(());
        }

        let download_res = state.http_client.get(attachment.url.as_str()).send().await;
        match download_res {
            Ok(resp) if resp.status().is_success() => match resp.bytes().await {
                Ok(bytes) => {
                    let _ = ensure_bg_dirs();
                    if let Err(err) = fs::write(get_welcome_bg_path(&guild_id_str), &bytes) {
                        edit_cmd_embed(
                            ctx,
                            interaction,
                            fixed_embed(0xED4245, format!("❌ Failed to save image: {err}")),
                        )
                        .await?;
                        return Ok(());
                    }

                    send_log(
                        ctx,
                        guild_id,
                        CreateEmbed::new()
                            .color(0x57F287)
                            .title("🖼️ Welcome Background Updated")
                            .fields([
                                ("🛡️ Admin", format!("<@{}>", interaction.user.id), true),
                                ("📁 File", attachment.filename.clone(), true),
                            ])
                            .timestamp(Timestamp::now()),
                    )
                    .await;

                    edit_cmd_embed(
                        ctx,
                        interaction,
                        fixed_embed(
                            0x57F287,
                            "✅ **Welcome** background updated!\nImages of any size are accepted — they will be auto-resized to fit.\nUse `/welcome preview` to see the result.",
                        ),
                    )
                    .await?;
                }
                Err(err) => {
                    edit_cmd_embed(
                        ctx,
                        interaction,
                        fixed_embed(0xED4245, format!("❌ Failed to download image: {err}")),
                    )
                    .await?;
                }
            },
            Ok(resp) => {
                edit_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(
                        0xED4245,
                        format!("❌ Failed to download image: HTTP {}", resp.status().as_u16()),
                    ),
                )
                .await?;
            }
            Err(err) => {
                edit_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(0xED4245, format!("❌ Failed to download image: {err}")),
                )
                .await?;
            }
        }
        return Ok(());
    }

    if sub == "text" {
        let target = get_str(sub_opts, "target").unwrap_or("text");
        let message = get_str(sub_opts, "message").unwrap_or_default().to_string();

        if target == "text" {
            state
                .db
                .update_guild_config(&guild_id_str, |c| {
                    c.welcome_embed_text = Some(message.clone());
                })
                .await?;

            send_log(
                ctx,
                guild_id,
                CreateEmbed::new()
                    .color(0x57F287)
                    .title("✏️ Welcome Embed Text Updated")
                    .fields([
                        ("🛡️ Admin", format!("<@{}>", interaction.user.id), true),
                        ("💬 Text", message.clone(), false),
                    ])
                    .timestamp(Timestamp::now()),
            )
            .await;

            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0x57F287,
                    format!(
                        "✅ **Welcome embed text** updated:\n> {message}\n\nVariables: `{{user}}`, `{{server}}`, `{{count}}`"
                    ),
                ),
            )
            .await?;
        } else {
            state
                .db
                .update_guild_config(&guild_id_str, |c| {
                    c.welcome_img_text = Some(message.clone());
                })
                .await?;

            send_log(
                ctx,
                guild_id,
                CreateEmbed::new()
                    .color(0x57F287)
                    .title("✏️ Welcome Image Text Updated")
                    .fields([
                        ("🛡️ Admin", format!("<@{}>", interaction.user.id), true),
                        ("🖼️ Text", message.clone(), false),
                    ])
                    .timestamp(Timestamp::now()),
            )
            .await;

            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0x57F287,
                    format!(
                        "✅ **Welcome image text** updated:\n> {message}\n\nVariables: `{{user}}`, `{{server}}`, `{{count}}`"
                    ),
                ),
            )
            .await?;
        }
        return Ok(());
    }

    if sub == "color" {
        let color_type = get_str(sub_opts, "type").unwrap_or("text");
        let hex = get_str(sub_opts, "hex").unwrap_or_default();
        let Some(normalized) = parse_hex(hex) else {
            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0xED4245,
                    "❌ Invalid hex color. Use format like `#ffffff` or `#fff`.",
                ),
            )
            .await?;
            return Ok(());
        };
        let embed_col = color_from_hex_or(Some(&normalized), Colour::new(0x57F287));

        if color_type == "text" {
            state
                .db
                .update_guild_config(&guild_id_str, |c| {
                    c.welcome_text_color = Some(normalized.clone());
                })
                .await?;

            send_log(
                ctx,
                guild_id,
                CreateEmbed::new()
                    .color(embed_col)
                    .title("🎨 Welcome Text Color Updated")
                    .fields([
                        ("🛡️ Admin", format!("<@{}>", interaction.user.id), true),
                        ("🎨 Color", normalized.clone(), true),
                    ])
                    .timestamp(Timestamp::now()),
            )
            .await;

            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    embed_col,
                    format!(
                        "✅ **Welcome text color** set to **{normalized}**.\nUse `/welcome preview` to see the result."
                    ),
                ),
            )
            .await?;
        } else {
            state
                .db
                .update_guild_config(&guild_id_str, |c| {
                    c.welcome_embed_color = Some(normalized.clone());
                })
                .await?;

            send_log(
                ctx,
                guild_id,
                CreateEmbed::new()
                    .color(embed_col)
                    .title("🎨 Welcome Embed Color Updated")
                    .fields([
                        ("🛡️ Admin", format!("<@{}>", interaction.user.id), true),
                        ("🎨 Color", normalized.clone(), true),
                    ])
                    .timestamp(Timestamp::now()),
            )
            .await;

            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    embed_col,
                    format!(
                        "✅ **Welcome embed color** set to **{normalized}**.\nUse `/welcome preview` to see the result."
                    ),
                ),
            )
            .await?;
        }
        return Ok(());
    }

    if sub == "preview" {
        let cfg = state.db.get_guild_config(&guild_id_str).await?;
        let display_name = interaction
            .member
            .as_deref()
            .map(|m| m.display_name().to_string())
            .unwrap_or_else(|| {
                interaction
                    .user
                    .global_name
                    .clone()
                    .unwrap_or_else(|| interaction.user.name.clone())
            });

        let img_result = generate_welcome_image(
            &state.http_client,
            Arc::clone(&state.fonts),
            CardOptions {
                is_goodbye: false,
                avatar_url: interaction.user.face(),
                username: display_name.clone(),
                guild_id: guild_id_str.clone(),
                custom_text: cfg.welcome_img_text.clone(),
                text_color: cfg
                    .welcome_text_color
                    .clone()
                    .unwrap_or_else(|| "#ffffff".to_string()),
                guild_name: guild_name.clone(),
                member_count,
            },
        )
        .await;

        match img_result {
            Ok(buffer) => {
                let filename = "welcome_preview.png";
                let attachment = CreateAttachment::bytes(buffer, filename);
                let embed_color_str = cfg
                    .welcome_embed_color
                    .clone()
                    .unwrap_or_else(|| "#57f287".to_string());
                let embed_col =
                    color_from_hex_or(Some(&embed_color_str), Colour::new(0x57F287));

                let mut footer = CreateEmbedFooter::new(guild_name.clone());
                if let Some(icon) = guild_icon {
                    footer = footer.icon_url(icon);
                }

                let mut embed = CreateEmbed::new()
                    .color(embed_col)
                    .title("👁️ Welcome Preview")
                    .image(format!("attachment://{filename}"))
                    .fields([
                        (
                            "🎨 Text Color",
                            cfg.welcome_text_color
                                .clone()
                                .unwrap_or_else(|| "`#ffffff` (default)".to_string()),
                            true,
                        ),
                        ("🖼️ Embed Color", embed_color_str, true),
                        (
                            "💬 Embed Text",
                            cfg.welcome_embed_text
                                .clone()
                                .unwrap_or_else(|| "`Not set`".to_string()),
                            false,
                        ),
                        (
                            "🖼️ Image Text",
                            cfg.welcome_img_text.clone().unwrap_or_else(|| {
                                "`Welcome to {server}! Member {count}` (default)".to_string()
                            }),
                            false,
                        ),
                    ])
                    .footer(footer);

                if let Some(ref desc_tmpl) = cfg.welcome_embed_text {
                    let resolved = desc_tmpl
                        .replace("{user}", &display_name)
                        .replace("{server}", &guild_name)
                        .replace("{count}", &format!("#{member_count}"));
                    embed = embed.description(resolved);
                }

                interaction
                    .edit_response(
                        &ctx.http,
                        EditInteractionResponse::new()
                            .embed(embed)
                            .new_attachment(attachment),
                    )
                    .await?;
            }
            Err(err) => {
                edit_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(0xED4245, format!("❌ Preview failed: {err}")),
                )
                .await?;
            }
        }
        return Ok(());
    }

    if sub == "reset" {
        let bg_path = get_welcome_bg_path(&guild_id_str);
        if bg_path.exists() {
            let _ = fs::remove_file(&bg_path);
        }
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.welcome_embed_text = None;
                c.welcome_img_text = None;
                c.welcome_text_color = None;
                c.welcome_embed_color = None;
            })
            .await?;

        send_log(
            ctx,
            guild_id,
            CreateEmbed::new()
                .color(0xED4245)
                .title("♻️ Welcome Reset")
                .field("🛡️ Admin", format!("<@{}>", interaction.user.id), true)
                .timestamp(Timestamp::now()),
        )
        .await;

        edit_cmd_embed(
            ctx,
            interaction,
            fixed_embed(0x57F287, "✅ **Welcome** settings have been reset to default."),
        )
        .await?;
    }

    Ok(())
}
