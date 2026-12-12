//! Rupiah (`Rp`) Economy System — Phase 1–3:
//! - Dual wallet (Dompet / Cash + Bank / Tabungan) with flexible Rupiah parser
//! - Income sources: `/daily`, `/weekly`, `/work`, `/beg` (+ passive chat income in `events/message.rs`)
//! - Banking: `/deposit` (min Rp 25.000, progressive tax 5% -> max 10% into Bank Negara,
//!   hourly compound bank interest 6%/day + 1.5%/day saving streak up to 9.5%/day), `/withdraw`
//! - Social & Treasury: `/balance`, `/pay`, `/rob`, `/leaderboard`, `/pajak`
//!
//! All core business logic (`exec_*`) returns a `CreateEmbed` and is shared directly
//! between Slash Commands and Prefix Commands (`src/commands/prefix/economy.rs`).

pub mod admin;
pub mod minigames;

use chrono::Utc;
use serenity::all::{
    CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption,
    CreateEmbed, CreateEmbedFooter, GuildId, Timestamp, User,
};

use crate::commands::{get_guild_meta, get_str, get_user};
use crate::db::GuildConfig;
use crate::state::get_state;
use crate::utils::economy::{
    accrue_bank_interest, bank_streak_days, calculate_deposit_tax, calculate_pay_tax,
    calculate_rob_fine, calculate_work_tax, daily_interest_rate_pct, format_cooldown,
    format_rupiah, hourly_interest_rate_decimal, jail_remaining_ms, parse_rupiah, roll_beg,
    roll_rob, roll_work, BASE_DAILY_INTEREST_PCT, BASE_DEPOSIT_TAX_PCT, BEG_COOLDOWN_MS,
    DAILY_BASE_REWARD, DAILY_COOLDOWN_MS, DAILY_DAY7_BONUS, DAILY_STREAK_GRACE_MS,
    DAILY_STREAK_MAX_DAYS, DAILY_STREAK_STEP, MAX_DAILY_INTEREST_PCT, MAX_DEPOSIT_TAX_PCT,
    MIN_DEPOSIT, PAY_TAX_MAX_PCT, PAY_TAX_STEP_ABOVE_10M_PCT, ROB_COOLDOWN_MS,
    ROB_FAIL_BALANCE_PCT, ROB_FAIL_BASE_FINE, ROB_FAIL_TAX_PCT, ROB_JAIL_DURATION_MS,
    ROB_MIN_ROBBER_BALANCE, ROB_MIN_TARGET_CASH, STREAK_INTEREST_STEP_PCT,
    TAX_STEP_PER_MILLION_PCT, WEEKLY_COOLDOWN_MS, WEEKLY_REWARD, WORK_COOLDOWN_MS, WORK_TAX_PCT,
};
use crate::utils::embed_utils::{fixed_embed, random_color, reply_cmd_embed};

// ── Slash Command Definitions ────────────────────────────────────────────────

pub fn register_balance() -> CreateCommand {
    CreateCommand::new("balance")
        .description("💰 Cek saldo Dompet, Bank, bunga per jam, & peringkat")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::User,
                "user",
                "User yang ingin dicek saldonya (default: diri sendiri)",
            )
            .required(false),
        )
}

pub fn register_daily() -> CreateCommand {
    CreateCommand::new("daily").description("🎁 Klaim hadiah Rupiah harian + bonus streak")
}

pub fn register_weekly() -> CreateCommand {
    CreateCommand::new("weekly").description("📅 Klaim bonus Rupiah mingguan (Rp 250.000)")
}

pub fn register_work() -> CreateCommand {
    CreateCommand::new("work")
        .description("💼 Kerja paruh waktu dapat Rupiah (cooldown 1 jam, pajak penghasilan 1.5%)")
}

pub fn register_beg() -> CreateCommand {
    CreateCommand::new("beg").description("🙏 Mengemis recehan untuk uang tambahan (cooldown 5 menit)")
}

pub fn register_deposit() -> CreateCommand {
    CreateCommand::new("deposit")
        .description("🏦 Setor Rupiah ke Bank (min 25k, pajak 5%-10%, bunga 6%-9.5%/hari)")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "amount",
                "Nominal deposit (contoh: 25k, 100rb, 1.5jt, 100000, all)",
            )
            .required(true),
        )
}

pub fn register_withdraw() -> CreateCommand {
    CreateCommand::new("withdraw")
        .description("💸 Tarik Rupiah dari Bank ke Dompet (0% pajak, mereset streak bunga)")
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "amount",
                "Nominal tarik (contoh: 50k, 100rb, 1jt, all)",
            )
            .required(true),
        )
}

pub fn register_pay() -> CreateCommand {
    CreateCommand::new("pay")
        .description("🤝 Transfer Rupiah ke member lain (pajak progresif 1%-12.5% ke Bank Negara)")
        .add_option(
            CreateCommandOption::new(CommandOptionType::User, "user", "Penerima transfer")
                .required(true),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::String,
                "amount",
                "Nominal transfer (contoh: 10k, 50rb, 1jt, all)",
            )
            .required(true),
        )
}

pub fn register_rob() -> CreateCommand {
    CreateCommand::new("rob")
        .description("🦹 Rampok Dompet member (min saldo 15k; gagal denda 15k+8% & penjara 30m)")
        .add_option(
            CreateCommandOption::new(CommandOptionType::User, "user", "Target rampok")
                .required(true),
        )
}

pub fn register_leaderboard() -> CreateCommand {
    CreateCommand::new("leaderboard")
        .description("🏆 Lihat Top 10 Sultan terkaya di server ini")
}

pub fn register_pajak() -> CreateCommand {
    CreateCommand::new("pajak")
        .description("🏛️ Cek saldo Kas Bank Negara, skema pajak deposit, & bunga bank")
}

// ── Slash Command Runners ────────────────────────────────────────────────────

pub(crate) async fn guild_only_guard(
    ctx: &Context,
    interaction: &CommandInteraction,
) -> anyhow::Result<Option<GuildId>> {
    if let Some(gid) = interaction.guild_id {
        Ok(Some(gid))
    } else {
        reply_cmd_embed(
            ctx,
            interaction,
            fixed_embed(0xED4245, "❌ Command ekonomi hanya dapat digunakan di dalam server."),
            true,
        )
        .await?;
        Ok(None)
    }
}

