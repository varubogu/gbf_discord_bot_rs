use crate::errors::RecruitmentError;
use crate::events::converters::{to_create_action_row, to_create_embed};
use crate::events::helpers::get_message_or_key_from_context;
use crate::facades::recruitment::new_recruit::{
    RecruitmentResult, new_recruitment, update_message_id,
};
use crate::gateway::PoiseDiscordGateway;
use crate::services::message::MessageTextId;
use crate::types::{AppError, PoiseContext, Result};
use crate::utils::discord_helper;
use poise::serenity_prelude::ReactionType;
use poise::serenity_prelude::all::{ChannelId, MessageId};
use std::collections::HashMap;
use std::sync::Arc;

/// 募集作成コマンドの入力値
pub(super) struct RecruitNewInput {
    pub quest: String,
    pub event_date: String,
    pub battle_style: Option<i32>,
    pub dismissal_times: Option<String>,
    /// ボタン版は true、リアクション版は false
    pub use_buttons: bool,
}

/// 募集を作成し、投稿・リアクション付与・実行者への応答までを行う
pub(super) async fn create_recruitment(
    ctx: PoiseContext<'_>,
    input: RecruitNewInput,
) -> Result<()> {
    ctx.defer().await?;

    let guild_id = ctx
        .guild_id()
        .ok_or_else(|| AppError::from(RecruitmentError::GuildOnly))?
        .get();
    let gateway = PoiseDiscordGateway::new(Arc::clone(&ctx.serenity_context().http));

    let result = new_recruitment(
        &ctx.data().app_state,
        &gateway,
        guild_id,
        ctx.channel_id().get(),
        &input.quest,
        input.battle_style,
        Some(input.event_date),
        input.use_buttons,
        input.dismissal_times,
        ctx.author().id.get(),
    )
    .await?;

    let message_id = match result.posted_message_id {
        Some(message_id) => {
            // 募集はマルチ募集チャンネルに投稿済みのため、実行したチャンネルにはリンクを返す
            reply_posted_link(&ctx, guild_id, result.channel_id, message_id).await?;
            message_id
        }
        None => reply_recruitment(&ctx, guild_id, &result).await?,
    };

    add_recruitment_reactions(&ctx, &result, message_id).await
}

/// 募集投稿そのものをコマンドの応答として送信し、メッセージIDを保存する
async fn reply_recruitment(
    ctx: &PoiseContext<'_>,
    guild_id: u64,
    result: &RecruitmentResult,
) -> Result<u64> {
    let reply = poise::CreateReply::default()
        .content(&result.message_content)
        .embed(to_create_embed(&result.embed_content))
        .components(result.components.iter().map(to_create_action_row).collect());

    let message_id = ctx.send(reply).await?.message().await?.id.get();
    update_message_id(
        &ctx.data().app_state,
        guild_id,
        result.recruitment_id,
        message_id,
    )
    .await?;

    Ok(message_id)
}

/// マルチ募集チャンネルに投稿した募集へのリンクを返す
async fn reply_posted_link(
    ctx: &PoiseContext<'_>,
    guild_id: u64,
    channel_id: u64,
    message_id: u64,
) -> Result<()> {
    let params = HashMap::from([
        ("channel_id".to_string(), channel_id.to_string()),
        (
            "message_url".to_string(),
            format!("https://discord.com/channels/{guild_id}/{channel_id}/{message_id}"),
        ),
    ]);
    let message = get_message_or_key_from_context(
        ctx,
        ctx.data().app_state.message_service(),
        MessageTextId::RecruitmentCommandNewPosted,
        params,
    )
    .await;

    ctx.say(message).await?;
    Ok(())
}

/// 募集投稿にリアクションを付与する（リアクション版のみ）
async fn add_recruitment_reactions(
    ctx: &PoiseContext<'_>,
    result: &RecruitmentResult,
    message_id: u64,
) -> Result<()> {
    if result.reaction_emojis.is_empty() {
        return Ok(());
    }

    let reactions: Vec<ReactionType> = result
        .reaction_emojis
        .iter()
        .map(|emoji| ReactionType::Unicode(emoji.clone()))
        .collect();

    discord_helper::add_reactions(
        ctx.serenity_context(),
        ChannelId::new(result.channel_id),
        MessageId::new(message_id),
        &reactions,
    )
    .await
    .map_err(|e| {
        AppError::from(RecruitmentError::Message {
            message: format!("リアクション追加に失敗しました: {e}"),
        })
    })
}
