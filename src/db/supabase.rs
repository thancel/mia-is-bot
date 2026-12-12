//! Supabase PostgREST adapter.
//! Requires `SUPABASE_URL` and `SUPABASE_KEY` in `.env`.
//!
//! Uses the exact same PostgreSQL schema as the original bot:
//! - `guild_configs (guild_id TEXT PRIMARY KEY, data JSONB NOT NULL DEFAULT '{}')`
//! - `warnings (id BIGSERIAL PRIMARY KEY, guild_id TEXT, user_id TEXT, reason TEXT, mod_id TEXT, mod_tag TEXT, timestamp BIGINT)`
//! - `temp_voices (channel_id TEXT PRIMARY KEY, owner_id TEXT, join_order JSONB NOT NULL DEFAULT '[]')`

use std::collections::HashMap;

use chrono::Utc;
use reqwest::{Client, Method, RequestBuilder, Response};
use serde::{Deserialize, Serialize};
use urlencoding::encode;

use super::{GuildConfig, TempVoiceRecord, Warning};

pub struct SupabaseAdapter {
    client: Client,
    rest_base: String,
    api_key: String,
}

#[derive(Deserialize)]
struct GuildConfigDataRow {
    data: GuildConfig,
}

#[derive(Deserialize)]
struct GuildConfigFullRow {
    guild_id: String,
    data: GuildConfig,
}

#[derive(Serialize)]
struct GuildConfigUpsert<'a> {
    guild_id: &'a str,
    data: &'a GuildConfig,
}

#[derive(Deserialize)]
struct WarningRow {
    id: i64,
    reason: String,
    mod_id: String,
    mod_tag: String,
    timestamp: i64,
}

#[derive(Deserialize)]
struct IdRow {
    id: i64,
}

#[derive(Serialize)]
struct WarningInsert<'a> {
    guild_id: &'a str,
    user_id: &'a str,
    reason: &'a str,
    mod_id: &'a str,
    mod_tag: &'a str,
    timestamp: i64,
}

#[derive(Deserialize)]
struct TempVoiceRow {
    channel_id: String,
    owner_id: String,
    #[serde(default)]
    join_order: Vec<String>,
}

#[derive(Serialize)]
struct TempVoiceUpsert<'a> {
    channel_id: &'a str,
    owner_id: &'a str,
    join_order: &'a [String],
}

impl SupabaseAdapter {
    pub async fn connect(
        client: Client,
        supabase_url: String,
        api_key: String,
    ) -> anyhow::Result<Self> {
        let trimmed = supabase_url.trim().trim_end_matches('/').to_string();
        let rest_base = format!("{trimmed}/rest/v1");
        let adapter = Self {
            client,
            rest_base,
            api_key: api_key.trim().to_string(),
        };

        // Simple ping to verify connection
        let resp = adapter
            .request(Method::GET, "/guild_configs?select=guild_id&limit=1")
            .send()
            .await?;
        Self::ensure_ok(resp, "Supabase connection error").await?;

        println!("✅ Supabase connected — {trimmed}");
        Ok(adapter)
    }

    fn request(&self, method: Method, path_and_query: &str) -> RequestBuilder {
        let url = format!("{}{}", self.rest_base, path_and_query);
        self.client
            .request(method, url)
            .header("apikey", &self.api_key)
            .header("Authorization", format!("Bearer {}", self.api_key))
    }

    async fn ensure_ok(resp: Response, context: &str) -> anyhow::Result<Response> {
        if resp.status().is_success() {
            Ok(resp)
        } else {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            Err(anyhow::anyhow!("{context}: HTTP {status} — {body}"))
        }
    }

    // ── Guild Config ─────────────────────────────────────────────────────────

