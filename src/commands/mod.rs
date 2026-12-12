pub mod anime;
pub mod economy;
pub mod info;
pub mod moderation;
pub mod prefix;
pub mod tickets;
pub mod voice;

use serenity::all::{
    Attachment, ChannelId, CommandInteraction, Context, CreateCommand, GuildId, Member,
    PartialChannel, PartialMember, Permissions, ResolvedOption, ResolvedValue, Role, User,
};

/// Returns all 37 slash command definitions for deployment via `deploy-commands`.
pub fn all_commands() -> Vec<CreateCommand> {
    vec![
        // Anime & Manga
        anime::anime::register(),
        anime::manga::register(),
        // Economy (Rupiah)
        economy::register_balance(),
        economy::register_daily(),
        economy::register_weekly(),
        economy::register_work(),
        economy::register_beg(),
        economy::register_deposit(),
        economy::register_withdraw(),
        economy::register_pay(),
        economy::register_rob(),
        economy::register_leaderboard(),
        economy::register_pajak(),
        // Economy Minigames & Admin Control
        economy::minigames::register_coinflip(),
        economy::minigames::register_slots(),
        economy::minigames::register_blackjack(),
        economy::admin::register(),
        // Info & Greetings
        info::welcome::register(),
        info::goodbye::register(),
        info::help::register(),
        info::prefix::register(),
        info::info::register_serverinfo(),
        info::info::register_userinfo(),
        info::say::register(),
        // Moderation & Engagement
        moderation::autorole::register(),
        moderation::giveaway::register(),
        moderation::log::register(),
        moderation::mod_cmd::register_ban(),
        moderation::mod_cmd::register_unban(),
        moderation::mod_cmd::register_kick(),
        moderation::mod_cmd::register_mute(),
        moderation::mod_cmd::register_unmute(),
        moderation::mod_cmd::register_purge(),
        moderation::reactionrole::register(),
        moderation::warn::register(),
        // Tickets
        tickets::ticket::register(),
        // Temp Voice
        voice::tempvoice::register(),
    ]
}

/// Dispatch an incoming slash command interaction to its handler.
pub async fn dispatch_command(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    match interaction.data.name.as_str() {
        "anime" => anime::anime::run(ctx, interaction).await,
        "manga" => anime::manga::run(ctx, interaction).await,
        "balance" => economy::run_balance(ctx, interaction).await,
        "daily" => economy::run_daily(ctx, interaction).await,
        "weekly" => economy::run_weekly(ctx, interaction).await,
        "work" => economy::run_work(ctx, interaction).await,
        "beg" => economy::run_beg(ctx, interaction).await,
        "deposit" => economy::run_deposit(ctx, interaction).await,
        "withdraw" => economy::run_withdraw(ctx, interaction).await,
        "pay" => economy::run_pay(ctx, interaction).await,
        "rob" => economy::run_rob(ctx, interaction).await,
        "leaderboard" => economy::run_leaderboard(ctx, interaction).await,
        "pajak" => economy::run_pajak(ctx, interaction).await,
        "coinflip" => economy::minigames::run_coinflip(ctx, interaction).await,
        "slots" => economy::minigames::run_slots(ctx, interaction).await,
        "blackjack" => economy::minigames::run_blackjack(ctx, interaction).await,
        "eco" => economy::admin::run(ctx, interaction).await,
        "welcome" => info::welcome::run(ctx, interaction).await,
        "goodbye" => info::goodbye::run(ctx, interaction).await,
        "help" => info::help::run(ctx, interaction).await,
        "prefix" => info::prefix::run(ctx, interaction).await,
        "serverinfo" => info::info::run_serverinfo(ctx, interaction).await,
        "userinfo" => info::info::run_userinfo(ctx, interaction).await,
        "say" => info::say::run(ctx, interaction).await,
        "autorole" => moderation::autorole::run(ctx, interaction).await,
        "giveaway" => moderation::giveaway::run(ctx, interaction).await,
        "log" => moderation::log::run(ctx, interaction).await,
        "ban" => moderation::mod_cmd::run_ban(ctx, interaction).await,
        "unban" => moderation::mod_cmd::run_unban(ctx, interaction).await,
        "kick" => moderation::mod_cmd::run_kick(ctx, interaction).await,
        "mute" => moderation::mod_cmd::run_mute(ctx, interaction).await,
        "unmute" => moderation::mod_cmd::run_unmute(ctx, interaction).await,
        "purge" => moderation::mod_cmd::run_purge(ctx, interaction).await,
        "reactionrole" => moderation::reactionrole::run(ctx, interaction).await,
        "warn" => moderation::warn::run(ctx, interaction).await,
        "ticket" => tickets::ticket::run(ctx, interaction).await,
        "voice" => voice::tempvoice::run(ctx, interaction).await,
        _ => Ok(()),
    }
}

/// Dispatch an incoming autocomplete interaction.
pub async fn dispatch_autocomplete(
    ctx: &Context,
    interaction: &CommandInteraction,
) -> anyhow::Result<()> {
    match interaction.data.name.as_str() {
        "giveaway" => moderation::giveaway::autocomplete(ctx, interaction).await,
        "reactionrole" => moderation::reactionrole::autocomplete(ctx, interaction).await,
        _ => Ok(()),
    }
}

// ── Option extraction helpers ────────────────────────────────────────────────

