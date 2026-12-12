use std::collections::HashMap;
use std::env;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use serenity::all::{ChannelId, GatewayIntents, UserId};
use serenity::Client;
use tokio::sync::{Mutex, RwLock};

use mia_is_bot::db::Database;
use mia_is_bot::events::Handler;
use mia_is_bot::state::{BotState, BotStateKey};
use mia_is_bot::utils::welcome_image::{ensure_bg_dirs, WelcomeFonts};

#[tokio::main]
async fn main() {
    let _ = dotenvy::dotenv();

    if let Err(err) = run().await {
        eprintln!("❌ Startup failed: {err:?}");
        std::process::exit(1);
    }
}

async fn run() -> anyhow::Result<()> {
    let token = env::var("TOKEN").map_err(|_| anyhow::anyhow!("TOKEN is not set in .env"))?;

    // Ensure welcome/goodbye background directories exist
    ensure_bg_dirs()?;

    // Load bundled fonts once
    let fonts = Arc::new(WelcomeFonts::load()?);

    // Shared HTTP client for external requests (AniList, Supabase, Discord CDN)
    let http_client = reqwest::Client::builder()
        .user_agent("mia-is-bot/1.0 (Rust)")
        .build()?;

    // 1. Connect to database (Supabase if SUPABASE_URL & SUPABASE_KEY are set, else JSON file)
    let db = Arc::new(Database::connect(http_client.clone()).await?);

    // 2. Restore temp voice channels from DB into memory map (survive bot restarts)
    let existing = db.get_all_temp_voices().await?;
    let mut temp_voice_map: HashMap<ChannelId, UserId> = HashMap::new();
    for record in &existing {
        if let (Ok(ch_u64), Ok(owner_u64)) = (
            record.channel_id.parse::<u64>(),
            record.owner_id.parse::<u64>(),
        ) {
            if ch_u64 > 0 && owner_u64 > 0 {
                temp_voice_map.insert(ChannelId::new(ch_u64), UserId::new(owner_u64));
            }
        }
    }
    if !existing.is_empty() {
        println!(
            "🔄 Restored {} temp voice channel(s) from database",
            existing.len()
        );
    }

    let state = Arc::new(BotState {
        db,
        http_client,
        temp_voice_channels: Arc::new(RwLock::new(temp_voice_map)),
        giveaway_timers: Arc::new(Mutex::new(HashMap::new())),
        giveaway_lock: Arc::new(Mutex::new(())),
        fonts,
        status_rotator_started: AtomicBool::new(false),
        chat_income_cooldowns: Arc::new(Mutex::new(HashMap::new())),
        minigame_cooldowns: Arc::new(Mutex::new(HashMap::new())),
        blackjack_games: Arc::new(Mutex::new(HashMap::new())),
    });

    // 3. Configure gateway intents and build Serenity client
    let intents = GatewayIntents::GUILDS
        | GatewayIntents::GUILD_MEMBERS
        | GatewayIntents::GUILD_MESSAGES
        | GatewayIntents::GUILD_VOICE_STATES
        | GatewayIntents::MESSAGE_CONTENT;

    let mut client = Client::builder(&token, intents)
        .event_handler(Handler)
        .await?;

    {
        let mut data = client.data.write().await;
        data.insert::<BotStateKey>(state);
    }

    // 4. Start gateway connection
    client.start().await?;
    Ok(())
}
