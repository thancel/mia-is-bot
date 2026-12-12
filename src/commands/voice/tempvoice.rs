use serenity::all::{
    ButtonStyle, ChannelId, ChannelType, CommandInteraction, CommandOptionType, Context,
    CreateActionRow, CreateAttachment, CreateButton, CreateChannel, CreateCommand,
    CreateCommandOption, CreateEmbed, CreateEmbedFooter, CreateMessage, EditChannel,
    EditInteractionResponse, GetMessages, GuildId, PermissionOverwrite, PermissionOverwriteType,
    Permissions, PremiumTier, ReactionType, Timestamp, UserId,
};

use crate::commands::{get_channel, get_subcommand};
use crate::state::get_state;
use crate::utils::embed_utils::{edit_cmd_embed, fixed_embed, reply_cmd_embed, send_log};

pub const TEMP_VOICE_TRIGGER_NAME: &str = "➕ Create Voice";
pub const TEMP_VOICE_PANEL_NAME: &str = "🎙️・interface";
const VOICE_PANEL_FILENAME: &str = "voicepanel.png";
const VOICE_PANEL_BYTES: &[u8] = include_bytes!("../../../assets/images/voicepanel.png");

pub fn build_control_panel() -> Vec<CreateActionRow> {
    let row1 = CreateActionRow::Buttons(vec![
        CreateButton::new("tv_rename")
            .emoji(ReactionType::Unicode("✏️".to_string()))
            .style(ButtonStyle::Primary),
        CreateButton::new("tv_limit")
            .emoji(ReactionType::Unicode("🔒".to_string()))
            .style(ButtonStyle::Primary),
        CreateButton::new("tv_privacy")
            .emoji(ReactionType::Unicode("🛡️".to_string()))
            .style(ButtonStyle::Primary),
        CreateButton::new("tv_waitingroom")
            .emoji(ReactionType::Unicode("⏳".to_string()))
            .style(ButtonStyle::Primary),
        CreateButton::new("tv_trust")
            .emoji(ReactionType::Unicode("👤".to_string()))
            .style(ButtonStyle::Primary),
    ]);

    let row2 = CreateActionRow::Buttons(vec![
        CreateButton::new("tv_block")
            .emoji(ReactionType::Unicode("🚫".to_string()))
            .style(ButtonStyle::Primary),
        CreateButton::new("tv_kick")
            .emoji(ReactionType::Unicode("🦶".to_string()))
            .style(ButtonStyle::Primary),
        CreateButton::new("tv_claim")
            .emoji(ReactionType::Unicode("👑".to_string()))
            .style(ButtonStyle::Primary),
        CreateButton::new("tv_transfer")
            .emoji(ReactionType::Unicode("🔄".to_string()))
            .style(ButtonStyle::Primary),
        CreateButton::new("tv_delete")
            .emoji(ReactionType::Unicode("🗑️".to_string()))
            .style(ButtonStyle::Primary),
    ]);

    let row3 = CreateActionRow::Buttons(vec![
        CreateButton::new("tv_invite")
            .emoji(ReactionType::Unicode("📩".to_string()))
            .style(ButtonStyle::Secondary),
        CreateButton::new("tv_bitrate")
            .emoji(ReactionType::Unicode("🎧".to_string()))
            .style(ButtonStyle::Secondary),
        CreateButton::new("tv_reset_preset")
            .emoji(ReactionType::Unicode("♻️".to_string()))
            .style(ButtonStyle::Secondary),
    ]);

    vec![row1, row2, row3]
}

/// Returns the maximum voice channel bitrate (in bps) allowed by a guild's boost tier.
pub fn guild_max_bitrate(ctx: &Context, guild_id: GuildId) -> u32 {
    let tier = ctx
        .cache
        .guild(guild_id)
        .map(|g| g.premium_tier)
        .unwrap_or(PremiumTier::Tier0);
    match tier {
        PremiumTier::Tier1 => 128_000,
        PremiumTier::Tier2 => 256_000,
        PremiumTier::Tier3 => 384_000,
        _ => 96_000,
    }
}

pub fn build_panel_embed() -> CreateEmbed {
    CreateEmbed::new()
        .color(0x5865F2)
        .title("🎙️ Voice Interface")
        .description(
            "This **interface** lets you manage your temporary voice channel.\n\
            Check the image guide below to see what each button does.",
        )
        .image(format!("attachment://{VOICE_PANEL_FILENAME}"))
        .footer(CreateEmbedFooter::new(
            "Press the buttons below while inside your voice room",
        ))
}

