use std::time::Instant;

use serenity::all::{
    ChannelId, ChannelType, Colour, Context, CreateEmbed, CreateEmbedFooter, CreateMessage,
    GuildId, Message, Permissions, PremiumTier, Timestamp, UserId, UserPublicFlags,
    VerificationLevel,
};

use crate::commands::info::prefix::validate_prefix;
use crate::commands::prefix::{
    check_perm, parse_channel_id, parse_user_id, reply_embed, reply_err, split_first,
};
use crate::db::DEFAULT_PREFIX;
use crate::state::get_state;
use crate::utils::anilist::run_search_from_message;
use crate::utils::embed_utils::{random_color, send_log};

// ── prefix / @Bot prefix <new|reset> ─────────────────────────────────────────

pub async fn cmd_prefix(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    current_prefix: &str,
    args: &str,
) -> anyhow::Result<()> {
    let bot_id = ctx.cache.current_user().id;
    let (arg, _) = split_first(args);

    // No argument -> show current prefix
    if arg.is_empty() {
        let embed = CreateEmbed::new()
            .color(random_color())
            .title("⚙️ Server Prefix")
            .description(format!(
                "Current prefix for this server is `{current_prefix}`.\n\n\
                • Change prefix: `<@{bot_id}> prefix <new_prefix>` (e.g. `<@{bot_id}> prefix ?`)\n\
                • Reset to default: `<@{bot_id}> prefix reset`"
            ))
            .timestamp(Timestamp::now());
        reply_embed(ctx, msg, embed).await?;
        return Ok(());
    }

    if !check_perm(ctx, msg, guild_id, Permissions::MANAGE_GUILD, "Manage Server").await? {
        return Ok(());
    }

    let state = get_state(ctx).await;
    let guild_id_str = guild_id.to_string();

    if arg.eq_ignore_ascii_case("reset") {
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
            .field("🛡️ Reset by", format!("<@{}>", msg.author.id), true)
            .timestamp(Timestamp::now());

        send_log(ctx, guild_id, embed.clone()).await;
        reply_embed(ctx, msg, embed).await?;
        return Ok(());
    }

    let new_prefix = match validate_prefix(arg) {
        Ok(p) => p,
        Err(err_msg) => {
            reply_err(ctx, msg, err_msg).await?;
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
            "Server prefix has been changed to `{new_prefix}`.\n\
            Try `{new_prefix}help` or `<@{bot_id}> prefix reset` to restore default."
        ))
        .fields([
            ("✏️ New Prefix", format!("`{new_prefix}`"), true),
            ("🛡️ Changed by", format!("<@{}>", msg.author.id), true),
        ])
        .timestamp(Timestamp::now());

    send_log(ctx, guild_id, embed.clone()).await;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

// ── help ─────────────────────────────────────────────────────────────────────

pub async fn cmd_help(ctx: &Context, msg: &Message, p: &str) -> anyhow::Result<()> {
    let (bot_id, bot_avatar) = {
        let me = ctx.cache.current_user();
        (me.id, me.face())
    };

    let embed = CreateEmbed::new()
        .color(random_color())
        .title("📖 Command List")
        .description(format!(
            "Both **Slash Commands** (`/`) and **Prefix Commands** (`{p}`) are supported!\n\
            Change prefix anytime with `<@{bot_id}> prefix <new>` (e.g. `<@{bot_id}> prefix ?`)."
        ))
        .thumbnail(bot_avatar)
        .fields([
            (
                "⚙️ Prefix",
                [
                    format!("`{p}prefix` or `<@{bot_id}>` — Show current prefix"),
                    format!("`<@{bot_id}> prefix <new>` — [Manage Server] Change server prefix"),
                    format!("`<@{bot_id}> prefix reset` — [Manage Server] Reset prefix to `!`"),
                ]
                .join("\n"),
                false,
            ),
            (
                "💰 Ekonomi (Rupiah)",
                [
                    format!("`{p}bal [@user]` (alias `uang`, `dompet`) — Cek Dompet, Bank & bunga per jam"),
                    format!("`{p}daily` • `{p}weekly` • `{p}work` (`kerja`) • `{p}beg` (`ngemis`) — Pemasukan Rupiah"),
                    format!("`{p}dep <nominal>` (`setor`) — Deposit Bank (min 25k, format `100k`/`100rb`/`1.5jt`/`all`)"),
                    format!("`{p}wd <nominal>` (`tarik`) — Tarik dari Bank (0% pajak)"),
                    format!("`{p}pay <@user> <nominal>` (`tf`) • `{p}rob <@user>` (`rampok`) — Sosial"),
                    format!("`{p}lb` (`sultan`) • `{p}pajak` (`kas`) — Top 10 Sultan & Kas Bank Negara"),
                    format!("`{p}cf <heads|tails> <bet>` • `{p}slots <bet>` *(GIF, no max bet)* • `{p}bj <bet>` — Minigame"),
                    format!("`{p}eco give/take/set/reset/unjail/kas` — [Admin] Kontrol ekonomi server"),
                ]
                .join("\n"),
                false,
            ),
            (
                "🎙️ Temp Voice",
                [
                    format!("`{p}voice setup <category_id>` / `/voice setup` — [Admin] Setup temp voice"),
                    format!("`{p}voice panel` / `/voice panel` — [Admin] Refresh interface panel"),
                ]
                .join("\n"),
                false,
            ),
            (
                "🎌 Anime & Manga",
                [
                    format!("`{p}anime <title>` / `/anime` — Search anime via AniList"),
                    format!("`{p}manga <title>` / `/manga` — Search manga via AniList"),
                ]
                .join("\n"),
                false,
            ),
            (
                "🛡️ Moderation",
                [
                    format!("`{p}ban <@user> [hours] <reason>` — Ban a user"),
                    format!("`{p}unban <user_id> [reason]` — Unban a user by ID"),
                    format!("`{p}kick <@user> [reason]` — Kick a user"),
                    format!("`{p}mute <@user> <duration> [reason]` — Timeout a user (e.g. `10m`, `2h`)"),
                    format!("`{p}unmute <@user> [reason]` — Remove timeout"),
                    format!("`{p}warn add/list/remove/clear ...` — Manage warnings"),
                    format!("`{p}purge <1-100> [@user]` — Bulk delete messages"),
                    format!("`{p}log set #ch / remove / status` — Configure log channel"),
                ]
                .join("\n"),
                false,
            ),
            (
                "👋 Welcome & Goodbye",
                [
                    format!("`{p}welcome setup/remove/background/text/color/preview/reset`"),
                    format!("`{p}goodbye setup/remove/background/text/color/preview/reset`"),
                ]
                .join("\n"),
                false,
            ),
            (
                "🏷️ Auto-Role & 🎭 Reaction Role",
                [
                    format!("`{p}autorole set @role / remove / status` — Manage auto-role"),
                    format!("`{p}reactionrole create/add/remove/edit/delete/list` (alias `{p}rr`)"),
                ]
                .join("\n"),
                false,
            ),
            (
                "🎉 Giveaway & 🎫 Tickets",
                [
                    format!("`{p}giveaway start/end/reroll/delete/list` (alias `{p}gw`)"),
                    format!("`{p}ticket setup/panel/add/remove` — Ticket system"),
                ]
                .join("\n"),
                false,
            ),
            (
                "ℹ️ Info",
                [
                    format!("`{p}help` — Show this message"),
                    format!("`{p}ping` — Check bot response latency"),
                    format!("`{p}serverinfo` (alias `{p}si`) — Display server info"),
                    format!("`{p}userinfo [@user]` (alias `{p}ui`) — Display user info"),
                    format!("`{p}say [#channel] <message>` — Send a message as the bot"),
                ]
                .join("\n"),
                false,
            ),
        ])
        .footer(
            CreateEmbedFooter::new(format!("Requested by {}", msg.author.tag()))
                .icon_url(msg.author.face()),
        )
        .timestamp(Timestamp::now());

    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

// ── ping ─────────────────────────────────────────────────────────────────────

pub async fn cmd_ping(ctx: &Context, msg: &Message) -> anyhow::Result<()> {
    let start = Instant::now();
    let mut sent = reply_embed(
        ctx,
        msg,
        CreateEmbed::new()
            .color(random_color())
            .description("🏓 Pinging..."),
    )
    .await?;
    let elapsed_ms = start.elapsed().as_millis();
    let _ = sent
        .edit(
            &ctx.http,
            serenity::all::EditMessage::new().embed(
                CreateEmbed::new()
                    .color(0x57F287)
                    .description(format!("🏓 **Pong!** REST latency: `{elapsed_ms}ms`")),
            ),
        )
        .await;
    Ok(())
}

// ── serverinfo ───────────────────────────────────────────────────────────────

pub async fn cmd_serverinfo(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
) -> anyhow::Result<()> {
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
        return reply_err(ctx, msg, "❌ Server data is not available in cache.").await;
    };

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

    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

// ── userinfo ─────────────────────────────────────────────────────────────────

pub async fn cmd_userinfo(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    args: &str,
) -> anyhow::Result<()> {
    let (first, _) = split_first(args);
    let target_user_id = if first.is_empty() {
        msg.author.id
    } else if let Some(uid) = parse_user_id(first) {
        uid
    } else {
        return reply_err(
            ctx,
            msg,
            "❌ Invalid user. Mention a user or provide a valid User ID.",
        )
        .await;
    };

    let Ok(member) = guild_id.member(&ctx.http, target_user_id).await else {
        return reply_err(ctx, msg, "❌ User not found in this server.").await;
    };

    let full_user = target_user_id
        .to_user(&ctx.http)
        .await
        .unwrap_or_else(|_| member.user.clone());

    let everyone_role = guild_id.everyone_role();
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
            msg.author.tag()
        )))
        .timestamp(Timestamp::now());

    if let Some(banner) = full_user.banner_url() {
        embed = embed.image(banner);
    }

    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