    pub async fn get_guild_config(&self, guild_id: &str) -> anyhow::Result<GuildConfig> {
        let path = format!(
            "/guild_configs?select=data&guild_id=eq.{}&limit=1",
            encode(guild_id)
        );
        let resp = self.request(Method::GET, &path).send().await?;
        if !resp.status().is_success() {
            return Ok(GuildConfig::default());
        }
        let rows: Vec<GuildConfigDataRow> = resp.json().await.unwrap_or_default();
        Ok(rows.into_iter().next().map(|r| r.data).unwrap_or_default())
    }

    pub async fn set_guild_config(
        &self,
        guild_id: &str,
        config: GuildConfig,
    ) -> anyhow::Result<GuildConfig> {
        let resp = self
            .request(Method::POST, "/guild_configs?on_conflict=guild_id")
            .header("Prefer", "resolution=merge-duplicates,return=minimal")
            .json(&GuildConfigUpsert {
                guild_id,
                data: &config,
            })
            .send()
            .await?;
        Self::ensure_ok(resp, "setGuildConfig error").await?;
        Ok(config)
    }

    pub async fn reset_guild_config(&self, guild_id: &str) -> anyhow::Result<()> {
        let path = format!("/guild_configs?guild_id=eq.{}", encode(guild_id));
        let resp = self.request(Method::DELETE, &path).send().await?;
        Self::ensure_ok(resp, "resetGuildConfig error").await?;
        Ok(())
    }

