//! Prefix command wrappers for the Rupiah (`Rp`) economy system.
//! Delegates directly to the shared core functions in `crate::commands::economy`.

use std::time::Duration;

use serenity::all::{
    Context, CreateAttachment, CreateMessage, EditAttachments, EditMessage, GuildId, Message,
    Permissions,
};

use crate::commands::economy::admin::{
    exec_eco_give, exec_eco_kas, exec_eco_reset_all, exec_eco_reset_user, exec_eco_set,
    exec_eco_take, exec_eco_unjail, BalanceTarget,
};
use crate::commands::economy::minigames::{
    exec_blackjack, exec_coinflip, prepare_slots_spin, SLOTS_GIF_FILENAME, SLOTS_SUSPENSE_WAIT_MS,
};
use crate::commands::economy::{
    exec_balance, exec_beg, exec_daily, exec_deposit, exec_leaderboard, exec_pajak, exec_pay,
    exec_rob, exec_weekly, exec_withdraw, exec_work,
};
use crate::commands::prefix::{check_perm, parse_user_id, reply_embed, reply_err, split_first};

pub async fn cmd_balance(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    args: &str,
) -> anyhow::Result<()> {
    let target_user = if args.trim().is_empty() {
        msg.author.clone()
    } else {
        let (tok, _) = split_first(args);
        let Some(uid) = parse_user_id(tok) else {
            return reply_err(
                ctx,
                msg,
                "❌ User tidak valid! Mention user atau masukkan User ID yang benar.",
            )
            .await;
        };
        match uid.to_user(&ctx.http).await {
            Ok(u) => u,
            Err(_) => {
                return reply_err(ctx, msg, "❌ User tidak ditemukan.").await;
            }
        }
    };

    let embed = exec_balance(ctx, guild_id, &msg.author, &target_user).await?;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

pub async fn cmd_daily(ctx: &Context, msg: &Message, guild_id: GuildId) -> anyhow::Result<()> {
    let embed = exec_daily(ctx, guild_id, &msg.author).await?;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

pub async fn cmd_weekly(ctx: &Context, msg: &Message, guild_id: GuildId) -> anyhow::Result<()> {
    let embed = exec_weekly(ctx, guild_id, &msg.author).await?;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

pub async fn cmd_work(ctx: &Context, msg: &Message, guild_id: GuildId) -> anyhow::Result<()> {
    let embed = exec_work(ctx, guild_id, &msg.author).await?;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

pub async fn cmd_beg(ctx: &Context, msg: &Message, guild_id: GuildId) -> anyhow::Result<()> {
    let embed = exec_beg(ctx, guild_id, &msg.author).await?;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

pub async fn cmd_deposit(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    prefix: &str,
    args: &str,
) -> anyhow::Result<()> {
    let raw = args.trim();
    if raw.is_empty() {
        return reply_err(
            ctx,
            msg,
            format!(
                "❌ Penggunaan: `{prefix}dep <nominal>`\nContoh: `{prefix}dep 25k`, `{prefix}dep 100rb`, `{prefix}dep 1.5jt`, `{prefix}dep all`"
            ),
        )
        .await;
    }
    let embed = exec_deposit(ctx, guild_id, &msg.author, raw).await?;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

pub async fn cmd_withdraw(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    prefix: &str,
    args: &str,
) -> anyhow::Result<()> {
    let raw = args.trim();
    if raw.is_empty() {
        return reply_err(
            ctx,
            msg,
            format!(
                "❌ Penggunaan: `{prefix}wd <nominal>`\nContoh: `{prefix}wd 50k`, `{prefix}wd 100rb`, `{prefix}wd all`"
            ),
        )
        .await;
    }
    let embed = exec_withdraw(ctx, guild_id, &msg.author, raw).await?;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

pub async fn cmd_pay(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    prefix: &str,
    args: &str,
) -> anyhow::Result<()> {
    let (user_tok, amount_raw) = split_first(args);
    if user_tok.is_empty() || amount_raw.is_empty() {
        return reply_err(
            ctx,
            msg,
            format!(
                "❌ Penggunaan: `{prefix}pay <@user> <nominal>`\nContoh: `{prefix}pay @user 50k`, `{prefix}pay @user 100rb`"
            ),
        )
        .await;
    }

    let Some(target_id) = parse_user_id(user_tok) else {
        return reply_err(
            ctx,
            msg,
            "❌ Penerima tidak valid! Mention user atau masukkan User ID yang benar.",
        )
        .await;
    };

    let target = match target_id.to_user(&ctx.http).await {
        Ok(u) => u,
        Err(_) => return reply_err(ctx, msg, "❌ Penerima transfer tidak ditemukan.").await,
    };

    let embed = exec_pay(ctx, guild_id, &msg.author, &target, amount_raw).await?;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

pub async fn cmd_rob(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    prefix: &str,
    args: &str,
) -> anyhow::Result<()> {
    let (user_tok, _) = split_first(args);
    if user_tok.is_empty() {
        return reply_err(
            ctx,
            msg,
            format!("❌ Penggunaan: `{prefix}rob <@user>`"),
        )
        .await;
    }

    let Some(target_id) = parse_user_id(user_tok) else {
        return reply_err(
            ctx,
            msg,
            "❌ Target tidak valid! Mention user atau masukkan User ID yang benar.",
        )
        .await;
    };

    let target = match target_id.to_user(&ctx.http).await {
        Ok(u) => u,
        Err(_) => return reply_err(ctx, msg, "❌ Target tidak ditemukan.").await,
    };

    let embed = exec_rob(ctx, guild_id, &msg.author, &target).await?;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

pub async fn cmd_leaderboard(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
) -> anyhow::Result<()> {
    let embed = exec_leaderboard(ctx, guild_id, &msg.author).await?;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

pub async fn cmd_pajak(ctx: &Context, msg: &Message, guild_id: GuildId) -> anyhow::Result<()> {
    let embed = exec_pajak(ctx, guild_id, &msg.author).await?;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

// ── Minigame Prefix Commands ─────────────────────────────────────────────────

pub async fn cmd_coinflip(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    prefix: &str,
    args: &str,
) -> anyhow::Result<()> {
    let (side_tok, bet_raw) = split_first(args);
    if side_tok.is_empty() || bet_raw.is_empty() {
        return reply_err(
            ctx,
            msg,
            format!(
                "❌ Penggunaan: `{prefix}cf <heads|tails> <taruhan>`\nContoh: `{prefix}cf heads 10k`, `{prefix}cf angka 50rb`, `{prefix}cf garuda all`"
            ),
        )
        .await;
    }
    let embed = exec_coinflip(ctx, guild_id, &msg.author, side_tok, bet_raw).await?;
    reply_embed(ctx, msg, embed).await?;
    Ok(())
}

pub async fn cmd_slots(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    prefix: &str,
    args: &str,
) -> anyhow::Result<()> {
    let raw = args.trim();
    if raw.is_empty() {
        return reply_err(
            ctx,
            msg,
            format!(
                "❌ Penggunaan: `{prefix}slots <taruhan>` (tanpa max bet)\nContoh: `{prefix}slots 10k`, `{prefix}slots 500rb`, `{prefix}slots all`"
            ),
        )
        .await;
    }

    let spin = match prepare_slots_spin(ctx, guild_id, &msg.author, raw).await? {
        Ok(s) => s,
        Err(err_embed) => {
            reply_embed(ctx, msg, err_embed).await?;
            return Ok(());
        }
    };

    // Phase 1 (Suspense): post animated slots.gif + spinning embed
    let attachment = CreateAttachment::bytes(spin.gif_bytes, SLOTS_GIF_FILENAME);
    let mut sent = msg
        .channel_id
        .send_message(
            &ctx.http,
            CreateMessage::new()
                .embed(spin.spinning_embed)
                .add_file(attachment)
                .reference_message(msg),
        )
        .await?;

    // Wait for the staggered reels to stop inside the GIF
    tokio::time::sleep(Duration::from_millis(SLOTS_SUSPENSE_WAIT_MS)).await;

    // Phase 2 (Reveal): keep slots.gif attached and show outcome + updated Dompet
    let mut edit = EditMessage::new().embed(spin.final_embed);
    if !sent.attachments.is_empty() {
        edit = edit.attachments(EditAttachments::keep_all(&sent));
    }
    sent.edit(&ctx.http, edit).await?;
    Ok(())
}

pub async fn cmd_blackjack(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    prefix: &str,
    args: &str,
) -> anyhow::Result<()> {
    let raw = args.trim();
    if raw.is_empty() {
        return reply_err(
            ctx,
            msg,
            format!(
                "❌ Penggunaan: `{prefix}bj <taruhan>`\nContoh: `{prefix}bj 25k`, `{prefix}bj 100rb`, `{prefix}bj all`"
            ),
        )
        .await;
    }
    let (embed, components) = exec_blackjack(ctx, guild_id, &msg.author, raw).await?;
    msg.channel_id
        .send_message(
            &ctx.http,
            CreateMessage::new()
                .embed(embed)
                .components(components)
                .reference_message(msg),
        )
        .await?;
    Ok(())
}

// ── Admin Economy Prefix Commands (`!eco`) ───────────────────────────────────

pub async fn cmd_eco(
    ctx: &Context,
    msg: &Message,
    guild_id: GuildId,
    prefix: &str,
    args: &str,
) -> anyhow::Result<()> {
    if !check_perm(ctx, msg, guild_id, Permissions::ADMINISTRATOR, "Administrator").await? {
        return Ok(());
    }

    let (sub, rest) = split_first(args);
    let sub_lower = sub.to_ascii_lowercase();

    match sub_lower.as_str() {
        "give" | "take" | "set" => {
            let (user_tok, after_user) = split_first(rest);
            let (amount_tok, target_tok) = split_first(after_user);
            if user_tok.is_empty() || amount_tok.is_empty() {
                return reply_err(
                    ctx,
                    msg,
                    format!(
                        "❌ Penggunaan: `{prefix}eco {sub_lower} <@user> <nominal> [cash|bank]`\nContoh: `{prefix}eco {sub_lower} @user 100k bank`"
                    ),
                )
                .await;
            }
            let Some(uid) = parse_user_id(user_tok) else {
                return reply_err(ctx, msg, "❌ User tidak valid! Mention user atau masukkan User ID.").await;
            };
            let target = match uid.to_user(&ctx.http).await {
                Ok(u) => u,
                Err(_) => return reply_err(ctx, msg, "❌ User tidak ditemukan.").await,
            };
            let bal_target = BalanceTarget::parse(target_tok);
            let embed = match sub_lower.as_str() {
                "give" => {
                    exec_eco_give(ctx, guild_id, &msg.author, &target, amount_tok, bal_target)
                        .await?
                }
                "take" => {
                    exec_eco_take(ctx, guild_id, &msg.author, &target, amount_tok, bal_target)
                        .await?
                }
                _ => {
                    exec_eco_set(ctx, guild_id, &msg.author, &target, amount_tok, bal_target).await?
                }
            };
            reply_embed(ctx, msg, embed).await?;
            Ok(())
        }
        "reset" => {
            let (target_tok, extra_tok) = split_first(rest);
            if target_tok.is_empty() {
                return reply_err(
                    ctx,
                    msg,
                    format!(
                        "❌ Penggunaan:\n• `{prefix}eco reset <@user>` — Reset 1 member\n• `{prefix}eco reset all [kas]` — Reset seluruh server (tambahkan `kas` untuk ikut reset Kas Negara)"
                    ),
                )
                .await;
            }
            if target_tok.eq_ignore_ascii_case("all") {
                let reset_kas = matches!(
                    extra_tok.trim().to_ascii_lowercase().as_str(),
                    "kas" | "all" | "true" | "yes"
                );
                let embed = exec_eco_reset_all(ctx, guild_id, &msg.author, reset_kas).await?;
                reply_embed(ctx, msg, embed).await?;
                return Ok(());
            }
            let Some(uid) = parse_user_id(target_tok) else {
                return reply_err(ctx, msg, "❌ User tidak valid! Gunakan `@user` atau `all`.").await;
            };
            let target = match uid.to_user(&ctx.http).await {
                Ok(u) => u,
                Err(_) => return reply_err(ctx, msg, "❌ User tidak ditemukan.").await,
            };
            let embed = exec_eco_reset_user(ctx, guild_id, &msg.author, &target).await?;
            reply_embed(ctx, msg, embed).await?;
            Ok(())
        }
        "unjail" => {
            let (user_tok, _) = split_first(rest);
            if user_tok.is_empty() {
                return reply_err(ctx, msg, format!("❌ Penggunaan: `{prefix}eco unjail <@user>`"))
                    .await;
            }
            let Some(uid) = parse_user_id(user_tok) else {
                return reply_err(ctx, msg, "❌ User tidak valid! Mention user atau masukkan User ID.").await;
            };
            let target = match uid.to_user(&ctx.http).await {
                Ok(u) => u,
                Err(_) => return reply_err(ctx, msg, "❌ User tidak ditemukan.").await,
            };
            let embed = exec_eco_unjail(ctx, guild_id, &msg.author, &target).await?;
            reply_embed(ctx, msg, embed).await?;
            Ok(())
        }
        "kas" => {
            let (action_tok, amount_raw) = split_first(rest);
            if action_tok.is_empty() || amount_raw.is_empty() {
                return reply_err(
                    ctx,
                    msg,
                    format!(
                        "❌ Penggunaan: `{prefix}eco kas <give|take|set> <nominal>`\nContoh: `{prefix}eco kas give 1jt`"
                    ),
                )
                .await;
            }
            let embed = exec_eco_kas(ctx, guild_id, &msg.author, action_tok, amount_raw).await?;
            reply_embed(ctx, msg, embed).await?;
            Ok(())
        }
        _ => {
            reply_err(
                ctx,
                msg,
                format!(
                    "❌ Penggunaan **Admin Economy**:\n\
                     • `{prefix}eco give <@user> <nominal> [cash|bank]`\n\
                     • `{prefix}eco take <@user> <nominal> [cash|bank]`\n\
                     • `{prefix}eco set <@user> <nominal> [cash|bank]`\n\
                     • `{prefix}eco reset <@user | all [kas]>`\n\
                     • `{prefix}eco unjail <@user>`\n\
                     • `{prefix}eco kas <give|take|set> <nominal>`"
                ),
            )
            .await
        }
    }
}
