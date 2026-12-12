//! Rupiah (`Rp`) Economy Minigames (Phase 5):
//! - `/coinflip <side> <bet>` (`!cf`) — 50:50 coin toss (max bet Rp 100.000)
//! - `/slots <bet>` (`!slots`) — Animated GIF 3-reel slot machine (Suspense Mode, 1.5x–5x, no max bet)
//! - `/blackjack <bet>` (`!bj`) — Interactive Discord-button Blackjack (Hit / Stand / Double Down, max bet Rp 250.000)
//!
//! All minigames enforce the 30-minute Jail guard and 5-second anti-spam cooldown.

use std::time::{Duration, Instant};

use chrono::Utc;
use serenity::all::{
    ButtonStyle, CommandInteraction, CommandOptionType, ComponentInteraction, Context,
    CreateActionRow, CreateAttachment, CreateButton, CreateCommand, CreateCommandOption,
    CreateEmbed, CreateEmbedFooter, CreateInteractionResponse, CreateInteractionResponseMessage,
    EditAttachments, EditInteractionResponse, GuildId, ReactionType, Timestamp, User, UserId,
};

use crate::commands::economy::{check_jail, guild_only_guard};
use crate::commands::get_str;
use crate::state::{get_state, BlackjackGame, BotState};
use crate::utils::economy::{
    format_hand, format_rupiah, hand_value, new_shuffled_deck, parse_rupiah, roll_coinflip,
    roll_slots, CoinSide, BLACKJACK_EXPIRE_SECS, BLACKJACK_MAX_BET, COINFLIP_MAX_BET,
    MINIGAME_COOLDOWN_SECS, MINIGAME_MIN_BET,
};
use crate::utils::embed_utils::{
    edit_cmd_embed, fixed_embed, reply_cmd_embed, reply_component_embed,
};
use crate::utils::slots_gif::{render_slots_gif, SlotsGifParams};

pub const SLOTS_GIF_FILENAME: &str = "slots.gif";
pub const SLOTS_SUSPENSE_WAIT_MS: u64 = 2_300;

/// Prepared animated slot spin with GIF bytes and both suspense + revealed embeds.
pub struct PreparedSlots {
    pub gif_bytes: Vec<u8>,
    pub spinning_embed: CreateEmbed,
    pub final_embed: CreateEmbed,
}

// ── Slash Command Definitions ────────────────────────────────────────────────

pub fn register_coinflip() -> CreateCommand {
    CreateCommand::new("coinflip")
        .description("🪙 Taruhan lempar koin 50:50 pakai Rupiah (max Rp 100.000)")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "side",
                "Pilih sisi koin",
            )
            .required(true)
            .add_string_choice("🦅 Garuda (Heads)", "heads")
            .add_string_choice("🔢 Angka (Tails)", "tails"),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "bet",
                "Taruhan (contoh: 5k, 25rb, 100k, all)",
            )
            .required(true),
        )
}

pub fn register_slots() -> CreateCommand {
    CreateCommand::new("slots")
        .description("🎰 Putar mesin slot GIF Rupiah (1.5x–5x, tanpa batas max bet)")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "bet",
                "Taruhan tanpa max bet (contoh: 5k, 100rb, 10jt, all)",
            )
            .required(true),
        )
}

pub fn register_blackjack() -> CreateCommand {
    CreateCommand::new("blackjack")
        .description("🃏 Main Blackjack 21 interaktif dengan tombol Hit / Stand / Double (max Rp 250.000)")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "bet",
                "Taruhan (contoh: 10k, 50rb, 250k, all)",
            )
            .required(true),
        )
}

// ── Slash Command Runners ────────────────────────────────────────────────────

