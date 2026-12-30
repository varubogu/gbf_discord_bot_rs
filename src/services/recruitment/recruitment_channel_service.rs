use crate::models::entities::master::channel_types::GuildChannelType;
use crate::repository::GuildChannelRepository;
use crate::types::Result;
use sea_orm::DatabaseTransaction;
use tracing::debug;

/// 募集投稿先チャンネルService
/// 手動募集の投稿先チャンネルを決定する責務を持つ
pub struct RecruitmentChannelService<GC: GuildChannelRepository> {
    guild_channel_repo: GC,
}

impl<GC: GuildChannelRepository> RecruitmentChannelService<GC> {
    pub fn new(guild_channel_repo: GC) -> Self {
        Self { guild_channel_repo }
    }

    /// 募集の投稿先チャンネルIDを決定する
    ///
    /// マルチ募集チャンネルが登録されていればそのチャンネル、
    /// 未登録ならコマンドを実行したチャンネルを返す。
    pub async fn resolve_post_channel_id(
        &self,
        txn: &DatabaseTransaction,
        guild_id: i64,
        invoked_channel_id: u64,
    ) -> Result<u64> {
        let registered_channel = self
            .guild_channel_repo
            .get_by_guild_and_type_with_txn(
                txn,
                guild_id,
                GuildChannelType::MultiRecruitment.as_i32(),
            )
            .await?;

        let post_channel_id =
            registered_channel.map_or(invoked_channel_id, |channel| channel.channel_id as u64);
        debug!(
            guild_id,
            invoked_channel_id, post_channel_id, "募集の投稿先チャンネルを決定しました"
        );

        Ok(post_channel_id)
    }
}
