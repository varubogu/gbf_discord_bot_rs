//! ロール同期の報告メッセージ組み立て
//!
//! 文言はすべて `locales/messages.yml`（およびDBのメッセージ定義）から取得する。
//! Discordの文字数上限を超えないよう、一覧は残り文字数に応じて省略する。

use std::collections::HashMap;

use sea_orm::ConnectionTrait;
use tracing::warn;

use crate::repository::{GuildMessageTextRepository, MessageTextRepository};
use crate::services::message::{MessageService, MessageTextId};
use crate::services::role_sync::role_sync_planner::{
    MemberRoleChange, RoleSyncAbortReason, RoleSyncPlan, RoleSyncWarning, UnmanageableRoleReason,
};
use crate::services::role_sync::role_sync_service::RoleSyncApplyFailure;
use crate::services::schedule::RoleSyncMode;
use crate::types::discord::DiscordRoleId;

/// Discordメッセージの上限（2000文字）に対する余裕を持った上限
const MESSAGE_BUDGET: usize = 1900;

/// 同期を中止した理由（差分計算前の失敗を含む）
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoleSyncAbort {
    /// 差分計算時の検証で中止
    Plan(RoleSyncAbortReason),
    /// 剥奪件数が上限を超過
    RemovalLimitExceeded { count: usize, limit: usize },
    /// guildスプレッドシート未登録
    SpreadsheetNotRegistered,
    /// 団員表・ロール設定の定義がスプレッドシートにない
    SheetMissing,
    /// スプレッドシートの読み込み失敗
    SheetImportFailed(String),
    /// Discordからの情報取得失敗
    DiscordFetchFailed(String),
    /// 同一guildで別の同期が実行中
    AlreadyRunning,
    /// 内部エラー
    Internal(String),
}

/// 報告メッセージの組み立て
pub struct RoleSyncReportBuilder<'a, G, M, C>
where
    G: GuildMessageTextRepository,
    M: MessageTextRepository,
    C: ConnectionTrait,
{
    message_service: &'a MessageService<G, M>,
    db: &'a C,
    guild_id: i64,
}