pub async fn run_coinflip(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = guild_only_guard(ctx, interaction).await? else {
        return Ok(());
    };
    let opts = interaction.data.options();
    let side = get_str(&opts, "side").unwrap_or("");
    let bet = get_str(&opts, "bet").unwrap_or("");
    let embed = exec_coinflip(ctx, guild_id, &interaction.user, side, bet).await?;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

pub async fn run_slots(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = guild_only_guard(ctx, interaction).await? else {
        return Ok(());
    };
    interaction.defer(&ctx.http).await?;

    let opts = interaction.data.options();
    let bet = get_str(&opts, "bet").unwrap_or("");

    let spin = match prepare_slots_spin(ctx, guild_id, &interaction.user, bet).await? {
        Ok(s) => s,
        Err(err_embed) => {
            edit_cmd_embed(ctx, interaction, err_embed).await?;
            return Ok(());
        }
    };

    // Phase 1 (Suspense): post spinning GIF + blurple "Memutar..." embed
    let attachment = CreateAttachment::bytes(spin.gif_bytes, SLOTS_GIF_FILENAME);
    let sent = interaction
        .edit_response(
            &ctx.http,
            EditInteractionResponse::new()
                .embed(spin.spinning_embed)
                .new_attachment(attachment),
        )
        .await?;

    // Wait until the staggered GIF reels finish locking onto the result
    tokio::time::sleep(Duration::from_millis(SLOTS_SUSPENSE_WAIT_MS)).await;

    // Phase 2 (Reveal): keep the slots.gif attachment and reveal final outcome + balance
    let mut reveal = EditInteractionResponse::new().embed(spin.final_embed);
    if !sent.attachments.is_empty() {
        reveal = reveal.attachments(EditAttachments::keep_all(&sent));
    }
    interaction.edit_response(&ctx.http, reveal).await?;
    Ok(())
}

pub async fn run_blackjack(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = guild_only_guard(ctx, interaction).await? else {
        return Ok(());
    };
    let opts = interaction.data.options();
    let bet = get_str(&opts, "bet").unwrap_or("");
    let (embed, components) = exec_blackjack(ctx, guild_id, &interaction.user, bet).await?;
    interaction
        .create_response(
            &ctx.http,
            CreateInteractionResponse::Message(
                CreateInteractionResponseMessage::new()
                    .embed(embed)
                    .components(components),
            ),
        )
        .await?;
    Ok(())
}

// ── Anti-Spam Cooldown Helper ────────────────────────────────────────────────

async fn check_cooldown(state: &BotState, guild_id: GuildId, user_id: UserId) -> Option<u64> {
    let now = Instant::now();
    let cd = Duration::from_secs(MINIGAME_COOLDOWN_SECS);
    let map = state.minigame_cooldowns.lock().await;
    if let Some(&last) = map.get(&(guild_id, user_id)) {
        let elapsed = now.duration_since(last);
        if elapsed < cd {
            return Some((cd - elapsed).as_secs().max(1));
        }
    }
    None
}

async fn stamp_cooldown(state: &BotState, guild_id: GuildId, user_id: UserId) {
    let mut map = state.minigame_cooldowns.lock().await;
    map.insert((guild_id, user_id), Instant::now());
}

fn validate_bet(raw_bet: &str, cash: i64, max_bet: Option<i64>) -> Result<i64, CreateEmbed> {
    if cash < MINIGAME_MIN_BET {
        return Err(fixed_embed(
            0xED4245,
            format!(
                "❌ Saldo Dompet kamu tidak cukup! Minimal taruhan adalah **{}** (Dompet kamu: **{}**).",
                format_rupiah(MINIGAME_MIN_BET),
                format_rupiah(cash)
            ),
        ));
    }

    let max_for_all = match max_bet {
        Some(cap) => cash.min(cap),
        None => cash,
    };
    let Some(bet) = parse_rupiah(raw_bet, max_for_all) else {
        return Err(fixed_embed(
            0xED4245,
            "❌ Format taruhan tidak valid!\nContoh: `5k`, `25rb`, `50000`, `all`.",
        ));
    };

    if bet < MINIGAME_MIN_BET {
        return Err(fixed_embed(
            0xED4245,
            format!(
                "❌ Minimal taruhan adalah **{}**.",
                format_rupiah(MINIGAME_MIN_BET)
            ),
        ));
    }

    if let Some(cap) = max_bet {
        if bet > cap {
            return Err(fixed_embed(
                0xED4245,
                format!(
                    "❌ Maksimal taruhan untuk game ini adalah **{}**.",
                    format_rupiah(cap)
                ),
            ));
        }
    }

    if bet > cash {
        return Err(fixed_embed(
            0xED4245,
            format!(
                "❌ Saldo Dompet tidak cukup!\nDompet kamu: **{}** • Taruhan: **{}**.",
                format_rupiah(cash),
                format_rupiah(bet)
            ),
        ));
    }

    Ok(bet)
}

// ── Coinflip Core ────────────────────────────────────────────────────────────

pub async fn exec_coinflip(
    ctx: &Context,
    guild_id: GuildId,
    user: &User,
    raw_side: &str,
    raw_bet: &str,
) -> anyhow::Result<CreateEmbed> {
    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let uid = user.id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    let cfg = state.db.get_guild_config(&guild_key).await?;
    if let Some(jail_embed) = check_jail(&cfg, &uid, now_ms) {
        return Ok(jail_embed);
    }

    if let Some(wait_s) = check_cooldown(&state, guild_id, user.id).await {
        return Ok(fixed_embed(
            0xFEE75C,
            format!("⏳ Tunggu **{wait_s} detik** sebelum bermain minigame lagi."),
        ));
    }

    let Some(chosen) = CoinSide::parse(raw_side) else {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Pilih sisi koin yang valid: `heads` (`garuda` / `kepala`) atau `tails` (`angka` / `ekor`).",
        ));
    };

    let cash = cfg
        .economy_accounts
        .get(&uid)
        .map(|a| a.cash)
        .unwrap_or(0);
    let bet = match validate_bet(raw_bet, cash, Some(COINFLIP_MAX_BET)) {
        Ok(b) => b,
        Err(e) => return Ok(e),
    };

    stamp_cooldown(&state, guild_id, user.id).await;

    let landed = roll_coinflip();
    let won = landed == chosen;

    let mut new_cash = 0_i64;
    let mut wins = 0_u64;
    let mut losses = 0_u64;

    state
        .db
        .update_guild_config(&guild_key, |c| {
            let acc = c.economy_accounts.entry(uid.clone()).or_default();
            if won {
                acc.cash = acc.cash.saturating_add(bet);
                acc.minigame_wins = acc.minigame_wins.saturating_add(1);
            } else {
                acc.cash = acc.cash.saturating_sub(bet);
                acc.minigame_losses = acc.minigame_losses.saturating_add(1);
            }
            new_cash = acc.cash;
            wins = acc.minigame_wins;
            losses = acc.minigame_losses;
        })
        .await?;

    let (color, title, result_line) = if won {
        (
            0x57F287,
            "🪙 Coinflip — MENANG!",
            format!("🎉 Kamu menang **+{}**!", format_rupiah(bet)),
        )
    } else {
        (
            0xED4245,
            "🪙 Coinflip — KALAH!",
            format!("💸 Kamu kalah **-{}**.", format_rupiah(bet)),
        )
    };

    let embed = CreateEmbed::new()
        .color(color)
        .title(title)
        .description(format!(
            "• Pilihanmu: **{}**\n\
             • Hasil koin: **{}**\n\n\
             {result_line}",
            chosen.label(),
            landed.label()
        ))
        .fields([
            ("🎲 Taruhan", format!("**{}**", format_rupiah(bet)), true),
            ("💵 Saldo Dompet", format!("**{}**", format_rupiah(new_cash)), true),
        ])
        .footer(CreateEmbedFooter::new(format!(
            "{} • Rekor Minigame: {wins}W / {losses}L",
            user.name
        )))
        .timestamp(Timestamp::now());

    Ok(embed)
}

