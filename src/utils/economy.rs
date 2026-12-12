//! Indonesian Rupiah (`Rp`) economy engine:
//! - Rupiah formatting (`Rp 25.000`, `Rp 1.500.000`)
//! - Flexible amount parsing (`100k`, `100rb`, `1.5jt`, `100.000`, `100000`, `all`)
//! - Progressive bank deposit tax (`5%` under 1jt, `+0.05%` per 1jt, capped at `10%`) -> Bank Negara
//! - Hourly bank return (`6%/day` base, `+1.5%/day` per unbroken saving streak day, capped at `9.5%/day`)
//! - Minimum deposit (`Rp 25.000`)

use rand::seq::SliceRandom;
use rand::Rng;

use crate::db::EconomyAccount;

pub const MIN_DEPOSIT: i64 = 25_000;
pub const BASE_DEPOSIT_TAX_PCT: f64 = 5.0;
pub const TAX_STEP_PER_MILLION_PCT: f64 = 0.05;
pub const MAX_DEPOSIT_TAX_PCT: f64 = 10.0;

pub const BASE_DAILY_INTEREST_PCT: f64 = 6.0;
pub const STREAK_INTEREST_STEP_PCT: f64 = 1.5;
pub const MAX_DAILY_INTEREST_PCT: f64 = 9.5;

pub const PAY_TAX_MAX_PCT: f64 = 12.5;
pub const PAY_TAX_STEP_ABOVE_10M_PCT: f64 = 0.1;
pub const WORK_TAX_PCT: f64 = 1.5;

pub const DAILY_BASE_REWARD: i64 = 50_000;
pub const DAILY_STREAK_STEP: i64 = 10_000;
pub const DAILY_STREAK_MAX_DAYS: u32 = 7;
pub const DAILY_DAY7_BONUS: i64 = 50_000;
pub const DAILY_COOLDOWN_MS: i64 = 24 * 3_600_000;
pub const DAILY_STREAK_GRACE_MS: i64 = 48 * 3_600_000;

pub const WEEKLY_REWARD: i64 = 250_000;
pub const WEEKLY_COOLDOWN_MS: i64 = 7 * 24 * 3_600_000;

pub const WORK_COOLDOWN_MS: i64 = 3_600_000;
pub const WORK_MIN_REWARD: i64 = 15_000;
pub const WORK_MAX_REWARD: i64 = 45_000;

pub const BEG_COOLDOWN_MS: i64 = 5 * 60_000;
pub const BEG_MIN_REWARD: i64 = 1_000;
pub const BEG_MAX_REWARD: i64 = 5_000;

pub const ROB_COOLDOWN_MS: i64 = 2 * 3_600_000;
pub const ROB_JAIL_DURATION_MS: i64 = 30 * 60_000;
pub const ROB_MIN_ROBBER_BALANCE: i64 = 15_000;
pub const ROB_MIN_TARGET_CASH: i64 = 10_000;
pub const ROB_MAX_STEAL: i64 = 250_000;
pub const ROB_FAIL_BASE_FINE: i64 = 15_000;
pub const ROB_FAIL_BALANCE_PCT: f64 = 8.0;
pub const ROB_FAIL_TAX_PCT: f64 = 2.5;

pub const CHAT_COOLDOWN_SECS: u64 = 60;
pub const CHAT_MIN_REWARD: i64 = 500;
pub const CHAT_MAX_REWARD: i64 = 1_500;

pub const MINIGAME_COOLDOWN_SECS: u64 = 5;
pub const MINIGAME_MIN_BET: i64 = 1_000;
pub const COINFLIP_MAX_BET: i64 = 100_000;
pub const BLACKJACK_MAX_BET: i64 = 250_000;
pub const BLACKJACK_EXPIRE_SECS: u64 = 300;

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 86_400_000;

