// ロール同期 結合テスト
//
// 対象:
// - イベント詳細アクション（action_type）からのロール同期タスク生成
// - guild用スプレッドシート取り込み時の他guildデータ保護
// - ロール同期タスク（task_type=9）のディスパッチ

use std::sync::Arc;
use std::time::Duration as StdDuration;

use chrono::{Duration, Utc};
use gbf_discord_bot_rs::facades::schedule::SchedulerTaskDispatchFacade;
use gbf_discord_bot_rs::infrastructure::database::repositories::{
    SeaOrmBattleRecruitmentsRepository, SeaOrmGuildMessageTextRepository,
    SeaOrmMessageTextRepository, SeaOrmRecruitmentParticipantsRepository,
};
use gbf_discord_bot_rs::models::entities::guild_master::{
    guild_event_schedule_details, guild_role_sync_members, guilds,
};
use gbf_discord_bot_rs::models::entities::master::event_schedules;
use gbf_discord_bot_rs::models::entities::worker::scheduled_tasks::{
    ScheduledTaskType, TaskExecutionStatus,
};
use gbf_discord_bot_rs::models::entities::worker::{scheduled_task_role_syncs, scheduled_tasks};
use gbf_discord_bot_rs::services::schedule::{SchedulerDispatchUseCase, SchedulerService};
use gbf_discord_bot_rs::services::spreadsheet::tables::{GuildRoleSyncMembersTable, TableConfig};
use gbf_discord_bot_rs::services::spreadsheet::{
    PostgresValue, RowData, SpreadsheetPersistenceService,
};
use gbf_discord_bot_rs::types::AppState;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter, Set,
    TransactionTrait,
};
use uuid::Uuid;

use super::test_helper::{MockTestGateway, TEST_GUILD_ID, TestDb, create_test_app_state};

/// ロール同期テスト専用のギルドID
const ROLE_SYNC_GUILD_ID: i64 = TEST_GUILD_ID + 1200;
/// 他guildへの影響確認用のギルドID
const OTHER_GUILD_ID: i64 = TEST_GUILD_ID + 1201;

async fn insert_guild(db: &DatabaseConnection, guild_id: i64) {
    guilds::ActiveModel {
        guild_id: Set(guild_id),
        name: Set(format!("guild-{guild_id}")),
        recruit_channel_id: Set(None),
        timezone: Set(None),
        default_recruit_duration: Set(None),
        created_at: Set(Utc::now()),
        updated_at: Set(Utc::now()),
    }
    .insert(db)
    .await
    .expect("ギルドの挿入に失敗");
}

async fn insert_future_event(db: &DatabaseConnection, profile: &str) {
    let start = (Utc::now() + Duration::days(10)).naive_utc();
    event_schedules::ActiveModel {
        id: Set(Uuid::new_v4()),
        event_type: Set("gw".to_string()),
        event_count: Set(1),
        profile: Set(profile.to_string()),
        weak_attribute: Set(1),
        start_at: Set(start),
        end_at: Set(start + Duration::days(7)),
        created_at: Set(Utc::now()),
        updated_at: Set(Utc::now()),
    }
    .insert(db)
    .await
    .expect("イベントスケジュールの挿入に失敗");
}

async fn insert_guild_detail(
    db: &DatabaseConnection,
    guild_id: i64,
    profile: &str,
    action_type: Option<&str>,
) {
    guild_event_schedule_details::ActiveModel {
        guild_id: Set(guild_id),
        id: Set(Uuid::new_v4()),
        profile: Set(profile.to_string()),
        start_day_relative: Set("-1".to_string()),
        time: Set("12:00:00".to_string()),
        schedule_name: Set("role_sync".to_string()),
        message_text_id: Set("role_sync_done".to_string()),
        notification_channel_type: Set(3),
        notification_channel_id: Set(None),
        reactions: Set(String::new()),
        action_type: Set(action_type.map(str::to_string)),
        created_at: Set(Utc::now()),
        updated_at: Set(Utc::now()),
    }
    .insert(db)
    .await
    .expect("イベント詳細の挿入に失敗");
}

async fn role_sync_tasks(db: &DatabaseConnection, guild_id: i64) -> Vec<scheduled_tasks::Model> {
    scheduled_tasks::Entity::find()
        .filter(scheduled_tasks::Column::GuildId.eq(guild_id))
        .filter(scheduled_tasks::Column::TaskType.eq(ScheduledTaskType::RoleSync.as_i32()))
        .all(db)
        .await
        .expect("タスク取得に失敗")
}