// ── Slots Core (Animated GIF + Suspense Mode, Unlimited Max Bet) ───────────────

pub async fn prepare_slots_spin(
    ctx: &Context,
    guild_id: GuildId,
    user: &User,
    raw_bet: &str,
) -> anyhow::Result<Result<PreparedSlots, CreateEmbed>> {
    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let uid = user.id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    let cfg = state.db.get_guild_config(&guild_key).await?;
    if let Some(jail_embed) = check_jail(&cfg, &uid, now_ms) {
        return Ok(Err(jail_embed));
    }

    if let Some(wait_s) = check_cooldown(&state, guild_id, user.id).await {
        return Ok(Err(fixed_embed(
            0xFEE75C,
            format!("⏳ Tunggu **{wait_s} detik** sebelum bermain minigame lagi."),
        )));
    }

    let cash = cfg
        .economy_accounts
        .get(&uid)
        .map(|a| a.cash)
        .unwrap_or(0);
    // Slots has NO max bet limit (only MINIGAME_MIN_BET and player's Dompet balance)
    let bet = match validate_bet(raw_bet, cash, None) {
        Ok(b) => b,
        Err(e) => return Ok(Err(e)),
    };

    stamp_cooldown(&state, guild_id, user.id).await;

    let res = roll_slots();
    // Exact integer math in i128 prevents precision loss on huge unlimited bets
    let gross_i128 = if res.multiplier_tenths > 0 {
        ((bet as i128) * (res.multiplier_tenths as i128) + 5) / 10
    } else {
        0
    };
    let gross_payout = gross_i128.min(i64::MAX as i128) as i64;
    let net_delta = gross_payout.saturating_sub(bet);
    let won = gross_payout > 0;
    let mult_display = (res.multiplier_tenths as f64) / 10.0;

    let bet_display = format_rupiah(bet);
    let banner_text = if res.multiplier_tenths >= 35 {
        format!("JACKPOT {mult_display:.1}x!")
    } else if res.multiplier_tenths >= 20 {
        format!("MENANG {mult_display:.1}x!")
    } else if res.multiplier_tenths > 0 {
        format!("2 COCOK {mult_display:.1}x!")
    } else {
        "BELUM BERUNTUNG".to_string()
    };

    let gif_bytes = render_slots_gif(
        state.fonts.clone(),
        SlotsGifParams {
            indices: res.indices,
            multiplier_tenths: res.multiplier_tenths,
            bet_display: bet_display.clone(),
            banner_text,
        },
    )
    .await?;

    let mut new_cash = 0_i64;
    let mut wins = 0_u64;
    let mut losses = 0_u64;

    state
        .db
        .update_guild_config(&guild_key, |c| {
            let acc = c.economy_accounts.entry(uid.clone()).or_default();
            acc.cash = acc.cash.saturating_sub(bet).saturating_add(gross_payout);
            if won {
                acc.minigame_wins = acc.minigame_wins.saturating_add(1);
            } else {
                acc.minigame_losses = acc.minigame_losses.saturating_add(1);
            }
            new_cash = acc.cash;
            wins = acc.minigame_wins;
            losses = acc.minigame_losses;
        })
        .await?;

    let attachment_url = format!("attachment://{SLOTS_GIF_FILENAME}");

    let spinning_embed = CreateEmbed::new()
        .color(0x5865F2)
        .title("🎰 Mesin Slot Rupiah — Memutar...")
        .description(format!(
            "Taruhan: **{bet_display}**\n⏳ Gulungan sedang berputar... Semoga beruntung!"
        ))
        .image(attachment_url.clone())
        .footer(CreateEmbedFooter::new(format!(
            "{} • Menunggu hasil putaran...",
            user.name
        )))
        .timestamp(Timestamp::now());

    let (color, headline, outcome_line) = if res.multiplier_tenths >= 30 {
        (
            0xFEE75C,
            "🎰 Mesin Slot Rupiah — JACKPOT!",
            format!(
                "🎉 **{}** (`{mult_display:.1}x`) — Total dapat **{}** *(profit +{})*!",
                res.label,
                format_rupiah(gross_payout),
                format_rupiah(net_delta)
            ),
        )
    } else if won {
        (
            0x57F287,
            "🎰 Mesin Slot Rupiah — MENANG!",
            format!(
                "✨ **{}** (`{mult_display:.1}x`) — Total dapat **{}** *(profit +{})*!",
                res.label,
                format_rupiah(gross_payout),
                format_rupiah(net_delta)
            ),
        )
    } else {
        (
            0xED4245,
            "🎰 Mesin Slot Rupiah — KALAH",
            format!("💸 **{}** — Kamu kalah **-{bet_display}**.", res.label),
        )
    };

    let final_embed = CreateEmbed::new()
        .color(color)
        .title(headline)
        .description(format!(
            "Hasil: **{} │ {} │ {}**\n{outcome_line}",
            res.reels[0], res.reels[1], res.reels[2]
        ))
        .image(attachment_url)
        .fields([
            ("🎲 Taruhan", format!("**{bet_display}**"), true),
            ("💵 Saldo Dompet", format!("**{}**", format_rupiah(new_cash)), true),
            (
                "📊 Tabel Multiplier",
                "2 sama `1.5x` • 🍒 `2x` • 🍋 `2.5x` • 🍇 `3x` • 🔔 `3.5x` • 7️⃣ `4.5x` • 💎 `5x` *(tanpa max bet)*"
                    .to_string(),
                false,
            ),
        ])
        .footer(CreateEmbedFooter::new(format!(
            "{} • Rekor Minigame: {wins}W / {losses}L",
            user.name
        )))
        .timestamp(Timestamp::now());

    Ok(Ok(PreparedSlots {
        gif_bytes,
        spinning_embed,
        final_embed,
    }))
}

