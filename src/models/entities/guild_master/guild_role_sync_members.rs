use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// ロール同期用の団員表（guildスプレッドシート「団員表」の取り込み結果）
#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(schema_name = "guild_master", table_name = "guild_role_sync_members")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub guild_id: i64,
    /// DiscordユーザーID（改行・カンマ・空白区切りで複数指定可）
    pub discord_user_ids: Option<String>,
    /// 所属団キー（単一団のguildでは空）
    pub crew_key: Option<String>,
    /// 役職キー
    pub position_key: Option<String>,
    /// 表示用の名前（照合には使用しない）
    pub member_name: Option<String>,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::guilds::Entity",
        from = "Column::GuildId",
        to = "super::guilds::Column::GuildId"
    )]
    Guild,
}

impl Related<super::guilds::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Guild.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
