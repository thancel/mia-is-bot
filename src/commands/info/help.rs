use serenity::all::{
    CommandInteraction, Context, CreateCommand, CreateEmbed, CreateEmbedFooter, Timestamp,
};

use crate::db::DEFAULT_PREFIX;
use crate::state::get_state;
use crate::utils::embed_utils::{random_color, reply_cmd_embed};

pub fn register() -> CreateCommand {
    CreateCommand::new("help").description("📖 Show all available commands")
}

pub async fn run(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let (bot_id, bot_avatar) = {
        let me = ctx.cache.current_user();
        (me.id, me.face())
    };

    let prefix = if let Some(guild_id) = interaction.guild_id {
        let state = get_state(ctx).await;
        state
            .db
            .get_guild_config(&guild_id.to_string())
            .await
            .map(|c| c.effective_prefix().to_string())
            .unwrap_or_else(|_| DEFAULT_PREFIX.to_string())
    } else {
        DEFAULT_PREFIX.to_string()
    };

    let embed = CreateEmbed::new()
        .color(random_color())
        .title("📖 Command List")
        .description(format!(
            "Supports both **Slash Commands** (`/`) and **Prefix Commands** (`{prefix}`).\n\
            Change prefix anytime with `<@{bot_id}> prefix <new>` (e.g. `<@{bot_id}> prefix ?`) or `/prefix set`."
        ))
        .thumbnail(bot_avatar)
        .fields([
            (
                "⚙️ Prefix",
                [
                    format!("`{prefix}prefix` or `<@{bot_id}>` — Show current prefix"),
                    format!("`<@{bot_id}> prefix <new>` / `/prefix set` — [Manage Server] Change prefix"),
                    format!("`<@{bot_id}> prefix reset` / `/prefix reset` — [Manage Server] Reset to `!`"),
                ]
                .join("\n"),
                false,
            ),
            (
                "💰 Ekonomi (Rupiah)",
                [
                    format!("`/balance [@user]` / `{prefix}bal` — Cek Dompet, Bank, bunga per jam, & rank"),
                    format!("`/daily` • `/weekly` • `/work` • `/beg` — Klaim & kerja dapat Rupiah (+chat pasif)"),
                    format!("`/deposit <nominal>` / `{prefix}dep` — Setor Bank (min 25k, pajak 5%-10%, bunga 6%-9.5%/hari)"),
                    format!("`/withdraw <nominal>` / `{prefix}wd` — Tarik dari Bank (0% pajak, reset streak)"),
                    format!("`/pay <@user> <nominal>` / `{prefix}pay` — Transfer (pajak 1%-12.5% ke Bank Negara)"),
                    format!("`/rob <@user>` / `{prefix}rob` — Rampok Dompet member (Bank aman; gagal denda & penjara 30m)"),
                    format!("`/leaderboard` / `{prefix}lb` • `/pajak` / `{prefix}pajak` — Top Sultan & Kas Bank Negara"),
                    format!("`/coinflip` (`{prefix}cf`) • `/slots` (`{prefix}slots`, GIF tanpa max bet) • `/blackjack` (`{prefix}bj`) — Minigame"),
                    format!("`/eco give/take/set/reset/resetall/unjail/kas` — [Admin] Kontrol ekonomi server"),
                ]
                .join("\n"),
                false,
            ),
            (
                "🎙️ Temp Voice",
                [
                    "`/voice setup <category>` — [Admin] Create trigger channel + interface panel",
                    "`/voice panel` — [Admin] Refresh and resend the interface panel",
                    "",
                    "**Panel Buttons** *(in #🎙️・interface)*",
                    "✏️ **Name** — Rename (auto-saved)  •  🔒 **Limit** — User limit (auto-saved)",
                    "🛡️ **Privacy** — Lock/Unlock  •  ⏳ **Waiting R.** — Waiting room",
                    "👤 **Trust/Untrust** — Manage access  •  🚫 **Block/Unblock** — Block user",
                    "🦶 **Kick** — Kick user  •  👑 **Claim** — Claim ownership",
                    "🔄 **Transfer** — Transfer owner  •  🗑️ **Delete** — Delete channel",
                    "📩 **Invite** — DM join link  •  🎧 **Bitrate** — Audio quality  •  ♻️ **Reset** — Clear preset",
                ]
                .join("\n"),
                false,
            ),
            (
                "🎌 Anime & Manga",
                [
                    format!("`/anime <title>` / `{prefix}anime <title>` — Search anime via AniList"),
                    format!("`/manga <title>` / `{prefix}manga <title>` — Search manga via AniList"),
                ]
                .join("\n"),
                false,
            ),
            (
                "🛡️ Moderation",
                [
                    "`/ban <user> <reason> [hours]` — Ban a user (optional: temporary)",
                    "`/unban <id> <reason>` — Unban a user by ID",
                    "`/kick <user> <reason>` — Kick a user from the server",
                    "`/mute <user> <duration> <reason>` — Timeout a user",
                    "`/unmute <user> <reason>` — Remove a user's timeout",
                    "`/warn add/list/remove/clear` — Manage user warnings",
                    "`/purge <amount> [user]` — Bulk delete messages (max 100)",
                    "`/log set/remove/status` — Configure the moderation log channel",
                ]
                .join("\n"),
                false,
            ),
            (
                "👋 Welcome & Goodbye",
                [
                    "`/welcome setup/remove/background/text/color/preview/reset`",
                    "`/goodbye setup/remove/background/text/color/preview/reset`",
                ]
                .join("\n"),
                false,
            ),
            (
                "🏷️ Auto-Role",
                [
                    "`/autorole set <role>` — Set auto-role for new members",
                    "`/autorole remove` — Remove the auto-role",
                    "`/autorole status` — Show current auto-role config",
                ]
                .join("\n"),
                false,
            ),
            (
                "🎭 Reaction Role",
                [
                    "`/reactionrole create <channel> <title>` — Create a role panel",
                    "`/reactionrole add <panel_id> <role> <label>` — Add a role button",
                    "`/reactionrole remove <panel_id> <role>` — Remove a role button",
                    "`/reactionrole edit <panel_id> [title] [desc] [color]` — Edit a panel",
                    "`/reactionrole delete <panel_id>` — Delete a panel",
                    "`/reactionrole list` — List all panels",
                ]
                .join("\n"),
                false,
            ),
            (
                "🎉 Giveaway",
                [
                    "`/giveaway start <prize> <duration> [ping] [role]` — Start a giveaway",
                    "`/giveaway end <id>` — End early",
                    "`/giveaway reroll <id>` — Reroll winner(s)",
                    "`/giveaway delete <id>` — Cancel & delete",
                    "`/giveaway list` — List all giveaways",
                ]
                .join("\n"),
                false,
            ),
            (
                "🎫 Tickets",
                [
                    "`/ticket setup [logs] [role]` — [Admin] Set up the ticket system",
                    "`/ticket panel` — [Admin] Resend the ticket opening panel",
                    "`/ticket add <user>` — Add a user to the current ticket",
                    "`/ticket remove <user>` — Remove a user from the current ticket",
                ]
                .join("\n"),
                false,
            ),
            (
                "ℹ️ Info",
                [
                    format!("`/help` / `{prefix}help` — Show this message"),
                    format!("`{prefix}ping` — Check bot latency"),
                    format!("`/serverinfo` / `{prefix}serverinfo` — Display server information"),
                    format!("`/userinfo [user]` / `{prefix}userinfo [@user]` — Display user information"),
                    format!("`/say <message> [channel]` / `{prefix}say [#ch] <msg>` — Send a message as the bot"),
                ]
                .join("\n"),
                false,
            ),
        ])
        .footer(
            CreateEmbedFooter::new(format!("Requested by {}", interaction.user.tag()))
                .icon_url(interaction.user.face()),
        )
        .timestamp(Timestamp::now());

    reply_cmd_embed(ctx, interaction, embed, true).await?;
    Ok(())
}