// ── Blackjack Core & Interactive Buttons ─────────────────────────────────────

fn build_blackjack_buttons(game_id: &str, can_double: bool) -> Vec<CreateActionRow> {
    let hit_btn = CreateButton::new(format!("bj_hit_{game_id}"))
        .emoji(ReactionType::Unicode("🃏".to_string()))
        .label("Hit")
        .style(ButtonStyle::Primary);
    let stand_btn = CreateButton::new(format!("bj_stand_{game_id}"))
        .emoji(ReactionType::Unicode("✋".to_string()))
        .label("Stand")
        .style(ButtonStyle::Success);
    let double_btn = CreateButton::new(format!("bj_double_{game_id}"))
        .emoji(ReactionType::Unicode("💰".to_string()))
        .label("Double Down")
        .style(ButtonStyle::Secondary)
        .disabled(!can_double);

    vec![CreateActionRow::Buttons(vec![hit_btn, stand_btn, double_btn])]
}

fn build_active_blackjack_embed(game: &BlackjackGame, cash_remaining: i64) -> CreateEmbed {
    let p_val = hand_value(&game.player_hand);
    let dealer_up = game
        .dealer_hand
        .first()
        .map(|c| c.display())
        .unwrap_or_else(|| "`?`".to_string());
    let dealer_up_val = game
        .dealer_hand
        .first()
        .map(|c| c.base_value())
        .unwrap_or(0);

    CreateEmbed::new()
        .color(0x5865F2)
        .title(format!("🃏 Blackjack 21 — {}", game.user_name))
        .description("Pilih **Hit** (tambah kartu), **Stand** (berhenti), atau **Double Down** (gandakan taruhan + ambil 1 kartu).")
        .fields([
            (
                "👤 Kartu Kamu",
                format!("{}  (**{}**)", format_hand(&game.player_hand), p_val),
                false,
            ),
            (
                "🎩 Kartu Dealer",
                format!("{dealer_up} `🂠`  (**{dealer_up_val} + ?**)"),
                false,
            ),
            ("🎲 Taruhan", format!("**{}**", format_rupiah(game.bet)), true),
            ("💵 Sisa Dompet", format!("**{}**", format_rupiah(cash_remaining)), true),
        ])
        .footer(CreateEmbedFooter::new("Sesi berlaku selama 5 menit"))
        .timestamp(Timestamp::now())
}

