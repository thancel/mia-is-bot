use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Instant;

use serenity::all::{ChannelId, Context, GuildId, UserId};
use serenity::prelude::TypeMapKey;
use tokio::sync::{Mutex, RwLock};
use tokio::task::JoinHandle;

use crate::db::Database;
use crate::utils::economy::Card;
use crate::utils::welcome_image::WelcomeFonts;

/// Active interactive Blackjack table state stored in memory.
#[derive(Debug, Clone)]
pub struct BlackjackGame {
    pub guild_id: GuildId,
    pub user_id: UserId,
    pub user_name: String,
    pub bet: i64,
    pub deck: Vec<Card>,
    pub player_hand: Vec<Card>,
    pub dealer_hand: Vec<Card>,
    pub created_at: Instant,
}

/// Shared application state stored in Serenity's `Context::data` TypeMap.
pub struct BotState {
    pub db: Arc<Database>,
    pub http_client: reqwest::Client,
    /// In-memory mirror: channel_id -> owner_id
    pub temp_voice_channels: Arc<RwLock<HashMap<ChannelId, UserId>>>,
    /// Active giveaway timer tasks: giveaway_id -> JoinHandle
    pub giveaway_timers: Arc<Mutex<HashMap<String, JoinHandle<()>>>>,
    /// Serializes giveaway entry/state mutations to prevent race conditions
    pub giveaway_lock: Arc<Mutex<()>>,
    /// Preloaded fonts for welcome & goodbye image rendering
    pub fonts: Arc<WelcomeFonts>,
    /// Guards against spawning duplicate status rotation loops on gateway reconnect
    pub status_rotator_started: AtomicBool,
    /// Cooldown tracker for passive chat Rupiah income: (guild_id, user_id) -> last reward instant
    pub chat_income_cooldowns: Arc<Mutex<HashMap<(GuildId, UserId), Instant>>>,
    /// Anti-spam cooldown for economy minigames: (guild_id, user_id) -> last game start instant
    pub minigame_cooldowns: Arc<Mutex<HashMap<(GuildId, UserId), Instant>>>,
    /// Active interactive Blackjack tables: game_id -> BlackjackGame
    pub blackjack_games: Arc<Mutex<HashMap<String, BlackjackGame>>>,
}

pub struct BotStateKey;

impl TypeMapKey for BotStateKey {
    type Value = Arc<BotState>;
}

/// Convenience helper to retrieve `Arc<BotState>` from a Serenity `Context`.
pub async fn get_state(ctx: &Context) -> Arc<BotState> {
    let data = ctx.data.read().await;
    Arc::clone(
        data.get::<BotStateKey>()
            .expect("BotState must be inserted into client.data before starting"),
    )
}