pub const WORK_JOBS: &[(&str, &str)] = &[
    ("🛵 Driver Ojol", "mengantar pesanan makanan keliling kota"),
    ("☕ Barista Kopi", "meracik kopi susu gula aren di kafe"),
    ("💻 Programmer Freelance", "menyelesaikan proyek backend Rust klien"),
    ("🏪 Kasir Minimarket", "menjaga shift kasir dan merapikan rak"),
    ("🎬 Konten Kreator", "mengedit video pendek dan dapat endorse"),
    ("📦 Kurir Paket", "mengantar puluhan paket COD tepat waktu"),
    ("🍜 Chef Warteg", "memasak menu makan siang untuk pelanggan"),
    ("🎨 Desainer Grafis", "membuat logo dan banner server Discord"),
];

pub const BEG_SUCCESS_QUOTES: &[&str] = &[
    "Seorang sultan lewat dan melempar uang receh",
    "Kamu dikasih tip sama pengunjung kafe",
    "Kamu nemu uang jatuh di dekat mesin ATM",
    "Teman lama mentraktir dan ngasih kembaliannya",
    "Warga baik hati memasukkan uang ke topimu",
];

pub const BEG_FAIL_QUOTES: &[&str] = &[
    "Semua orang lagi tanggal tua, coba lagi nanti ya!",
    "Satpam nyuruh kamu pindah tempat, nihil hari ini.",
    "Orang yang kamu mintai malah balik minta pinjam duit.",
    "Cuma dapet senyuman doang, nggak dapet Rupiah.",
];

/// Format an amount in Indonesian Rupiah style: `Rp 25.000`, `Rp 1.500.000`.
pub fn format_rupiah(amount: i64) -> String {
    let neg = amount < 0;
    let abs_str = amount.unsigned_abs().to_string();
    let bytes = abs_str.as_bytes();
    let mut formatted = String::with_capacity(abs_str.len() + abs_str.len() / 3);
    for (i, &b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            formatted.push('.');
        }
        formatted.push(b as char);
    }
    if neg {
        format!("-Rp {formatted}")
    } else {
        format!("Rp {formatted}")
    }
}

/// Parse flexible Rupiah inputs:
/// - `all`, `semua`, `max`
/// - `100000`, `100.000`, `100,000`, `Rp 100.000`
/// - `25k`, `100rb`, `100ribu`, `1.5jt`, `2,5juta`, `1m`, `1b`, `1miliar`
pub fn parse_rupiah(raw: &str, max_available: i64) -> Option<i64> {
    let mut s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return None;
    }

    if matches!(s.as_str(), "all" | "semua" | "max") {
        return (max_available > 0).then_some(max_available);
    }

    if let Some(stripped) = s.strip_prefix("rp") {
        s = stripped.trim().to_string();
    }
    s = s.replace(' ', "");
    if s.is_empty() {
        return None;
    }

    // Check multiplier suffixes (longest first so "ribu" matches before "rb", "miliar" before "m")
    let suffixes: &[(&str, f64)] = &[
        ("miliar", 1_000_000_000.0),
        ("milyar", 1_000_000_000.0),
        ("juta", 1_000_000.0),
        ("ribu", 1_000.0),
        ("jt", 1_000_000.0),
        ("rb", 1_000.0),
        ("b", 1_000_000_000.0),
        ("m", 1_000_000.0),
        ("k", 1_000.0),
    ];

    for (suf, mult) in suffixes {
        if let Some(num_part) = s.strip_suffix(suf) {
            if num_part.is_empty() {
                return None;
            }
            let normalized = num_part.replace(',', ".");
            let val: f64 = normalized.parse().ok()?;
            if !val.is_finite() || val <= 0.0 {
                return None;
            }
            let total = (val * mult).round();
            if total > (i64::MAX as f64 / 2.0) {
                return None;
            }
            let int_val = total as i64;
            return (int_val > 0).then_some(int_val);
        }
    }

    // Plain number (supports thousands separators `.` `,` `_`, e.g. `100.000` or `1,000,000`)
    let cleaned = s.replace(['.', ',', '_'], "");
    let val: i64 = cleaned.parse().ok()?;
    (val > 0).then_some(val)
}