fn build_final_blackjack_embed(
    user_name: &str,
    game: &BlackjackGame,
    color: u32,
    headline: &str,
    summary: String,
    cash_after: i64,
    wins: u64,
    losses: u64,
) -> CreateEmbed {
    let p_val = hand_value(&game.player_hand);
    let d_val = hand_value(&game.dealer_hand);

    CreateEmbed::new()
        .color(color)
        .title(format!("🃏 Blackjack 21 — {headline}"))
        .description(summary)
        .fields([
            (
                "👤 Kartu Kamu",
                format!("{}  (**{}**)", format_hand(&game.player_hand), p_val),
                false,
            ),
            (
                "🎩 Kartu Dealer",
                format!("{}  (**{}**)", format_hand(&game.dealer_hand), d_val),
                false,
            ),
            ("🎲 Taruhan", format!("**{}**", format_rupiah(game.bet)), true),
            ("💵 Saldo Dompet", format!("**{}**", format_rupiah(cash_after)), true),
        ])
        .footer(CreateEmbedFooter::new(format!(
            "{user_name} • Rekor Minigame: {wins}W / {losses}L"
        )))
        .timestamp(Timestamp::now())
}

fn prune_expired_games(games: &mut std::collections::HashMap<String, BlackjackGame>) {
    let now = Instant::now();
    let max_age = Duration::from_secs(BLACKJACK_EXPIRE_SECS);
    games.retain(|_, g| now.duration_since(g.created_at) < max_age);
}

