//! Auto-cleanup reaction-role panels and giveaways when their message is deleted
//! (manually, via `/purge`, or any other means).

use std::collections::HashSet;

use serenity::all::{Context, GuildId, MessageId};

use crate::commands::moderation::giveaway::cancel_giveaway_timer;
use crate::state::get_state;

pub async fn handle_deleted_messages(
    ctx: &Context,
    guild_id: GuildId,
    deleted_ids: &[MessageId],
) {
    if deleted_ids.is_empty() {
        return;
    }

    let id_set: HashSet<String> = deleted_ids.iter().map(|id| id.to_string()).collect();
    let guild_id_str = guild_id.to_string();
    let state = get_state(ctx).await;

    let _guard = state.giveaway_lock.lock().await;
    let Ok(mut cfg) = state.db.get_guild_config(&guild_id_str).await else {
        return;
    };

    let mut changed = false;

    // ── Reaction Role Panels ─────────────────────────────────────────────────
    let matched_panels: Vec<String> = cfg
        .reaction_role_panels
        .iter()
        .filter(|(_, p)| {
            p.message_id
                .as_ref()
                .map(|mid| id_set.contains(mid))
                .unwrap_or(false)
        })
        .map(|(k, _)| k.clone())
        .collect();

    for panel_id in matched_panels {
        cfg.reaction_role_panels.remove(&panel_id);
        changed = true;
        println!(
            "🗑️  Auto-cleanup: Reaction-role panel \"{panel_id}\" removed (message deleted)"
        );
    }

    // ── Giveaways ────────────────────────────────────────────────────────────
    let matched_giveaways: Vec<String> = cfg
        .giveaways
        .iter()
        .filter(|(_, g)| {
            g.message_id
                .as_ref()
                .map(|mid| id_set.contains(mid))
                .unwrap_or(false)
        })
        .map(|(k, _)| k.clone())
        .collect();

    for gw_id in matched_giveaways {
        cancel_giveaway_timer(&state, &gw_id).await;
        cfg.giveaways.remove(&gw_id);
        changed = true;
        println!("🗑️  Auto-cleanup: Giveaway \"{gw_id}\" removed (message deleted)");
    }

    if changed {
        let _ = state.db.set_guild_config(&guild_id_str, cfg).await;
    }
}
