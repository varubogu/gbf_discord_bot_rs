//! ロール同期Facade
//!
//! guildスプレッドシートの取り込み、差分計算、Discordへの反映、報告・通知を組み立てる。
//! トランザクション境界はこのFacadeが管理し、Discordへの反映中はトランザクションを保持しない。

use std::sync::Arc;

use sea_orm::{DatabaseConnection, DatabaseTransaction, TransactionTrait};
use tracing::{error, info, warn};

use crate::di::Repositories;
use crate::facades::spreadsheet::SpreadsheetImportFacade;
use crate::gateway::DiscordGateway;
use crate::infrastructure::database::repositories::{
    SeaOrmGuildChannelRepository, SeaOrmGuildEnvironmentRepository,
    SeaOrmGuildMessageTextRepository, SeaOrmGuildRoleSyncRepository, SeaOrmMessageTextRepository,
    SeaOrmScheduledTaskRepository, SeaOrmScheduledTaskRoleSyncRepository,
};
use crate::infrastructure::database::session::set_current_guild_id;
use crate::models::entities::worker::scheduled_tasks::TaskExecutionStatus;
use crate::services::message::{MessageService, MessageTextId};
use crate::services::role_sync::{
    ROLE_SYNC_TABLES, RoleSyncAbort, RoleSyncApplyFailure, RoleSyncGuildLock, RoleSyncPlan,
    RoleSyncReportBuilder, RoleSyncService, ScheduledRoleSyncTask, plan_role_sync,
};
use crate::services::schedule::RoleSyncMode;
use crate::types::Result;

type RoleSyncServiceImpl<G> = RoleSyncService<
    G,
    SeaOrmGuildRoleSyncRepository,
    SeaOrmGuildEnvironmentRepository,
    SeaOrmGuildChannelRepository,
    SeaOrmScheduledTaskRepository,
    SeaOrmScheduledTaskRoleSyncRepository,
>;

type MessageServiceImpl =
    MessageService<SeaOrmGuildMessageTextRepository, SeaOrmMessageTextRepository>;

/// ロール同期の実行結果の区分
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoleSyncOutcomeStatus {
    /// 警告なしで完了
    Succeeded,
    /// 警告・一部失敗ありで完了
    SucceededWithWarning,
    /// 中止（Discordへの変更なし）
    Aborted,
}

impl RoleSyncOutcomeStatus {
    fn task_status(self) -> TaskExecutionStatus {
        match self {
            Self::Succeeded => TaskExecutionStatus::Succeeded,
            Self::SucceededWithWarning => TaskExecutionStatus::SucceededWithWarning,
            Self::Aborted => TaskExecutionStatus::Failed,
        }
    }
}

/// ロール同期の実行結果
#[derive(Debug, Clone)]
pub struct RoleSyncOutcome {
    pub status: RoleSyncOutcomeStatus,
    /// 報告メッセージ
    pub report: String,
}

/// 差分計算・反映の成功結果
struct RoleSyncExecution {
    plan: RoleSyncPlan,
    failures: Vec<RoleSyncApplyFailure>,
    /// 剥奪件数が上限を超える場合の（件数, 上限）
    removal_limit: Option<(usize, usize)>,
}

/// ロール同期Facade
pub struct RoleSyncFacade<G>
where
    G: DiscordGateway + Send + Sync + 'static,
{
    db: DatabaseConnection,
    gateway: Arc<G>,
    repos: Repositories,
}

