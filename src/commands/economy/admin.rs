//! Admin Economy Controls (Phase 6):
//! - `/eco give <user> <amount> [target: cash|bank]`
//! - `/eco take <user> <amount> [target: cash|bank]`
//! - `/eco set <user> <amount> [target: cash|bank]`
//! - `/eco reset <user>`
//! - `/eco resetall <confirm> [reset_kas]`
//! - `/eco unjail <user>`
//! - `/eco kas <action: give|take|set> <amount>`
//!
//! All core logic (`exec_eco_*`) is shared between Slash (`/eco`) and Prefix (`!eco`).

use chrono::Utc;
use serenity::all::{
    CommandInteraction, CommandOptionType, Context, CreateCommand, CreateCommandOption,
    CreateEmbed, GuildId, Permissions, Timestamp, User,
};

use crate::commands::economy::guild_only_guard;
use crate::commands::{get_bool, get_str, get_subcommand, get_user};
use crate::db::EconomyAccount;
use crate::state::get_state;
use crate::utils::economy::{
    accrue_bank_interest, format_rupiah, jail_remaining_ms, parse_rupiah, parse_rupiah_non_negative,
};
use crate::utils::embed_utils::{fixed_embed, reply_cmd_embed, send_log};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BalanceTarget {
    Cash,
    Bank,
}

impl BalanceTarget {
    pub fn parse(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "bank" | "tabungan" => Self::Bank,
            _ => Self::Cash,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Cash => "💵 Dompet (Cash)",
            Self::Bank => "🏦 Bank (Tabungan)",
        }
    }
}

// ── Slash Command Definition ─────────────────────────────────────────────────

pub fn register() -> CreateCommand {
    let target_opt = || {
        CreateCommandOption::new(
            CommandOptionType::String,
            "target",
            "Target saldo (default: Dompet / Cash)",
        )
        .required(false)
        .add_string_choice("💵 Dompet (Cash)", "cash")
        .add_string_choice("🏦 Bank (Tabungan)", "bank")
    };

    CreateCommand::new("eco")
        .description("🛠️ [Admin] Kontrol ekonomi Rupiah server (give, take, set, reset, unjail, kas)")
        .default_member_permissions(Permissions::ADMINISTRATOR)
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "give",
                "Tambah Rupiah ke saldo member",
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::User, "user", "Member target")
                    .required(true),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "amount",
                    "Nominal (contoh: 50k, 100rb, 1.5jt, 500000)",
                )
                .required(true),
            )
            .add_sub_option(target_opt()),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "take",
                "Kurangi Rupiah dari saldo member",
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::User, "user", "Member target")
                    .required(true),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "amount",
                    "Nominal (contoh: 50k, 100rb, all)",
                )
                .required(true),
            )
            .add_sub_option(target_opt()),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "set",
                "Atur saldo member secara langsung (bisa 0)",
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::User, "user", "Member target")
                    .required(true),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "amount",
                    "Nominal baru (contoh: 0, 100k, 5jt)",
                )
                .required(true),
            )
            .add_sub_option(target_opt()),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "reset",
                "Reset seluruh data ekonomi 1 member ke Rp 0",
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::User, "user", "Member yang akan di-reset")
                    .required(true),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "resetall",
                "⚠️ Reset seluruh data ekonomi SEMUA member di server ini",
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Boolean,
                    "confirm",
                    "Pilih True untuk konfirmasi reset seluruh ekonomi server",
                )
                .required(true),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::Boolean,
                    "reset_kas",
                    "Ikut reset Kas Bank Negara ke Rp 0? (default: False)",
                )
                .required(false),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "unjail",
                "Bebaskan member dari penjara 30 menit lebih awal",
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::User, "user", "Member yang dibebaskan")
                    .required(true),
            ),
        )
        .add_option(
            CreateCommandOption::new(
                CommandOptionType::SubCommand,
                "kas",
                "Kelola saldo Kas Bank Negara (give / take / set)",
            )
            .add_sub_option(
                CreateCommandOption::new(CommandOptionType::String, "action", "Aksi pada Kas Negara")
                    .required(true)
                    .add_string_choice("➕ Tambah (give)", "give")
                    .add_string_choice("➖ Kurangi (take)", "take")
                    .add_string_choice("✏️ Atur langsung (set)", "set"),
            )
            .add_sub_option(
                CreateCommandOption::new(
                    CommandOptionType::String,
                    "amount",
                    "Nominal (contoh: 0, 100k, 5jt, all)",
                )
                .required(true),
            ),
        )
}

