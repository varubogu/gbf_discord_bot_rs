use sea_orm_migration::prelude::*;

/// イベント詳細アクションとロール同期のためのスキーマ追加
///
/// - イベント詳細（global / guild）へ `action_type` 列を追加
/// - ロール同期用のギルドテーブル（団員表・ロール設定）を追加
/// - ロール同期タスク（task_type = 9）の関連テーブルを追加
/// - バックグラウンド実行中を表す実行状態 `running` を追加
#[derive(DeriveMigrationName)]
pub struct Migration;

/// ロール同期用ギルドテーブル（RLS・権限・トリガー設定を共通化する）
const ROLE_SYNC_GUILD_TABLES: [&str; 2] = ["guild_role_sync_members", "guild_role_sync_mappings"];

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let conn = manager.get_connection();

        // ========================================
        // 1. イベント詳細へアクション種別を追加（NULLは通知として扱う）
        // ========================================
        conn.execute_unprepared(
            "ALTER TABLE master.event_schedule_details
             ADD COLUMN IF NOT EXISTS action_type TEXT",
        )
        .await?;

        conn.execute_unprepared(
            "ALTER TABLE guild_master.guild_event_schedule_details
             ADD COLUMN IF NOT EXISTS action_type TEXT",
        )
        .await?;

        // ========================================
        // 2. 団員表
        // ========================================
        conn.execute_unprepared(
            "CREATE TABLE guild_master.guild_role_sync_members (
                id SERIAL PRIMARY KEY,
                guild_id BIGINT NOT NULL
                    REFERENCES guild_master.guilds(guild_id) ON DELETE CASCADE,
                discord_user_ids TEXT,
                crew_key TEXT,
                position_key TEXT,
                member_name TEXT,
                created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
                updated_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP
            )",
        )
        .await?;

        // ========================================
        // 3. ロール設定
        // ========================================
        conn.execute_unprepared(
            "CREATE TABLE guild_master.guild_role_sync_mappings (
                id SERIAL PRIMARY KEY,
                guild_id BIGINT NOT NULL
                    REFERENCES guild_master.guilds(guild_id) ON DELETE CASCADE,
                crew_key TEXT,
                position_key TEXT,
                discord_role_id BIGINT NOT NULL,
                description TEXT,
                created_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP,
                updated_at TIMESTAMPTZ NOT NULL DEFAULT CURRENT_TIMESTAMP
            )",
        )
        .await?;

        for table in ROLE_SYNC_GUILD_TABLES {
            conn.execute_unprepared(&format!(
                "CREATE INDEX idx_{table}_guild_id ON guild_master.{table}(guild_id)"
            ))
            .await?;

            conn.execute_unprepared(&format!(
                "CREATE TRIGGER update_{table}_updated_at
                 BEFORE UPDATE ON guild_master.{table}
                 FOR EACH ROW EXECUTE FUNCTION update_updated_at_column()"
            ))
            .await?;

            conn.execute_unprepared(&format!(
                "ALTER TABLE guild_master.{table} ENABLE ROW LEVEL SECURITY"
            ))
            .await?;

            conn.execute_unprepared(&format!(
                "CREATE POLICY {table}_guild_policy ON guild_master.{table} \
                 FOR ALL TO gbf_bot_guild \
                 USING (guild_id = current_setting('app.current_guild_id')::bigint)"
            ))
            .await?;

            conn.execute_unprepared(&format!(
                "GRANT SELECT, INSERT, UPDATE, DELETE ON guild_master.{table}
                 TO gbf_bot_system, gbf_bot_guild, gbf_bot_global, gbf_bot_admin"
            ))
            .await?;

            conn.execute_unprepared(&format!(
                "GRANT USAGE, SELECT ON SEQUENCE guild_master.{table}_id_seq
                 TO gbf_bot_system, gbf_bot_guild, gbf_bot_global, gbf_bot_admin"
            ))
            .await?;
        }

        // ========================================
        // 4. ロール同期タスクの関連テーブル
        // ========================================
        conn.execute_unprepared(
            "CREATE TABLE worker.scheduled_task_role_syncs (
                task_id INT PRIMARY KEY
                    REFERENCES worker.scheduled_tasks(id) ON DELETE CASCADE,
                mode TEXT NOT NULL CHECK (mode IN ('preview', 'apply')),
                message_text_id TEXT,
                created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
            )",
        )
        .await?;

        conn.execute_unprepared(
            "GRANT SELECT, INSERT, UPDATE, DELETE
             ON worker.scheduled_task_role_syncs
             TO gbf_bot_system, gbf_bot_guild, gbf_bot_global, gbf_bot_admin",
        )
        .await?;

        conn.execute_unprepared(
            "DO $$
             BEGIN
                 IF EXISTS (SELECT 1 FROM pg_roles WHERE rolname = 'gbf_bot_cleanup') THEN
                     GRANT DELETE, SELECT
                     ON worker.scheduled_task_role_syncs
                     TO gbf_bot_cleanup;
                 END IF;
             END
             $$;",
        )
        .await?;

        // ========================================
        // 5. 実行状態 running を追加
        // ========================================
        // ALTER TYPE ... ADD VALUE は古いPostgreSQLではトランザクション内で実行できないため、
        // ENUM型を作り直して列の型を差し替える。
        conn.execute_unprepared(&rebuild_execution_status_sql(&[
            "pending",
            "succeeded",
            "succeeded_with_warning",
            "failed",
            "running",
        ]))
        .await?;

        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let conn = manager.get_connection();

        // running のタスクを failed に戻してからENUM型を元の値に作り直す
        conn.execute_unprepared(
            "UPDATE worker.scheduled_tasks
             SET execution_status = 'failed'::worker.task_execution_status
             WHERE execution_status::text = 'running'",
        )
        .await?;

        conn.execute_unprepared(&rebuild_execution_status_sql(&[
            "pending",
            "succeeded",
            "succeeded_with_warning",
            "failed",
        ]))
        .await?;

        conn.execute_unprepared(
            "DELETE FROM worker.scheduled_tasks
             WHERE id IN (SELECT task_id FROM worker.scheduled_task_role_syncs)",
        )
        .await?;

        conn.execute_unprepared("DROP TABLE IF EXISTS worker.scheduled_task_role_syncs")
            .await?;

        for table in ROLE_SYNC_GUILD_TABLES {
            conn.execute_unprepared(&format!("DROP TABLE IF EXISTS guild_master.{table}"))
                .await?;
        }

        conn.execute_unprepared(
            "ALTER TABLE guild_master.guild_event_schedule_details
             DROP COLUMN IF EXISTS action_type",
        )
        .await?;

        conn.execute_unprepared(
            "ALTER TABLE master.event_schedule_details
             DROP COLUMN IF EXISTS action_type",
        )
        .await?;

        Ok(())
    }
}