async fn regenerate_for_guild(app_state: &AppState, guild_id: i64) {
    let repos = app_state.repositories;
    let service = SchedulerService::new(
        repos.schedule,
        repos.notification,
        repos.notification_rel_event_schedule,
        repos.scheduled_task,
        repos.battle_recruitment_schedule,
        repos.last_process_time,
        repos.scheduled_task_role_sync,
    );
    let txn = app_state
        .guild_db()
        .begin()
        .await
        .expect("トランザクション開始に失敗");
    service
        .generate_and_persist_schedules_for_guild(&txn, app_state, guild_id, None)
        .await
        .expect("スケジュール再生成に失敗");
    txn.commit().await.expect("コミットに失敗");
}

/// 1-1: guild詳細の role_sync_apply から、そのguildにのみロール同期タスクが生成される
#[tokio::test]
async fn test_regeneration_creates_role_sync_task_only_for_defining_guild() {
    let app_state = create_test_app_state().await;
    let db = app_state.guild_db();

    insert_guild(db, ROLE_SYNC_GUILD_ID).await;
    insert_guild(db, OTHER_GUILD_ID).await;
    insert_future_event(db, "gw_profile").await;
    insert_guild_detail(
        db,
        ROLE_SYNC_GUILD_ID,
        "gw_profile",
        Some("role_sync_apply"),
    )
    .await;

    regenerate_for_guild(&app_state, ROLE_SYNC_GUILD_ID).await;
    regenerate_for_guild(&app_state, OTHER_GUILD_ID).await;

    let tasks = role_sync_tasks(db, ROLE_SYNC_GUILD_ID).await;
    assert_eq!(
        tasks.len(),
        1,
        "定義したguildにロール同期タスクが1件生成されること"
    );
    assert!(
        role_sync_tasks(db, OTHER_GUILD_ID).await.is_empty(),
        "他guildにはロール同期タスクが生成されないこと"
    );

    let detail = scheduled_task_role_syncs::Entity::find_by_id(tasks[0].id)
        .one(db)
        .await
        .expect("詳細取得に失敗")
        .expect("ロール同期タスクの詳細が存在すること");
    assert_eq!(detail.mode, "apply");
    assert_eq!(detail.message_text_id.as_deref(), Some("role_sync_done"));
}

/// 1-2: 再生成では未実行タスクのみを置き換え、実行済みタスクは履歴として残す
#[tokio::test]
async fn test_regeneration_keeps_executed_role_sync_tasks() {
    let app_state = create_test_app_state().await;
    let db = app_state.guild_db();

    insert_guild(db, ROLE_SYNC_GUILD_ID).await;
    insert_future_event(db, "gw_profile").await;
    insert_guild_detail(
        db,
        ROLE_SYNC_GUILD_ID,
        "gw_profile",
        Some("role_sync_preview"),
    )
    .await;

    regenerate_for_guild(&app_state, ROLE_SYNC_GUILD_ID).await;
    let first = role_sync_tasks(db, ROLE_SYNC_GUILD_ID).await;
    assert_eq!(first.len(), 1);

    // 実行済みにしてから再生成する
    let mut executed: scheduled_tasks::ActiveModel = first[0].clone().into();
    executed.execution_status = Set(TaskExecutionStatus::Succeeded);
    executed.update(db).await.expect("状態更新に失敗");

    regenerate_for_guild(&app_state, ROLE_SYNC_GUILD_ID).await;

    let tasks = role_sync_tasks(db, ROLE_SYNC_GUILD_ID).await;
    assert_eq!(tasks.len(), 2, "実行済み1件 + 再生成された未実行1件");
    assert!(
        tasks
            .iter()
            .any(|t| t.id == first[0].id && t.execution_status == TaskExecutionStatus::Succeeded)
    );
    assert_eq!(
        tasks
            .iter()
            .filter(|t| t.execution_status == TaskExecutionStatus::Pending)
            .count(),
        1
    );
}