pub fn build_panel_message() -> CreateMessage {
    CreateMessage::new()
        .embed(build_panel_embed())
        .add_file(CreateAttachment::bytes(
            VOICE_PANEL_BYTES,
            VOICE_PANEL_FILENAME,
        ))
        .components(build_control_panel())
}

pub fn panel_permissions(guild_id: GuildId, bot_id: UserId) -> Vec<PermissionOverwrite> {
    vec![
        PermissionOverwrite {
            allow: Permissions::VIEW_CHANNEL
                | Permissions::READ_MESSAGE_HISTORY
                | Permissions::USE_EXTERNAL_EMOJIS,
            deny: Permissions::SEND_MESSAGES
                | Permissions::SEND_MESSAGES_IN_THREADS
                | Permissions::CREATE_PUBLIC_THREADS
                | Permissions::CREATE_PRIVATE_THREADS
                | Permissions::ADD_REACTIONS
                | Permissions::ATTACH_FILES
                | Permissions::EMBED_LINKS
                | Permissions::USE_APPLICATION_COMMANDS,
            kind: PermissionOverwriteType::Role(guild_id.everyone_role()),
        },
        PermissionOverwrite {
            allow: Permissions::VIEW_CHANNEL
                | Permissions::SEND_MESSAGES
                | Permissions::EMBED_LINKS
                | Permissions::ATTACH_FILES
                | Permissions::MANAGE_MESSAGES
                | Permissions::READ_MESSAGE_HISTORY,
            deny: Permissions::empty(),
            kind: PermissionOverwriteType::Member(bot_id),
        },
    ]
}

pub async fn refresh_panel(
    ctx: &Context,
    guild_id: GuildId,
    panel_channel_id: ChannelId,
) -> anyhow::Result<()> {
    let bot_id = ctx.cache.current_user().id;
    let _ = panel_channel_id
        .edit(
            &ctx.http,
            EditChannel::new().permissions(panel_permissions(guild_id, bot_id)),
        )
        .await;

    if let Ok(messages) = panel_channel_id
        .messages(&ctx.http, GetMessages::new().limit(20))
        .await
    {
        for msg in messages {
            if msg.author.id == bot_id && !msg.components.is_empty() {
                let _ = panel_channel_id.delete_message(&ctx.http, msg.id).await;
            }
        }
    }

    panel_channel_id
        .send_message(&ctx.http, build_panel_message())
        .await?;
    Ok(())
}