/// Like `parse_rupiah`, but also accepts `"0"` (useful for admin `/eco set 0`).
pub fn parse_rupiah_non_negative(raw: &str, max_available: i64) -> Option<i64> {
    let trimmed = raw.trim().to_ascii_lowercase();
    let stripped = trimmed.strip_prefix("rp").unwrap_or(&trimmed).trim();
    if stripped == "0" {
        return Some(0);
    }
    parse_rupiah(raw, max_available)
}

/// Progressive deposit tax rate (%):
/// - `< Rp 1.000.000` -> `5.00%`
/// - `+0.05%` for every full `Rp 1.000.000`
/// - Hard cap at `10.00%`
pub fn deposit_tax_rate_pct(amount: i64) -> f64 {
    let millions = (amount.max(0) / 1_000_000) as f64;
    (BASE_DEPOSIT_TAX_PCT + TAX_STEP_PER_MILLION_PCT * millions).min(MAX_DEPOSIT_TAX_PCT)
}

/// Returns `(tax_rate_pct, tax_amount, net_credited_to_bank)`.
pub fn calculate_deposit_tax(amount: i64) -> (f64, i64, i64) {
    let rate_pct = deposit_tax_rate_pct(amount);
    let tax = ((amount as f64) * (rate_pct / 100.0)).round() as i64;
    let net = amount.saturating_sub(tax);
    (rate_pct, tax, net)
}

/// Progressive transfer (`/pay` / `!tf`) tax rate (%):
/// - `< Rp 1.000.000` -> `1.0%`
/// - `Rp 1.000.000 .. < Rp 5.000.000` -> `2.0%`
/// - `Rp 5.000.000 .. < Rp 10.000.000` -> `2.5%`
/// - `>= Rp 10.000.000` -> `3.0%` + `0.1%` per full `Rp 1.000.000` above 10jt, capped at `12.5%`
pub fn pay_tax_rate_pct(amount: i64) -> f64 {
    if amount < 1_000_000 {
        1.0
    } else if amount < 5_000_000 {
        2.0
    } else if amount < 10_000_000 {
        2.5
    } else {
        let extra_millions = ((amount - 10_000_000) / 1_000_000) as f64;
        (3.0 + PAY_TAX_STEP_ABOVE_10M_PCT * extra_millions).min(PAY_TAX_MAX_PCT)
    }
}

/// Returns `(tax_rate_pct, tax_amount, net_received)` for `/pay` transfers.
pub fn calculate_pay_tax(amount: i64) -> (f64, i64, i64) {
    let rate_pct = pay_tax_rate_pct(amount);
    let tax = ((amount as f64) * (rate_pct / 100.0)).round() as i64;
    let net = amount.saturating_sub(tax);
    (rate_pct, tax, net)
}

/// Returns `(tax_amount, net_earned)` for `/work` income (`1.5%` tax into Kas Bank Negara).
pub fn calculate_work_tax(gross_earned: i64) -> (i64, i64) {
    let tax = ((gross_earned as f64) * (WORK_TAX_PCT / 100.0)).round() as i64;
    let net = gross_earned.saturating_sub(tax);
    (tax, net)
}

/// Number of completed unbroken 24-hour saving streak days in the bank.
pub fn bank_streak_days(account: &EconomyAccount, now_ms: i64) -> u64 {
    if account.bank <= 0 {
        return 0;
    }
    let Some(since) = account.bank_streak_since else {
        return 0;
    };
    ((now_ms - since).max(0) / DAY_MS) as u64
}

/// Effective daily interest rate (%) based on unbroken bank saving streak days:
/// - Day 0: `6.0%`
/// - Day 1: `7.5%`
/// - Day 2: `9.0%`
/// - Day 3+: `9.5%` (MAX)
pub fn daily_interest_rate_pct(streak_days: u64) -> f64 {
    (BASE_DAILY_INTEREST_PCT + STREAK_INTEREST_STEP_PCT * (streak_days as f64))
        .min(MAX_DAILY_INTEREST_PCT)
}

