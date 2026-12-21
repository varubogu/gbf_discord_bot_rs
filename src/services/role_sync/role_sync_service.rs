//! ロール同期サービス
//!
//! 団員表・ロール設定の読み出し、Discordの現状取得、差分の反映、タスク状態の更新を担う。
//! トランザクション境界はFacadeが管理する。

use std::sync::Arc;
use std::time::Duration;

use sea_orm::DatabaseTransaction;
use tracing::{info, warn};

use crate::errors::GatewayError;
use crate::gateway::DiscordGateway;
use crate::models::entities::master::channel_types::GuildChannelType;
use crate::models::entities::worker::scheduled_tasks::TaskExecutionStatus;
use crate::repository::schedule::{ScheduledTaskRepository, ScheduledTaskRoleSyncRepository};
use crate::repository::{
    GuildChannelRepository, GuildEnvironmentRepository, GuildRoleSyncRepository,
};
use crate::services::role_sync::role_sync_planner::{
    RoleSyncGuildMember, RoleSyncGuildRole, RoleSyncGuildState, RoleSyncMappingRow,
    RoleSyncMemberRow, RoleSyncPlan,
};
use crate::services::schedule::RoleSyncMode;
use crate::types::Result;
use crate::types::discord::{
    DiscordChannelId, DiscordGuildId, DiscordRoleId, DiscordUserId, MessageContent,
};

/// ロール同期で取り込むguildテーブル
pub const ROLE_SYNC_TABLES: &[&str] = &["guild_role_sync_members", "guild_role_sync_mappings"];

/// 自動反映時の剥奪件数上限を設定するguild環境変数キー
pub const ROLE_SYNC_MAX_REMOVALS_KEY: &str = "ROLE_SYNC_MAX_REMOVALS";

/// 剥奪件数上限の既定値
pub const DEFAULT_ROLE_SYNC_MAX_REMOVALS: usize = 10;

/// ロール変更APIの呼び出し間隔（bot全体のレート制限を一guildで使い切らないため）
const APPLY_INTERVAL: Duration = Duration::from_millis(250);

/// スケジュール実行されるロール同期タスクの内容
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledRoleSyncTask {
    pub task_id: i32,
    pub guild_id: i64,
    pub mode: RoleSyncMode,
    pub message_text_id: Option<String>,
    pub notify_channel_id: Option<i64>,
}

/// 反映に失敗したメンバー
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleSyncApplyFailure {
    pub user_id: DiscordUserId,
    pub display_name: String,
    pub error: String,
}

/// ロール同期サービス
pub struct RoleSyncService<G, GRR, GER, GCR, STR, RSR>
where
    G: DiscordGateway,
    GRR: GuildRoleSyncRepository,
    GER: GuildEnvironmentRepository,
    GCR: GuildChannelRepository,
    STR: ScheduledTaskRepository,
    RSR: ScheduledTaskRoleSyncRepository,
{
    gateway: Arc<G>,
    role_sync_repo: GRR,
    guild_environment_repo: GER,
    guild_channel_repo: GCR,
    scheduled_task_repo: STR,
    scheduled_task_role_sync_repo: RSR,
}

