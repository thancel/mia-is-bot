use serenity::all::{
    ChannelType, Colour, CommandInteraction, CommandOptionType, Context, CreateCommand,
    CreateCommandOption, CreateEmbed, CreateEmbedFooter, PremiumTier, Timestamp, UserId,
    UserPublicFlags, VerificationLevel,
};

use crate::commands::get_user;
use crate::utils::embed_utils::{fixed_embed, random_color, reply_cmd_embed};

// ── /serverinfo ──────────────────────────────────────────────────────────────

pub fn register_serverinfo() -> CreateCommand {
    CreateCommand::new("serverinfo").description("🏠 Display server information")
}

pub async fn run_serverinfo(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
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

    // Snapshot guild data from cache (drop cache lock before any `.await`)
    let cached = ctx.cache.guild(guild_id).map(|g| {
        let text_count = g
            .channels
            .values()
            .filter(|c| c.kind == ChannelType::Text)
            .count();
        let voice_count = g
            .channels
            .values()
            .filter(|c| c.kind == ChannelType::Voice)
            .count();
        let cat_count = g
            .channels
            .values()
            .filter(|c| c.kind == ChannelType::Category)
            .count();
        let cached_bots = g.members.values().filter(|m| m.user.bot).count();
        let cached_member_len = g.members.len() as u64;
        (
            g.name.clone(),
            g.owner_id,
            g.member_count,
            cached_member_len,
            cached_bots,
            text_count,
            voice_count,
            cat_count,
            g.roles.len(),
            g.emojis.len(),
            g.premium_tier,
            g.verification_level,
            g.icon_url(),
            g.banner_url(),
        )
    });

    let Some((
        name,
        owner_id,
        total_members,
        cached_member_len,
        mut bots,
        text_count,
        voice_count,
        cat_count,
        role_count,
        emoji_count,
        premium_tier,
        verification_level,
        icon_url,
        banner_url,
    )) = cached
    else {
        reply_cmd_embed(
            ctx,
            interaction,
            fixed_embed(0xED4245, "❌ Server data is not available in cache."),
            true,
        )
        .await?;
        return Ok(());
    };

    // Fetch members over HTTP if cache is incomplete so bot/human counts are accurate
    if cached_member_len < total_members {
        let mut all_bots = 0usize;
        let mut after: Option<UserId> = None;
        loop {
            match guild_id.members(&ctx.http, Some(1000), after).await {
                Ok(batch) if !batch.is_empty() => {
                    all_bots += batch.iter().filter(|m| m.user.bot).count();
                    if batch.len() < 1000 {
                        break;
                    }
                    after = batch.last().map(|m| m.user.id);
                }
                _ => break,
            }
        }
        bots = all_bots;
    }

    let humans = total_members.saturating_sub(bots as u64);
    let created_ts = guild_id.created_at().unix_timestamp();

    let boost_tier = match premium_tier {
        PremiumTier::Tier0 => "None",
        PremiumTier::Tier1 => "Level 1",
        PremiumTier::Tier2 => "Level 2",
        PremiumTier::Tier3 => "Level 3",
        _ => "None",
    };

    let verification_str = match verification_level {
        VerificationLevel::None => "0",
        VerificationLevel::Low => "1",
        VerificationLevel::Medium => "2",
        VerificationLevel::High => "3",
        VerificationLevel::Higher => "4",
        _ => "0",
    };

    let mut embed = CreateEmbed::new()
        .color(random_color())
        .title(format!("🏠 {name}"))
        .fields([
            ("🆔 Server ID", guild_id.to_string(), true),
            ("👑 Owner", format!("<@{owner_id}>"), true),
            ("📅 Created", format!("<t:{created_ts}:R>"), true),
            ("👥 Total Members", total_members.to_string(), true),
            ("🧑 Humans", humans.to_string(), true),
            ("🤖 Bots", bots.to_string(), true),
            ("📢 Text Channels", text_count.to_string(), true),
            ("🎙️ Voice Channels", voice_count.to_string(), true),
            ("📁 Categories", cat_count.to_string(), true),
            ("🎭 Roles", role_count.to_string(), true),
            ("😀 Emojis", emoji_count.to_string(), true),
            ("✨ Boost Level", boost_tier.to_string(), true),
            ("🔒 Verification", verification_str.to_string(), true),
        ])
        .timestamp(Timestamp::now());

    if let Some(icon) = icon_url {
        embed = embed.thumbnail(icon);
    }
    if let Some(banner) = banner_url {
        embed = embed.image(banner);
    }

    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

// ── /userinfo ────────────────────────────────────────────────────────────────

pub fn register_userinfo() -> CreateCommand {
    CreateCommand::new("userinfo")
        .description("👤 Display user information")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::User,
                "user",
                "User to inspect (default: yourself)",
            )
            .required(false),
        )
}

