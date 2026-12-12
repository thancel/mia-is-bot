use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use rand::Rng;
use serenity::all::{ActivityData, ChannelId, Context, Ready};
use sysinfo::{get_current_pid, System};

use crate::commands::moderation::giveaway::schedule_giveaway;
use crate::commands::voice::tempvoice::refresh_panel;
use crate::state::get_state;

const ASCII_ART: &str = r#"
 ███╗   ███╗██╗ █████╗ 
 ████╗ ████║██║██╔══██╗
 ██╔████╔██║██║███████║
 ██║╚██╔╝██║██║██╔══██║
 ██║ ╚═╝ ██║██║██║  ██║
 ╚═╝     ╚═╝╚═╝╚═╝  ╚═╝
"#;

const STREAM_URL: &str = "https://www.twitch.tv/discord";
const STATUS_INTERVAL_SECS: u64 = 20;

#[derive(Clone, Copy)]
enum StatusKind {
    Streaming,
    Watching,
    Playing,
    Listening,
    Competing,
}

const STATUS_POOL: &[(StatusKind, &str)] = &[
    (StatusKind::Streaming, "/help • !help • Mia Bot"),
    (StatusKind::Streaming, "Live in {servers} servers ✨"),
    (StatusKind::Streaming, "Temp Voice & Giveaways 🎉"),
    (StatusKind::Streaming, "Mia Bot • Powered by Rust 🦀"),
    (StatusKind::Watching, "{servers} servers • {members} members"),
    (StatusKind::Watching, "anime & manga on AniList 🎌"),
    (StatusKind::Watching, "tickets & moderation logs 🛡️"),
    (StatusKind::Watching, "new members join 👋"),
    (StatusKind::Watching, "@Mia prefix to change prefix"),
    (StatusKind::Playing, "/help | !help"),
    (StatusKind::Playing, "with {servers} communities 🤖"),
    (StatusKind::Playing, "with Reaction Roles 🎭"),
    (StatusKind::Listening, "your commands | !help"),
    (StatusKind::Listening, "private voice rooms 🎙️"),
    (StatusKind::Listening, "@Mia prefix ⚙️"),
    (StatusKind::Competing, "Server Moderation 🛡️"),
    (StatusKind::Competing, "Giveaways & Events 🎉"),
];

fn pick_random_activity(
    ctx: &Context,
    fallback_servers: usize,
    last_idx: &mut Option<usize>,
) -> ActivityData {
    let cached_guilds = ctx.cache.guilds();
    let server_count = if cached_guilds.is_empty() {
        fallback_servers
    } else {
        cached_guilds.len()
    };

    let mut total_members = 0_u64;
    for gid in &cached_guilds {
        if let Some(g) = ctx.cache.guild(*gid) {
            total_members = total_members.saturating_add(g.member_count);
        }
    }

    let idx = {
        let mut rng = rand::thread_rng();
        let len = STATUS_POOL.len();
        let mut candidate = rng.gen_range(0..len);
        if len > 1 {
            if let Some(prev) = *last_idx {
                while candidate == prev {
                    candidate = rng.gen_range(0..len);
                }
            }
        }
        candidate
    };
    *last_idx = Some(idx);

    let (kind, template) = STATUS_POOL[idx];
    let text = template
        .replace("{servers}", &server_count.to_string())
        .replace("{members}", &total_members.to_string());

    match kind {
        StatusKind::Streaming => {
            ActivityData::streaming(text.clone(), STREAM_URL).unwrap_or_else(|_| ActivityData::playing(text))
        }
        StatusKind::Watching => ActivityData::watching(text),
        StatusKind::Playing => ActivityData::playing(text),
        StatusKind::Listening => ActivityData::listening(text),
        StatusKind::Competing => ActivityData::competing(text),
    }
}