// ── say ──────────────────────────────────────────────────────────────────────

pub async fn cmd_say(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    p: &str,
    args: &str,
) -> anyhow::Result<()> {
    if !check_perm(ctx, msg, guild_id, Permissions::MANAGE_MESSAGES, "Manage Messages").await? {
        return Ok(());
    }

    if args.is_empty() {
        return reply_err(ctx, msg, format!("❌ Usage: `{p}say [#channel] <message>`")).await;
    }

    let (first, rest) = split_first(args);
    let (target_ch, text): (ChannelId, &str) =
        if first.starts_with("<#") && first.ends_with('>') && !rest.is_empty() {
            match parse_channel_id(first) {
                Some(cid) => (cid, rest),
                None => (msg.channel_id, args),
            }
        } else {
            (msg.channel_id, args)
        };

    match target_ch
        .send_message(&ctx.http, CreateMessage::new().content(text))
        .await
    {
        Ok(_) => {
            let _ = msg.delete(&ctx.http).await;
        }
        Err(err) => {
            reply_err(ctx, msg, format!("❌ Failed to send message: {err}")).await?;
        }
    }
    Ok(())
}

// ── anime / manga ────────────────────────────────────────────────────────────

pub async fn cmd_anime(ctx: &Context, msg: &Message, p: &str, args: &str) -> anyhow::Result<()> {
    if args.is_empty() {
        return reply_err(ctx, msg, format!("❌ Usage: `{p}anime <title>`")).await;
    }
    run_search_from_message(ctx, msg, "ANIME", args).await;
    Ok(())
}

pub async fn cmd_manga(ctx: &Context, msg: &Message, p: &str, args: &str) -> anyhow::Result<()> {
    if args.is_empty() {
        return reply_err(ctx, msg, format!("❌ Usage: `{p}manga <title>`")).await;
    }
    run_search_from_message(ctx, msg, "MANGA", args).await;
    Ok(())
}