/// Exact hourly compound interest rate (as a decimal fraction, e.g. `0.002431` = `0.2431%/jam`)
/// such that 24 hourly compounding periods equal the exact `daily_rate_pct` per day.
pub fn hourly_interest_rate_decimal(daily_rate_pct: f64) -> f64 {
    (1.0 + daily_rate_pct / 100.0).powf(1.0 / 24.0) - 1.0
}

/// Accrue any completed hourly bank interest since `last_interest_at` up to `now_ms`.
/// Returns `(total_interest_added, hours_credited)`.
pub fn accrue_bank_interest(account: &mut EconomyAccount, now_ms: i64) -> (i64, u64) {
    if account.bank <= 0 {
        account.bank_streak_since = None;
        account.last_interest_at = None;
        return (0, 0);
    }

    let streak_since = match account.bank_streak_since {
        Some(ts) => ts,
        None => {
            account.bank_streak_since = Some(now_ms);
            account.last_interest_at = Some(now_ms);
            return (0, 0);
        }
    };

    let last_at = match account.last_interest_at {
        Some(ts) => ts,
        None => {
            account.last_interest_at = Some(now_ms);
            return (0, 0);
        }
    };

    if now_ms <= last_at {
        return (0, 0);
    }

    let elapsed_hours = ((now_ms - last_at) / HOUR_MS) as u64;
    if elapsed_hours == 0 {
        return (0, 0);
    }

    // Cap single accrual pass to 90 days (2160 hours) to stay fast & prevent overflow
    let hours_to_process = elapsed_hours.min(24 * 90);
    let mut total_earned = 0_i64;

    for h in 0..hours_to_process {
        let hour_ts = last_at + (h as i64) * HOUR_MS;
        let streak_days = ((hour_ts - streak_since).max(0) / DAY_MS) as u64;
        let daily_pct = daily_interest_rate_pct(streak_days);
        let hourly_dec = hourly_interest_rate_decimal(daily_pct);

        let gain = ((account.bank as f64) * hourly_dec).round() as i64;
        if gain > 0 {
            account.bank = account.bank.saturating_add(gain);
            total_earned = total_earned.saturating_add(gain);
        }
    }

    account.total_interest_earned = account.total_interest_earned.saturating_add(total_earned);
    // Advance by total elapsed whole hours (preserving fractional hour remainder)
    account.last_interest_at = Some(last_at + (elapsed_hours as i64) * HOUR_MS);

    (total_earned, hours_to_process)
}

/// Returns remaining jail time in milliseconds if the account is currently jailed.
pub fn jail_remaining_ms(account: &EconomyAccount, now_ms: i64) -> Option<i64> {
    if account.jail_until > now_ms {
        Some(account.jail_until - now_ms)
    } else {
        None
    }
}

/// Format remaining cooldown milliseconds into Indonesian readable form (e.g. `23j 15m 40d`).
pub fn format_cooldown(remaining_ms: i64) -> String {
    let total_secs = (remaining_ms.max(0) + 999) / 1000;
    let days = total_secs / 86_400;
    let hours = (total_secs % 86_400) / 3_600;
    let mins = (total_secs % 3_600) / 60;
    let secs = total_secs % 60;

    let mut parts = Vec::new();
    if days > 0 {
        parts.push(format!("{days}h"));
    }
    if hours > 0 {
        parts.push(format!("{hours}j"));
    }
    if mins > 0 {
        parts.push(format!("{mins}m"));
    }
    if secs > 0 || parts.is_empty() {
        parts.push(format!("{secs}d"));
    }
    parts.join(" ")
}

/// Pick a random work job & payout.
pub fn roll_work() -> (&'static str, &'static str, i64) {
    let mut rng = rand::thread_rng();
    let &(job, action) = WORK_JOBS.choose(&mut rng).unwrap_or(&WORK_JOBS[0]);
    let earned = rng.gen_range(WORK_MIN_REWARD..=WORK_MAX_REWARD);
    (job, action, earned)
}

