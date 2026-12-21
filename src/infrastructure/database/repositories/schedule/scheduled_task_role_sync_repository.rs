use crate::models::entities::worker::{
    scheduled_task_role_syncs,
    scheduled_tasks::{self, ScheduledTaskType, TaskExecutionStatus},
};
use crate::repository::schedule::ScheduledTaskRoleSyncRepository;
use crate::types::{AppError, Result};
use async_trait::async_trait;
use chrono::Utc;
use sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter, Set};
use tracing::{debug, error};

/// ロール同期タスクリポジトリ
#[derive(Default, Debug, Clone, Copy)]
pub struct SeaOrmScheduledTaskRoleSyncRepository;

impl SeaOrmScheduledTaskRoleSyncRepository {
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl ScheduledTaskRoleSyncRepository for SeaOrmScheduledTaskRoleSyncRepository {
    async fn create(
        &self,
        txn: &DatabaseTransaction,
        task_id: i32,
        mode: &str,
        message_text_id: Option<String>,
    ) -> Result<scheduled_task_role_syncs::Model> {
        let model = scheduled_task_role_syncs::ActiveModel {
            task_id: Set(task_id),
            mode: Set(mode.to_string()),
            message_text_id: Set(message_text_id),
            created_at: Set(Utc::now()),
        }
        .insert(txn)
        .await
        .map_err(|e| {
            error!(error = %e, task_id, "ロール同期タスクの作成に失敗しました");
            AppError::Database(e)
        })?;

        debug!(task_id, mode, "ロール同期タスクを作成しました");
        Ok(model)
    }

    async fn find_by_task_id(
        &self,
        txn: &DatabaseTransaction,
        task_id: i32,
    ) -> Result<Option<scheduled_task_role_syncs::Model>> {
        scheduled_task_role_syncs::Entity::find_by_id(task_id)
            .one(txn)
            .await
            .map_err(|e| {
                error!(error = %e, task_id, "ロール同期タスクの取得に失敗しました");
                AppError::Database(e)
            })
    }

    async fn delete_pending(
        &self,
        txn: &DatabaseTransaction,
        guild_id: Option<i64>,
    ) -> Result<u64> {
        let mut query = scheduled_tasks::Entity::delete_many()
            .filter(scheduled_tasks::Column::TaskType.eq(ScheduledTaskType::RoleSync.as_i32()))
            .filter(scheduled_tasks::Column::ExecutionStatus.eq(TaskExecutionStatus::Pending));
        if let Some(guild_id) = guild_id {
            query = query.filter(scheduled_tasks::Column::GuildId.eq(guild_id));
        }

        let result = query.exec(txn).await.map_err(|e| {
            error!(error = %e, ?guild_id, "未実行ロール同期タスクの削除に失敗しました");
            AppError::Database(e)
        })?;

        debug!(
            ?guild_id,
            deleted = result.rows_affected,
            "未実行ロール同期タスクを削除しました"
        );
        Ok(result.rows_affected)
    }
}
