/// guild_role_sync_membersテーブル設定（ロール同期の団員表）
use crate::models::entities;

use super::TableConfig;

/// guild_role_sync_membersテーブル設定
pub struct GuildRoleSyncMembersTable;

impl TableConfig for GuildRoleSyncMembersTable {
    type Entity = entities::guild_master::guild_role_sync_members::Entity;

    fn table_name() -> &'static str {
        "guild_role_sync_members"
    }

    /// 連番IDはDB採番、guild_idは実行ギルドで固定するためシートから読まない
    ///
    /// 数式で生成された行にID書き戻しを行わないよう、IDはシートに持たせない。
    fn excluded_columns_for_read() -> Vec<&'static str> {
        vec!["id", "guild_id", "created_at", "updated_at"]
    }
}
