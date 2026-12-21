use crate::models::entities::guild_master::{guild_role_sync_mappings, guild_role_sync_members};
use crate::types::Result;
use async_trait::async_trait;
use sea_orm::DatabaseTransaction;

/// ロール同期設定（団員表・ロール設定）リポジトリの抽象インターフェース
#[async_trait]
pub trait GuildRoleSyncRepository: Send + Sync {
    /// 指定guildの団員表を取得（取り込み順）
    async fn find_members_by_guild(
        &self,
        txn: &DatabaseTransaction,
        guild_id: i64,
    ) -> Result<Vec<guild_role_sync_members::Model>>;

    /// 指定guildのロール設定を取得（取り込み順）
    async fn find_mappings_by_guild(
        &self,
        txn: &DatabaseTransaction,
        guild_id: i64,
    ) -> Result<Vec<guild_role_sync_mappings::Model>>;
}
