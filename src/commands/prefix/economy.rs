//! Prefix command wrappers for the Rupiah (`Rp`) economy system.
//! Delegates directly to the shared core functions in `crate::commands::economy`.

use serenity::all::{Context, GuildId, Message};

use crate::commands::economy::{
    exec_balance, exec_beg, exec_daily, exec_deposit, exec_leaderboard, exec_pajak, exec_pay,
    exec_rob, exec_weekly, exec_withdraw, exec_work,
};
use crate::commands::prefix::{parse_user_id, reply_embed, reply_err, split_first};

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