pub async fn run_balance(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = guild_only_guard(ctx, interaction).await? else {
        return Ok(());
    };
    let opts = interaction.data.options();
    let target = get_user(&opts, "user")
        .map(|(u, _)| u)
        .unwrap_or(&interaction.user);
    let embed = exec_balance(ctx, guild_id, &interaction.user, target).await?;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

pub async fn run_daily(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = guild_only_guard(ctx, interaction).await? else {
        return Ok(());
    };
    let embed = exec_daily(ctx, guild_id, &interaction.user).await?;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

pub async fn run_weekly(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = guild_only_guard(ctx, interaction).await? else {
        return Ok(());
    };
    let embed = exec_weekly(ctx, guild_id, &interaction.user).await?;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

pub async fn run_work(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = guild_only_guard(ctx, interaction).await? else {
        return Ok(());
    };
    let embed = exec_work(ctx, guild_id, &interaction.user).await?;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

pub async fn run_beg(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = guild_only_guard(ctx, interaction).await? else {
        return Ok(());
    };
    let embed = exec_beg(ctx, guild_id, &interaction.user).await?;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

pub async fn run_deposit(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = guild_only_guard(ctx, interaction).await? else {
        return Ok(());
    };
    let opts = interaction.data.options();
    let raw_amount = get_str(&opts, "amount").unwrap_or("");
    let embed = exec_deposit(ctx, guild_id, &interaction.user, raw_amount).await?;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

pub async fn run_withdraw(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = guild_only_guard(ctx, interaction).await? else {
        return Ok(());
    };
    let opts = interaction.data.options();
    let raw_amount = get_str(&opts, "amount").unwrap_or("");
    let embed = exec_withdraw(ctx, guild_id, &interaction.user, raw_amount).await?;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

pub async fn run_pay(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = guild_only_guard(ctx, interaction).await? else {
        return Ok(());
    };
    let opts = interaction.data.options();
    let Some((target, _)) = get_user(&opts, "user") else {
        reply_cmd_embed(
            ctx,
            interaction,
            fixed_embed(0xED4245, "❌ Penerima transfer tidak ditemukan."),
            true,
        )
        .await?;
        return Ok(());
    };
    let raw_amount = get_str(&opts, "amount").unwrap_or("");
    let embed = exec_pay(ctx, guild_id, &interaction.user, target, raw_amount).await?;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

pub async fn run_rob(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = guild_only_guard(ctx, interaction).await? else {
        return Ok(());
    };
    let opts = interaction.data.options();
    let Some((target, _)) = get_user(&opts, "user") else {
        reply_cmd_embed(
            ctx,
            interaction,
            fixed_embed(0xED4245, "❌ Target rampok tidak ditemukan."),
            true,
        )
        .await?;
        return Ok(());
    };
    let embed = exec_rob(ctx, guild_id, &interaction.user, target).await?;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

pub async fn run_leaderboard(
    ctx: &Context,
    interaction: &CommandInteraction,
) -> anyhow::Result<()> {
    let Some(guild_id) = guild_only_guard(ctx, interaction).await? else {
        return Ok(());
    };
    let embed = exec_leaderboard(ctx, guild_id, &interaction.user).await?;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

pub async fn run_pajak(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = guild_only_guard(ctx, interaction).await? else {
        return Ok(());
    };
    let embed = exec_pajak(ctx, guild_id, &interaction.user).await?;
    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

// ── Shared Economy Core Logic (Used by Both Slash & Prefix Commands) ─────────

/// Returns a jail-block embed if `user_id` is currently serving a 30-minute jail sentence.
pub(crate) fn check_jail(cfg: &GuildConfig, user_id: &str, now_ms: i64) -> Option<CreateEmbed> {
    let acc = cfg.economy_accounts.get(user_id)?;
    let remaining = jail_remaining_ms(acc, now_ms)?;
    let release_ts = acc.jail_until / 1000;
    Some(
        CreateEmbed::new()
            .color(0xED4245)
            .title("🚔 Kamu Sedang di Penjara!")
            .description(format!(
                "Kamu tertangkap saat merampok dan tidak bisa menggunakan command ekonomi selama **30 menit**.\n\n\
                 • Sisa hukuman: **{}**\n\
                 • Bebas: <t:{release_ts}:R>",
                format_cooldown(remaining)
            ))
            .footer(CreateEmbedFooter::new("Tunggu hingga masa tahanan selesai"))
            .timestamp(Timestamp::now()),
    )
}

pub async fn exec_balance(
    ctx: &Context,
    guild_id: GuildId,
    requester: &User,
    target: &User,
) -> anyhow::Result<CreateEmbed> {
    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let req_uid = requester.id.to_string();
    let uid = target.id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    let mut cfg = state.db.get_guild_config(&guild_key).await?;
    if let Some(jail_embed) = check_jail(&cfg, &req_uid, now_ms) {
        return Ok(jail_embed);
    }

    if target.bot {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Bot tidak memiliki akun Dompet/Bank Rupiah.",
        ));
    }

    let mut accrued_gain = 0_i64;
    let mut accrued_hours = 0_u64;

    let mut needs_save = false;
    if let Some(acc) = cfg.economy_accounts.get_mut(&uid) {
        let (gain, hours) = accrue_bank_interest(acc, now_ms);
        accrued_gain = gain;
        accrued_hours = hours;
        if gain > 0 || hours > 0 {
            needs_save = true;
        }
    }
    if needs_save {
        state.db.set_guild_config(&guild_key, cfg.clone()).await?;
    }

    let acc = cfg.economy_accounts.get(&uid).cloned().unwrap_or_default();
    let total = acc.cash.saturating_add(acc.bank);

    // Compute guild rank by total wealth
    let mut totals: Vec<(&String, i64)> = cfg
        .economy_accounts
        .iter()
        .map(|(k, a)| (k, a.cash.saturating_add(a.bank)))
        .filter(|(_, t)| *t > 0)
        .collect();
    totals.sort_by(|a, b| b.1.cmp(&a.1));
    let rank_str = totals
        .iter()
        .position(|(k, _)| k.as_str() == uid.as_str())
        .map(|i| format!("#{} dari {} sultan", i + 1, totals.len()))
        .unwrap_or_else(|| "Belum masuk peringkat".to_string());

    let interest_field = if acc.bank > 0 {
        let streak_days = bank_streak_days(&acc, now_ms);
        let daily_pct = daily_interest_rate_pct(streak_days);
        let hourly_dec = hourly_interest_rate_decimal(daily_pct);
        let hourly_pct = hourly_dec * 100.0;
        let est_per_hour = ((acc.bank as f64) * hourly_dec).round() as i64;
        let max_tag = if daily_pct >= MAX_DAILY_INTEREST_PCT {
            " **(MAX)**"
        } else {
            ""
        };
        format!(
            "• Rate aktif: **{daily_pct:.1}%/hari**{max_tag} (`{hourly_pct:.4}%/jam`)\n\
             • Streak simpanan: **{streak_days} hari** *(+{STREAK_INTEREST_STEP_PCT:.1}%/hari s/d {MAX_DAILY_INTEREST_PCT:.1}%)*\n\
             • Estimasi return: **+{}/jam**\n\
             • Total bunga diterima: **{}**",
            format_rupiah(est_per_hour),
            format_rupiah(acc.total_interest_earned)
        )
    } else {
        format!(
            "Belum ada tabungan di Bank.\n\
             Setor minimal **{}** dengan `/deposit` atau `!dep` untuk mulai dapat bunga **{BASE_DAILY_INTEREST_PCT:.1}%/hari**!",
            format_rupiah(MIN_DEPOSIT)
        )
    };

    let mut desc = format!("Ringkasan keuangan **{}** di server ini.", target.name);
    if let Some(rem) = jail_remaining_ms(&acc, now_ms) {
        let release_ts = acc.jail_until / 1000;
        desc.push_str(&format!(
            "\n\n🚔 **Sedang di Penjara** — sisa **{}** (bebas <t:{release_ts}:R>).",
            format_cooldown(rem)
        ));
    }
    if accrued_gain > 0 {
        desc.push_str(&format!(
            "\n\n✨ **Bunga Bank Cair!** Kamu baru saja menerima **+{}** dari **{accrued_hours} jam** penyimpanan.",
            format_rupiah(accrued_gain)
        ));
    }

    let embed = CreateEmbed::new()
        .color(random_color())
        .title(format!("💰 Dompet & Bank — {}", target.name))
        .thumbnail(target.face())
        .description(desc)
        .fields([
            ("💵 Dompet (Cash)", format!("**{}**", format_rupiah(acc.cash)), true),
            ("🏦 Bank (Tabungan)", format!("**{}**", format_rupiah(acc.bank)), true),
            ("💎 Total Kekayaan", format!("**{}**", format_rupiah(total)), true),
            ("📈 Bunga Bank (Per Jam)", interest_field, false),
            ("🏆 Peringkat Server", rank_str, true),
            ("🔥 Daily Streak", format!("**{} hari**", acc.daily_streak), true),
            (
                "🎰 Rekor Minigame",
                format!("**{}W / {}L**", acc.minigame_wins, acc.minigame_losses),
                true,
            ),
        ])
        .footer(CreateEmbedFooter::new(
            "Tips: Gunakan !pajak untuk info Kas Negara & skema pajak/bunga",
        ))
        .timestamp(Timestamp::now());

    Ok(embed)
}

pub async fn exec_daily(
    ctx: &Context,
    guild_id: GuildId,
    user: &User,
) -> anyhow::Result<CreateEmbed> {
    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let uid = user.id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    let cfg = state.db.get_guild_config(&guild_key).await?;
    if let Some(jail_embed) = check_jail(&cfg, &uid, now_ms) {
        return Ok(jail_embed);
    }
    let existing = cfg.economy_accounts.get(&uid).cloned().unwrap_or_default();

    let elapsed = now_ms.saturating_sub(existing.last_daily);
    if existing.last_daily > 0 && elapsed < DAILY_COOLDOWN_MS {
        let remaining = DAILY_COOLDOWN_MS - elapsed;
        return Ok(fixed_embed(
            0xFEE75C,
            format!(
                "⏳ Kamu sudah klaim **Daily** hari ini!\nCoba lagi dalam **{}**.",
                format_cooldown(remaining)
            ),
        ));
    }

    let new_streak = if existing.last_daily > 0 && elapsed <= DAILY_STREAK_GRACE_MS {
        existing.daily_streak.saturating_add(1)
    } else {
        1
    };

    let streak_bonus_days = new_streak.saturating_sub(1).min(DAILY_STREAK_MAX_DAYS - 1) as i64;
    let streak_bonus = streak_bonus_days * DAILY_STREAK_STEP;
    let milestone_bonus = if new_streak % DAILY_STREAK_MAX_DAYS == 0 {
        DAILY_DAY7_BONUS
    } else {
        0
    };
    let total_reward = DAILY_BASE_REWARD + streak_bonus + milestone_bonus;

    let mut new_cash = 0_i64;
    state
        .db
        .update_guild_config(&guild_key, |c| {
            let acc = c.economy_accounts.entry(uid.clone()).or_default();
            acc.cash = acc.cash.saturating_add(total_reward);
            acc.daily_streak = new_streak;
            acc.last_daily = now_ms;
            new_cash = acc.cash;
        })
        .await?;

    let mut breakdown = format!(
        "• Hadiah dasar: **{}**\n• Bonus streak (Hari ke-**{new_streak}**): **+{}**",
        format_rupiah(DAILY_BASE_REWARD),
        format_rupiah(streak_bonus)
    );
    if milestone_bonus > 0 {
        breakdown.push_str(&format!(
            "\n• 🎉 Bonus Milestone 7 Hari: **+{}**",
            format_rupiah(milestone_bonus)
        ));
    }

    let embed = CreateEmbed::new()
        .color(0x57F287)
        .title("🎁 Klaim Daily Berhasil!")
        .thumbnail(user.face())
        .description(format!(
            "Kamu menerima **+{}** masuk ke Dompet!\n\n{breakdown}",
            format_rupiah(total_reward)
        ))
        .fields([
            ("💵 Saldo Dompet", format!("**{}**", format_rupiah(new_cash)), true),
            ("🔥 Streak Aktif", format!("**{new_streak} hari**"), true),
        ])
        .footer(CreateEmbedFooter::new(
            "Klaim lagi dalam 24 jam (maks 48 jam agar streak tidak reset)",
        ))
        .timestamp(Timestamp::now());

    Ok(embed)
}

pub async fn exec_weekly(
    ctx: &Context,
    guild_id: GuildId,
    user: &User,
) -> anyhow::Result<CreateEmbed> {
    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let uid = user.id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    let cfg = state.db.get_guild_config(&guild_key).await?;
    if let Some(jail_embed) = check_jail(&cfg, &uid, now_ms) {
        return Ok(jail_embed);
    }
    let existing = cfg.economy_accounts.get(&uid).cloned().unwrap_or_default();

    let elapsed = now_ms.saturating_sub(existing.last_weekly);
    if existing.last_weekly > 0 && elapsed < WEEKLY_COOLDOWN_MS {
        let remaining = WEEKLY_COOLDOWN_MS - elapsed;
        return Ok(fixed_embed(
            0xFEE75C,
            format!(
                "⏳ Kamu sudah klaim **Weekly** minggu ini!\nCoba lagi dalam **{}**.",
                format_cooldown(remaining)
            ),
        ));
    }

    let mut new_cash = 0_i64;
    state
        .db
        .update_guild_config(&guild_key, |c| {
            let acc = c.economy_accounts.entry(uid.clone()).or_default();
            acc.cash = acc.cash.saturating_add(WEEKLY_REWARD);
            acc.last_weekly = now_ms;
            new_cash = acc.cash;
        })
        .await?;

    let embed = CreateEmbed::new()
        .color(0x57F287)
        .title("📅 Bonus Mingguan Diterima!")
        .thumbnail(user.face())
        .description(format!(
            "Selamat! Kamu mendapatkan gaji mingguan sebesar **+{}** ke Dompet.",
            format_rupiah(WEEKLY_REWARD)
        ))
        .fields([("💵 Saldo Dompet", format!("**{}**", format_rupiah(new_cash)), true)])
        .footer(CreateEmbedFooter::new("Cooldown: 7 hari"))
        .timestamp(Timestamp::now());

    Ok(embed)
}

pub async fn exec_work(
    ctx: &Context,
    guild_id: GuildId,
    user: &User,
) -> anyhow::Result<CreateEmbed> {
    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let uid = user.id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    let cfg = state.db.get_guild_config(&guild_key).await?;
    if let Some(jail_embed) = check_jail(&cfg, &uid, now_ms) {
        return Ok(jail_embed);
    }
    let existing = cfg.economy_accounts.get(&uid).cloned().unwrap_or_default();

    let elapsed = now_ms.saturating_sub(existing.last_work);
    if existing.last_work > 0 && elapsed < WORK_COOLDOWN_MS {
        let remaining = WORK_COOLDOWN_MS - elapsed;
        return Ok(fixed_embed(
            0xFEE75C,
            format!(
                "⏳ Kamu masih capek habis kerja!\nIstirahat dulu selama **{}**.",
                format_cooldown(remaining)
            ),
        ));
    }

    let (job, action, gross_earned) = roll_work();
    let (tax, net_earned) = calculate_work_tax(gross_earned);

    let mut new_cash = 0_i64;
    state
        .db
        .update_guild_config(&guild_key, |c| {
            let acc = c.economy_accounts.entry(uid.clone()).or_default();
            acc.cash = acc.cash.saturating_add(net_earned);
            acc.last_work = now_ms;
            new_cash = acc.cash;

            if tax > 0 {
                c.state_bank = c.state_bank.saturating_add(tax);
                c.state_bank_total_collected = c.state_bank_total_collected.saturating_add(tax);
                c.state_bank_tx_count = c.state_bank_tx_count.saturating_add(1);
            }
        })
        .await?;

    let embed = CreateEmbed::new()
        .color(0x2ECC71)
        .title(format!("💼 Kerja Selesai — {job}"))
        .description(format!(
            "Kamu bekerja {action}!\n\n\
             • Gaji kotor: **{}**\n\
             • Pajak penghasilan (**{WORK_TAX_PCT:.1}%** → Bank Negara): **-{}**\n\
             • Masuk ke Dompet: **+{}**",
            format_rupiah(gross_earned),
            format_rupiah(tax),
            format_rupiah(net_earned)
        ))
        .fields([("💵 Saldo Dompet", format!("**{}**", format_rupiah(new_cash)), true)])
        .footer(CreateEmbedFooter::new("Cooldown kerja: 1 jam"))
        .timestamp(Timestamp::now());

    Ok(embed)
}

pub async fn exec_beg(
    ctx: &Context,
    guild_id: GuildId,
    user: &User,
) -> anyhow::Result<CreateEmbed> {
    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let uid = user.id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    let cfg = state.db.get_guild_config(&guild_key).await?;
    if let Some(jail_embed) = check_jail(&cfg, &uid, now_ms) {
        return Ok(jail_embed);
    }
    let existing = cfg.economy_accounts.get(&uid).cloned().unwrap_or_default();

    let elapsed = now_ms.saturating_sub(existing.last_beg);
    if existing.last_beg > 0 && elapsed < BEG_COOLDOWN_MS {
        let remaining = BEG_COOLDOWN_MS - elapsed;
        return Ok(fixed_embed(
            0xFEE75C,
            format!(
                "⏳ Jangan terlalu sering mengemis!\nTunggu **{}** lagi.",
                format_cooldown(remaining)
            ),
        ));
    }

    let outcome = roll_beg();
    let mut new_cash = 0_i64;
    let gain = match outcome {
        Ok((_, amt)) => amt,
        Err(_) => 0,
    };

    state
        .db
        .update_guild_config(&guild_key, |c| {
            let acc = c.economy_accounts.entry(uid.clone()).or_default();
            acc.cash = acc.cash.saturating_add(gain);
            acc.last_beg = now_ms;
            new_cash = acc.cash;
        })
        .await?;

    let embed = match outcome {
        Ok((quote, amt)) => CreateEmbed::new()
            .color(0x57F287)
            .title("🙏 Rezeki Anak Soleh!")
            .description(format!("{quote} sebesar **+{}**!", format_rupiah(amt)))
            .fields([("💵 Saldo Dompet", format!("**{}**", format_rupiah(new_cash)), true)])
            .footer(CreateEmbedFooter::new("Cooldown: 5 menit"))
            .timestamp(Timestamp::now()),
        Err(quote) => CreateEmbed::new()
            .color(0xE67E22)
            .title("🙏 Belum Beruntung...")
            .description(quote)
            .footer(CreateEmbedFooter::new("Coba lagi dalam 5 menit"))
            .timestamp(Timestamp::now()),
    };

    Ok(embed)
}

pub async fn exec_deposit(
    ctx: &Context,
    guild_id: GuildId,
    user: &User,
    raw_amount: &str,
) -> anyhow::Result<CreateEmbed> {
    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let uid = user.id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    let cfg = state.db.get_guild_config(&guild_key).await?;
    if let Some(jail_embed) = check_jail(&cfg, &uid, now_ms) {
        return Ok(jail_embed);
    }
    let existing = cfg.economy_accounts.get(&uid).cloned().unwrap_or_default();

    if existing.cash <= 0 {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Saldo Dompet kamu kosong (`Rp 0`). Kerja dulu pakai `/work` atau `/daily`!",
        ));
    }

    let Some(amount) = parse_rupiah(raw_amount, existing.cash) else {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Format nominal tidak valid!\nContoh: `25k`, `100rb`, `100000`, `1.5jt`, `all`.",
        ));
    };

    if amount < MIN_DEPOSIT {
        return Ok(fixed_embed(
            0xED4245,
            format!(
                "❌ Minimal deposit ke Bank adalah **{}** (nominal kamu: **{}**).",
                format_rupiah(MIN_DEPOSIT),
                format_rupiah(amount)
            ),
        ));
    }

    if amount > existing.cash {
        return Ok(fixed_embed(
            0xED4245,
            format!(
                "❌ Saldo Dompet tidak cukup!\nDompet kamu: **{}** • Diminta: **{}**.",
                format_rupiah(existing.cash),
                format_rupiah(amount)
            ),
        ));
    }

    let (tax_rate_pct, tax_amount, net_deposit) = calculate_deposit_tax(amount);

    let mut accrued_before = 0_i64;
    let mut new_cash = 0_i64;
    let mut new_bank = 0_i64;
    let mut streak_days = 0_u64;
    let mut state_bank_after = 0_i64;

    state
        .db
        .update_guild_config(&guild_key, |c| {
            let acc = c.economy_accounts.entry(uid.clone()).or_default();
            // Accrue any pending hourly interest at the previous balance first
            let (gain, _) = accrue_bank_interest(acc, now_ms);
            accrued_before = gain;

            let had_bank = acc.bank > 0;
            acc.cash = acc.cash.saturating_sub(amount);
            acc.bank = acc.bank.saturating_add(net_deposit);

            if !had_bank {
                acc.bank_streak_since = Some(now_ms);
                acc.last_interest_at = Some(now_ms);
            } else {
                if acc.bank_streak_since.is_none() {
                    acc.bank_streak_since = Some(now_ms);
                }
                if acc.last_interest_at.is_none() {
                    acc.last_interest_at = Some(now_ms);
                }
            }

            // Credit progressive tax into Kas Bank Negara
            if tax_amount > 0 {
                c.state_bank = c.state_bank.saturating_add(tax_amount);
                c.state_bank_total_collected =
                    c.state_bank_total_collected.saturating_add(tax_amount);
                c.state_bank_tx_count = c.state_bank_tx_count.saturating_add(1);
            }

            new_cash = acc.cash;
            new_bank = acc.bank;
            streak_days = bank_streak_days(acc, now_ms);
            state_bank_after = c.state_bank;
        })
        .await?;

    let daily_pct = daily_interest_rate_pct(streak_days);
    let hourly_dec = hourly_interest_rate_decimal(daily_pct);
    let hourly_pct = hourly_dec * 100.0;
    let est_per_hour = ((new_bank as f64) * hourly_dec).round() as i64;

    let mut desc = format!(
        "• Nominal setor: **{}**\n\
         • Pajak deposit (**{tax_rate_pct:.2}%** → Bank Negara): **-{}**\n\
         • Masuk ke Bank: **+{}**",
        format_rupiah(amount),
        format_rupiah(tax_amount),
        format_rupiah(net_deposit)
    );
    if accrued_before > 0 {
        desc.push_str(&format!(
            "\n• ✨ Bunga tertunda cair sebelum setor: **+{}**",
            format_rupiah(accrued_before)
        ));
    }

    let embed = CreateEmbed::new()
        .color(0x57F287)
        .title("🏦 Deposit Bank Berhasil!")
        .description(desc)
        .fields([
            ("💵 Sisa Dompet", format!("**{}**", format_rupiah(new_cash)), true),
            ("🏦 Saldo Bank", format!("**{}**", format_rupiah(new_bank)), true),
            ("🏛️ Kas Bank Negara", format!("**{}**", format_rupiah(state_bank_after)), true),
            (
                "📈 Bunga Bank Aktif",
                format!(
                    "**{daily_pct:.1}%/hari** (`{hourly_pct:.4}%/jam`) • Streak **{streak_days} hari**\n\
                     Estimasi return: **+{}/jam** *(naik +{STREAK_INTEREST_STEP_PCT:.1}%/hari s/d {MAX_DAILY_INTEREST_PCT:.1}%)*",
                    format_rupiah(est_per_hour)
                ),
                false,
            ),
        ])
        .footer(CreateEmbedFooter::new(
            "Cek kas negara & tabel pajak dengan !pajak atau /pajak",
        ))
        .timestamp(Timestamp::now());

    Ok(embed)
}

pub async fn exec_withdraw(
    ctx: &Context,
    guild_id: GuildId,
    user: &User,
    raw_amount: &str,
) -> anyhow::Result<CreateEmbed> {
    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let uid = user.id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    // First read and simulate accrual so `withdraw all` includes pending interest
    let cfg = state.db.get_guild_config(&guild_key).await?;
    if let Some(jail_embed) = check_jail(&cfg, &uid, now_ms) {
        return Ok(jail_embed);
    }
    let mut preview = cfg.economy_accounts.get(&uid).cloned().unwrap_or_default();
    let _ = accrue_bank_interest(&mut preview, now_ms);

    if preview.bank <= 0 {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Saldo Bank kamu kosong (`Rp 0`).",
        ));
    }

    let Some(amount) = parse_rupiah(raw_amount, preview.bank) else {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Format nominal tidak valid!\nContoh: `50k`, `100rb`, `1jt`, `all`.",
        ));
    };

    if amount > preview.bank {
        return Ok(fixed_embed(
            0xED4245,
            format!(
                "❌ Saldo Bank tidak cukup!\nSaldo Bank kamu: **{}** • Diminta: **{}**.",
                format_rupiah(preview.bank),
                format_rupiah(amount)
            ),
        ));
    }

    let mut accrued_before = 0_i64;
    let mut prev_streak_days = 0_u64;
    let mut new_cash = 0_i64;
    let mut new_bank = 0_i64;

    state
        .db
        .update_guild_config(&guild_key, |c| {
            let acc = c.economy_accounts.entry(uid.clone()).or_default();
            let (gain, _) = accrue_bank_interest(acc, now_ms);
            accrued_before = gain;
            prev_streak_days = bank_streak_days(acc, now_ms);

            let actual = amount.min(acc.bank);
            acc.bank = acc.bank.saturating_sub(actual);
            acc.cash = acc.cash.saturating_add(actual);

            // Withdrawing resets bank saving streak back to Day 0 (6%/day)
            if acc.bank > 0 {
                acc.bank_streak_since = Some(now_ms);
                acc.last_interest_at = Some(now_ms);
            } else {
                acc.bank_streak_since = None;
                acc.last_interest_at = None;
            }

            new_cash = acc.cash;
            new_bank = acc.bank;
        })
        .await?;

    let mut desc = format!(
        "Kamu menarik **{}** dari Bank ke Dompet (**0% pajak**).",
        format_rupiah(amount)
    );
    if accrued_before > 0 {
        desc.push_str(&format!(
            "\n✨ Bunga tertunda cair sebelum tarik: **+{}**",
            format_rupiah(accrued_before)
        ));
    }
    if prev_streak_days > 0 {
        desc.push_str(&format!(
            "\n⚠️ Streak tabungan (**{prev_streak_days} hari**) di-reset kembali ke **{BASE_DAILY_INTEREST_PCT:.1}%/hari** karena penarikan."
        ));
    }

    let embed = CreateEmbed::new()
        .color(0x3498DB)
        .title("💸 Penarikan Bank Berhasil!")
        .description(desc)
        .fields([
            ("💵 Saldo Dompet", format!("**{}**", format_rupiah(new_cash)), true),
            ("🏦 Sisa Bank", format!("**{}**", format_rupiah(new_bank)), true),
        ])
        .timestamp(Timestamp::now());

    Ok(embed)
}

pub async fn exec_pay(
    ctx: &Context,
    guild_id: GuildId,
    sender: &User,
    target: &User,
    raw_amount: &str,
) -> anyhow::Result<CreateEmbed> {
    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let sender_uid = sender.id.to_string();
    let target_uid = target.id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    let cfg = state.db.get_guild_config(&guild_key).await?;
    if let Some(jail_embed) = check_jail(&cfg, &sender_uid, now_ms) {
        return Ok(jail_embed);
    }
    if target.id == sender.id {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Kamu tidak bisa transfer ke diri sendiri.",
        ));
    }
    if target.bot {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Kamu tidak bisa transfer Rupiah ke bot.",
        ));
    }
    let sender_acc = cfg
        .economy_accounts
        .get(&sender_uid)
        .cloned()
        .unwrap_or_default();

    if sender_acc.cash <= 0 {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Saldo Dompet kamu kosong (`Rp 0`). Tarik dulu dari Bank jika perlu.",
        ));
    }

    let Some(amount) = parse_rupiah(raw_amount, sender_acc.cash) else {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Format nominal tidak valid!\nContoh: `10k`, `50rb`, `100000`, `all`.",
        ));
    };

    if amount < 100 {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Minimal transfer adalah **Rp 100**.",
        ));
    }

    if amount > sender_acc.cash {
        return Ok(fixed_embed(
            0xED4245,
            format!(
                "❌ Saldo Dompet tidak cukup!\nDompet kamu: **{}** • Diminta: **{}**.",
                format_rupiah(sender_acc.cash),
                format_rupiah(amount)
            ),
        ));
    }

    let (tax_rate_pct, tax, net_received) = calculate_pay_tax(amount);

    let mut sender_cash_after = 0_i64;
    let mut target_cash_after = 0_i64;

    state
        .db
        .update_guild_config(&guild_key, |c| {
            {
                let s_acc = c.economy_accounts.entry(sender_uid.clone()).or_default();
                s_acc.cash = s_acc.cash.saturating_sub(amount);
                sender_cash_after = s_acc.cash;
            }
            {
                let t_acc = c.economy_accounts.entry(target_uid.clone()).or_default();
                t_acc.cash = t_acc.cash.saturating_add(net_received);
                target_cash_after = t_acc.cash;
            }
            if tax > 0 {
                c.state_bank = c.state_bank.saturating_add(tax);
                c.state_bank_total_collected = c.state_bank_total_collected.saturating_add(tax);
                c.state_bank_tx_count = c.state_bank_tx_count.saturating_add(1);
            }
        })
        .await?;

    let embed = CreateEmbed::new()
        .color(0x57F287)
        .title("🤝 Transfer Rupiah Berhasil!")
        .description(format!(
            "<@{}> mengirim **{}** ke <@{}>!\n\n\
             • Pajak transfer (**{tax_rate_pct:.1}%** → Bank Negara): **-{}**\n\
             • Diterima <@{}>: **+{}**",
            sender.id,
            format_rupiah(amount),
            target.id,
            format_rupiah(tax),
            target.id,
            format_rupiah(net_received)
        ))
        .fields([
            (
                "💵 Dompet Pengirim",
                format!("**{}**", format_rupiah(sender_cash_after)),
                true,
            ),
            (
                "💵 Dompet Penerima",
                format!("**{}**", format_rupiah(target_cash_after)),
                true,
            ),
        ])
        .timestamp(Timestamp::now());

    Ok(embed)
}