    pub async fn get_all_guild_configs(&self) -> anyhow::Result<HashMap<String, GuildConfig>> {
        let resp = self
            .request(Method::GET, "/guild_configs?select=guild_id,data")
            .send()
            .await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            eprintln!("Supabase fetch error (getAllConfigs): HTTP {status} — {body}");
            return Ok(HashMap::new());
        }
        let rows: Vec<GuildConfigFullRow> = resp.json().await.unwrap_or_default();
        let mut map = HashMap::with_capacity(rows.len());
        for row in rows {
            map.insert(row.guild_id, row.data);
        }
        Ok(map)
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
        let resp = self
            .request(Method::POST, "/warnings")
            .header("Prefer", "return=minimal")
            .json(&WarningInsert {
                guild_id,
                user_id,
                reason,
                mod_id,
                mod_tag,
                timestamp: Utc::now().timestamp_millis(),
            })
            .send()
            .await?;
        Self::ensure_ok(resp, "addWarning error").await?;
        Ok(())
    }

    pub async fn get_warnings(&self, guild_id: &str, user_id: &str) -> anyhow::Result<Vec<Warning>> {
        let path = format!(
            "/warnings?select=*&guild_id=eq.{}&user_id=eq.{}&order=id.asc",
            encode(guild_id),
            encode(user_id)
        );
        let resp = self.request(Method::GET, &path).send().await?;
        let resp = Self::ensure_ok(resp, "getWarnings error").await?;
        let rows: Vec<WarningRow> = resp.json().await?;
        Ok(rows
            .into_iter()
            .map(|r| Warning {
                id: r.id,
                reason: r.reason,
                mod_id: r.mod_id,
                mod_tag: r.mod_tag,
                timestamp: r.timestamp,
            })
            .collect())
    }

    pub async fn remove_warning(
        &self,
        guild_id: &str,
        user_id: &str,
        index: usize,
    ) -> anyhow::Result<bool> {
        let path = format!(
            "/warnings?select=id&guild_id=eq.{}&user_id=eq.{}&order=id.asc",
            encode(guild_id),
            encode(user_id)
        );
        let resp = self.request(Method::GET, &path).send().await?;
        let resp = Self::ensure_ok(resp, "removeWarning error").await?;
        let rows: Vec<IdRow> = resp.json().await?;
        let Some(target) = rows.get(index) else {
            return Ok(false);
        };
        let del_path = format!("/warnings?id=eq.{}", target.id);
        let del_resp = self.request(Method::DELETE, &del_path).send().await?;
        Self::ensure_ok(del_resp, "removeWarning delete error").await?;
        Ok(true)
    }

    pub async fn clear_warnings(&self, guild_id: &str, user_id: &str) -> anyhow::Result<usize> {
        let path = format!(
            "/warnings?guild_id=eq.{}&user_id=eq.{}&select=id",
            encode(guild_id),
            encode(user_id)
        );
        let resp = self
            .request(Method::DELETE, &path)
            .header("Prefer", "return=representation")
            .send()
            .await?;
        let resp = Self::ensure_ok(resp, "clearWarnings error").await?;
        let rows: Vec<IdRow> = resp.json().await.unwrap_or_default();
        Ok(rows.len())
    }

    // ── Temp Voice ───────────────────────────────────────────────────────────

    pub async fn set_temp_voice(
        &self,
        channel_id: &str,
        owner_id: &str,
        join_order: Vec<String>,
    ) -> anyhow::Result<()> {
        let resp = self
            .request(Method::POST, "/temp_voices?on_conflict=channel_id")
            .header("Prefer", "resolution=merge-duplicates,return=minimal")
            .json(&TempVoiceUpsert {
                channel_id,
                owner_id,
                join_order: &join_order,
            })
            .send()
            .await?;
        Self::ensure_ok(resp, "setTempVoice error").await?;
        Ok(())
    }

    pub async fn get_temp_voice(&self, channel_id: &str) -> anyhow::Result<Option<TempVoiceRecord>> {
        let path = format!(
            "/temp_voices?select=*&channel_id=eq.{}&limit=1",
            encode(channel_id)
        );
        let resp = self.request(Method::GET, &path).send().await?;
        if !resp.status().is_success() {
            return Ok(None);
        }
        let rows: Vec<TempVoiceRow> = resp.json().await.unwrap_or_default();
        Ok(rows.into_iter().next().map(|r| TempVoiceRecord {
            channel_id: r.channel_id,
            owner_id: r.owner_id,
            join_order: r.join_order,
        }))
    }

    pub async fn delete_temp_voice(&self, channel_id: &str) -> anyhow::Result<()> {
        let path = format!("/temp_voices?channel_id=eq.{}", encode(channel_id));
        let resp = self.request(Method::DELETE, &path).send().await?;
        Self::ensure_ok(resp, "deleteTempVoice error").await?;
        Ok(())
    }

    pub async fn get_all_temp_voices(&self) -> anyhow::Result<Vec<TempVoiceRecord>> {
        let resp = self
            .request(Method::GET, "/temp_voices?select=*")
            .send()
            .await?;
        let resp = Self::ensure_ok(resp, "getAllTempVoices error").await?;
        let rows: Vec<TempVoiceRow> = resp.json().await?;
        Ok(rows
            .into_iter()
            .map(|r| TempVoiceRecord {
                channel_id: r.channel_id,
                owner_id: r.owner_id,
                join_order: r.join_order,
            })
            .collect())
    }

    pub async fn update_temp_voice_owner(
        &self,
        channel_id: &str,
        new_owner_id: &str,
    ) -> anyhow::Result<()> {
        let path = format!("/temp_voices?channel_id=eq.{}", encode(channel_id));
        let resp = self
            .request(Method::PATCH, &path)
            .header("Prefer", "return=minimal")
            .json(&serde_json::json!({ "owner_id": new_owner_id }))
            .send()
            .await?;
        Self::ensure_ok(resp, "updateTempVoiceOwner error").await?;
        Ok(())
    }

    pub async fn update_temp_voice_join_order(
        &self,
        channel_id: &str,
        join_order: Vec<String>,
    ) -> anyhow::Result<()> {
        let path = format!("/temp_voices?channel_id=eq.{}", encode(channel_id));
        let resp = self
            .request(Method::PATCH, &path)
            .header("Prefer", "return=minimal")
            .json(&serde_json::json!({ "join_order": join_order }))
            .send()
            .await?;
        Self::ensure_ok(resp, "updateTempVoiceJoinOrder error").await?;
        Ok(())
    }
}
