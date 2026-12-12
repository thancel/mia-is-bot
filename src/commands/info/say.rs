use serenity::all::{
    ChannelType, CommandInteraction, CommandOptionType, Context, CreateCommand,
    CreateCommandOption, CreateInteractionResponse, CreateInteractionResponseMessage,
    CreateMessage, Permissions,
};

use crate::commands::{get_channel, get_str};
use crate::utils::embed_utils::{fixed_embed, reply_cmd_embed};

pub fn register() -> CreateCommand {
    CreateCommand::new("say")
        .description("📢 Send a message as the bot")
        .default_member_permissions(Permissions::MANAGE_MESSAGES)
        .add_option(
            CreateCommandOption::new(CommandOptionType::String, "message", "Message to send")
                .required(true)
                .min_length(1)
                .max_length(2000),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::Channel,
                "channel",
                "Destination channel (default: current channel)",
            )
            .required(false),
        )
}

pub async fn run(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let options = interaction.data.options();
    let message = get_str(&options, "message").unwrap_or_default();

    let (target_channel_id, is_text_based) = if let Some(ch) = get_channel(&options, "channel") {
        let text_based = matches!(
            ch.kind,
            ChannelType::Text
                | ChannelType::News
                | ChannelType::NewsThread
                | ChannelType::PublicThread
                | ChannelType::PrivateThread
                | ChannelType::Voice
                | ChannelType::Stage
        );
        (ch.id, text_based)
    } else {
        (interaction.channel_id, true)
    };

    if !is_text_based {
        reply_cmd_embed(
            ctx,
            interaction,
            fixed_embed(0xED4245, "❌ That channel is not a text channel."),
            true,
        )
        .await?;
        return Ok(());
    }

    match target_channel_id
        .send_message(&ctx.http, CreateMessage::new().content(message))
        .await
    {
        Ok(_) => {
            let _ = interaction
                .create_response(
                    &ctx.http,
                    CreateInteractionResponse::Message(
                        CreateInteractionResponseMessage::new()
                            .content("✅")
                            .ephemeral(true),
                    ),
                )
                .await;
            let _ = interaction.delete_response(&ctx.http).await;
        }
        Err(err) => {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, format!("❌ Failed to send message: {err}")),
                true,
            )
            .await?;
        }
    }

    Ok(())
}