pub async fn exec_rob(
    ctx: &Context,
    guild_id: GuildId,
    robber: &User,
    target: &User,
) -> anyhow::Result<CreateEmbed> {
    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let robber_uid = robber.id.to_string();
    let target_uid = target.id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    let cfg = state.db.get_guild_config(&guild_key).await?;
    if let Some(jail_embed) = check_jail(&cfg, &robber_uid, now_ms) {
        return Ok(jail_embed);
    }
    if target.id == robber.id {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Kamu tidak bisa merampok diri sendiri.",
        ));
    }
    if target.bot {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Kamu tidak bisa merampok bot.",
        ));
    }
    let mut robber_acc = cfg
        .economy_accounts
        .get(&robber_uid)
        .cloned()
        .unwrap_or_default();
    let _ = accrue_bank_interest(&mut robber_acc, now_ms);
    let target_acc = cfg
        .economy_accounts
        .get(&target_uid)
        .cloned()
        .unwrap_or_default();

    let elapsed = now_ms.saturating_sub(robber_acc.last_rob);
    if robber_acc.last_rob > 0 && elapsed < ROB_COOLDOWN_MS {
        let remaining = ROB_COOLDOWN_MS - elapsed;
        return Ok(fixed_embed(
            0xFEE75C,
            format!(
                "⏳ Polisi masih mencarimu!\nTunggu **{}** sebelum bisa merampok lagi.",
                format_cooldown(remaining)
            ),
        ));
    }

    let robber_total_preview = robber_acc.cash.saturating_add(robber_acc.bank);
    if robber_total_preview < ROB_MIN_ROBBER_BALANCE {
        return Ok(fixed_embed(
            0xED4245,
            format!(
                "❌ Minimal total saldo (Dompet + Bank) untuk merampok adalah **{}**!\n\
                 Saldo total kamu saat ini: **{}**.",
                format_rupiah(ROB_MIN_ROBBER_BALANCE),
                format_rupiah(robber_total_preview)
            ),
        ));
    }

    if target_acc.cash < ROB_MIN_TARGET_CASH {
        return Ok(fixed_embed(
            0xE67E22,
            format!(
                "🛡️ <@{}> hanya punya kurang dari **{}** di Dompet (saldo Bank aman dari rampok!). Cari target lain.",
                target.id,
                format_rupiah(ROB_MIN_TARGET_CASH)
            ),
        ));
    }

    let outcome = roll_rob(target_acc.cash);
    let mut robber_cash_after = 0_i64;
    let mut robber_bank_after = 0_i64;
    let mut actual_stolen_out = 0_i64;
    let mut actual_fine = 0_i64;
    let mut pct_fine_part = 0_i64;
    let mut victim_comp = 0_i64;
    let mut state_fine = 0_i64;
    let jail_until = now_ms.saturating_add(ROB_JAIL_DURATION_MS);

    state
        .db
        .update_guild_config(&guild_key, |c| {
            match outcome {
                Some(stolen) => {
                    let actual_stolen = {
                        let t_acc = c.economy_accounts.entry(target_uid.clone()).or_default();
                        let taken = stolen.min(t_acc.cash);
                        t_acc.cash = t_acc.cash.saturating_sub(taken);
                        taken
                    };
                    actual_stolen_out = actual_stolen;
                    let r_acc = c.economy_accounts.entry(robber_uid.clone()).or_default();
                    r_acc.cash = r_acc.cash.saturating_add(actual_stolen);
                    r_acc.last_rob = now_ms;
                    robber_cash_after = r_acc.cash;
                    robber_bank_after = r_acc.bank;
                }
                None => {
                    let (fine, pct_part, state_share, victim_share) = {
                        let r_acc = c.economy_accounts.entry(robber_uid.clone()).or_default();
                        let _ = accrue_bank_interest(r_acc, now_ms);
                        let total_bal = r_acc.cash.saturating_add(r_acc.bank);
                        let (f, pct_p, st_s, vic_s) = calculate_rob_fine(total_bal);

                        // Deduct fine from Dompet (cash) first, then Bank if cash is insufficient
                        let from_cash = f.min(r_acc.cash.max(0));
                        r_acc.cash = r_acc.cash.saturating_sub(from_cash);
                        let rem = f.saturating_sub(from_cash);
                        if rem > 0 {
                            r_acc.bank = r_acc.bank.saturating_sub(rem);
                            if r_acc.bank <= 0 {
                                r_acc.bank = 0;
                                r_acc.bank_streak_since = None;
                                r_acc.last_interest_at = None;
                            }
                        }

                        r_acc.last_rob = now_ms;
                        r_acc.jail_until = jail_until;
                        robber_cash_after = r_acc.cash;
                        robber_bank_after = r_acc.bank;
                        (f, pct_p, st_s, vic_s)
                    };
                    actual_fine = fine;
                    pct_fine_part = pct_part;
                    state_fine = state_share;
                    victim_comp = victim_share;

                    if victim_comp > 0 {
                        let t_acc = c.economy_accounts.entry(target_uid.clone()).or_default();
                        t_acc.cash = t_acc.cash.saturating_add(victim_comp);
                    }
                    if state_fine > 0 {
                        c.state_bank = c.state_bank.saturating_add(state_fine);
                        c.state_bank_total_collected =
                            c.state_bank_total_collected.saturating_add(state_fine);
                        c.state_bank_tx_count = c.state_bank_tx_count.saturating_add(1);
                    }
                }
            }
        })
        .await?;

    let embed = match outcome {
        Some(_) => CreateEmbed::new()
            .color(0x57F287)
            .title("🦹 Rampok Berhasil!")
            .description(format!(
                "Kamu berhasil mencopet **{}** dari Dompet <@{}>!",
                format_rupiah(actual_stolen_out),
                target.id
            ))
            .fields([(
                "💵 Saldo Dompet Kamu",
                format!("**{}**", format_rupiah(robber_cash_after)),
                true,
            )])
            .footer(CreateEmbedFooter::new("Cooldown rampok: 2 jam"))
            .timestamp(Timestamp::now()),
        None => {
            let release_ts = jail_until / 1000;
            CreateEmbed::new()
                .color(0xED4245)
                .title("🚨 Tertangkap Basah & Dipenjara!")
                .description(format!(
                    "Aksi rampokmu terhadap <@{}> gagal total!\n\n\
                     • Denda total (**{} + {ROB_FAIL_BALANCE_PCT:.0}%** saldo `+{}`): **-{}**\n\
                     • Masuk Kas Bank Negara (**{ROB_FAIL_TAX_PCT:.1}%** dari denda): **{}**\n\
                     • Ganti rugi ke korban (**97.5%** dari denda): **{}**\n\
                     • 🚔 **Hukuman Penjara:** Tidak bisa pakai command ekonomi selama **30 menit** (bebas <t:{release_ts}:R>).",
                    target.id,
                    format_rupiah(ROB_FAIL_BASE_FINE),
                    format_rupiah(pct_fine_part),
                    format_rupiah(actual_fine),
                    format_rupiah(state_fine),
                    format_rupiah(victim_comp)
                ))
                .fields([
                    (
                        "💵 Sisa Dompet",
                        format!("**{}**", format_rupiah(robber_cash_after)),
                        true,
                    ),
                    (
                        "🏦 Sisa Bank",
                        format!("**{}**", format_rupiah(robber_bank_after)),
                        true,
                    ),
                ])
                .footer(CreateEmbedFooter::new(
                    "Penjara: 30 menit • Cooldown rampok: 2 jam",
                ))
                .timestamp(Timestamp::now())
        }
    };

    Ok(embed)
}