impl<G, GRR, GER, GCR, STR, RSR> RoleSyncService<G, GRR, GER, GCR, STR, RSR>
where
    G: DiscordGateway,
    GRR: GuildRoleSyncRepository,
    GER: GuildEnvironmentRepository,
    GCR: GuildChannelRepository,
    STR: ScheduledTaskRepository,
    RSR: ScheduledTaskRoleSyncRepository,
{
    pub fn new(
        gateway: Arc<G>,
        role_sync_repo: GRR,
        guild_environment_repo: GER,
        guild_channel_repo: GCR,
        scheduled_task_repo: STR,
        scheduled_task_role_sync_repo: RSR,
    ) -> Self {
        Self {
            gateway,
            role_sync_repo,
            guild_environment_repo,
            guild_channel_repo,
            scheduled_task_repo,
            scheduled_task_role_sync_repo,
        }
    }

    /// ロール同期タスクの内容を取得する
    ///
    /// 詳細が存在しない、またはモードが不正な場合は `None` を返す。
    pub async fn find_scheduled_task(
        &self,
        txn: &DatabaseTransaction,
        task_id: i32,
    ) -> Result<Option<ScheduledRoleSyncTask>> {
        let Some(task) = self.scheduled_task_repo.find_by_id(txn, task_id).await? else {
            return Ok(None);
        };
        let Some(detail) = self
            .scheduled_task_role_sync_repo
            .find_by_task_id(txn, task_id)
            .await?
        else {
            return Ok(None);
        };
        let (Some(guild_id), Some(mode)) = (task.guild_id, RoleSyncMode::parse(&detail.mode))
        else {
            return Ok(None);
        };

        Ok(Some(ScheduledRoleSyncTask {
            task_id,
            guild_id,
            mode,
            message_text_id: detail.message_text_id,
            notify_channel_id: task.channel_id,
        }))
    }

    /// タスクの実行状態を更新する
    pub async fn update_task_status(
        &self,
        txn: &DatabaseTransaction,
        task_id: i32,
        status: TaskExecutionStatus,
    ) -> Result<()> {
        self.scheduled_task_repo
            .update_execution_status(txn, task_id, status)
            .await?;
        Ok(())
    }

    /// 管理者通知チャンネルIDを取得する
    pub async fn find_admin_channel_id(
        &self,
        txn: &DatabaseTransaction,
        guild_id: i64,
    ) -> Result<Option<i64>> {
        Ok(self
            .guild_channel_repo
            .get_by_guild_and_type_with_txn(
                txn,
                guild_id,
                GuildChannelType::AdminNotification.as_i32(),
            )
            .await?
            .map(|channel| channel.channel_id))
    }

    /// 自動反映時の剥奪件数上限を取得する（未設定・不正値は既定値）
    pub async fn max_removals(&self, txn: &DatabaseTransaction, guild_id: i64) -> Result<usize> {
        let value = self
            .guild_environment_repo
            .get_by_guild_and_key(txn, guild_id, ROLE_SYNC_MAX_REMOVALS_KEY)
            .await?
            .map(|env| env.value);

        Ok(parse_max_removals(value.as_deref(), guild_id))
    }

    /// 取り込み済みの団員表・ロール設定を差分計算用に読み出す
    pub async fn load_rows(
        &self,
        txn: &DatabaseTransaction,
        guild_id: i64,
    ) -> Result<(Vec<RoleSyncMemberRow>, Vec<RoleSyncMappingRow>)> {
        let members = self
            .role_sync_repo
            .find_members_by_guild(txn, guild_id)
            .await?
            .into_iter()
            .enumerate()
            .map(|(index, member)| RoleSyncMemberRow {
                label: member
                    .member_name
                    .map(|name| name.trim().to_string())
                    .filter(|name| !name.is_empty())
                    .unwrap_or_else(|| format!("#{}", index + 1)),
                discord_user_ids: member.discord_user_ids,
                crew_key: member.crew_key,
                position_key: member.position_key,
            })
            .collect();

        let mappings = self
            .role_sync_repo
            .find_mappings_by_guild(txn, guild_id)
            .await?
            .into_iter()
            .map(|mapping| RoleSyncMappingRow {
                crew_key: mapping.crew_key,
                position_key: mapping.position_key,
                // 負値はDiscordに存在しないIDとして扱われ、検証で中止される
                role_id: DiscordRoleId::new(mapping.discord_role_id as u64),
            })
            .collect();

        Ok((members, mappings))
    }

    /// Discord側の現状（ロール・メンバー・botの最上位ロール）を取得する
    pub async fn fetch_guild_state(
        &self,
        guild_id: i64,
    ) -> std::result::Result<RoleSyncGuildState, GatewayError> {
        let discord_guild_id = DiscordGuildId::new(guild_id as u64);

        let roles = self.gateway.get_roles(discord_guild_id).await?;
        let members = self.gateway.list_members(discord_guild_id).await?;
        let bot_member = self.gateway.get_current_member(discord_guild_id).await?;

        let bot_highest_role_position = roles
            .iter()
            .filter(|role| bot_member.roles.contains(&role.id))
            .map(|role| role.position)
            .max()
            .unwrap_or(0);

        Ok(RoleSyncGuildState {
            guild_id: discord_guild_id,
            roles: roles
                .into_iter()
                .map(|role| RoleSyncGuildRole {
                    id: role.id,
                    name: role.name,
                    position: role.position,
                    managed: role.managed,
                })
                .collect(),
            members: members
                .into_iter()
                .map(|member| RoleSyncGuildMember {
                    user_id: member.user_id,
                    display_name: member.display_name,
                    roles: member.roles,
                    is_bot: member.is_bot,
                })
                .collect(),
            bot_highest_role_position,
        })
    }

    /// 差分をDiscordへ反映する
    ///
    /// 一部メンバーの失敗では中断せず、失敗一覧を返す。
    pub async fn apply_plan(
        &self,
        guild_id: i64,
        plan: &RoleSyncPlan,
        audit_log_reason: &str,
    ) -> Vec<RoleSyncApplyFailure> {
        let discord_guild_id = DiscordGuildId::new(guild_id as u64);
        let mut failures = Vec::new();

        for change in &plan.changes {
            let mut errors = Vec::new();

            for role_id in &change.add {
                if let Err(e) = self
                    .gateway
                    .add_member_role(
                        discord_guild_id,
                        change.user_id,
                        *role_id,
                        Some(audit_log_reason.to_string()),
                    )
                    .await
                {
                    errors.push(e.to_string());
                }
                tokio::time::sleep(APPLY_INTERVAL).await;
            }

            for role_id in &change.remove {
                if let Err(e) = self
                    .gateway
                    .remove_member_role(
                        discord_guild_id,
                        change.user_id,
                        *role_id,
                        Some(audit_log_reason.to_string()),
                    )
                    .await
                {
                    errors.push(e.to_string());
                }
                tokio::time::sleep(APPLY_INTERVAL).await;
            }

            if !errors.is_empty() {
                warn!(
                    guild_id,
                    user_id = %change.user_id,
                    errors = ?errors,
                    "メンバーのロール反映に失敗しました"
                );
                failures.push(RoleSyncApplyFailure {
                    user_id: change.user_id,
                    display_name: change.display_name.clone(),
                    error: errors.join(" / "),
                });
            }
        }

        info!(
            guild_id,
            changed_members = plan.changes.len(),
            failed_members = failures.len(),
            "ロール同期の反映が完了しました"
        );
        failures
    }

    /// 指定チャンネルへメッセージを送信する
    pub async fn send_message(&self, channel_id: i64, text: String) -> Result<()> {
        self.gateway
            .send_message(
                DiscordChannelId::new(channel_id as u64),
                MessageContent::text(text),
            )
            .await?;
        Ok(())
    }
}