pub fn register() -> CreateCommand {
    CreateCommand::new("voice")
        .description("🎙️ Temp Voice Channel management")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "setup",
                "[Admin] Create the trigger channel and control panel",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Channel,
                    "category",
                    "Category where channels will be created",
                )
                .channel_types(vec![ChannelType::Category])
                .required(true),
            ),
        )
        .add_option(CreateCommandOption::new(
            CommandOptionType::SubCommand,
            "panel",
            "🎛️ [Admin] Refresh and resend the control panel to this channel",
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

    let is_admin = interaction
        .member
        .as_deref()
        .and_then(|m| m.permissions)
        .map(|p| p.administrator())
        .unwrap_or(false);

    let state = get_state(ctx).await;
    let guild_id_str = guild_id.to_string();

    if sub == "setup" {
        interaction.defer_ephemeral(&ctx.http).await?;

        if !is_admin {
            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(
                    0xED4245,
                    "❌ **Admin Only:** You do not have the required permissions.",
                ),
            )
            .await?;
            return Ok(());
        }

        // Snapshot existing channels from cache (or HTTP fallback)
        let channels = match ctx.cache.guild(guild_id).map(|g| g.channels.clone()) {
            Some(chs) => chs,
            None => guild_id.channels(&ctx.http).await.unwrap_or_default(),
        };

        let found_voice = channels
            .values()
            .find(|c| c.name == TEMP_VOICE_TRIGGER_NAME && c.kind == ChannelType::Voice);
        let found_panel = channels
            .values()
            .find(|c| c.name == TEMP_VOICE_PANEL_NAME && c.kind == ChannelType::Text);

        if let (Some(voice_ch), Some(panel_ch)) = (found_voice, found_panel) {
            let embed = CreateEmbed::new()
                .color(0xED4245)
                .title("❌ Setup Already Active")
                .description(format!(
                    "Temp Voice is already fully set up.\n\n🔊 **Trigger:** <#{}>\n💬 **Panel:** <#{}>\n\nIf you want to re-setup, delete one of these channels first.",
                    voice_ch.id, panel_ch.id
                ));
            edit_cmd_embed(ctx, interaction, embed).await?;
            return Ok(());
        }

        // Cleanup incomplete setup channels
        for ch in channels.values() {
            if ch.name == TEMP_VOICE_TRIGGER_NAME || ch.name == TEMP_VOICE_PANEL_NAME {
                if let Err(err) = ctx
                    .http
                    .delete_channel(ch.id, Some("Cleanup before new temp voice setup"))
                    .await
                {
                    eprintln!(
                        "[Voice Setup] Failed to delete old channel {}: {err}",
                        ch.name
                    );
                }
            }
        }

        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.voice_panel_channel_id = None;
            })
            .await?;

        let Some(category) = get_channel(sub_opts, "category") else {
            return Ok(());
        };
        let category_name = category
            .name
            .clone()
            .unwrap_or_else(|| format!("<#{}>", category.id));

        let trigger_ch = match guild_id
            .create_channel(
                &ctx.http,
                CreateChannel::new(TEMP_VOICE_TRIGGER_NAME)
                    .kind(ChannelType::Voice)
                    .category(category.id),
            )
            .await
        {
            Ok(ch) => ch,
            Err(err) => {
                edit_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(0xED4245, format!("❌ Setup failed: {err}")),
                )
                .await?;
                return Ok(());
            }
        };

        let bot_id = ctx.cache.current_user().id;
        let panel_ch = match guild_id
            .create_channel(
                &ctx.http,
                CreateChannel::new(TEMP_VOICE_PANEL_NAME)
                    .kind(ChannelType::Text)
                    .category(category.id)
                    .permissions(panel_permissions(guild_id, bot_id)),
            )
            .await
        {
            Ok(ch) => ch,
            Err(err) => {
                edit_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(0xED4245, format!("❌ Setup failed: {err}")),
                )
                .await?;
                return Ok(());
            }
        };

        let panel_id_str = panel_ch.id.to_string();
        state
            .db
            .update_guild_config(&guild_id_str, |c| {
                c.voice_panel_channel_id = Some(panel_id_str);
            })
            .await?;

        if let Err(err) = panel_ch
            .id
            .send_message(&ctx.http, build_panel_message())
            .await
        {
            edit_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, format!("❌ Setup failed: {err}")),
            )
            .await?;
            return Ok(());
        }

        send_log(
            ctx,
            guild_id,
            CreateEmbed::new()
                .color(0x5865F2)
                .title("🎙️ Temp Voice Setup")
                .fields([
                    ("🛡️ Admin", format!("<@{}>", interaction.user.id), false),
                    ("🔊 Trigger Channel", format!("<#{}>", trigger_ch.id), true),
                    ("💬 Panel Channel", format!("<#{}>", panel_ch.id), true),
                    ("📁 Category", category_name, false),
                ])
                .timestamp(Timestamp::now()),
        )
        .await;

        let done_embed = CreateEmbed::new()
            .color(0x57F287)
            .title("✅ Setup Complete!")
            .fields([
                ("🔊 Trigger Channel", format!("<#{}>", trigger_ch.id), true),
                ("💬 Panel Channel", format!("<#{}>", panel_ch.id), true),
            ])
            .footer(CreateEmbedFooter::new(
                "Users join the trigger channel to create their own room.",
            ));
        edit_cmd_embed(ctx, interaction, done_embed).await?;
        return Ok(());
    }

    if sub == "panel" {
        interaction.defer_ephemeral(&ctx.http).await?;

        if !is_admin {
            edit_cmd_embed(ctx, interaction, fixed_embed(0xED4245, "❌ **Admin Only.**")).await?;
            return Ok(());
        }

        refresh_panel(ctx, guild_id, interaction.channel_id).await?;

        send_log(
            ctx,
            guild_id,
            CreateEmbed::new()
                .color(0x5865F2)
                .title("🎛️ Voice Panel Refreshed")
                .fields([
                    ("🛡️ Admin", format!("<@{}>", interaction.user.id), false),
                    ("💬 Channel", format!("<#{}>", interaction.channel_id), false),
                ])
                .timestamp(Timestamp::now()),
        )
        .await;

        interaction
            .edit_response(
                &ctx.http,
                EditInteractionResponse::new().content("✅ Panel successfully refreshed!"),
            )
            .await?;
    }

    Ok(())
}
