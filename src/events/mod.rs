pub mod guild_member_add;
pub mod guild_member_remove;
pub mod interaction_create;
pub mod message;
pub mod message_delete;
pub mod ready;
pub mod voice_state_update;

use async_trait::async_trait;
use serenity::all::{
    ChannelId, Context, EventHandler, GuildId, Interaction, Member, Message, MessageId, Ready,
    User, VoiceState,
};

pub struct Handler;

#[async_trait]
impl EventHandler for Handler {
    async fn ready(&self, ctx: Context, ready_data: Ready) {
        ready::handle(&ctx, ready_data).await;
    }

    async fn guild_member_addition(&self, ctx: Context, new_member: Member) {
        guild_member_add::handle(&ctx, new_member).await;
    }

    async fn guild_member_removal(
        &self,
        ctx: Context,
        guild_id: GuildId,
        user: User,
        member_data_if_available: Option<Member>,
    ) {
        guild_member_remove::handle(&ctx, guild_id, user, member_data_if_available).await;
    }

    async fn interaction_create(&self, ctx: Context, interaction: Interaction) {
        interaction_create::handle(&ctx, interaction).await;
    }

    async fn message(&self, ctx: Context, msg: Message) {
        message::handle(&ctx, msg).await;
    }

    async fn message_delete(
        &self,
        ctx: Context,
        _channel_id: ChannelId,
        deleted_message_id: MessageId,
        guild_id: Option<GuildId>,
    ) {
        if let Some(gid) = guild_id {
            message_delete::handle_deleted_messages(&ctx, gid, &[deleted_message_id]).await;
        }
    }

    async fn message_delete_bulk(
        &self,
        ctx: Context,
        _channel_id: ChannelId,
        multiple_deleted_messages_ids: Vec<MessageId>,
        guild_id: Option<GuildId>,
    ) {
        if let Some(gid) = guild_id {
            message_delete::handle_deleted_messages(&ctx, gid, &multiple_deleted_messages_ids)
                .await;
        }
    }

    async fn voice_state_update(&self, ctx: Context, old: Option<VoiceState>, new: VoiceState) {
        voice_state_update::handle(&ctx, old, new).await;
    }
}
