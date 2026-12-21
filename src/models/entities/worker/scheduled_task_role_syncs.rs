use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// ロール同期タスク（task_type = 9）の詳細
#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(schema_name = "worker", table_name = "scheduled_task_role_syncs")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub task_id: i32,
    /// 実行モード（preview / apply）
    pub mode: String,
    /// 同期完了後に団員へ送る通知のメッセージテキストID（apply のみ使用）
    pub message_text_id: Option<String>,
    pub created_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::scheduled_tasks::Entity",
        from = "Column::TaskId",
        to = "super::scheduled_tasks::Column::Id"
    )]
    ScheduledTask,
}

impl Related<super::scheduled_tasks::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::ScheduledTask.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
