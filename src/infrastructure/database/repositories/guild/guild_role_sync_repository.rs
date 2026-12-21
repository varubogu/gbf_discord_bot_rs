use crate::models::entities::guild_master::{guild_role_sync_mappings, guild_role_sync_members};
use crate::repository::GuildRoleSyncRepository;
use crate::types::{AppError, Result};
use async_trait::async_trait;
use sea_orm::{ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, QueryOrder};
use tracing::error;

/// ロール同期設定リポジトリ
#[derive(Default, Debug, Clone, Copy)]
pub struct SeaOrmGuildRoleSyncRepository;

impl SeaOrmGuildRoleSyncRepository {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl GuildRoleSyncRepository for SeaOrmGuildRoleSyncRepository {
    async fn find_members_by_guild(
        &self,
        txn: &DatabaseTransaction,
        guild_id: i64,
    ) -> Result<Vec<guild_role_sync_members::Model>> {
        guild_role_sync_members::Entity::find()
            .filter(guild_role_sync_members::Column::GuildId.eq(guild_id))
            .order_by_asc(guild_role_sync_members::Column::Id)
            .all(txn)
            .await
            .map_err(|e| {
                error!(error = %e, guild_id, "団員表の取得に失敗しました");
                AppError::Database(e)
            })
    }

    async fn find_mappings_by_guild(
        &self,
        txn: &DatabaseTransaction,
        guild_id: i64,
    ) -> Result<Vec<guild_role_sync_mappings::Model>> {
        guild_role_sync_mappings::Entity::find()
            .filter(guild_role_sync_mappings::Column::GuildId.eq(guild_id))
            .order_by_asc(guild_role_sync_mappings::Column::Id)
            .all(txn)
            .await
            .map_err(|e| {
                error!(error = %e, guild_id, "ロール設定の取得に失敗しました");
                AppError::Database(e)
            })
    }
}