// ── Slash Command Runner ─────────────────────────────────────────────────────

pub async fn run(ctx: &Context, interaction: &CommandInteraction) -> anyhow::Result<()> {
    let Some(guild_id) = guild_only_guard(ctx, interaction).await? else {
        return Ok(());
    };

    let is_admin = interaction
        .member
        .as_ref()
        .and_then(|m| m.permissions)
        .map(|p| p.administrator())
        .unwrap_or(false);
    if !is_admin {
        reply_cmd_embed(
            ctx,
            interaction,
            fixed_embed(
                0xED4245,
                "❌ Kamu memerlukan permission **Administrator** untuk menggunakan `/eco`.",
            ),
            true,
        )
        .await?;
        return Ok(());
    }

    let opts = interaction.data.options();
    let Some((sub, sub_opts)) = get_subcommand(&opts) else {
        reply_cmd_embed(
            ctx,
            interaction,
            fixed_embed(0xED4245, "❌ Subcommand `/eco` tidak ditemukan."),
            true,
        )
        .await?;
        return Ok(());
    };

    let embed = match sub {
        "give" => {
            let Some((target, _)) = get_user(sub_opts, "user") else {
                reply_cmd_embed(ctx, interaction, fixed_embed(0xED4245, "❌ User tidak valid."), true).await?;
                return Ok(());
            };
            let raw_amount = get_str(sub_opts, "amount").unwrap_or("");
            let bal_target = BalanceTarget::parse(get_str(sub_opts, "target").unwrap_or("cash"));
            exec_eco_give(ctx, guild_id, &interaction.user, target, raw_amount, bal_target).await?
        }
        "take" => {
            let Some((target, _)) = get_user(sub_opts, "user") else {
                reply_cmd_embed(ctx, interaction, fixed_embed(0xED4245, "❌ User tidak valid."), true).await?;
                return Ok(());
            };
            let raw_amount = get_str(sub_opts, "amount").unwrap_or("");
            let bal_target = BalanceTarget::parse(get_str(sub_opts, "target").unwrap_or("cash"));
            exec_eco_take(ctx, guild_id, &interaction.user, target, raw_amount, bal_target).await?
        }
        "set" => {
            let Some((target, _)) = get_user(sub_opts, "user") else {
                reply_cmd_embed(ctx, interaction, fixed_embed(0xED4245, "❌ User tidak valid."), true).await?;
                return Ok(());
            };
            let raw_amount = get_str(sub_opts, "amount").unwrap_or("");
            let bal_target = BalanceTarget::parse(get_str(sub_opts, "target").unwrap_or("cash"));
            exec_eco_set(ctx, guild_id, &interaction.user, target, raw_amount, bal_target).await?
        }
        "reset" => {
            let Some((target, _)) = get_user(sub_opts, "user") else {
                reply_cmd_embed(ctx, interaction, fixed_embed(0xED4245, "❌ User tidak valid."), true).await?;
                return Ok(());
            };
            exec_eco_reset_user(ctx, guild_id, &interaction.user, target).await?
        }
        "resetall" => {
            let confirm = get_bool(sub_opts, "confirm").unwrap_or(false);
            let reset_kas = get_bool(sub_opts, "reset_kas").unwrap_or(false);
            if !confirm {
                reply_cmd_embed(
                    ctx,
                    interaction,
                    fixed_embed(
                        0xFEE75C,
                        "⚠️ Reset dibatalkan. Set `confirm: True` untuk mereset seluruh ekonomi server.",
                    ),
                    true,
                )
                .await?;
                return Ok(());
            }
            exec_eco_reset_all(ctx, guild_id, &interaction.user, reset_kas).await?
        }
        "unjail" => {
            let Some((target, _)) = get_user(sub_opts, "user") else {
                reply_cmd_embed(ctx, interaction, fixed_embed(0xED4245, "❌ User tidak valid."), true).await?;
                return Ok(());
            };
            exec_eco_unjail(ctx, guild_id, &interaction.user, target).await?
        }
        "kas" => {
            let action = get_str(sub_opts, "action").unwrap_or("");
            let raw_amount = get_str(sub_opts, "amount").unwrap_or("");
            exec_eco_kas(ctx, guild_id, &interaction.user, action, raw_amount).await?
        }
        _ => fixed_embed(0xED4245, "❌ Subcommand tidak dikenal."),
    };

    reply_cmd_embed(ctx, interaction, embed, false).await?;
    Ok(())
}