pub async fn run_userinfo(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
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
    let target_user_id = get_user(&options, "user")
        .map(|(u, _)| u.id)
        .unwrap_or(interaction.user.id);

    let member = match guild_id.member(&ctx.http, target_user_id).await {
        Ok(m) => m,
        Err(_) => {
            reply_cmd_embed(
                ctx,
                interaction,
                fixed_embed(0xED4245, "❌ User not found in this server."),
                true,
            )
            .await?;
            return Ok(());
        }
    };

    // Fetch full user object to get banner URL if present
    let full_user = target_user_id
        .to_user(&ctx.http)
        .await
        .unwrap_or_else(|_| member.user.clone());

    let everyone_role = guild_id.everyone_role();

    // Sort roles by descending position using cached guild role map (HTTP fallback)
    let guild_roles = match ctx.cache.guild(guild_id).map(|g| g.roles.clone()) {
        Some(r) => r,
        None => guild_id.roles(&ctx.http).await.unwrap_or_default(),
    };

    let mut member_roles: Vec<_> = member
        .roles
        .iter()
        .filter(|&&rid| rid != everyone_role)
        .filter_map(|rid| guild_roles.get(rid))
        .collect();
    member_roles.sort_by(|a, b| b.position.cmp(&a.position));

    let role_count = member_roles.len();
    let roles_text = if member_roles.is_empty() {
        "None".to_string()
    } else {
        member_roles
            .iter()
            .take(10)
            .map(|r| format!("<@&{}>", r.id))
            .collect::<Vec<_>>()
            .join(", ")
    };

    let highest_role_str = member_roles
        .first()
        .map(|r| format!("<@&{}>", r.id))
        .unwrap_or_else(|| "@everyone".to_string());

    let display_color = member_roles
        .iter()
        .find(|r| r.colour.0 != 0)
        .map(|r| r.colour)
        .filter(|c| *c != Colour::default())
        .unwrap_or_else(random_color);

    let mut badges: Vec<&str> = Vec::new();
    if let Some(flags) = full_user.public_flags {
        if flags.contains(UserPublicFlags::DISCORD_EMPLOYEE) {
            badges.push("👨‍💼 Discord Staff");
        }
        if flags.contains(UserPublicFlags::PARTNERED_SERVER_OWNER) {
            badges.push("🤝 Partner");
        }
        if flags.contains(UserPublicFlags::BUG_HUNTER_LEVEL_1) {
            badges.push("🐛 Bug Hunter");
        }
        if flags.contains(UserPublicFlags::ACTIVE_DEVELOPER) {
            badges.push("👨‍💻 Active Developer");
        }
        if flags.contains(UserPublicFlags::VERIFIED_BOT) {
            badges.push("✅ Verified Bot");
        }
    }
    if full_user.bot {
        badges.push("🤖 Bot");
    }

    let created_ts = full_user.id.created_at().unix_timestamp();
    let joined_str = member
        .joined_at
        .map(|ts| format!("<t:{}:R>", ts.unix_timestamp()))
        .unwrap_or_else(|| "N/A".to_string());

    let roles_header = format!("🏷️ Roles ({role_count})");
    let mut embed = CreateEmbed::new()
        .color(display_color)
        .title(format!("👤 {}", full_user.tag()))
        .thumbnail(full_user.face())
        .fields([
            ("🆔 User ID", full_user.id.to_string(), true),
            ("🎨 Display Name", member.display_name().to_string(), true),
            (
                "🤖 Bot?",
                if full_user.bot { "Yes" } else { "No" }.to_string(),
                true,
            ),
            ("📅 Account Created", format!("<t:{created_ts}:R>"), true),
            ("📅 Joined Server", joined_str, true),
            ("🎖️ Highest Role", highest_role_str, true),
            (roles_header.as_str(), roles_text, false),
            (
                "🏅 Badges",
                if badges.is_empty() {
                    "None".to_string()
                } else {
                    badges.join(", ")
                },
                false,
            ),
        ])
        .footer(CreateEmbedFooter::new(format!(
            "Requested by {}",
            interaction.user.tag()
        )))
        .timestamp(Timestamp::now());

    if let Some(banner) = full_user.banner_url() {
        embed = embed.image(banner);
    }

    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}
