use std::sync::Arc;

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

    if let Ok(activity) =
        ActivityData::streaming("/help • Mia Bot • Online", "https://www.twitch.tv/discord")
    {
        ctx.set_activity(Some(activity));
    }

    let state = get_state(ctx).await;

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