impl<G> RoleSyncFacade<G>
where
    G: DiscordGateway + Send + Sync + 'static,
{
    pub fn new(db: DatabaseConnection, gateway: Arc<G>, repos: Repositories) -> Self {
        Self { db, gateway, repos }
    }

    fn service(&self) -> RoleSyncServiceImpl<G> {
        RoleSyncService::new(
            Arc::clone(&self.gateway),
            self.repos.guild_role_sync,
            self.repos.guild_environment,
            self.repos.guild_channel,
            self.repos.scheduled_task,
            self.repos.scheduled_task_role_sync,
        )
    }

    fn message_service(&self) -> MessageServiceImpl {
        MessageService::new(self.repos.guild_message_text, self.repos.message_text)
    }

    /// guild_id付きのトランザクションを開始する
    async fn begin(&self, guild_id: i64) -> Result<DatabaseTransaction> {
        let txn = self.db.begin().await?;
        set_current_guild_id(&txn, guild_id).await?;
        Ok(txn)
    }

    /// コマンドからの手動実行
    ///
    /// 剥奪件数の上限は適用せず、報告メッセージを返す（管理者通知チャンネルへは投稿しない）。
    pub async fn run_manual(&self, guild_id: i64, mode: RoleSyncMode) -> RoleSyncOutcome {
        info!(
            guild_id,
            mode = mode.as_str(),
            "ロール同期（手動）を開始します"
        );
        let result = self.execute(guild_id, mode, false).await;
        self.build_outcome(guild_id, mode, result, &[]).await
    }

    /// スケジュールされたロール同期タスクを実行する
    ///
    /// 実行前に `running` へ更新済みであることを前提とし、最終的な実行状態を記録する。
    pub async fn run_scheduled_task(&self, task_id: i32) {
        let status = match self.run_scheduled_task_inner(task_id).await {
            Ok(status) => status,
            Err(e) => {
                error!(task_id, error = %e, "ロール同期タスクの実行中にエラーが発生しました");
                TaskExecutionStatus::Failed
            }
        };

        if let Err(e) = self.record_task_status(task_id, status).await {
            error!(task_id, error = %e, "ロール同期タスクの状態更新に失敗しました");
        }
    }

    async fn run_scheduled_task_inner(&self, task_id: i32) -> Result<TaskExecutionStatus> {
        let service = self.service();

        let txn = self.db.begin().await?;
        let task = service.find_scheduled_task(&txn, task_id).await?;
        txn.commit().await?;

        let Some(task) = task else {
            warn!(
                task_id,
                "ロール同期タスクの詳細が見つかりません（データ不整合）"
            );
            return Ok(TaskExecutionStatus::Failed);
        };

        let ScheduledRoleSyncTask {
            guild_id,
            mode,
            message_text_id,
            notify_channel_id,
            ..
        } = task;

        // 無人実行の結果を必ず人が確認できるよう、管理者通知チャンネルを必須とする
        let txn = self.begin(guild_id).await?;
        let admin_channel_id = service.find_admin_channel_id(&txn, guild_id).await?;
        txn.commit().await?;

        let Some(admin_channel_id) = admin_channel_id else {
            error!(
                task_id,
                guild_id, "管理者通知チャンネルが未設定のため、ロール同期を実行しません"
            );
            return Ok(TaskExecutionStatus::Failed);
        };

        info!(
            task_id,
            guild_id,
            mode = mode.as_str(),
            "ロール同期（スケジュール）を開始します"
        );
        let result = self.execute(guild_id, mode, true).await;
        let applied = mode == RoleSyncMode::Apply && result.is_ok();

        // 完了通知の投稿先を解決できない場合は報告に追記する
        let mut notes = Vec::new();
        if applied && message_text_id.is_some() && notify_channel_id.is_none() {
            let message_service = self.message_service();
            let builder = RoleSyncReportBuilder::new(&message_service, &self.db, guild_id);
            notes.push(
                builder
                    .plain_text(MessageTextId::RoleSyncReportNotificationChannelUnresolved)
                    .await,
            );
        }

        let outcome = self.build_outcome(guild_id, mode, result, &notes).await;

        if let Err(e) = service
            .send_message(admin_channel_id, outcome.report.clone())
            .await
        {
            error!(task_id, guild_id, error = %e, "ロール同期の報告送信に失敗しました");
        }

        if applied
            && let (Some(message_text_id), Some(channel_id)) = (message_text_id, notify_channel_id)
        {
            self.send_completion_notification(guild_id, channel_id, &message_text_id)
                .await;
        }

        Ok(outcome.status.task_status())
    }

    /// 同期完了を団員へ通知する
    async fn send_completion_notification(
        &self,
        guild_id: i64,
        channel_id: i64,
        message_text_id: &str,
    ) {
        let message_service = self.message_service();
        let text = match message_service
            .get_message(
                &self.db,
                message_text_id,
                std::collections::HashMap::new(),
                Some(guild_id),
                None,
            )
            .await
        {
            Ok(text) => text,
            Err(e) => {
                error!(guild_id, message_text_id, error = %e, "完了通知のメッセージ取得に失敗しました");
                return;
            }
        };

        if let Err(e) = self.service().send_message(channel_id, text).await {
            error!(guild_id, channel_id, error = %e, "完了通知の送信に失敗しました");
        }
    }

    async fn record_task_status(&self, task_id: i32, status: TaskExecutionStatus) -> Result<()> {
        let txn = self.db.begin().await?;
        match self
            .service()
            .update_task_status(&txn, task_id, status)
            .await
        {
            Ok(()) => {
                txn.commit().await?;
                Ok(())
            }
            Err(e) => {
                txn.rollback().await?;
                Err(e)
            }
        }
    }

    /// 取り込み → 差分計算 → （applyなら）反映 を行う
    async fn execute(
        &self,
        guild_id: i64,
        mode: RoleSyncMode,
        enforce_removal_limit: bool,
    ) -> std::result::Result<RoleSyncExecution, RoleSyncAbort> {
        let Some(_lock) = RoleSyncGuildLock::try_acquire(guild_id) else {
            return Err(RoleSyncAbort::AlreadyRunning);
        };

        self.import_sheets(guild_id).await?;

        let service = self.service();
        let (members, mappings, max_removals) = self
            .load_settings(&service, guild_id)
            .await
            .map_err(|e| RoleSyncAbort::Internal(e.to_string()))?;

        let state = service
            .fetch_guild_state(guild_id)
            .await
            .map_err(|e| RoleSyncAbort::DiscordFetchFailed(e.to_string()))?;

        let plan = plan_role_sync(&members, &mappings, &state).map_err(RoleSyncAbort::Plan)?;

        let remove_count = plan.remove_count();
        let removal_limit = (remove_count > max_removals).then_some((remove_count, max_removals));

        if mode == RoleSyncMode::Preview {
            return Ok(RoleSyncExecution {
                plan,
                failures: Vec::new(),
                removal_limit,
            });
        }

        if enforce_removal_limit && let Some((count, limit)) = removal_limit {
            return Err(RoleSyncAbort::RemovalLimitExceeded { count, limit });
        }

        let message_service = self.message_service();
        let reason = RoleSyncReportBuilder::new(&message_service, &self.db, guild_id)
            .audit_log_reason()
            .await;
        let failures = service.apply_plan(guild_id, &plan, &reason).await;

        Ok(RoleSyncExecution {
            plan,
            failures,
            removal_limit: None,
        })
    }

    /// 団員表・ロール設定のみをguildスプレッドシートから取り込む
    async fn import_sheets(&self, guild_id: i64) -> std::result::Result<(), RoleSyncAbort> {
        let import_facade = SpreadsheetImportFacade::new_for_partial_import(self.db.clone())
            .map_err(|e| RoleSyncAbort::Internal(e.to_string()))?;

        let spreadsheet_id = import_facade
            .get_guild_spreadsheet_id(guild_id)
            .await
            .map_err(|e| RoleSyncAbort::SheetImportFailed(e.to_string()))?
            .ok_or(RoleSyncAbort::SpreadsheetNotRegistered)?;

        let result = import_facade
            .import_guild_tables(&spreadsheet_id, guild_id, ROLE_SYNC_TABLES)
            .await
            .map_err(|e| RoleSyncAbort::SheetImportFailed(e.to_string()))?;

        if result.failure_count > 0 || !result.errors.is_empty() {
            let errors: Vec<&str> = result.errors.iter().take(3).map(String::as_str).collect();
            return Err(RoleSyncAbort::SheetImportFailed(errors.join(" / ")));
        }
        if result.success_count < ROLE_SYNC_TABLES.len() {
            return Err(RoleSyncAbort::SheetMissing);
        }

        Ok(())
    }

    async fn load_settings(
        &self,
        service: &RoleSyncServiceImpl<G>,
        guild_id: i64,
    ) -> Result<(
        Vec<crate::services::role_sync::role_sync_planner::RoleSyncMemberRow>,
        Vec<crate::services::role_sync::role_sync_planner::RoleSyncMappingRow>,
        usize,
    )> {
        let txn = self.begin(guild_id).await?;
        let result = async {
            let (members, mappings) = service.load_rows(&txn, guild_id).await?;
            let max_removals = service.max_removals(&txn, guild_id).await?;
            Ok::<_, crate::types::AppError>((members, mappings, max_removals))
        }
        .await;

        match result {
            Ok(value) => {
                txn.commit().await?;
                Ok(value)
            }
            Err(e) => {
                txn.rollback().await?;
                Err(e)
            }
        }
    }

    async fn build_outcome(
        &self,
        guild_id: i64,
        mode: RoleSyncMode,
        result: std::result::Result<RoleSyncExecution, RoleSyncAbort>,
        notes: &[String],
    ) -> RoleSyncOutcome {
        let message_service = self.message_service();
        let builder = RoleSyncReportBuilder::new(&message_service, &self.db, guild_id);

        match result {
            Ok(execution) => {
                let has_warning = !execution.failures.is_empty()
                    || !execution.plan.warnings.is_empty()
                    || execution.removal_limit.is_some()
                    || !notes.is_empty();
                let report = builder
                    .build_result(
                        mode,
                        &execution.plan,
                        &execution.failures,
                        execution.removal_limit,
                        notes,
                    )
                    .await;
                info!(
                    guild_id,
                    mode = mode.as_str(),
                    added = execution.plan.add_count(),
                    removed = execution.plan.remove_count(),
                    failed = execution.failures.len(),
                    warnings = execution.plan.warnings.len(),
                    "ロール同期が完了しました"
                );
                RoleSyncOutcome {
                    status: if has_warning {
                        RoleSyncOutcomeStatus::SucceededWithWarning
                    } else {
                        RoleSyncOutcomeStatus::Succeeded
                    },
                    report,
                }
            }
            Err(abort) => {
                warn!(guild_id, mode = mode.as_str(), abort = ?abort, "ロール同期を中止しました");
                RoleSyncOutcome {
                    status: RoleSyncOutcomeStatus::Aborted,
                    report: builder.build_aborted(&abort).await,
                }
            }
        }
    }
}