/// 剥奪件数上限の設定値を解釈する
fn parse_max_removals(value: Option<&str>, guild_id: i64) -> usize {
    match value.map(str::trim).filter(|v| !v.is_empty()) {
        None => DEFAULT_ROLE_SYNC_MAX_REMOVALS,
        Some(raw) => raw.parse::<usize>().unwrap_or_else(|_| {
            warn!(
                guild_id,
                key = ROLE_SYNC_MAX_REMOVALS_KEY,
                value = raw,
                "剥奪件数上限の設定値が不正なため既定値を使用します"
            );
            DEFAULT_ROLE_SYNC_MAX_REMOVALS
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_max_removals_uses_default_when_unset_or_invalid() {
        assert_eq!(parse_max_removals(None, 1), DEFAULT_ROLE_SYNC_MAX_REMOVALS);
        assert_eq!(
            parse_max_removals(Some("  "), 1),
            DEFAULT_ROLE_SYNC_MAX_REMOVALS
        );
        assert_eq!(
            parse_max_removals(Some("abc"), 1),
            DEFAULT_ROLE_SYNC_MAX_REMOVALS
        );
        assert_eq!(
            parse_max_removals(Some("-1"), 1),
            DEFAULT_ROLE_SYNC_MAX_REMOVALS
        );
    }

    #[test]
    fn parse_max_removals_accepts_non_negative_integer() {
        assert_eq!(parse_max_removals(Some("0"), 1), 0);
        assert_eq!(parse_max_removals(Some(" 25 "), 1), 25);
    }
}
