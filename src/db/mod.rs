pub mod json;
pub mod supabase;

use std::collections::HashMap;
use std::env;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use self::json::JsonAdapter;
use self::supabase::SupabaseAdapter;

pub const DEFAULT_PREFIX: &str = "!";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GuildConfig {
    pub prefix: Option<String>,
    pub welcome_channel_id: Option<String>,
    pub goodbye_channel_id: Option<String>,
    pub welcome_text: Option<String>,
    pub goodbye_text: Option<String>,
    pub welcome_embed_text: Option<String>,
    pub welcome_img_text: Option<String>,
    pub goodbye_embed_text: Option<String>,
    pub goodbye_img_text: Option<String>,
    pub welcome_text_color: Option<String>,
    pub goodbye_text_color: Option<String>,
    pub welcome_embed_color: Option<String>,
    pub goodbye_embed_color: Option<String>,
    pub voice_panel_channel_id: Option<String>,
    pub log_channel_id: Option<String>,
    pub auto_role_id: Option<String>,
    pub ticket_panel_channel_id: Option<String>,
    pub ticket_category_id: Option<String>,
    pub ticket_log_channel_id: Option<String>,
    pub ticket_admin_role_id: Option<String>,
    pub ticket_count: u64,
    pub reaction_role_panels: HashMap<String, ReactionRolePanel>,
    pub giveaways: HashMap<String, Giveaway>,
    /// Per-user saved temp voice preferences: user_id -> VoicePreset
    pub voice_presets: HashMap<String, VoicePreset>,
    /// Per-user Rupiah economy accounts: user_id -> EconomyAccount
    pub economy_accounts: HashMap<String, EconomyAccount>,
    /// Kas Bank Negara (accumulated deposit/transfer taxes & rob fines)
    pub state_bank: i64,
    pub state_bank_total_collected: i64,
    pub state_bank_tx_count: u64,
    /// Preserves any unknown extra properties from existing JSON/Supabase records.
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct EconomyAccount {
    pub cash: i64,
    pub bank: i64,
    pub daily_streak: u32,
    pub last_daily: i64,
    pub last_weekly: i64,
    pub last_work: i64,
    pub last_beg: i64,
    pub last_rob: i64,
    /// Timestamp (ms) until which the user is jailed after a failed `/rob`
    pub jail_until: i64,
    /// Timestamp (ms) when the current unbroken bank deposit streak began
    pub bank_streak_since: Option<i64>,
    /// Timestamp (ms) of the last hourly bank interest accrual
    pub last_interest_at: Option<i64>,
    /// Lifetime Rupiah earned from bank interest
    pub total_interest_earned: i64,
    /// Lifetime minigame win/loss counters
    pub minigame_wins: u64,
    pub minigame_losses: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VoicePreset {
    pub name: Option<String>,
    pub user_limit: Option<u32>,
    /// Bitrate in bits per second (e.g. 64000, 96000, 128000, 256000, 384000)
    pub bitrate: Option<u32>,
}

impl GuildConfig {
    /// Returns the guild's configured prefix, or `"!"` if not customized.
    pub fn effective_prefix(&self) -> &str {
        self.prefix
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(DEFAULT_PREFIX)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReactionRolePanel {
    pub panel_id: String,
    pub channel_id: String,
    pub message_id: Option<String>,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "default_blurple")]
    pub color: u32,
    #[serde(default)]
    pub roles: Vec<ReactionRoleItem>,
}

fn default_blurple() -> u32 {
    0x5865F2
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReactionRoleItem {
    pub role_id: String,
    pub label: String,
    pub emoji: Option<String>,
    #[serde(default = "default_button_style")]
    pub style: u8,
}

fn default_button_style() -> u8 {
    2 // ButtonStyle::Secondary
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Giveaway {
    pub giveaway_id: String,
    pub channel_id: String,
    pub message_id: Option<String>,
    pub prize: String,
    /// Unix timestamp in milliseconds
    pub end_time: i64,
    pub winner_count: usize,
    #[serde(default)]
    pub entries: Vec<String>,
    #[serde(default)]
    pub ended: bool,
    pub host_id: String,
    #[serde(default)]
    pub host_tag: String,
    pub message: Option<String>,
    #[serde(default)]
    pub winners: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Warning {
    pub id: i64,
    pub reason: String,
    pub mod_id: String,
    #[serde(rename = "mod")]
    pub mod_tag: String,
    pub timestamp: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TempVoiceRecord {
    pub channel_id: String,
    pub owner_id: String,
    #[serde(default)]
    pub join_order: Vec<String>,
}

/// Database abstraction layer:
/// - `SUPABASE_URL` & `SUPABASE_KEY` set in `.env` -> Supabase (PostgREST / PostgreSQL)
/// - Otherwise -> local JSON file (`data/db.json`)
pub enum Database {
    Json(JsonAdapter),
    Supabase(SupabaseAdapter),
}

impl Database {
    pub async fn connect(http_client: reqwest::Client) -> anyhow::Result<Self> {
        let supabase_url = env::var("SUPABASE_URL")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let supabase_key = env::var("SUPABASE_KEY")
            .ok()
            .filter(|s| !s.trim().is_empty());

        if let (Some(url), Some(key)) = (supabase_url, supabase_key) {
            println!("🗄️  Database: Supabase");
            let adapter = SupabaseAdapter::connect(http_client, url, key).await?;
            Ok(Self::Supabase(adapter))
        } else {
            println!("🗄️  Database: JSON file (data/db.json)");
            let adapter = JsonAdapter::connect().await?;
            Ok(Self::Json(adapter))
        }
    }

    // ── Guild Config ─────────────────────────────────────────────────────────

    pub async fn get_guild_config(&self, guild_id: &str) -> anyhow::Result<GuildConfig> {
        match self {
            Self::Json(a) => a.get_guild_config(guild_id).await,
            Self::Supabase(a) => a.get_guild_config(guild_id).await,
        }
    }

    pub async fn set_guild_config(
        &self,
        guild_id: &str,
        config: GuildConfig,
    ) -> anyhow::Result<GuildConfig> {
        match self {
            Self::Json(a) => a.set_guild_config(guild_id, config).await,
            Self::Supabase(a) => a.set_guild_config(guild_id, config).await,
        }
    }

    pub async fn update_guild_config<F>(
        &self,
        guild_id: &str,
        updater: F,
    ) -> anyhow::Result<GuildConfig>
    where
        F: FnOnce(&mut GuildConfig),
    {
        match self {
            Self::Json(a) => a.update_guild_config(guild_id, updater).await,
            Self::Supabase(a) => {
                let mut cfg = a.get_guild_config(guild_id).await?;
                updater(&mut cfg);
                a.set_guild_config(guild_id, cfg).await
            }
        }
    }

    pub async fn reset_guild_config(&self, guild_id: &str) -> anyhow::Result<()> {
        match self {
            Self::Json(a) => a.reset_guild_config(guild_id).await,
            Self::Supabase(a) => a.reset_guild_config(guild_id).await,
        }
    }

    pub async fn get_all_guild_configs(&self) -> anyhow::Result<HashMap<String, GuildConfig>> {
        match self {
            Self::Json(a) => a.get_all_guild_configs().await,
            Self::Supabase(a) => a.get_all_guild_configs().await,
        }
    }

    // ── Warnings ─────────────────────────────────────────────────────────────

    pub async fn add_warning(
        &self,
        guild_id: &str,
        user_id: &str,
        reason: &str,
        mod_id: &str,
        mod_tag: &str,
    ) -> anyhow::Result<()> {
        match self {
            Self::Json(a) => {
                a.add_warning(guild_id, user_id, reason, mod_id, mod_tag)
                    .await
            }
            Self::Supabase(a) => {
                a.add_warning(guild_id, user_id, reason, mod_id, mod_tag)
                    .await
            }
        }
    }

    pub async fn get_warnings(&self, guild_id: &str, user_id: &str) -> anyhow::Result<Vec<Warning>> {
        match self {
            Self::Json(a) => a.get_warnings(guild_id, user_id).await,
            Self::Supabase(a) => a.get_warnings(guild_id, user_id).await,
        }
    }

    pub async fn remove_warning(
        &self,
        guild_id: &str,
        user_id: &str,
        index: usize,
    ) -> anyhow::Result<bool> {
        match self {
            Self::Json(a) => a.remove_warning(guild_id, user_id, index).await,
            Self::Supabase(a) => a.remove_warning(guild_id, user_id, index).await,
        }
    }

    pub async fn clear_warnings(&self, guild_id: &str, user_id: &str) -> anyhow::Result<usize> {
        match self {
            Self::Json(a) => a.clear_warnings(guild_id, user_id).await,
            Self::Supabase(a) => a.clear_warnings(guild_id, user_id).await,
        }
    }

    // ── Temp Voice ───────────────────────────────────────────────────────────

    pub async fn set_temp_voice(
        &self,
        channel_id: &str,
        owner_id: &str,
        join_order: Vec<String>,
    ) -> anyhow::Result<()> {
        match self {
            Self::Json(a) => a.set_temp_voice(channel_id, owner_id, join_order).await,
            Self::Supabase(a) => a.set_temp_voice(channel_id, owner_id, join_order).await,
        }
    }

    pub async fn get_temp_voice(&self, channel_id: &str) -> anyhow::Result<Option<TempVoiceRecord>> {
        match self {
            Self::Json(a) => a.get_temp_voice(channel_id).await,
            Self::Supabase(a) => a.get_temp_voice(channel_id).await,
        }
    }

    pub async fn delete_temp_voice(&self, channel_id: &str) -> anyhow::Result<()> {
        match self {
            Self::Json(a) => a.delete_temp_voice(channel_id).await,
            Self::Supabase(a) => a.delete_temp_voice(channel_id).await,
        }
    }

    pub async fn get_all_temp_voices(&self) -> anyhow::Result<Vec<TempVoiceRecord>> {
        match self {
            Self::Json(a) => a.get_all_temp_voices().await,
            Self::Supabase(a) => a.get_all_temp_voices().await,
        }
    }

    pub async fn update_temp_voice_owner(
        &self,
        channel_id: &str,
        new_owner_id: &str,
    ) -> anyhow::Result<()> {
        match self {
            Self::Json(a) => a.update_temp_voice_owner(channel_id, new_owner_id).await,
            Self::Supabase(a) => a.update_temp_voice_owner(channel_id, new_owner_id).await,
        }
    }

    pub async fn update_temp_voice_join_order(
        &self,
        channel_id: &str,
        join_order: Vec<String>,
    ) -> anyhow::Result<()> {
        match self {
            Self::Json(a) => a.update_temp_voice_join_order(channel_id, join_order).await,
            Self::Supabase(a) => a.update_temp_voice_join_order(channel_id, join_order).await,
        }
    }
}