pub async fn exec_leaderboard(
    ctx: &Context,
    guild_id: GuildId,
    requester: &User,
) -> anyhow::Result<CreateEmbed> {
    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    // Accrue pending hourly bank interest across all guild accounts so rankings are accurate
    let mut cfg = state.db.get_guild_config(&guild_key).await?;
    let req_uid = requester.id.to_string();
    if let Some(jail_embed) = check_jail(&cfg, &req_uid, now_ms) {
        return Ok(jail_embed);
    }
    let mut any_changed = false;
    for acc in cfg.economy_accounts.values_mut() {
        let (gain, hours) = accrue_bank_interest(acc, now_ms);
        if gain > 0 || hours > 0 {
            any_changed = true;
        }
    }
    if any_changed {
        state.db.set_guild_config(&guild_key, cfg.clone()).await?;
    }

    let mut ranked: Vec<(String, i64, i64, i64)> = cfg
        .economy_accounts
        .iter()
        .map(|(uid, acc)| {
            let total = acc.cash.saturating_add(acc.bank);
            (uid.clone(), total, acc.cash, acc.bank)
        })
        .filter(|(_, total, _, _)| *total > 0)
        .collect();

    ranked.sort_by(|a, b| b.1.cmp(&a.1));

    let (guild_name, guild_icon, _) = get_guild_meta(ctx, guild_id).await;

    let body = if ranked.is_empty() {
        "Belum ada member yang memiliki Rupiah di server ini.\nMulai dengan `/daily`, `/work`, atau chat di server!".to_string()
    } else {
        ranked
            .iter()
            .take(10)
            .enumerate()
            .map(|(idx, (uid, total, cash, bank))| {
                let medal = match idx {
                    0 => "🥇",
                    1 => "🥈",
                    2 => "🥉",
                    _ => "🔹",
                };
                format!(
                    "{medal} **#{}** <@{uid}> — **{}**\n> 💵 {} • 🏦 {}",
                    idx + 1,
                    format_rupiah(*total),
                    format_rupiah(*cash),
                    format_rupiah(*bank)
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    };

    let footer_text = ranked
        .iter()
        .position(|(uid, _, _, _)| uid == &req_uid)
        .map(|pos| {
            format!(
                "Peringkat kamu: #{} dari {} sultan • Kas Negara: {}",
                pos + 1,
                ranked.len(),
                format_rupiah(cfg.state_bank)
            )
        })
        .unwrap_or_else(|| {
            format!(
                "Total {} akun aktif • Kas Negara: {}",
                ranked.len(),
                format_rupiah(cfg.state_bank)
            )
        });

    let mut embed = CreateEmbed::new()
        .color(0xFEE75C)
        .title(format!("🏆 Top 10 Sultan — {guild_name}"))
        .description(body)
        .footer(CreateEmbedFooter::new(footer_text))
        .timestamp(Timestamp::now());

    if let Some(icon) = guild_icon {
        embed = embed.thumbnail(icon);
    }

    Ok(embed)
}

pub async fn exec_pajak(
    ctx: &Context,
    guild_id: GuildId,
    requester: &User,
) -> anyhow::Result<CreateEmbed> {
    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let now_ms = Utc::now().timestamp_millis();
    let cfg = state.db.get_guild_config(&guild_key).await?;
    if let Some(jail_embed) = check_jail(&cfg, &requester.id.to_string(), now_ms) {
        return Ok(jail_embed);
    }
    let (guild_name, guild_icon, _) = get_guild_meta(ctx, guild_id).await;

    let h0 = hourly_interest_rate_decimal(6.0) * 100.0;
    let h1 = hourly_interest_rate_decimal(7.5) * 100.0;
    let h2 = hourly_interest_rate_decimal(9.0) * 100.0;
    let h3 = hourly_interest_rate_decimal(9.5) * 100.0;

    let tax_schema = format!(
        "**🏦 Deposit Bank** *(min {})*:\n\
         • `< 1jt`: **{BASE_DEPOSIT_TAX_PCT:.2}%** • `+{TAX_STEP_PER_MILLION_PCT:.2}%`/1jt • Max **{MAX_DEPOSIT_TAX_PCT:.2}%** *(100jt+)*\n\
         **🤝 Transfer (`/pay` / `!tf`)**:\n\
         • `< 1jt`: **1.0%** • `1jt–<5jt`: **2.0%** • `5jt–<10jt`: **2.5%**\n\
         • `10jt+`: **3.0%** `+{PAY_TAX_STEP_ABOVE_10M_PCT:.1}%`/1jt diatas 10jt • Max **{PAY_TAX_MAX_PCT:.1}%** *(105jt+)*\n\
         **💼 Kerja (`/work`)**: **{WORK_TAX_PCT:.1}%** • **💸 Tarik (`/wd`)**: **0%**\n\
         **🦹 Denda Gagal `/rob`**: **{} + {ROB_FAIL_BALANCE_PCT:.0}%** saldo (**{ROB_FAIL_TAX_PCT:.1}%** → Bank Negara) + **Penjara 30m**",
        format_rupiah(MIN_DEPOSIT),
        format_rupiah(ROB_FAIL_BASE_FINE)
    );

    let interest_schema = format!(
        "• Hari 0 (awal): **6.0%/hari** ≈ **`{h0:.4}%/jam`** *(linear: 0.2500%/jam)*\n\
         • Hari 1 streak: **7.5%/hari** ≈ **`{h1:.4}%/jam`** *(linear: 0.3125%/jam)*\n\
         • Hari 2 streak: **9.0%/hari** ≈ **`{h2:.4}%/jam`** *(linear: 0.3750%/jam)*\n\
         • Hari 3+ **(MAX)**: **9.5%/hari** ≈ **`{h3:.4}%/jam`** *(linear: 0.3958%/jam)*\n\
         *Return dihitung otomatis per jam (compound) & naik +{STREAK_INTEREST_STEP_PCT:.1}%/hari selama tidak ditarik.*"
    );

    let mut embed = CreateEmbed::new()
        .color(0x5865F2)
        .title(format!("🏛️ Bank Negara & Info Pajak — {guild_name}"))
        .description("Seluruh pajak deposit, transfer, kerja, dan pajak denda rampok masuk ke **Kas Bank Negara**.")
        .fields([
            (
                "🏦 Kas Bank Negara",
                format!("**{}**", format_rupiah(cfg.state_bank)),
                true,
            ),
            (
                "📊 Total Pajak Terkumpul",
                format!("**{}**", format_rupiah(cfg.state_bank_total_collected)),
                true,
            ),
            (
                "🧾 Transaksi Pajak",
                format!("**{} transaksi**", cfg.state_bank_tx_count),
                true,
            ),
            ("💸 Skema Pajak Deposit & Transfer", tax_schema, false),
            ("📈 Skema Bunga Bank (Return Per Jam)", interest_schema, false),
        ])
        .footer(CreateEmbedFooter::new(
            "Format uang: 25k, 100rb, 100000, 1.5jt, 2juta, all",
        ))
        .timestamp(Timestamp::now());

    if let Some(icon) = guild_icon {
        embed = embed.thumbnail(icon);
    }

    Ok(embed)
}
