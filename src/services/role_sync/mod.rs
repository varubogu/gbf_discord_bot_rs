//! ロール同期
//!
//! guildスプレッドシートの団員表・ロール設定をもとにDiscordロールを宣言的に同期する。

pub mod guild_lock;
pub mod role_sync_planner;
pub mod role_sync_report;
pub mod role_sync_service;

pub use guild_lock::RoleSyncGuildLock;
pub use role_sync_planner::{RoleSyncPlan, plan_role_sync};
pub use role_sync_report::{RoleSyncAbort, RoleSyncReportBuilder};
pub use role_sync_service::{
    DEFAULT_ROLE_SYNC_MAX_REMOVALS, ROLE_SYNC_MAX_REMOVALS_KEY, ROLE_SYNC_TABLES,
    RoleSyncApplyFailure, RoleSyncService, ScheduledRoleSyncTask,
};
