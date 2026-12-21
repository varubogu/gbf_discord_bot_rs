//! イベント詳細アクション
//!
//! イベントスケジュール詳細の `action_type` 列を解釈し、
//! 定義可能なスコープ（global / guild）を検証する。

use sea_orm::DatabaseTransaction;

use crate::errors::service::BusinessRuleError;
use crate::repository::schedule::ScheduleRepository;

/// ロール同期の実行モード
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RoleSyncMode {
    /// 差分を報告するのみ（Discordは変更しない）
    Preview,
    /// 差分をDiscordへ反映する
    Apply,
}

impl RoleSyncMode {
    /// DB保存用の文字列
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Preview => "preview",
            Self::Apply => "apply",
        }
    }

    /// DB保存値から変換
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "preview" => Some(Self::Preview),
            "apply" => Some(Self::Apply),
            _ => None,
        }
    }
}

/// イベント詳細で指定できるアクション
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventDetailAction {
    /// メッセージ投稿（既定）
    Notification,
    /// ロール同期
    RoleSync(RoleSyncMode),
}

impl EventDetailAction {
    /// `action_type` 列の値を解釈する（空欄・NULLは通知）
    pub fn parse(action_type: Option<&str>) -> Result<Self, String> {
        match action_type.map(str::trim).filter(|v| !v.is_empty()) {
            None | Some("notification") => Ok(Self::Notification),
            Some("role_sync_preview") => Ok(Self::RoleSync(RoleSyncMode::Preview)),
            Some("role_sync_apply") => Ok(Self::RoleSync(RoleSyncMode::Apply)),
            Some(other) => Err(other.to_string()),
        }
    }

    /// guildスプレッドシートでのみ定義できるアクションか
    pub fn is_guild_only(&self) -> bool {
        matches!(self, Self::RoleSync(_))
    }
}

/// 取り込み後のイベント詳細アクションを検証するサービス
pub struct EventDetailActionValidationService<SR>
where
    SR: ScheduleRepository,
{
    schedule_repo: SR,
}

impl<SR> EventDetailActionValidationService<SR>
where
    SR: ScheduleRepository,
{
    pub fn new(schedule_repo: SR) -> Self {
        Self { schedule_repo }
    }

    /// globalのイベント詳細を検証する
    ///
    /// 未知のアクション、およびguild専用アクションの定義をエラーとする。
    pub async fn validate_global(
        &self,
        txn: &DatabaseTransaction,
    ) -> Result<(), BusinessRuleError> {
        let details = self
            .schedule_repo
            .find_all_event_schedule_details(txn)
            .await
            .map_err(|_| {
                table_error("event_schedule_details", "イベント詳細の取得に失敗しました")
            })?;

        for detail in details {
            let action = parse_or_error("event_schedule_details", detail.action_type.as_deref())?;
            if action.is_guild_only() {
                return Err(table_error(
                    "event_schedule_details",
                    &format!(
                        "action_type「{}」はギルド用スプレッドシートでのみ定義できます（id: {}）",
                        detail.action_type.unwrap_or_default(),
                        detail.id
                    ),
                ));
            }
        }

        Ok(())
    }

    /// 指定guildのイベント詳細を検証する（未知のアクションをエラーとする）
    pub async fn validate_guild(
        &self,
        txn: &DatabaseTransaction,
        guild_id: i64,
    ) -> Result<(), BusinessRuleError> {
        let details = self
            .schedule_repo
            .find_all_guild_event_schedule_details(txn)
            .await
            .map_err(|_| {
                table_error(
                    "guild_event_schedule_details",
                    "イベント詳細の取得に失敗しました",
                )
            })?;

        for detail in details.into_iter().filter(|d| d.guild_id == guild_id) {
            parse_or_error(
                "guild_event_schedule_details",
                detail.action_type.as_deref(),
            )?;
        }

        Ok(())
    }
}

fn parse_or_error(
    table_name: &str,
    action_type: Option<&str>,
) -> Result<EventDetailAction, BusinessRuleError> {
    EventDetailAction::parse(action_type).map_err(|value| {
        table_error(
            table_name,
            &format!("未知のaction_type「{value}」が指定されています"),
        )
    })
}

fn table_error(table_name: &str, reason: &str) -> BusinessRuleError {
    BusinessRuleError::TableDefinitionError {
        table_name: table_name.to_string(),
        reason: reason.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_treats_blank_as_notification() {
        assert_eq!(
            EventDetailAction::parse(None),
            Ok(EventDetailAction::Notification)
        );
        assert_eq!(
            EventDetailAction::parse(Some("  ")),
            Ok(EventDetailAction::Notification)
        );
        assert_eq!(
            EventDetailAction::parse(Some("notification")),
            Ok(EventDetailAction::Notification)
        );
    }

    #[test]
    fn parse_role_sync_actions() {
        assert_eq!(
            EventDetailAction::parse(Some("role_sync_preview")),
            Ok(EventDetailAction::RoleSync(RoleSyncMode::Preview))
        );
        assert_eq!(
            EventDetailAction::parse(Some(" role_sync_apply ")),
            Ok(EventDetailAction::RoleSync(RoleSyncMode::Apply))
        );
    }

    #[test]
    fn parse_rejects_unknown_action() {
        assert_eq!(
            EventDetailAction::parse(Some("delete_everything")),
            Err("delete_everything".to_string())
        );
    }

    #[test]
    fn role_sync_is_guild_only() {
        assert!(!EventDetailAction::Notification.is_guild_only());
        assert!(EventDetailAction::RoleSync(RoleSyncMode::Apply).is_guild_only());
    }

    #[test]
    fn role_sync_mode_round_trip() {
        for mode in [RoleSyncMode::Preview, RoleSyncMode::Apply] {
            assert_eq!(RoleSyncMode::parse(mode.as_str()), Some(mode));
        }
        assert_eq!(RoleSyncMode::parse("unknown"), None);
    }
}
