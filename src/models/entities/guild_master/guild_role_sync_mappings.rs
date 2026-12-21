use sea_orm::entity::prelude::*;
use serde::{Deserialize, Serialize};

/// ロール同期用のロール設定（guildスプレッドシート「ロール設定」の取り込み結果）
#[derive(Clone, Debug, PartialEq, DeriveEntityModel, Serialize, Deserialize)]
#[sea_orm(schema_name = "guild_master", table_name = "guild_role_sync_mappings")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i32,
    pub guild_id: i64,
    /// 対象の所属団キー（空はすべての所属団）
    pub crew_key: Option<String>,
    /// 対象の役職キー（空はすべての役職）
    pub position_key: Option<String>,
    /// 付与するDiscordロールID
    pub discord_role_id: i64,
    /// 説明（プログラムでは未使用）
    pub description: Option<String>,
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