// ── Shared Admin Economy Core Logic ──────────────────────────────────────────

pub async fn exec_eco_give(
    ctx: &Context,
    guild_id: GuildId,
    admin: &User,
    target: &User,
    raw_amount: &str,
    bal_target: BalanceTarget,
) -> anyhow::Result<CreateEmbed> {
    if target.bot {
        return Ok(fixed_embed(0xED4245, "❌ Tidak dapat mengubah saldo bot."));
    }
    let Some(amount) = parse_rupiah(raw_amount, 0) else {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Nominal tidak valid! Contoh: `50k`, `100rb`, `1.5jt`, `500000`.",
        ));
    };

    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let uid = target.id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    let mut cash_after = 0_i64;
    let mut bank_after = 0_i64;

    state
        .db
        .update_guild_config(&guild_key, |c| {
            let acc = c.economy_accounts.entry(uid.clone()).or_default();
            match bal_target {
                BalanceTarget::Cash => {
                    acc.cash = acc.cash.saturating_add(amount);
                }
                BalanceTarget::Bank => {
                    let _ = accrue_bank_interest(acc, now_ms);
                    let had_bank = acc.bank > 0;
                    acc.bank = acc.bank.saturating_add(amount);
                    if !had_bank {
                        acc.bank_streak_since = Some(now_ms);
                        acc.last_interest_at = Some(now_ms);
                    }
                }
            }
            cash_after = acc.cash;
            bank_after = acc.bank;
        })
        .await?;

    let embed = CreateEmbed::new()
        .color(0x57F287)
        .title("🛠️ Admin Economy — Give")
        .description(format!(
            "<@{}> menambahkan **+{}** ke **{}** milik <@{}>.",
            admin.id,
            format_rupiah(amount),
            bal_target.label(),
            target.id
        ))
        .fields([
            ("💵 Dompet", format!("**{}**", format_rupiah(cash_after)), true),
            ("🏦 Bank", format!("**{}**", format_rupiah(bank_after)), true),
            (
                "💎 Total",
                format!("**{}**", format_rupiah(cash_after.saturating_add(bank_after))),
                true,
            ),
        ])
        .timestamp(Timestamp::now());

    send_log(ctx, guild_id, embed.clone()).await;
    Ok(embed)
}

pub async fn exec_eco_take(
    ctx: &Context,
    guild_id: GuildId,
    admin: &User,
    target: &User,
    raw_amount: &str,
    bal_target: BalanceTarget,
) -> anyhow::Result<CreateEmbed> {
    if target.bot {
        return Ok(fixed_embed(0xED4245, "❌ Tidak dapat mengubah saldo bot."));
    }

    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let uid = target.id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    let cfg = state.db.get_guild_config(&guild_key).await?;
    let mut existing = cfg.economy_accounts.get(&uid).cloned().unwrap_or_default();
    if bal_target == BalanceTarget::Bank {
        let _ = accrue_bank_interest(&mut existing, now_ms);
    }
    let current_val = match bal_target {
        BalanceTarget::Cash => existing.cash,
        BalanceTarget::Bank => existing.bank,
    };

    let Some(amount) = parse_rupiah(raw_amount, current_val) else {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Nominal tidak valid! Contoh: `50k`, `100rb`, `all`.",
        ));
    };

    let mut taken_actual = 0_i64;
    let mut cash_after = 0_i64;
    let mut bank_after = 0_i64;

    state
        .db
        .update_guild_config(&guild_key, |c| {
            let acc = c.economy_accounts.entry(uid.clone()).or_default();
            match bal_target {
                BalanceTarget::Cash => {
                    taken_actual = amount.min(acc.cash.max(0));
                    acc.cash = acc.cash.saturating_sub(taken_actual);
                }
                BalanceTarget::Bank => {
                    let _ = accrue_bank_interest(acc, now_ms);
                    taken_actual = amount.min(acc.bank.max(0));
                    acc.bank = acc.bank.saturating_sub(taken_actual);
                    if acc.bank <= 0 {
                        acc.bank = 0;
                        acc.bank_streak_since = None;
                        acc.last_interest_at = None;
                    }
                }
            }
            cash_after = acc.cash;
            bank_after = acc.bank;
        })
        .await?;

    let embed = CreateEmbed::new()
        .color(0xE67E22)
        .title("🛠️ Admin Economy — Take")
        .description(format!(
            "<@{}> mengurangi **-{}** dari **{}** milik <@{}>.",
            admin.id,
            format_rupiah(taken_actual),
            bal_target.label(),
            target.id
        ))
        .fields([
            ("💵 Dompet", format!("**{}**", format_rupiah(cash_after)), true),
            ("🏦 Bank", format!("**{}**", format_rupiah(bank_after)), true),
            (
                "💎 Total",
                format!("**{}**", format_rupiah(cash_after.saturating_add(bank_after))),
                true,
            ),
        ])
        .timestamp(Timestamp::now());

    send_log(ctx, guild_id, embed.clone()).await;
    Ok(embed)
}