/// 2-1: guild取り込みの全件置き換えは、実行guildの行のみを対象とする
#[tokio::test]
async fn test_guild_import_replaces_only_target_guild_rows() {
    let test_db = TestDb::new().await;
    let db = test_db.guild_db().await;

    insert_guild(&db, ROLE_SYNC_GUILD_ID).await;
    insert_guild(&db, OTHER_GUILD_ID).await;

    for guild_id in [ROLE_SYNC_GUILD_ID, OTHER_GUILD_ID] {
        guild_role_sync_members::ActiveModel {
            guild_id: Set(guild_id),
            discord_user_ids: Set(Some("300000000000000001".to_string())),
            crew_key: Set(Some("A".to_string())),
            position_key: Set(None),
            member_name: Set(Some(format!("old-{guild_id}"))),
            created_at: Set(Utc::now()),
            updated_at: Set(Utc::now()),
            ..Default::default()
        }
        .insert(&db)
        .await
        .expect("団員表の挿入に失敗");
    }

    let schema = GuildRoleSyncMembersTable::read_columns();
    let values = schema
        .iter()
        .map(|column| match column.column_name.as_str() {
            "discord_user_ids" => PostgresValue::Text("300000000000000002".to_string()),
            "crew_key" => PostgresValue::Text("B".to_string()),
            "member_name" => PostgresValue::Text("new".to_string()),
            _ => PostgresValue::Null,
        })
        .collect();
    let rows = vec![RowData {
        row_number: 3,
        values,
    }];

    let txn = db.begin().await.expect("トランザクション開始に失敗");
    SpreadsheetPersistenceService::new()
        .persist_table_data(
            &txn,
            "guild_role_sync_members",
            &schema,
            &rows,
            Some(ROLE_SYNC_GUILD_ID),
        )
        .await
        .expect("取り込みに失敗");
    txn.commit().await.expect("コミットに失敗");

    let target_rows = guild_role_sync_members::Entity::find()
        .filter(guild_role_sync_members::Column::GuildId.eq(ROLE_SYNC_GUILD_ID))
        .all(&db)
        .await
        .expect("取得に失敗");
    assert_eq!(target_rows.len(), 1);
    assert_eq!(target_rows[0].member_name.as_deref(), Some("new"));

    let other_rows = guild_role_sync_members::Entity::find()
        .filter(guild_role_sync_members::Column::GuildId.eq(OTHER_GUILD_ID))
        .all(&db)
        .await
        .expect("取得に失敗");
    assert_eq!(other_rows.len(), 1, "他guildの行は削除されないこと");
    assert_eq!(
        other_rows[0].member_name.as_deref(),
        Some(format!("old-{OTHER_GUILD_ID}").as_str())
    );
}

/// 3-1: 管理者通知チャンネルが未設定の場合、ロール同期は実行されず失敗として記録される
#[tokio::test]
async fn test_dispatch_role_sync_fails_without_admin_channel() {
    let app_state = create_test_app_state().await;
    let db = app_state.system_db();

    insert_guild(db, ROLE_SYNC_GUILD_ID).await;

    let task = scheduled_tasks::ActiveModel {
        schedule_datetime: Set(Utc::now() - Duration::minutes(1)),
        task_type: Set(ScheduledTaskType::RoleSync.as_i32()),
        guild_id: Set(Some(ROLE_SYNC_GUILD_ID)),
        channel_id: Set(None),
        execution_status: Set(TaskExecutionStatus::Pending),
        ..Default::default()
    }
    .insert(db)
    .await
    .expect("タスクの挿入に失敗");

    scheduled_task_role_syncs::ActiveModel {
        task_id: Set(task.id),
        mode: Set("apply".to_string()),
        message_text_id: Set(Some("role_sync_done".to_string())),
        created_at: Set(Utc::now()),
    }
    .insert(db)
    .await
    .expect("ロール同期タスク詳細の挿入に失敗");

    // Discordへの送信・ロール変更は一切行われないこと
    let mut gateway = MockTestGateway::new();
    gateway.expect_send_message().times(0);
    gateway.expect_add_member_role().times(0);
    gateway.expect_remove_member_role().times(0);
    gateway.expect_list_members().times(0);
    let gateway = Arc::new(gateway);

    let repos = app_state.repositories;
    let facade: SchedulerTaskDispatchFacade<
        SeaOrmBattleRecruitmentsRepository,
        SeaOrmRecruitmentParticipantsRepository,
        SeaOrmGuildMessageTextRepository,
        SeaOrmMessageTextRepository,
    > = SchedulerTaskDispatchFacade::new(
        app_state.system_db.clone(),
        Arc::new(repos.battle_recruitments),
        Arc::new(repos.recruitment_participants),
        app_state.message_service.clone(),
        repos,
    );

    facade
        .dispatch_due_tasks(&gateway)
        .await
        .expect("ディスパッチに失敗");

    // バックグラウンド実行の完了を待つ
    let mut status = TaskExecutionStatus::Running;
    for _ in 0..50 {
        status = scheduled_tasks::Entity::find_by_id(task.id)
            .one(db)
            .await
            .expect("タスク取得に失敗")
            .expect("タスクが存在しない")
            .execution_status;
        if status != TaskExecutionStatus::Running && status != TaskExecutionStatus::Pending {
            break;
        }
        tokio::time::sleep(StdDuration::from_millis(100)).await;
    }

    assert_eq!(status, TaskExecutionStatus::Failed);
}