impl<'a, G, M, C> RoleSyncReportBuilder<'a, G, M, C>
where
    G: GuildMessageTextRepository,
    M: MessageTextRepository,
    C: ConnectionTrait,
{
    pub fn new(message_service: &'a MessageService<G, M>, db: &'a C, guild_id: i64) -> Self {
        Self {
            message_service,
            db,
            guild_id,
        }
    }

    /// メッセージを取得する（取得できない場合はキーを返す）
    async fn text(&self, id: MessageTextId, params: &[(&str, String)]) -> String {
        let params: HashMap<String, String> = params
            .iter()
            .map(|(k, v)| ((*k).to_string(), v.clone()))
            .collect();
        match self
            .message_service
            .get_message(self.db, id.as_str(), params, Some(self.guild_id), None)
            .await
        {
            Ok(text) => text,
            Err(e) => {
                warn!(error = %e, message_id = id.as_str(), "ロール同期のメッセージ取得に失敗しました");
                id.as_str().to_string()
            }
        }
    }

    /// パラメータなしのメッセージを取得する
    pub async fn plain_text(&self, id: MessageTextId) -> String {
        self.text(id, &[]).await
    }

    /// 監査ログに残す理由文字列
    pub async fn audit_log_reason(&self) -> String {
        self.text(MessageTextId::RoleSyncAuditLogReason, &[]).await
    }

    /// 中止の報告メッセージ
    pub async fn build_aborted(&self, abort: &RoleSyncAbort) -> String {
        let reason = self.abort_reason(abort).await;
        self.text(MessageTextId::RoleSyncReportAborted, &[("reason", reason)])
            .await
    }

    /// 中止理由の文言
    pub async fn abort_reason(&self, abort: &RoleSyncAbort) -> String {
        match abort {
            RoleSyncAbort::Plan(reason) => self.plan_abort_reason(reason).await,
            RoleSyncAbort::RemovalLimitExceeded { count, limit } => {
                self.text(
                    MessageTextId::RoleSyncAbortRemovalLimitExceeded,
                    &[("count", count.to_string()), ("limit", limit.to_string())],
                )
                .await
            }
            RoleSyncAbort::SpreadsheetNotRegistered => {
                self.text(MessageTextId::RoleSyncAbortSpreadsheetNotRegistered, &[])
                    .await
            }
            RoleSyncAbort::SheetMissing => {
                self.text(MessageTextId::RoleSyncAbortSheetMissing, &[])
                    .await
            }
            RoleSyncAbort::SheetImportFailed(error) => {
                self.text(
                    MessageTextId::RoleSyncAbortSheetImportFailed,
                    &[("error", error.clone())],
                )
                .await
            }
            RoleSyncAbort::DiscordFetchFailed(error) => {
                self.text(
                    MessageTextId::RoleSyncAbortDiscordFetchFailed,
                    &[("error", error.clone())],
                )
                .await
            }
            RoleSyncAbort::AlreadyRunning => {
                self.text(MessageTextId::RoleSyncAbortAlreadyRunning, &[])
                    .await
            }
            RoleSyncAbort::Internal(error) => {
                self.text(
                    MessageTextId::RoleSyncAbortInternalError,
                    &[("error", error.clone())],
                )
                .await
            }
        }
    }

    async fn plan_abort_reason(&self, reason: &RoleSyncAbortReason) -> String {
        match reason {
            RoleSyncAbortReason::EmptyMappings => {
                self.text(MessageTextId::RoleSyncAbortEmptyMappings, &[])
                    .await
            }
            RoleSyncAbortReason::EmptyMembers => {
                self.text(MessageTextId::RoleSyncAbortEmptyMembers, &[])
                    .await
            }
            RoleSyncAbortReason::CrewWithoutMembers { crew_key } => {
                self.text(
                    MessageTextId::RoleSyncAbortCrewWithoutMembers,
                    &[("crew", crew_key.clone())],
                )
                .await
            }
            RoleSyncAbortReason::RoleNotFound { role_id } => {
                self.text(
                    MessageTextId::RoleSyncAbortRoleNotFound,
                    &[("role_id", role_id.to_string())],
                )
                .await
            }
            RoleSyncAbortReason::RoleNotManageable {
                role_name, reason, ..
            } => {
                let id = match reason {
                    UnmanageableRoleReason::Everyone => MessageTextId::RoleSyncAbortRoleEveryone,
                    UnmanageableRoleReason::Integration => {
                        MessageTextId::RoleSyncAbortRoleIntegration
                    }
                    UnmanageableRoleReason::AboveBot => MessageTextId::RoleSyncAbortRoleAboveBot,
                };
                self.text(id, &[("role", role_name.clone())]).await
            }
        }
    }

    /// 差分（preview）・反映結果（apply）の報告メッセージ
    ///
    /// - `failures`: apply時に反映に失敗したメンバー
    /// - `removal_limit`: 剥奪件数が上限を超える場合の（件数, 上限）
    /// - `notes`: 末尾に追記する補足
    pub async fn build_result(
        &self,
        mode: RoleSyncMode,
        plan: &RoleSyncPlan,
        failures: &[RoleSyncApplyFailure],
        removal_limit: Option<(usize, usize)>,
        notes: &[String],
    ) -> String {
        let counts = [
            ("add_count", plan.add_count().to_string()),
            ("remove_count", plan.remove_count().to_string()),
            ("member_count", plan.changes.len().to_string()),
            ("failed_count", failures.len().to_string()),
        ];
        let header_id = match mode {
            RoleSyncMode::Preview => MessageTextId::RoleSyncReportPreviewHeader,
            RoleSyncMode::Apply => MessageTextId::RoleSyncReportApplyHeader,
        };

        let mut fixed_sections = vec![self.text(header_id, &counts).await];
        if let Some((count, limit)) = removal_limit {
            fixed_sections.push(
                self.text(
                    MessageTextId::RoleSyncReportRemovalLimitWarning,
                    &[("count", count.to_string()), ("limit", limit.to_string())],
                )
                .await,
            );
        }
        fixed_sections.extend(notes.iter().cloned());

        let mut change_lines = Vec::new();
        for change in &plan.changes {
            change_lines.push(self.change_line(change, plan).await);
        }
        if change_lines.is_empty() {
            change_lines.push(self.text(MessageTextId::RoleSyncReportNoChanges, &[]).await);
        }

        let mut failure_lines = Vec::new();
        for failure in failures {
            failure_lines.push(
                self.text(
                    MessageTextId::RoleSyncReportFailureLine,
                    &[
                        ("member", failure.display_name.clone()),
                        ("error", failure.error.clone()),
                    ],
                )
                .await,
            );
        }

        let mut warning_lines = Vec::new();
        for warning in &plan.warnings {
            warning_lines.push(self.warning_line(warning).await);
        }

        let fixed = fixed_sections.join("\n");
        let mut remaining = MESSAGE_BUDGET.saturating_sub(fixed.chars().count());
        let mut sections = vec![fixed];

        // 変更一覧 → 失敗一覧 → 警告一覧の順に、残り文字数の範囲で掲載する
        let changes_budget = remaining * 3 / 5;
        let changes_text = self.limited_lines(&change_lines, changes_budget).await;
        remaining = remaining.saturating_sub(changes_text.chars().count());
        sections.push(changes_text);

        if !failure_lines.is_empty() {
            let header = self
                .text(MessageTextId::RoleSyncReportFailuresHeader, &[])
                .await;
            let budget = (remaining / 2).saturating_sub(header.chars().count());
            let body = self.limited_lines(&failure_lines, budget).await;
            remaining = remaining.saturating_sub(header.chars().count() + body.chars().count());
            sections.push(format!("{header}\n{body}"));
        }

        if !warning_lines.is_empty() {
            let header = self
                .text(MessageTextId::RoleSyncReportWarningsHeader, &[])
                .await;
            let budget = remaining.saturating_sub(header.chars().count() + 4);
            let body = self.limited_lines(&warning_lines, budget).await;
            sections.push(format!("{header}\n{body}"));
        }

        sections.join("\n\n")
    }

    async fn change_line(&self, change: &MemberRoleChange, plan: &RoleSyncPlan) -> String {
        let mut parts = Vec::new();
        if !change.add.is_empty() {
            parts.push(
                self.text(
                    MessageTextId::RoleSyncReportAddedRoles,
                    &[("roles", role_names(&change.add, plan))],
                )
                .await,
            );
        }
        if !change.remove.is_empty() {
            parts.push(
                self.text(
                    MessageTextId::RoleSyncReportRemovedRoles,
                    &[("roles", role_names(&change.remove, plan))],
                )
                .await,
            );
        }

        self.text(
            MessageTextId::RoleSyncReportChangeLine,
            &[
                ("member", change.display_name.clone()),
                ("changes", parts.join(" ")),
            ],
        )
        .await
    }

    async fn warning_line(&self, warning: &RoleSyncWarning) -> String {
        match warning {
            RoleSyncWarning::EmptyUserIds { row } => {
                self.text(
                    MessageTextId::RoleSyncWarningEmptyUserIds,
                    &[("row", row.clone())],
                )
                .await
            }
            RoleSyncWarning::InvalidUserId { row, value } => {
                self.text(
                    MessageTextId::RoleSyncWarningInvalidUserId,
                    &[("row", row.clone()), ("value", value.clone())],
                )
                .await
            }
            RoleSyncWarning::UserNotInGuild { row, user_id } => {
                self.text(
                    MessageTextId::RoleSyncWarningUserNotInGuild,
                    &[("row", row.clone()), ("user_id", user_id.to_string())],
                )
                .await
            }
        }
    }

    /// 文字数の範囲で行を掲載し、収まらない分は件数のみ表示する
    async fn limited_lines(&self, lines: &[String], budget: usize) -> String {
        let mut shown: Vec<&str> = Vec::new();
        let mut used = 0usize;
        // 省略表示の行のために確保する文字数
        const TRUNCATION_RESERVE: usize = 24;

        for (index, line) in lines.iter().enumerate() {
            let cost = line.chars().count() + 1;
            let is_last = index + 1 == lines.len();
            let reserve = if is_last { 0 } else { TRUNCATION_RESERVE };
            if used + cost + reserve > budget {
                break;
            }
            shown.push(line);
            used += cost;
        }

        let hidden = lines.len() - shown.len();
        let mut text = shown.join("\n");
        if hidden > 0 {
            let truncated = self
                .text(
                    MessageTextId::RoleSyncReportTruncated,
                    &[("count", hidden.to_string())],
                )
                .await;
            if !text.is_empty() {
                text.push('\n');
            }
            text.push_str(&truncated);
        }
        text
    }
}

/// ロール名の一覧（メンションによる通知を避けるため名前で表示する）
fn role_names(role_ids: &[DiscordRoleId], plan: &RoleSyncPlan) -> String {
    role_ids
        .iter()
        .map(|id| {
            plan.role_names
                .get(id)
                .cloned()
                .unwrap_or_else(|| id.to_string())
        })
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::role_sync::role_sync_planner::MemberRoleChange;
    use crate::types::discord::DiscordUserId;
    use std::collections::BTreeMap;

    #[test]
    fn role_names_uses_names_and_falls_back_to_id() {
        let plan = RoleSyncPlan {
            changes: vec![MemberRoleChange {
                user_id: DiscordUserId::new(1),
                display_name: "user".to_string(),
                add: vec![],
                remove: vec![],
            }],
            warnings: vec![],
            role_names: BTreeMap::from([(DiscordRoleId::new(10), "団員".to_string())]),
        };

        assert_eq!(
            role_names(&[DiscordRoleId::new(10), DiscordRoleId::new(20)], &plan),
            "団員, 20"
        );
    }
}