pub async fn exec_blackjack(
    ctx: &Context,
    guild_id: GuildId,
    user: &User,
    raw_bet: &str,
) -> anyhow::Result<(CreateEmbed, Vec<CreateActionRow>)> {
    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let uid = user.id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    let cfg = state.db.get_guild_config(&guild_key).await?;
    if let Some(jail_embed) = check_jail(&cfg, &uid, now_ms) {
        return Ok((jail_embed, vec![]));
    }

    if let Some(wait_s) = check_cooldown(&state, guild_id, user.id).await {
        return Ok((
            fixed_embed(
                0xFEE75C,
                format!("⏳ Tunggu **{wait_s} detik** sebelum bermain minigame lagi."),
            ),
            vec![],
        ));
    }

    // Check if player already has an active Blackjack table in this guild
    {
        let mut games = state.blackjack_games.lock().await;
        prune_expired_games(&mut games);
        if games
            .values()
            .any(|g| g.guild_id == guild_id && g.user_id == user.id)
        {
            return Ok((
                fixed_embed(
                    0xFEE75C,
                    "⚠️ Kamu masih memiliki meja **Blackjack** yang aktif! Selesaikan dulu dengan tombol **Hit** / **Stand**.",
                ),
                vec![],
            ));
        }
    }

    let cash = cfg
        .economy_accounts
        .get(&uid)
        .map(|a| a.cash)
        .unwrap_or(0);
    let bet = match validate_bet(raw_bet, cash, Some(BLACKJACK_MAX_BET)) {
        Ok(b) => b,
        Err(e) => return Ok((e, vec![])),
    };

    stamp_cooldown(&state, guild_id, user.id).await;

    let mut deck = new_shuffled_deck();
    let player_hand = vec![deck.pop().expect("52"), deck.pop().expect("51")];
    let dealer_hand = vec![deck.pop().expect("50"), deck.pop().expect("49")];

    let p_val = hand_value(&player_hand);
    let d_val = hand_value(&dealer_hand);

    let game = BlackjackGame {
        guild_id,
        user_id: user.id,
        user_name: user.name.clone(),
        bet,
        deck,
        player_hand,
        dealer_hand,
        created_at: Instant::now(),
    };

    // Handle immediate Natural Blackjack outcomes
    if p_val == 21 || d_val == 21 {
        let (payout, win_delta, loss_delta, color, headline, summary) =
            if p_val == 21 && d_val == 21 {
                (
                    bet,
                    0_u64,
                    0_u64,
                    0xFEE75C,
                    "SERI (PUSH)",
                    format!(
                        "🤝 Sama-sama **Natural Blackjack (21)**! Taruhan **{}** dikembalikan.",
                        format_rupiah(bet)
                    ),
                )
            } else if p_val == 21 {
                let profit = (bet * 3) / 2;
                let total_pay = bet.saturating_add(profit);
                (
                    total_pay,
                    1_u64,
                    0_u64,
                    0xFEE75C,
                    "NATURAL BLACKJACK! 🎉",
                    format!(
                        "🎉 **BLACKJACK 21!** Bayaran **2.5x** → kamu menang profit **+{}** *(total {})*!",
                        format_rupiah(profit),
                        format_rupiah(total_pay)
                    ),
                )
            } else {
                (
                    0_i64,
                    0_u64,
                    1_u64,
                    0xED4245,
                    "DEALER BLACKJACK!",
                    format!(
                        "💸 Dealer langsung dapat **Blackjack (21)**! Kamu kalah **-{}**.",
                        format_rupiah(bet)
                    ),
                )
            };

        let mut cash_after = 0_i64;
        let mut wins = 0_u64;
        let mut losses = 0_u64;
        state
            .db
            .update_guild_config(&guild_key, |c| {
                let acc = c.economy_accounts.entry(uid.clone()).or_default();
                acc.cash = acc.cash.saturating_sub(bet).saturating_add(payout);
                acc.minigame_wins = acc.minigame_wins.saturating_add(win_delta);
                acc.minigame_losses = acc.minigame_losses.saturating_add(loss_delta);
                cash_after = acc.cash;
                wins = acc.minigame_wins;
                losses = acc.minigame_losses;
            })
            .await?;

        let embed = build_final_blackjack_embed(
            &user.name, &game, color, headline, summary, cash_after, wins, losses,
        );
        return Ok((embed, vec![]));
    }

    // Deduct upfront bet so player cannot double-spend while table is open
    let mut cash_after = 0_i64;
    state
        .db
        .update_guild_config(&guild_key, |c| {
            let acc = c.economy_accounts.entry(uid.clone()).or_default();
            acc.cash = acc.cash.saturating_sub(bet);
            cash_after = acc.cash;
        })
        .await?;

    let game_id = format!("{}_{}", user.id, now_ms);
    let can_double = cash_after >= bet;
    let embed = build_active_blackjack_embed(&game, cash_after);
    let buttons = build_blackjack_buttons(&game_id, can_double);

    {
        let mut games = state.blackjack_games.lock().await;
        games.insert(game_id, game);
    }

    Ok((embed, buttons))
}