/// Roll `/beg`: 70% chance of `Rp 1.000 - Rp 5.000`, 30% chance of failure quote.
pub fn roll_beg() -> Result<(&'static str, i64), &'static str> {
    let mut rng = rand::thread_rng();
    if rng.gen_bool(0.70) {
        let quote = BEG_SUCCESS_QUOTES
            .choose(&mut rng)
            .copied()
            .unwrap_or(BEG_SUCCESS_QUOTES[0]);
        let amount = rng.gen_range(BEG_MIN_REWARD..=BEG_MAX_REWARD);
        Ok((quote, amount))
    } else {
        let quote = BEG_FAIL_QUOTES
            .choose(&mut rng)
            .copied()
            .unwrap_or(BEG_FAIL_QUOTES[0]);
        Err(quote)
    }
}

/// Roll `/rob`: 40% success (steals 15%–35% of victim's cash, max `ROB_MAX_STEAL`).
pub fn roll_rob(victim_cash: i64) -> Option<i64> {
    let mut rng = rand::thread_rng();
    if rng.gen_bool(0.40) {
        let pct = rng.gen_range(15..=35) as f64 / 100.0;
        let stolen = ((victim_cash as f64) * pct)
            .round()
            .clamp(1_000.0, ROB_MAX_STEAL as f64) as i64;
        Some(stolen.min(victim_cash))
    } else {
        None
    }
}

/// Calculate failed `/rob` penalty from robber's total balance (`cash + bank`):
/// - Total fine = `Rp 15.000 + 8% * robber_total_balance` (capped at `robber_total_balance`)
/// - `2.5%` of total fine goes to Kas Bank Negara; remainder (`97.5%`) compensates victim.
/// Returns `(total_fine, balance_pct_part, state_tax_share, victim_share)`.
pub fn calculate_rob_fine(robber_total_balance: i64) -> (i64, i64, i64, i64) {
    let total = robber_total_balance.max(0);
    let pct_part = ((total as f64) * (ROB_FAIL_BALANCE_PCT / 100.0)).round() as i64;
    let total_fine = ROB_FAIL_BASE_FINE.saturating_add(pct_part).min(total);
    let state_tax = ((total_fine as f64) * (ROB_FAIL_TAX_PCT / 100.0)).round() as i64;
    let victim_share = total_fine.saturating_sub(state_tax);
    (total_fine, pct_part, state_tax, victim_share)
}

/// Roll passive chat reward (`Rp 500 – Rp 1.500`).
pub fn roll_chat_income() -> i64 {
    let mut rng = rand::thread_rng();
    rng.gen_range(CHAT_MIN_REWARD..=CHAT_MAX_REWARD)
}

// ── Minigame Engines (Coinflip, Slots, Blackjack) ────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CoinSide {
    Heads,
    Tails,
}

impl CoinSide {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "heads" | "head" | "h" | "kepala" | "garuda" => Some(Self::Heads),
            "tails" | "tail" | "t" | "ekor" | "angka" => Some(Self::Tails),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Heads => "🦅 Garuda (Heads)",
            Self::Tails => "🔢 Angka (Tails)",
        }
    }
}

/// Fair 50:50 coin flip.
pub fn roll_coinflip() -> CoinSide {
    let mut rng = rand::thread_rng();
    if rng.gen_bool(0.5) {
        CoinSide::Heads
    } else {
        CoinSide::Tails
    }
}

