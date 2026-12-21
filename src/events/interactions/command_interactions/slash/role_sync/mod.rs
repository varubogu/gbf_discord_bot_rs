//! ロール同期コマンド
//!
//! gbf_bot_controlロール保持者が、guildスプレッドシートの団員表・ロール設定に基づく
//! ロール同期を手動で実行する。自動実行と同じ検証を行うが、剥奪件数の上限は適用しない。

use crate::events::helpers::get_message_from_context;
use crate::events::permission::check_bot_control_role;
use crate::facades::role_sync::RoleSyncFacade;
use crate::gateway::r#impl::poise_discord_gateway::PoiseDiscordGateway;
use crate::services::message::MessageTextId;
use crate::services::schedule::RoleSyncMode;
use crate::types::{PoiseContext, Result};
use std::collections::HashMap;
use std::sync::Arc;
use tracing::info;

/// ロール同期の差分を確認する（Discordは変更しない）
#[poise::command(
    slash_command,
    guild_only,
    check = "check_bot_control_role",
    ephemeral = true,
    name_localized("ja", "ロール同期プレビュー"),
    description_localized("ja", "団員表とロール設定に基づくロール変更の予定を確認")
)]
pub async fn role_sync_preview(ctx: PoiseContext<'_>) -> Result<()> {
    run_role_sync(ctx, RoleSyncMode::Preview).await
}

/// ロール同期を実行する
#[poise::command(
    slash_command,
    guild_only,
    check = "check_bot_control_role",
    ephemeral = true,
    name_localized("ja", "ロール同期実行"),
    description_localized("ja", "団員表とロール設定に基づいてロールを付与・剥奪")
)]
pub async fn role_sync_apply(ctx: PoiseContext<'_>) -> Result<()> {
    run_role_sync(ctx, RoleSyncMode::Apply).await
}

async fn run_role_sync(ctx: PoiseContext<'_>, mode: RoleSyncMode) -> Result<()> {
    // スプレッドシート読み込みとロール反映に時間がかかるため即座にdeferする
    ctx.defer_ephemeral().await?;

    let message_service = ctx.data().app_state.message_service();

    let Some(guild_id) = ctx.guild_id().map(|id| id.get() as i64) else {
        let message = get_message_from_context(
            &ctx,
            message_service,
            MessageTextId::ErrorsGuildOnly,
            HashMap::new(),
        )
        .await
        .unwrap_or_else(|_| MessageTextId::ErrorsGuildOnly.as_str().to_string());
        ctx.say(message).await?;
        return Ok(());
    };

    info!(
        user_id = %ctx.author().id,
        guild_id,
        mode = mode.as_str(),
        "ロール同期コマンドを実行します"
    );

    let running = get_message_from_context(
        &ctx,
        message_service,
        MessageTextId::RoleSyncCommandRunning,
        HashMap::new(),
    )
    .await
    .unwrap_or_else(|_| MessageTextId::RoleSyncCommandRunning.as_str().to_string());
    let reply = ctx.say(running).await?;

    let app_state = &ctx.data().app_state;
    let gateway = Arc::new(PoiseDiscordGateway::new(Arc::clone(
        &ctx.serenity_context().http,
    )));
    let facade = RoleSyncFacade::new(
        app_state.guild_db().clone(),
        gateway,
        app_state.repositories,
    );

    let outcome = facade.run_manual(guild_id, mode).await;

    reply
        .edit(ctx, poise::CreateReply::default().content(outcome.report))
        .await?;
    Ok(())
}
