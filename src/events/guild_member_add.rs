use std::sync::Arc;

use serenity::all::{
    ChannelId, Context, CreateAttachment, CreateEmbed, CreateEmbedFooter, CreateMessage, Member,
    RoleId, Timestamp,
};

use crate::commands::{bot_highest_role_position, get_guild_meta};
use crate::state::get_state;
use crate::utils::embed_utils::{color_from_hex_or, random_color};
use crate::utils::welcome_image::{generate_welcome_image, CardOptions};

pub async fn handle(ctx: &Context, member: Member) {
    let guild_id = member.guild_id;
    let guild_id_str = guild_id.to_string();
    let state = get_state(ctx).await;

    let Ok(cfg) = state.db.get_guild_config(&guild_id_str).await else {
        return;
    };

    // ── Auto-Role ────────────────────────────────────────────────────────────
    if let Some(ref role_id_str) = cfg.auto_role_id {
        if let Ok(rid_u64) = role_id_str.parse::<u64>() {
            if rid_u64 > 0 {
                let role_id = RoleId::new(rid_u64);
                let role_opt = ctx
                    .cache
                    .guild(guild_id)
                    .and_then(|g| g.roles.get(&role_id).cloned());
                if let Some(role) = role_opt {
                    let bot_pos = bot_highest_role_position(ctx, guild_id).await;
                    if !role.managed && bot_pos > role.position {
                        match ctx
                            .http
                            .add_member_role(
                                guild_id,
                                member.user.id,
                                role_id,
                                Some("Auto-role on join"),
                            )
                            .await
                        {
                            Ok(_) => println!(
                                "🏷️  Auto-role: Assigned \"{}\" to {}",
                                role.name,
                                member.user.tag()
                            ),
                            Err(err) => eprintln!(
                                "❌ Auto-role failed for {}: {err}",
                                member.user.tag()
                            ),
                        }
                    }
                }
            }
        }
    }

    // ── Welcome Message ──────────────────────────────────────────────────────
    let Some(ref ch_id_str) = cfg.welcome_channel_id else {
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
    let embed_color = color_from_hex_or(cfg.welcome_embed_color.as_deref(), random_color());
    let display_name = member.display_name().to_string();
    let user_mention = format!("<@{}>", member.user.id);

    let img_res = generate_welcome_image(
        &state.http_client,
        Arc::clone(&state.fonts),
        CardOptions {
            is_goodbye: false,
            avatar_url: member.user.face(),
            username: display_name.clone(),
            guild_id: guild_id_str,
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

    match img_res {
        Ok(buffer) => {
            let attachment = CreateAttachment::bytes(buffer, "welcome.png");
            let desc = match cfg.welcome_embed_text.as_deref() {
                Some(tmpl) if !tmpl.is_empty() => tmpl
                    .replace("{user}", &display_name)
                    .replace("{server}", &guild_name)
                    .replace("{count}", &format!("#{member_count}")),
                _ => format!(
                    "👋 Hey {user_mention}! Welcome to **{guild_name}**!\nYou are member **#{member_count}**."
                ),
            };

            let mut footer = CreateEmbedFooter::new(guild_name);
            if let Some(icon) = guild_icon {
                footer = footer.icon_url(icon);
            }

            let created_ts = member.user.id.created_at().unix_timestamp();
            let embed = CreateEmbed::new()
                .color(embed_color)
                .description(desc)
                .image("attachment://welcome.png")
                .fields([
                    ("📛 Username", member.user.tag(), true),
                    ("🆔 ID", member.user.id.to_string(), true),
                    ("📅 Account Age", format!("<t:{created_ts}:R>"), true),
                ])
                .footer(footer)
                .timestamp(Timestamp::now());

            let _ = channel_id
                .send_message(
                    &ctx.http,
                    CreateMessage::new()
                        .content(user_mention)
                        .embed(embed)
                        .add_file(attachment),
                )
                .await;
        }
        Err(err) => {
            eprintln!("❌ Welcome image error: {err}");
            let fallback = CreateEmbed::new()
                .color(embed_color)
                .title("👋 Welcome!")
                .description(format!(
                    "Hey {user_mention}! Welcome to **{guild_name}**!\nYou are member **#{member_count}**."
                ))
                .thumbnail(member.user.face())
                .timestamp(Timestamp::now());

            let _ = channel_id
                .send_message(
                    &ctx.http,
                    CreateMessage::new().content(user_mention).embed(fallback),
                )
                .await;
        }
    }
}