pub async fn exec_eco_set(
    ctx: &Context,
    guild_id: GuildId,
    admin: &User,
    target: &User,
    raw_amount: &str,
    bal_target: BalanceTarget,
) -> anyhow::Result<CreateEmbed> {
    if target.bot {
        return Ok(fixed_embed(0xED4245, "❌ Tidak dapat mengubah saldo bot."));
    }
    let Some(amount) = parse_rupiah_non_negative(raw_amount, 0) else {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Nominal tidak valid! Contoh: `0`, `50k`, `100rb`, `5jt`.",
        ));
    };

    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let uid = target.id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    let mut cash_after = 0_i64;
    let mut bank_after = 0_i64;

    state
        .db
        .update_guild_config(&guild_key, |c| {
            let acc = c.economy_accounts.entry(uid.clone()).or_default();
            match bal_target {
                BalanceTarget::Cash => {
                    acc.cash = amount;
                }
                BalanceTarget::Bank => {
                    let had_bank = acc.bank > 0;
                    acc.bank = amount;
                    if amount <= 0 {
                        acc.bank = 0;
                        acc.bank_streak_since = None;
                        acc.last_interest_at = None;
                    } else if !had_bank {
                        acc.bank_streak_since = Some(now_ms);
                        acc.last_interest_at = Some(now_ms);
                    }
                }
            }
            cash_after = acc.cash;
            bank_after = acc.bank;
        })
        .await?;

    let embed = CreateEmbed::new()
        .color(0x3498DB)
        .title("🛠️ Admin Economy — Set")
        .description(format!(
            "<@{}> mengatur **{}** milik <@{}> menjadi **{}**.",
            admin.id,
            bal_target.label(),
            target.id,
            format_rupiah(amount)
        ))
        .fields([
            ("💵 Dompet", format!("**{}**", format_rupiah(cash_after)), true),
            ("🏦 Bank", format!("**{}**", format_rupiah(bank_after)), true),
            (
                "💎 Total",
                format!("**{}**", format_rupiah(cash_after.saturating_add(bank_after))),
                true,
            ),
        ])
        .timestamp(Timestamp::now());

    send_log(ctx, guild_id, embed.clone()).await;
    Ok(embed)
}

pub async fn exec_eco_reset_user(
    ctx: &Context,
    guild_id: GuildId,
    admin: &User,
    target: &User,
) -> anyhow::Result<CreateEmbed> {
    if target.bot {
        return Ok(fixed_embed(0xED4245, "❌ Bot tidak memiliki akun ekonomi."));
    }

    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let uid = target.id.to_string();

    state
        .db
        .update_guild_config(&guild_key, |c| {
            c.economy_accounts.insert(uid.clone(), EconomyAccount::default());
        })
        .await?;

    let embed = CreateEmbed::new()
        .color(0xED4245)
        .title("🛠️ Admin Economy — Reset User")
        .description(format!(
            "<@{}> telah mereset seluruh akun ekonomi <@{}> (Dompet, Bank, Streak, Cooldown, & Status Penjara) kembali ke **Rp 0**.",
            admin.id, target.id
        ))
        .timestamp(Timestamp::now());

    send_log(ctx, guild_id, embed.clone()).await;
    Ok(embed)
}

