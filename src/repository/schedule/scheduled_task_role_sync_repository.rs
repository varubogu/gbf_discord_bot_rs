use crate::models::entities::worker::scheduled_task_role_syncs;
use crate::types::Result;
use async_trait::async_trait;
use sea_orm::DatabaseTransaction;

/// ロール同期タスク（task_type = 9）リポジトリの抽象インターフェース
#[async_trait]
pub trait ScheduledTaskRoleSyncRepository: Send + Sync {
    /// ロール同期タスクの詳細を作成
    async fn create(
        &self,
        txn: &DatabaseTransaction,
        task_id: i32,
        mode: &str,
        message_text_id: Option<String>,
    ) -> Result<scheduled_task_role_syncs::Model>;

    /// task_idでロール同期タスクの詳細を取得
    async fn find_by_task_id(
        &self,
        txn: &DatabaseTransaction,
        task_id: i32,
    ) -> Result<Option<scheduled_task_role_syncs::Model>>;

    /// 未実行（pending）のロール同期タスクを削除
    ///
    /// `guild_id` が `None` の場合は全guildを対象とする。実行済み・実行中のタスクは履歴として残す。
    async fn delete_pending(&self, txn: &DatabaseTransaction, guild_id: Option<i64>)
    -> Result<u64>;
}
