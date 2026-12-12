//! JSON adapter — persists data to `data/db.json`.
//! Zero external dependencies. Data survives bot restarts.
//! Used automatically when `SUPABASE_URL` & `SUPABASE_KEY` are not set in `.env`.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tokio::sync::RwLock;

use super::{GuildConfig, TempVoiceRecord, Warning};

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct JsonDbData {
    guild_configs: HashMap<String, GuildConfig>,
    warnings: HashMap<String, Vec<Warning>>,
    temp_voices: HashMap<String, TempVoiceRecord>,
}

pub struct JsonAdapter {
    data_dir: PathBuf,
    db_path: PathBuf,
    store: RwLock<JsonDbData>,
}

impl JsonAdapter {
    pub async fn connect() -> anyhow::Result<Self> {
        let data_dir = PathBuf::from("data");
        let db_path = data_dir.join("db.json");
        fs::create_dir_all(&data_dir)?;

        let data: JsonDbData = if db_path.exists() {
            match fs::read_to_string(&db_path) {
                Ok(raw) => serde_json::from_str(&raw).unwrap_or_default(),
                Err(_) => JsonDbData::default(),
            }
        } else {
            JsonDbData::default()
        };

        let adapter = Self {
            data_dir,
            db_path,
            store: RwLock::new(data),
        };

        {
            let guard = adapter.store.read().await;
            adapter.flush_locked(&guard)?;
        }

        let display_path = fs::canonicalize(&adapter.db_path).unwrap_or_else(|_| adapter.db_path.clone());
        println!("✅ JSON DB loaded — {}", display_path.display());
        Ok(adapter)
    }

    fn flush_locked(&self, data: &JsonDbData) -> anyhow::Result<()> {
        fs::create_dir_all(&self.data_dir)?;
        let serialized = serde_json::to_string_pretty(data)?;
        fs::write(&self.db_path, serialized)?;
        Ok(())
    }

    fn warn_key(guild_id: &str, user_id: &str) -> String {
        format!("{guild_id}:{user_id}")
    }

    fn next_warn_id(data: &JsonDbData) -> i64 {
        let mut max_id = 0_i64;
        for list in data.warnings.values() {
            for w in list {
                if w.id > max_id {
                    max_id = w.id;
                }
            }
        }
        max_id + 1
    }

    // ── Guild Config ─────────────────────────────────────────────────────────

    pub async fn get_guild_config(&self, guild_id: &str) -> anyhow::Result<GuildConfig> {
        let guard = self.store.read().await;
        Ok(guard
            .guild_configs
            .get(guild_id)
            .cloned()
            .unwrap_or_default())
    }

    pub async fn set_guild_config(
        &self,
        guild_id: &str,
        config: GuildConfig,
    ) -> anyhow::Result<GuildConfig> {
        let mut guard = self.store.write().await;
        guard
            .guild_configs
            .insert(guild_id.to_string(), config.clone());
        self.flush_locked(&guard)?;
        Ok(config)
    }

    pub async fn update_guild_config<F>(
        &self,
        guild_id: &str,
        updater: F,
    ) -> anyhow::Result<GuildConfig>
    where
        F: FnOnce(&mut GuildConfig),
    {
        let mut guard = self.store.write().await;
        let entry = guard
            .guild_configs
            .entry(guild_id.to_string())
            .or_default();
        updater(entry);
        let cloned = entry.clone();
        self.flush_locked(&guard)?;
        Ok(cloned)
    }

    pub async fn reset_guild_config(&self, guild_id: &str) -> anyhow::Result<()> {
        let mut guard = self.store.write().await;
        guard.guild_configs.remove(guild_id);
        self.flush_locked(&guard)?;
        Ok(())
    }

    pub async fn get_all_guild_configs(&self) -> anyhow::Result<HashMap<String, GuildConfig>> {
        let guard = self.store.read().await;
        Ok(guard.guild_configs.clone())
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
        let mut guard = self.store.write().await;
        let next_id = Self::next_warn_id(&guard);
        let key = Self::warn_key(guild_id, user_id);
        guard.warnings.entry(key).or_default().push(Warning {
            id: next_id,
            reason: reason.to_string(),
            mod_id: mod_id.to_string(),
            mod_tag: mod_tag.to_string(),
            timestamp: Utc::now().timestamp_millis(),
        });
        self.flush_locked(&guard)?;
        Ok(())
    }

    pub async fn get_warnings(&self, guild_id: &str, user_id: &str) -> anyhow::Result<Vec<Warning>> {
        let guard = self.store.read().await;
        let key = Self::warn_key(guild_id, user_id);
        Ok(guard.warnings.get(&key).cloned().unwrap_or_default())
    }

    pub async fn remove_warning(
        &self,
        guild_id: &str,
        user_id: &str,
        index: usize,
    ) -> anyhow::Result<bool> {
        let mut guard = self.store.write().await;
        let key = Self::warn_key(guild_id, user_id);
        let should_remove_key = {
            let Some(list) = guard.warnings.get_mut(&key) else {
                return Ok(false);
            };
            if index >= list.len() {
                return Ok(false);
            }
            list.remove(index);
            list.is_empty()
        };
        if should_remove_key {
            guard.warnings.remove(&key);
        }
        self.flush_locked(&guard)?;
        Ok(true)
    }

    pub async fn clear_warnings(&self, guild_id: &str, user_id: &str) -> anyhow::Result<usize> {
        let mut guard = self.store.write().await;
        let key = Self::warn_key(guild_id, user_id);
        let count = guard.warnings.remove(&key).map_or(0, |v| v.len());
        self.flush_locked(&guard)?;
        Ok(count)
    }

    // ── Temp Voice ───────────────────────────────────────────────────────────

    pub async fn set_temp_voice(
        &self,
        channel_id: &str,
        owner_id: &str,
        join_order: Vec<String>,
    ) -> anyhow::Result<()> {
        let mut guard = self.store.write().await;
        guard.temp_voices.insert(
            channel_id.to_string(),
            TempVoiceRecord {
                channel_id: channel_id.to_string(),
                owner_id: owner_id.to_string(),
                join_order,
            },
        );
        self.flush_locked(&guard)?;
        Ok(())
    }

    pub async fn get_temp_voice(&self, channel_id: &str) -> anyhow::Result<Option<TempVoiceRecord>> {
        let guard = self.store.read().await;
        Ok(guard.temp_voices.get(channel_id).cloned())
    }

    pub async fn delete_temp_voice(&self, channel_id: &str) -> anyhow::Result<()> {
        let mut guard = self.store.write().await;
        guard.temp_voices.remove(channel_id);
        self.flush_locked(&guard)?;
        Ok(())
    }

    pub async fn get_all_temp_voices(&self) -> anyhow::Result<Vec<TempVoiceRecord>> {
        let guard = self.store.read().await;
        Ok(guard.temp_voices.values().cloned().collect())
    }

    pub async fn update_temp_voice_owner(
        &self,
        channel_id: &str,
        new_owner_id: &str,
    ) -> anyhow::Result<()> {
        let mut guard = self.store.write().await;
        if let Some(rec) = guard.temp_voices.get_mut(channel_id) {
            rec.owner_id = new_owner_id.to_string();
            self.flush_locked(&guard)?;
        }
        Ok(())
    }

    pub async fn update_temp_voice_join_order(
        &self,
        channel_id: &str,
        join_order: Vec<String>,
    ) -> anyhow::Result<()> {
        let mut guard = self.store.write().await;
        if let Some(rec) = guard.temp_voices.get_mut(channel_id) {
            rec.join_order = join_order;
            self.flush_locked(&guard)?;
        }
        Ok(())
    }
}