pub fn get_subcommand<'a>(
    options: &'a [ResolvedOption<'a>],
) -> Option<(&'a str, &'a [ResolvedOption<'a>])> {
    options.iter().find_map(|opt| match &opt.value {
        ResolvedValue::SubCommand(sub_opts) => Some((opt.name, sub_opts.as_slice())),
        _ => None,
    })
}

pub fn get_str<'a>(options: &'a [ResolvedOption<'a>], name: &str) -> Option<&'a str> {
    options.iter().find_map(|opt| {
        if opt.name == name {
            if let ResolvedValue::String(s) = opt.value {
                return Some(s);
            }
        }
        None
    })
}

pub fn get_int(options: &[ResolvedOption<'_>], name: &str) -> Option<i64> {
    options.iter().find_map(|opt| {
        if opt.name == name {
            if let ResolvedValue::Integer(i) = opt.value {
                return Some(i);
            }
        }
        None
    })
}

pub fn get_bool(options: &[ResolvedOption<'_>], name: &str) -> Option<bool> {
    options.iter().find_map(|opt| {
        if opt.name == name {
            if let ResolvedValue::Boolean(b) = opt.value {
                return Some(b);
            }
        }
        None
    })
}

pub fn get_user<'a>(
    options: &'a [ResolvedOption<'a>],
    name: &str,
) -> Option<(&'a User, Option<&'a PartialMember>)> {
    options.iter().find_map(|opt| {
        if opt.name == name {
            if let ResolvedValue::User(u, m) = opt.value {
                return Some((u, m));
            }
        }
        None
    })
}

pub fn get_channel<'a>(options: &'a [ResolvedOption<'a>], name: &str) -> Option<&'a PartialChannel> {
    options.iter().find_map(|opt| {
        if opt.name == name {
            if let ResolvedValue::Channel(c) = opt.value {
                return Some(c);
            }
        }
        None
    })
}

pub fn get_role<'a>(options: &'a [ResolvedOption<'a>], name: &str) -> Option<&'a Role> {
    options.iter().find_map(|opt| {
        if opt.name == name {
            if let ResolvedValue::Role(r) = opt.value {
                return Some(r);
            }
        }
        None
    })
}

pub fn get_attachment<'a>(options: &'a [ResolvedOption<'a>], name: &str) -> Option<&'a Attachment> {
    options.iter().find_map(|opt| {
        if opt.name == name {
            if let ResolvedValue::Attachment(a) = opt.value {
                return Some(a);
            }
        }
        None
    })
}

// ── Role hierarchy & permission helpers ──────────────────────────────────────

/// Returns the bot's highest role position in the guild (0 if only `@everyone`).
pub async fn bot_highest_role_position(ctx: &Context, guild_id: GuildId) -> u16 {
    let bot_id = ctx.cache.current_user().id;
    if let Some(guild) = ctx.cache.guild(guild_id) {
        if let Some(me) = guild.members.get(&bot_id) {
            return me
                .roles
                .iter()
                .filter_map(|r| guild.roles.get(r).map(|role| role.position))
                .max()
                .unwrap_or(0);
        }
    }
    // Fallback to HTTP if not cached
    if let (Ok(me), Ok(roles)) = (
        guild_id.member(&ctx.http, bot_id).await,
        guild_id.roles(&ctx.http).await,
    ) {
        return me
            .roles
            .iter()
            .filter_map(|r| roles.get(r).map(|role| role.position))
            .max()
            .unwrap_or(0);
    }
    0
}

/// Checks whether the bot can moderate (ban/kick/timeout) a target member based on role hierarchy
/// and guild ownership.
pub async fn bot_can_manage_member(
    ctx: &Context,
    guild_id: GuildId,
    target: &Member,
    required_perm: Permissions,
) -> bool {
    let bot_id = ctx.cache.current_user().id;
    if target.user.id == bot_id {
        return false;
    }

    // Check cached guild data first
    if let Some(guild) = ctx.cache.guild(guild_id) {
        if guild.owner_id == target.user.id {
            return false;
        }
        let Some(me) = guild.members.get(&bot_id) else {
            return false;
        };

        // Check bot guild-level permissions
        let mut bot_perms = guild
            .roles
            .get(&guild_id.everyone_role())
            .map(|r| r.permissions)
            .unwrap_or(Permissions::empty());
        let mut bot_max_pos = 0_u16;
        for r_id in &me.roles {
            if let Some(role) = guild.roles.get(r_id) {
                bot_perms |= role.permissions;
                bot_max_pos = bot_max_pos.max(role.position);
            }
        }
        if !bot_perms.administrator() && !bot_perms.contains(required_perm) {
            return false;
        }

        if guild.owner_id == bot_id {
            return true;
        }

        let target_max_pos = target
            .roles
            .iter()
            .filter_map(|r| guild.roles.get(r).map(|role| role.position))
            .max()
            .unwrap_or(0);

        return bot_max_pos > target_max_pos;
    }

    // Fallback: allow Discord API to enforce if guild is uncached
    true
}

/// Checks whether the bot has a specific permission in a channel.
pub async fn bot_has_channel_perm(
    ctx: &Context,
    guild_id: GuildId,
    channel_id: ChannelId,
    perm: Permissions,
) -> bool {
    let bot_id = ctx.cache.current_user().id;
    if let Some(guild) = ctx.cache.guild(guild_id) {
        if let (Some(channel), Some(me)) =
            (guild.channels.get(&channel_id), guild.members.get(&bot_id))
        {
            return guild.user_permissions_in(channel, me).contains(perm);
        }
    }
    true
}

/// Extract guild name and icon URL from cache (with HTTP fallback).
pub async fn get_guild_meta(ctx: &Context, guild_id: GuildId) -> (String, Option<String>, u64) {
    if let Some(guild) = ctx.cache.guild(guild_id) {
        return (guild.name.clone(), guild.icon_url(), guild.member_count);
    }
    if let Ok(pg) = guild_id.to_partial_guild_with_counts(&ctx.http).await {
        return (
            pg.name.clone(),
            pg.icon_url(),
            pg.approximate_member_count.unwrap_or(0),
        );
    }
    ("Server".to_string(), None, 0)
}
