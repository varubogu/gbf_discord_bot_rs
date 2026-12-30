use crate::types::{PoiseContext, Result};

use super::super::autocomplete::{battle_style_auto_complete, quest_auto_complete};
use super::recruit_new_common::{RecruitNewInput, create_recruitment};

#[poise::command(
    slash_command,
    name_localized("ja", "マルチバトル募集2"),
    description_localized("ja", "マルチバトル募集を作成します（ボタン版）")
)]
pub async fn recruit_new_v2(
    ctx: PoiseContext<'_>,

    #[autocomplete = "quest_auto_complete"]
    #[name_localized("ja", "クエスト名")]
    #[description = "quest name or alias"]
    #[description_localized("ja", "クエスト名またはクエスト別名")]
    quest: String,

    #[name_localized("ja", "クエスト出発日時")]
    #[description = "Quest departure date and time"]
    #[description_localized("ja", "クエスト出発日時")]
    event_date: String,

    #[autocomplete = "battle_style_auto_complete"]
    #[name_localized("ja", "マルチ攻略方法")]
    #[description = "battle style"]
    #[description_localized("ja", "マルチ攻略方法（未指定の場合はクエストのデフォルト値を使用）")]
    battle_style: Option<i32>,

    #[name_localized("ja", "解散時刻")]
    #[description = "dismissal times (comma-separated, max 3)"]
    #[description_localized("ja", "解散時刻（カンマ区切り、最大3つ。例: 1時間前, 21:00, 2日前）")]
    dismissal_times: Option<String>,
) -> Result<()> {
    create_recruitment(
        ctx,
        RecruitNewInput {
            quest,
            event_date,
            battle_style,
            dismissal_times,
            use_buttons: true,
        },
    )
    .await
}