/// 実行状態ENUM（worker.task_execution_status）を指定した値で作り直すSQL
///
/// 列の既定値と部分インデックスが旧型に依存するため、一度外してから付け直す。
fn rebuild_execution_status_sql(values: &[&str]) -> String {
    let labels = values
        .iter()
        .map(|value| format!("'{value}'"))
        .collect::<Vec<_>>()
        .join(", ");

    format!(
        "DROP INDEX IF EXISTS worker.idx_scheduled_tasks_datetime_pending;
         ALTER TABLE worker.scheduled_tasks ALTER COLUMN execution_status DROP DEFAULT;
         ALTER TYPE worker.task_execution_status RENAME TO task_execution_status_old;
         CREATE TYPE worker.task_execution_status AS ENUM ({labels});
         ALTER TABLE worker.scheduled_tasks
             ALTER COLUMN execution_status TYPE worker.task_execution_status
             USING execution_status::text::worker.task_execution_status;
         ALTER TABLE worker.scheduled_tasks
             ALTER COLUMN execution_status SET DEFAULT 'pending';
         DROP TYPE worker.task_execution_status_old;
         CREATE INDEX idx_scheduled_tasks_datetime_pending
             ON worker.scheduled_tasks(schedule_datetime)
             WHERE execution_status = 'pending';"
    )
}