#[derive(Debug, Clone)]
pub struct SlotResult {
    pub reels: [&'static str; 3],
    pub indices: [usize; 3],
    /// Payout multiplier in tenths (e.g. `0` = 0.0x, `15` = 1.5x, `50` = 5.0x)
    pub multiplier_tenths: i64,
    pub label: &'static str,
}

const SLOT_SYMBOLS: &[(&str, u32, i64, &str)] = &[
    ("🍒", 32, 20, "TRIPLE CHERRY!"),
    ("🍋", 26, 25, "TRIPLE LEMON!"),
    ("🍇", 20, 30, "TRIPLE GRAPE!"),
    ("🔔", 12, 35, "BIG WIN BELL!"),
    ("7️⃣", 7, 45, "MEGA WIN 777!"),
    ("💎", 3, 50, "JACKPOT DIAMOND!"),
];

fn pick_slot_symbol(rng: &mut impl Rng) -> usize {
    let roll = rng.gen_range(0..100_u32);
    let mut acc = 0_u32;
    for (idx, &(_, weight, _, _)) in SLOT_SYMBOLS.iter().enumerate() {
        acc += weight;
        if roll < acc {
            return idx;
        }
    }
    0
}

/// Spin a 3-reel weighted slot machine (~90.5% RTP, 2x–5x triple multipliers, 1.5x pair).
pub fn roll_slots() -> SlotResult {
    let mut rng = rand::thread_rng();
    let i0 = pick_slot_symbol(&mut rng);
    let i1 = pick_slot_symbol(&mut rng);
    let i2 = pick_slot_symbol(&mut rng);

    let indices = [i0, i1, i2];
    let reels = [SLOT_SYMBOLS[i0].0, SLOT_SYMBOLS[i1].0, SLOT_SYMBOLS[i2].0];

    if i0 == i1 && i1 == i2 {
        SlotResult {
            reels,
            indices,
            multiplier_tenths: SLOT_SYMBOLS[i0].2,
            label: SLOT_SYMBOLS[i0].3,
        }
    } else if i0 == i1 || i1 == i2 || i0 == i2 {
        SlotResult {
            reels,
            indices,
            multiplier_tenths: 15,
            label: "2 Simbol Cocok!",
        }
    } else {
        SlotResult {
            reels,
            indices,
            multiplier_tenths: 0,
            label: "Zonk! Belum Beruntung",
        }
    }
}

/// A playing card for Blackjack (`rank`: 1=Ace, 2..=10, 11=J, 12=Q, 13=K; `suit`: 0..=3).
#[derive(Debug, Clone, Copy)]
pub struct Card {
    pub rank: u8,
    pub suit: u8,
}

impl Card {
    pub fn display(self) -> String {
        let r = match self.rank {
            1 => "A",
            2 => "2",
            3 => "3",
            4 => "4",
            5 => "5",
            6 => "6",
            7 => "7",
            8 => "8",
            9 => "9",
            10 => "10",
            11 => "J",
            12 => "Q",
            _ => "K",
        };
        let s = match self.suit {
            0 => "♠",
            1 => "♥",
            2 => "♦",
            _ => "♣",
        };
        format!("`{r}{s}`")
    }

    pub fn base_value(self) -> u8 {
        match self.rank {
            1 => 11,
            2..=10 => self.rank,
            _ => 10,
        }
    }
}

/// Build and shuffle a standard 52-card Blackjack deck.
pub fn new_shuffled_deck() -> Vec<Card> {
    let mut deck = Vec::with_capacity(52);
    for suit in 0..4_u8 {
        for rank in 1..=13_u8 {
            deck.push(Card { rank, suit });
        }
    }
    let mut rng = rand::thread_rng();
    deck.shuffle(&mut rng);
    deck
}

/// Evaluate optimal Blackjack hand value (counting Aces as 11 or 1 as needed).
pub fn hand_value(hand: &[Card]) -> u8 {
    let mut total = 0_u8;
    let mut aces = 0_u8;
    for &c in hand {
        total = total.saturating_add(c.base_value());
        if c.rank == 1 {
            aces += 1;
        }
    }
    while total > 21 && aces > 0 {
        total -= 10;
        aces -= 1;
    }
    total
}

/// Format a hand of cards as space-separated inline code badges (e.g. `` `A♠` `K♥` ``).
pub fn format_hand(hand: &[Card]) -> String {
    hand.iter()
        .map(|c| c.display())
        .collect::<Vec<_>>()
        .join(" ")
}