pub async fn handle(ctx: &Context, ready_data: Ready) {
    // Measure CPU usage across MINIMUM_CPU_UPDATE_INTERVAL
    let mut sys = System::new_all();
    tokio::time::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL).await;
    sys.refresh_cpu_usage();
    sys.refresh_memory();

    let cpu_percent = sys.global_cpu_usage();
    let cpu_model = sys
        .cpus()
        .first()
        .map(|c| c.brand().trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown CPU".to_string());
    let cpu_cores = sys.cpus().len();

    let total_ram_gb = sys.total_memory() as f64 / 1024.0 / 1024.0 / 1024.0;
    let used_ram_gb = sys.used_memory() as f64 / 1024.0 / 1024.0 / 1024.0;
    let bot_ram_mb = get_current_pid()
        .ok()
        .and_then(|pid| sys.process(pid))
        .map(|p| p.memory() as f64 / 1024.0 / 1024.0)
        .unwrap_or(0.0);

    println!("{ASCII_ART}");
    println!("🤖 Bot Online:     {}", ready_data.user.tag());
    println!("📡 Servers:        {}", ready_data.guilds.len());
    println!(
        "💻 CPU:            {} ({} Cores) | {:.2}% Load",
        cpu_model, cpu_cores, cpu_percent
    );
    println!(
        "🖥️  System RAM:     {:.2} GB / {:.2} GB",
        used_ram_gb, total_ram_gb
    );
    println!("🧠 Bot RAM:        {:.2} MB", bot_ram_mb);
    println!();

    let state = get_state(ctx).await;

    // Start auto-rotating random activity status (Streaming / Watching / Playing / Listening / Competing)
    if !state.status_rotator_started.swap(true, Ordering::SeqCst) {
        let rotator_ctx = ctx.clone();
        let initial_servers = ready_data.guilds.len();
        tokio::spawn(async move {
            let mut last_idx: Option<usize> = None;
            loop {
                let activity = pick_random_activity(&rotator_ctx, initial_servers, &mut last_idx);
                rotator_ctx.set_activity(Some(activity));
                tokio::time::sleep(Duration::from_secs(STATUS_INTERVAL_SECS)).await;
            }
        });
    }

    // Refresh voice panels across all guilds after restart
    let mut refreshed = 0usize;
    for unavailable in &ready_data.guilds {
        let guild_id = unavailable.id;
        match state.db.get_guild_config(&guild_id.to_string()).await {
            Ok(cfg) => {
                if let Some(ref panel_id_str) = cfg.voice_panel_channel_id {
                    if let Ok(ch_u64) = panel_id_str.parse::<u64>() {
                        if ch_u64 > 0 {
                            match refresh_panel(ctx, guild_id, ChannelId::new(ch_u64)).await {
                                Ok(_) => refreshed += 1,
                                Err(err) => eprintln!(
                                    "[ready] Failed to refresh panel for guild {guild_id}: {err}"
                                ),
                            }
                        }
                    }
                }
            }
            Err(err) => {
                eprintln!("[ready] Failed to load config for guild {guild_id}: {err}");
            }
        }
    }
    if refreshed > 0 {
        println!("🔄 Refreshed {refreshed} voice panel(s)");
    }

    // Restore giveaway timers across all guilds after restart
    let mut gw_restored = 0usize;
    for unavailable in &ready_data.guilds {
        let guild_id = unavailable.id;
        match state.db.get_guild_config(&guild_id.to_string()).await {
            Ok(cfg) => {
                for gw in cfg.giveaways.values() {
                    if !gw.ended {
                        schedule_giveaway(
                            Arc::clone(&ctx.http),
                            Arc::clone(&state),
                            guild_id,
                            gw,
                        )
                        .await;
                        gw_restored += 1;
                    }
                }
            }
            Err(err) => {
                eprintln!("[ready] Failed to restore giveaways for guild {guild_id}: {err}");
            }
        }
    }
    if gw_restored > 0 {
        println!("🎉 Restored {gw_restored} active giveaway timer(s)");
    }
}