pub async fn exec_eco_reset_all(
    ctx: &Context,
    guild_id: GuildId,
    admin: &User,
    reset_kas: bool,
) -> anyhow::Result<CreateEmbed> {
    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let mut cleared_accounts = 0_usize;

    state
        .db
        .update_guild_config(&guild_key, |c| {
            cleared_accounts = c.economy_accounts.len();
            c.economy_accounts.clear();
            if reset_kas {
                c.state_bank = 0;
                c.state_bank_total_collected = 0;
                c.state_bank_tx_count = 0;
            }
        })
        .await?;

    // Clear any active in-memory Blackjack tables for this guild
    {
        let mut games = state.blackjack_games.lock().await;
        games.retain(|_, g| g.guild_id != guild_id);
    }

    let kas_note = if reset_kas {
        "\n• 🏛️ Kas Bank Negara juga di-reset ke **Rp 0**."
    } else {
        "\n• 🏛️ Kas Bank Negara tetap dipertahankan."
    };

    let embed = CreateEmbed::new()
        .color(0xED4245)
        .title("🛠️ Admin Economy — Reset Server")
        .description(format!(
            "<@{}> telah mereset seluruh data ekonomi server!\n\n\
             • Akun di-reset: **{cleared_accounts} member**{kas_note}",
            admin.id
        ))
        .timestamp(Timestamp::now());

    send_log(ctx, guild_id, embed.clone()).await;
    Ok(embed)
}

pub async fn exec_eco_unjail(
    ctx: &Context,
    guild_id: GuildId,
    admin: &User,
    target: &User,
) -> anyhow::Result<CreateEmbed> {
    if target.bot {
        return Ok(fixed_embed(0xED4245, "❌ Bot tidak bisa dipenjara."));
    }

    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let uid = target.id.to_string();
    let now_ms = Utc::now().timestamp_millis();

    let cfg = state.db.get_guild_config(&guild_key).await?;
    let is_jailed = cfg
        .economy_accounts
        .get(&uid)
        .and_then(|a| jail_remaining_ms(a, now_ms))
        .is_some();

    if !is_jailed {
        return Ok(fixed_embed(
            0xFEE75C,
            format!("ℹ️ <@{}> saat ini sedang tidak berada di dalam penjara.", target.id),
        ));
    }

    state
        .db
        .update_guild_config(&guild_key, |c| {
            let acc = c.economy_accounts.entry(uid.clone()).or_default();
            acc.jail_until = 0;
        })
        .await?;

    let embed = CreateEmbed::new()
        .color(0x57F287)
        .title("🔓 Admin Economy — Bebas Penjara")
        .description(format!(
            "<@{}> telah membebaskan <@{}> dari penjara lebih awal! Command ekonomi sekarang bisa digunakan kembali.",
            admin.id, target.id
        ))
        .timestamp(Timestamp::now());

    send_log(ctx, guild_id, embed.clone()).await;
    Ok(embed)
}

pub async fn exec_eco_kas(
    ctx: &Context,
    guild_id: GuildId,
    admin: &User,
    action: &str,
    raw_amount: &str,
) -> anyhow::Result<CreateEmbed> {
    let act = action.trim().to_ascii_lowercase();
    if !matches!(act.as_str(), "give" | "take" | "set") {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Aksi kas tidak valid! Pilih `give`, `take`, atau `set`.",
        ));
    }

    let state = get_state(ctx).await;
    let guild_key = guild_id.to_string();
    let cfg = state.db.get_guild_config(&guild_key).await?;

    let amount = match act.as_str() {
        "set" => parse_rupiah_non_negative(raw_amount, 0),
        "take" => parse_rupiah(raw_amount, cfg.state_bank),
        _ => parse_rupiah(raw_amount, 0),
    };
    let Some(amount) = amount else {
        return Ok(fixed_embed(
            0xED4245,
            "❌ Nominal tidak valid! Contoh: `0`, `100k`, `5jt`, `all`.",
        ));
    };

    let mut kas_after = 0_i64;
    state
        .db
        .update_guild_config(&guild_key, |c| {
            match act.as_str() {
                "give" => c.state_bank = c.state_bank.saturating_add(amount),
                "take" => c.state_bank = c.state_bank.saturating_sub(amount).max(0),
                "set" => c.state_bank = amount.max(0),
                _ => {}
            }
            kas_after = c.state_bank;
        })
        .await?;

    let verb = match act.as_str() {
        "give" => format!("menambahkan **+{}** ke", format_rupiah(amount)),
        "take" => format!("mengurangi **-{}** dari", format_rupiah(amount)),
        _ => format!("mengatur saldo menjadi **{}** pada", format_rupiah(amount)),
    };

    let embed = CreateEmbed::new()
        .color(0x5865F2)
        .title("🏛️ Admin Economy — Kas Bank Negara")
        .description(format!("<@{}> {verb} **Kas Bank Negara**.", admin.id))
        .fields([(
            "🏦 Saldo Kas Bank Negara",
            format!("**{}**", format_rupiah(kas_after)),
            true,
        )])
        .timestamp(Timestamp::now());

    send_log(ctx, guild_id, embed.clone()).await;
    Ok(embed)
}