/// Handle `bj_hit_*`, `bj_stand_*`, and `bj_double_*` button interactions.
pub async fn handle_blackjack_button(
    ctx: &Context,
    comp: &ComponentInteraction,
    guild_id: GuildId,
) -> anyhow::Result<()> {
    let custom_id = comp.data.custom_id.as_str();
    let (action, game_id) = if let Some(id) = custom_id.strip_prefix("bj_hit_") {
        ("hit", id)
    } else if let Some(id) = custom_id.strip_prefix("bj_stand_") {
        ("stand", id)
    } else if let Some(id) = custom_id.strip_prefix("bj_double_") {
        ("double", id)
    } else {
        return Ok(());
    };

    let state = get_state(ctx).await;

    // Extract active game atomically to prevent race conditions from rapid button clicks
    enum Lookup {
        Missing,
        WrongOwner,
        Ready(BlackjackGame),
    }

    let lookup = {
        let mut games = state.blackjack_games.lock().await;
        prune_expired_games(&mut games);

        match games.get(game_id).map(|g| g.user_id) {
            None => Lookup::Missing,
            Some(owner) if owner != comp.user.id => Lookup::WrongOwner,
            Some(_) => Lookup::Ready(games.remove(game_id).expect("checked")),
        }
    };

    let mut game = match lookup {
        Lookup::Missing => {
            reply_component_embed(
                ctx,
                comp,
                fixed_embed(
                    0xED4245,
                    "⏳ Sesi Blackjack ini sudah selesai atau kadaluarsa (> 5 menit).",
                ),
                true,
            )
            .await?;
            return Ok(());
        }
        Lookup::WrongOwner => {
            reply_component_embed(
                ctx,
                comp,
                fixed_embed(0xED4245, "❌ Ini bukan meja Blackjack kamu!"),
                true,
            )
            .await?;
            return Ok(());
        }
        Lookup::Ready(g) => g,
    };

    let guild_key = guild_id.to_string();
    let uid = comp.user.id.to_string();

    if action == "double" {
        if game.player_hand.len() != 2 {
            {
                let mut games = state.blackjack_games.lock().await;
                games.insert(game_id.to_string(), game);
            }
            reply_component_embed(
                ctx,
                comp,
                fixed_embed(
                    0xED4245,
                    "❌ Double Down hanya bisa dilakukan pada 2 kartu awal.",
                ),
                true,
            )
            .await?;
            return Ok(());
        }

        let cfg = state.db.get_guild_config(&guild_key).await?;
        let current_cash = cfg
            .economy_accounts
            .get(&uid)
            .map(|a| a.cash)
            .unwrap_or(0);
        if current_cash < game.bet {
            let needed_bet = game.bet;
            {
                let mut games = state.blackjack_games.lock().await;
                games.insert(game_id.to_string(), game);
            }
            reply_component_embed(
                ctx,
                comp,
                fixed_embed(
                    0xED4245,
                    format!(
                        "❌ Saldo Dompet tidak cukup untuk Double Down! Butuh tambahan **{}**.",
                        format_rupiah(needed_bet)
                    ),
                ),
                true,
            )
            .await?;
            return Ok(());
        }

        // Deduct additional stake and double the bet
        let extra = game.bet;
        state
            .db
            .update_guild_config(&guild_key, |c| {
                let acc = c.economy_accounts.entry(uid.clone()).or_default();
                acc.cash = acc.cash.saturating_sub(extra);
            })
            .await?;
        game.bet = game.bet.saturating_mul(2);

        if let Some(card) = game.deck.pop() {
            game.player_hand.push(card);
        }
    } else if action == "hit" {
        if let Some(card) = game.deck.pop() {
            game.player_hand.push(card);
        }
        let p_val = hand_value(&game.player_hand);
        if p_val < 21 {
            // Game continues — re-insert and update table embed
            let cfg = state.db.get_guild_config(&guild_key).await?;
            let cash_remaining = cfg
                .economy_accounts
                .get(&uid)
                .map(|a| a.cash)
                .unwrap_or(0);
            let embed = build_active_blackjack_embed(&game, cash_remaining);
            let buttons = build_blackjack_buttons(game_id, false);
            {
                let mut games = state.blackjack_games.lock().await;
                games.insert(game_id.to_string(), game);
            }
            comp.create_response(
                &ctx.http,
                CreateInteractionResponse::UpdateMessage(
                    CreateInteractionResponseMessage::new()
                        .embed(embed)
                        .components(buttons),
                ),
            )
            .await?;
            return Ok(());
        }
    }

    // Resolve final outcome (Bust, 21 auto-stand, Double Down, or Stand)
    let p_val = hand_value(&game.player_hand);
    if p_val <= 21 {
        while hand_value(&game.dealer_hand) < 17 {
            if let Some(card) = game.deck.pop() {
                game.dealer_hand.push(card);
            } else {
                break;
            }
        }
    }
    let d_val = hand_value(&game.dealer_hand);

    let (payout, win_delta, loss_delta, color, headline, summary) = if p_val > 21 {
        (
            0_i64,
            0_u64,
            1_u64,
            0xED4245,
            "BUST (KALAH)",
            format!(
                "💥 Total kartu kamu **{p_val}** (melebihi 21)! Kamu kalah **-{}**.",
                format_rupiah(game.bet)
            ),
        )
    } else if d_val > 21 {
        let total_pay = game.bet.saturating_mul(2);
        (
            total_pay,
            1_u64,
            0_u64,
            0x57F287,
            "MENANG! (DEALER BUST)",
            format!(
                "🎉 Dealer BUST (**{d_val}**)! Kamu menang profit **+{}** *(total {})*!",
                format_rupiah(game.bet),
                format_rupiah(total_pay)
            ),
        )
    } else if p_val > d_val {
        let total_pay = game.bet.saturating_mul(2);
        (
            total_pay,
            1_u64,
            0_u64,
            0x57F287,
            "MENANG!",
            format!(
                "🎉 Kartu kamu (**{p_val}**) mengalahkan Dealer (**{d_val}**)! Kamu menang profit **+{}** *(total {})*!",
                format_rupiah(game.bet),
                format_rupiah(total_pay)
            ),
        )
    } else if p_val == d_val {
        (
            game.bet,
            0_u64,
            0_u64,
            0xFEE75C,
            "SERI (PUSH)",
            format!(
                "🤝 Sama-sama **{p_val}**! Taruhan **{}** dikembalikan ke Dompet.",
                format_rupiah(game.bet)
            ),
        )
    } else {
        (
            0_i64,
            0_u64,
            1_u64,
            0xED4245,
            "KALAH",
            format!(
                "💸 Dealer (**{d_val}**) lebih tinggi dari kamu (**{p_val}**). Kamu kalah **-{}**.",
                format_rupiah(game.bet)
            ),
        )
    };

    let mut cash_after = 0_i64;
    let mut wins = 0_u64;
    let mut losses = 0_u64;
    state
        .db
        .update_guild_config(&guild_key, |c| {
            let acc = c.economy_accounts.entry(uid.clone()).or_default();
            acc.cash = acc.cash.saturating_add(payout);
            acc.minigame_wins = acc.minigame_wins.saturating_add(win_delta);
            acc.minigame_losses = acc.minigame_losses.saturating_add(loss_delta);
            cash_after = acc.cash;
            wins = acc.minigame_wins;
            losses = acc.minigame_losses;
        })
        .await?;

    let embed = build_final_blackjack_embed(
        &game.user_name,
        &game,
        color,
        headline,
        summary,
        cash_after,
        wins,
        losses,
    );

    comp.create_response(
        &ctx.http,
        CreateInteractionResponse::UpdateMessage(
            CreateInteractionResponseMessage::new()
                .embed(embed)
                .components(vec![]),
        ),
    )
    .await?;

    Ok(())
}
