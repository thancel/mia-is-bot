//! Shared embed, color, formatting, and logging helpers.

use chrono::{DateTime, Local, Utc};
use rand::seq::SliceRandom;
use serenity::all::{
    ChannelId, Colour, CommandInteraction, ComponentInteraction, Context, CreateEmbed,
    CreateInteractionResponse, CreateInteractionResponseFollowup, CreateInteractionResponseMessage,
    CreateMessage, EditInteractionResponse, GuildId, ModalInteraction, ReactionType,
};

use crate::state::get_state;

const PALETTE: &[u32] = &[
    0x5865F2, // Discord Blurple
    0x57F287, // Green
    0xFEE75C, // Yellow
    0xEB459E, // Pink
    0xED4245, // Red
    0xFF7F50, // Coral
    0x1ABC9C, // Turquoise
    0x3498DB, // Blue
    0x9B59B6, // Purple
    0xE67E22, // Orange
    0x2ECC71, // Emerald
    0xE91E63, // Hot Pink
    0x00BCD4, // Cyan
    0xFF5722, // Deep Orange
    0x8BC34A, // Light Green
    0x673AB7, // Deep Purple
    0x009688, // Teal
    0xF06292, // Light Pink
    0x42A5F5, // Light Blue
    0xFFCA28, // Amber
];

/// Returns a random vibrant Discord embed color from the curated palette.
pub fn random_color() -> Colour {
    let mut rng = rand::thread_rng();
    let hex = PALETTE.choose(&mut rng).copied().unwrap_or(0x5865F2);
    Colour::new(hex)
}

/// Quick embed with a random vibrant color.
pub fn quick_embed(description: impl Into<String>) -> CreateEmbed {
    CreateEmbed::new()
        .color(random_color())
        .description(description)
}

/// Quick embed with a fixed color (e.g. error/success states).
pub fn fixed_embed(color: impl Into<Colour>, description: impl Into<String>) -> CreateEmbed {
    CreateEmbed::new().color(color).description(description)
}

/// Parse a strict `#RGB` or `#RRGGBB` hex string, returning normalized `#RRGGBB`.
pub fn parse_hex(hex: &str) -> Option<String> {
    let t = hex.trim();
    let stripped = t.strip_prefix('#')?;
    if !stripped.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    match stripped.len() {
        3 => {
            let expanded: String = stripped.chars().flat_map(|c| [c, c]).collect();
            Some(format!("#{expanded}"))
        }
        6 => Some(format!("#{stripped}")),
        _ => None,
    }
}

/// Parse a hex color string (with or without leading `#`) into a 24-bit integer.
pub fn parse_hex_u32(hex: &str) -> Option<u32> {
    let cleaned = hex.trim().trim_start_matches('#');
    if cleaned.len() < 3 || cleaned.len() > 6 || !cleaned.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let normalized = if cleaned.len() == 3 {
        cleaned.chars().flat_map(|c| [c, c]).collect::<String>()
    } else {
        cleaned.to_string()
    };
    u32::from_str_radix(&normalized, 16).ok()
}

/// Parse a hex string into a Serenity `Colour`, falling back to `default`.
pub fn color_from_hex_or(hex: Option<&str>, default: Colour) -> Colour {
    hex.and_then(parse_hex_u32)
        .map(Colour::new)
        .unwrap_or(default)
}

/// Display an optional channel ID as `<#id>` or `` `Not set` ``.
pub fn display_channel(id: &Option<String>) -> String {
    match id {
        Some(ch_id) if !ch_id.is_empty() => format!("<#{ch_id}>"),
        _ => "`Not set`".to_string(),
    }
}

/// Format an integer with thousands commas (e.g. `1234567` -> `"1,234,567"`).
pub fn format_with_commas(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(b as char);
    }
    out
}

/// Truncate a string safely by Unicode scalar count (never panics on UTF-8 boundaries).
pub fn truncate_chars(s: &str, max_chars: usize) -> String {
    s.chars().take(max_chars).collect()
}

/// Format a millisecond Unix timestamp into a human-readable local date/time string.
pub fn format_timestamp_ms(ms: i64) -> String {
    DateTime::<Utc>::from_timestamp_millis(ms)
        .map(|dt| {
            dt.with_timezone(&Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_else(|| "Unknown".to_string())
}

/// Parse a Unicode or custom Discord emoji string (`<:name:id>`, `<a:name:id>`, or `🎮`) into `ReactionType`.
pub fn parse_emoji(raw: &str) -> Option<ReactionType> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    ReactionType::try_from(trimmed.to_string()).ok()
}

/// Send an embed to the guild's configured moderation log channel (if set).
pub async fn send_log(ctx: &Context, guild_id: GuildId, embed: CreateEmbed) {
    let state = get_state(ctx).await;
    let Ok(cfg) = state.db.get_guild_config(&guild_id.to_string()).await else {
        return;
    };
    let Some(log_id_str) = cfg.log_channel_id else {
        return;
    };
    let Ok(log_id) = log_id_str.parse::<u64>() else {
        return;
    };
    if log_id == 0 {
        return;
    }
    let _ = ChannelId::new(log_id)
        .send_message(&ctx.http, CreateMessage::new().embed(embed))
        .await;
}

// ── Interaction reply convenience helpers ────────────────────────────────────

pub async fn reply_cmd_embed(
    ctx: &Context,
    interaction: &CommandInteraction,
    embed: CreateEmbed,
    ephemeral: bool,
) -> serenity::Result<()> {
    interaction
        .create_response(
            &ctx.http,
            CreateInteractionResponse::Message(
                CreateInteractionResponseMessage::new()
                    .embed(embed)
                    .ephemeral(ephemeral),
            ),
        )
        .await
}

pub async fn edit_cmd_embed(
    ctx: &Context,
    interaction: &CommandInteraction,
    embed: CreateEmbed,
) -> serenity::Result<()> {
    interaction
        .edit_response(&ctx.http, EditInteractionResponse::new().embed(embed))
        .await?;
    Ok(())
}

pub async fn reply_component_embed(
    ctx: &Context,
    interaction: &ComponentInteraction,
    embed: CreateEmbed,
    ephemeral: bool,
) -> serenity::Result<()> {
    interaction
        .create_response(
            &ctx.http,
            CreateInteractionResponse::Message(
                CreateInteractionResponseMessage::new()
                    .embed(embed)
                    .ephemeral(ephemeral),
            ),
        )
        .await
}

pub async fn followup_component_embed(
    ctx: &Context,
    interaction: &ComponentInteraction,
    embed: CreateEmbed,
    ephemeral: bool,
) -> serenity::Result<()> {
    interaction
        .create_followup(
            &ctx.http,
            CreateInteractionResponseFollowup::new()
                .embed(embed)
                .ephemeral(ephemeral),
        )
        .await?;
    Ok(())
}

pub async fn edit_modal_embed(
    ctx: &Context,
    interaction: &ModalInteraction,
    embed: CreateEmbed,
) -> serenity::Result<()> {
    interaction
        .edit_response(&ctx.http, EditInteractionResponse::new().embed(embed))
        .await?;
    Ok(())
}
