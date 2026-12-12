use std::sync::Arc;

use serenity::all::{
    ChannelId, Context, CreateAttachment, CreateEmbed, CreateEmbedFooter, CreateMessage, GuildId,
    Member, Timestamp, User,
};

use crate::commands::get_guild_meta;
use crate::state::get_state;
use crate::utils::embed_utils::{color_from_hex_or, random_color};
use crate::utils::welcome_image::{generate_goodbye_image, CardOptions};

pub async fn handle(
    ctx: &Context,
    guild_id: GuildId,
    user: User,
    member_data: Option<Member>,
) {
    let guild_id_str = guild_id.to_string();
    let state = get_state(ctx).await;

    let Ok(cfg) = state.db.get_guild_config(&guild_id_str).await else {
        return;
    };

    let Some(ref ch_id_str) = cfg.goodbye_channel_id else {
        return;
    };
    let Ok(ch_u64) = ch_id_str.parse::<u64>() else {
        return;
    };
    if ch_u64 == 0 {
        return;
    }
    let channel_id = ChannelId::new(ch_u64);

    let (guild_name, guild_icon, member_count) = get_guild_meta(ctx, guild_id).await;
    let embed_color = color_from_hex_or(cfg.goodbye_embed_color.as_deref(), random_color());

    let display_name = member_data
        .as_ref()
        .map(|m| m.display_name().to_string())
        .unwrap_or_else(|| {
            user.global_name
                .clone()
                .unwrap_or_else(|| user.name.clone())
        });

    let joined_str = member_data
        .as_ref()
        .and_then(|m| m.joined_at)
        .map(|ts| format!("<t:{}:R>", ts.unix_timestamp()))
        .unwrap_or_else(|| "Unknown".to_string());

    let img_res = generate_goodbye_image(
        &state.http_client,
        Arc::clone(&state.fonts),
        CardOptions {
            is_goodbye: true,
            avatar_url: user.face(),
            username: display_name.clone(),
            guild_id: guild_id_str,
            custom_text: cfg.goodbye_img_text.clone(),
            text_color: cfg
                .goodbye_text_color
                .clone()
                .unwrap_or_else(|| "#ffffff".to_string()),
            guild_name: guild_name.clone(),
            member_count,
        },
    )
    .await;

    let mut footer = CreateEmbedFooter::new(guild_name.clone());
    if let Some(icon) = guild_icon {
        footer = footer.icon_url(icon);
    }

    match img_res {
        Ok(buffer) => {
            let attachment = CreateAttachment::bytes(buffer, "goodbye.png");
            let desc = match cfg.goodbye_embed_text.as_deref() {
                Some(tmpl) if !tmpl.is_empty() => tmpl
                    .replace("{user}", &display_name)
                    .replace("{server}", &guild_name)
                    .replace("{count}", &format!("#{member_count}")),
                _ => format!(
                    "**{}** has left the server.\n**{member_count}** members remaining.",
                    user.tag()
                ),
            };

            let embed = CreateEmbed::new()
                .color(embed_color)
                .description(desc)
                .image("attachment://goodbye.png")
                .fields([
                    ("📛 Username", user.tag(), true),
                    ("🆔 ID", user.id.to_string(), true),
                    ("📅 Joined", joined_str, true),
                ])
                .footer(footer)
                .timestamp(Timestamp::now());

            let _ = channel_id
                .send_message(
                    &ctx.http,
                    CreateMessage::new().embed(embed).add_file(attachment),
                )
                .await;
        }
        Err(err) => {
            eprintln!("❌ Goodbye image error: {err}");
            let fallback = CreateEmbed::new()
                .color(embed_color)
                .title("👋 Goodbye!")
                .description(format!(
                    "**{}** has left the server.\n**{member_count}** members remaining.",
                    user.tag()
                ))
                .thumbnail(user.face())
                .fields([
                    ("📛 Username", user.tag(), true),
                    ("🆔 ID", user.id.to_string(), true),
                    ("📅 Joined", joined_str, true),
                ])
                .footer(footer)
                .timestamp(Timestamp::now());

            let _ = channel_id
                .send_message(&ctx.http, CreateMessage::new().embed(fallback))
                .await;
        }
    }
}
