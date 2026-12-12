use serenity::all::{
    ChannelId, ChannelType, Context, CreateChannel, CreateEmbed, GuildId, PermissionOverwrite,
    PermissionOverwriteType, Permissions, Timestamp, UserId, VoiceState,
};

use crate::commands::voice::tempvoice::{guild_max_bitrate, TEMP_VOICE_TRIGGER_NAME};
use crate::state::get_state;
use crate::utils::embed_utils::send_log;

/// Return all user IDs currently connected to a voice channel from Serenity's cache.
fn voice_channel_member_ids(ctx: &Context, guild_id: GuildId, channel_id: ChannelId) -> Vec<UserId> {
    ctx.cache
        .guild(guild_id)
        .map(|g| {
            g.voice_states
                .values()
                .filter(|vs| vs.channel_id == Some(channel_id))
                .map(|vs| vs.user_id)
                .collect()
        })
        .unwrap_or_default()
}

pub async fn handle(ctx: &Context, old: Option<VoiceState>, new: VoiceState) {
    let Some(guild_id) = new.guild_id.or_else(|| old.as_ref().and_then(|o| o.guild_id)) else {
        return;
    };

    let user_id = new.user_id;
    let old_channel_id = old.as_ref().and_then(|o| o.channel_id);
    let new_channel_id = new.channel_id;

    // Resolve member info for display name & tag
    let member_opt = match new.member.clone().or_else(|| old.and_then(|o| o.member)) {
        Some(m) => Some(m),
        None => guild_id.member(&ctx.http, user_id).await.ok(),
    };
    let display_name = member_opt
        .as_ref()
        .map(|m| m.display_name().to_string())
        .unwrap_or_else(|| "User".to_string());
    let user_tag = member_opt
        .as_ref()
        .map(|m| m.user.tag())
        .unwrap_or_else(|| user_id.to_string());

    let state = get_state(ctx).await;

    // ── 1. USER JOINS TRIGGER -> CLEANUP OLD + CREATE NEW ROOM ───────────────
    if let Some(new_ch_id) = new_channel_id {
        let new_ch_info = ctx.cache.guild(guild_id).and_then(|g| {
            g.channels
                .get(&new_ch_id)
                .map(|c| (c.name.clone(), c.parent_id))
        });

        if let Some((ch_name, parent_id)) = new_ch_info {
            if ch_name == TEMP_VOICE_TRIGGER_NAME {
                // Clean up any existing room owned by this user
                let existing_channel_id = {
                    let map = state.temp_voice_channels.read().await;
                    map.iter()
                        .find(|(_, &owner)| owner == user_id)
                        .map(|(&cid, _)| cid)
                };

                if let Some(existing_cid) = existing_channel_id {
                    let exists_in_guild = ctx
                        .cache
                        .guild(guild_id)
                        .map(|g| g.channels.contains_key(&existing_cid))
                        .unwrap_or(false);
                    if exists_in_guild {
                        match ctx
                            .http
                            .delete_channel(
                                existing_cid,
                                Some("User creating a new temporary channel"),
                            )
                            .await
                        {
                            Ok(_) => {
                                let _ = state.db.delete_temp_voice(&existing_cid.to_string()).await;
                                state.temp_voice_channels.write().await.remove(&existing_cid);
                            }
                            Err(err) => {
                                eprintln!("❌ Failed to cleanup old channel: {err}");
                            }
                        }
                    }
                }

                // Load user's saved room preset (name, user limit, bitrate) if configured
                let owner_id_str = user_id.to_string();
                let preset = state
                    .db
                    .get_guild_config(&guild_id.to_string())
                    .await
                    .ok()
                    .and_then(|cfg| cfg.voice_presets.get(&owner_id_str).cloned());

                let room_name = preset
                    .as_ref()
                    .and_then(|p| p.name.as_deref())
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| format!("{display_name}'s Room"));
                let room_limit = preset
                    .as_ref()
                    .and_then(|p| p.user_limit)
                    .map(|l| l.min(99))
                    .unwrap_or(0);
                let max_bitrate = guild_max_bitrate(ctx, guild_id);
                let room_bitrate = preset
                    .as_ref()
                    .and_then(|p| p.bitrate)
                    .map(|b| b.clamp(8_000, max_bitrate));

                // Create new temporary voice room
                let overwrites = vec![
                    PermissionOverwrite {
                        allow: Permissions::MANAGE_CHANNELS
                            | Permissions::MOVE_MEMBERS
                            | Permissions::MUTE_MEMBERS
                            | Permissions::CONNECT
                            | Permissions::SPEAK
                            | Permissions::STREAM,
                        deny: Permissions::empty(),
                        kind: PermissionOverwriteType::Member(user_id),
                    },
                    PermissionOverwrite {
                        allow: Permissions::CONNECT | Permissions::SPEAK | Permissions::STREAM,
                        deny: Permissions::empty(),
                        kind: PermissionOverwriteType::Role(guild_id.everyone_role()),
                    },
                ];

                let mut builder = CreateChannel::new(room_name.as_str())
                    .kind(ChannelType::Voice)
                    .permissions(overwrites)
                    .user_limit(room_limit);
                if let Some(bps) = room_bitrate {
                    builder = builder.bitrate(bps);
                }
                if let Some(pid) = parent_id {
                    builder = builder.category(pid);
                }

                match guild_id.create_channel(&ctx.http, builder).await {
                    Ok(new_channel) => {
                        let join_order = vec![owner_id_str.clone()];

                        let _ = state
                            .db
                            .set_temp_voice(&new_channel.id.to_string(), &owner_id_str, join_order)
                            .await;
                        state
                            .temp_voice_channels
                            .write()
                            .await
                            .insert(new_channel.id, user_id);

                        let _ = guild_id
                            .move_member(&ctx.http, user_id, new_channel.id)
                            .await;

                        send_log(
                            ctx,
                            guild_id,
                            CreateEmbed::new()
                                .color(0x57F287)
                                .title("🎙️ Temp Voice Created")
                                .fields([
                                    ("👤 Owner", format!("<@{user_id}> ({user_tag})"), false),
                                    ("🔊 Channel", new_channel.name.clone(), false),
                                ])
                                .timestamp(Timestamp::now()),
                        )
                        .await;
                    }
                    Err(err) => {
                        eprintln!("❌ Failed to create temp voice: {err}");
                    }
                }

                // Also clean up the channel the user just left (if it's a temp voice and now empty)
                if let Some(left_cid) = old_channel_id {
                    let is_temp = state.temp_voice_channels.read().await.contains_key(&left_cid);
                    if is_temp && voice_channel_member_ids(ctx, guild_id, left_cid).is_empty() {
                        let _ = state.db.delete_temp_voice(&left_cid.to_string()).await;
                        state.temp_voice_channels.write().await.remove(&left_cid);
                        let _ = ctx
                            .http
                            .delete_channel(left_cid, Some("Temp voice empty"))
                            .await;
                    }
                }

                return;
            }
        }

        // Track join order when a user joins an existing temp voice channel
        if old_channel_id != Some(new_ch_id) {
            let is_temp = state.temp_voice_channels.read().await.contains_key(&new_ch_id);
            if is_temp {
                let ch_str = new_ch_id.to_string();
                let uid_str = user_id.to_string();
                if let Ok(Some(mut rec)) = state.db.get_temp_voice(&ch_str).await {
                    if !rec.join_order.contains(&uid_str) {
                        rec.join_order.push(uid_str);
                        let _ = state
                            .db
                            .update_temp_voice_join_order(&ch_str, rec.join_order)
                            .await;
                    }
                }
            }
        }
    }

    // ── 2. USER LEAVES -> AUTO-DELETE OR OWNERSHIP TRANSFER ──────────────────
    if let Some(left_cid) = old_channel_id {
        if old_channel_id == new_channel_id {
            return;
        }

        let is_temp = state.temp_voice_channels.read().await.contains_key(&left_cid);
        if !is_temp {
            return;
        }

        let left_cid_str = left_cid.to_string();
        let Ok(Some(record)) = state.db.get_temp_voice(&left_cid_str).await else {
            return;
        };

        let left_channel_name = ctx
            .cache
            .guild(guild_id)
            .and_then(|g| g.channels.get(&left_cid).map(|c| c.name.clone()))
            .unwrap_or_else(|| format!("<#{left_cid}>"));

        let remaining_members = voice_channel_member_ids(ctx, guild_id, left_cid);

        // Channel empty -> delete
        if remaining_members.is_empty() {
            let _ = state.db.delete_temp_voice(&left_cid_str).await;
            state.temp_voice_channels.write().await.remove(&left_cid);
            let _ = ctx
                .http
                .delete_channel(left_cid, Some("Temp voice empty"))
                .await;

            send_log(
                ctx,
                guild_id,
                CreateEmbed::new()
                    .color(0x99AAB5)
                    .title("🗑️ Temp Voice Deleted")
                    .fields([
                        ("🔊 Channel", left_channel_name, false),
                        ("📝 Reason", "Channel was empty".to_string(), false),
                    ])
                    .timestamp(Timestamp::now()),
            )
            .await;
            return;
        }

        // Owner left -> transfer ownership
        let leaving_str = user_id.to_string();
        if record.owner_id == leaving_str {
            let remaining_strs: Vec<String> =
                remaining_members.iter().map(|id| id.to_string()).collect();

            let next_owner_str = record
                .join_order
                .iter()
                .filter(|id| *id != &leaving_str)
                .find(|id| remaining_strs.contains(id))
                .cloned()
                .or_else(|| remaining_strs.first().cloned());

            if let Some(next_id_str) = next_owner_str {
                if let Ok(next_uid_num) = next_id_str.parse::<u64>() {
                    if next_uid_num > 0 {
                        let next_uid = UserId::new(next_uid_num);
                        if let Ok(old_owner_num) = record.owner_id.parse::<u64>() {
                            if old_owner_num > 0 {
                                let _ = left_cid
                                    .delete_permission(
                                        &ctx.http,
                                        PermissionOverwriteType::Member(UserId::new(old_owner_num)),
                                    )
                                    .await;
                            }
                        }

                        let new_perms = PermissionOverwrite {
                            allow: Permissions::MANAGE_CHANNELS
                                | Permissions::MOVE_MEMBERS
                                | Permissions::MUTE_MEMBERS
                                | Permissions::CONNECT
                                | Permissions::SPEAK,
                            deny: Permissions::empty(),
                            kind: PermissionOverwriteType::Member(next_uid),
                        };

                        if let Err(err) = left_cid.create_permission(&ctx.http, new_perms).await {
                            eprintln!("❌ Failed to transfer ownership: {err}");
                            return;
                        }

                        let updated_order: Vec<String> = record
                            .join_order
                            .into_iter()
                            .filter(|id| id != &leaving_str)
                            .collect();
                        let _ = state
                            .db
                            .update_temp_voice_owner(&left_cid_str, &next_id_str)
                            .await;
                        let _ = state
                            .db
                            .update_temp_voice_join_order(&left_cid_str, updated_order)
                            .await;
                        state
                            .temp_voice_channels
                            .write()
                            .await
                            .insert(left_cid, next_uid);

                        let new_owner_label = match guild_id.member(&ctx.http, next_uid).await {
                            Ok(m) => format!("<@{next_uid}> ({})", m.user.tag()),
                            Err(_) => format!("<@{next_uid}>"),
                        };

                        send_log(
                            ctx,
                            guild_id,
                            CreateEmbed::new()
                                .color(0xFFA500)
                                .title("👑 Voice Ownership Transferred")
                                .fields([
                                    ("🔊 Channel", left_channel_name, false),
                                    ("⬅️ Old Owner", format!("<@{user_id}> ({user_tag})"), false),
                                    ("➡️ New Owner", new_owner_label, false),
                                ])
                                .timestamp(Timestamp::now()),
                        )
                        .await;
                    }
                }
            }
        }
    }
}
