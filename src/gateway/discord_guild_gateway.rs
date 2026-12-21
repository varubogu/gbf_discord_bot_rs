//! Discordギルド操作Gatewayトレイト

use async_trait::async_trait;

use crate::errors::GatewayError;
use crate::types::discord::{
    DiscordGuildId, DiscordRoleId, DiscordUserId, GuildEmoji, GuildMember, GuildMemberSummary,
    GuildRole,
};

/// Discordギルド操作を抽象化するトレイト
///
/// ギルド情報、メンバー、ロール、絵文字の取得を提供する。
/// ビジネスロジック層はこのトレイトを通じてギルド情報を取得する。
#[async_trait]
pub trait DiscordGuildGateway: Send + Sync {
    /// ギルドメンバーを取得する
    ///
    /// # Arguments
    ///
    /// * `guild_id` - ギルドID
    /// * `user_id` - ユーザーID
    ///
    /// # Returns
    ///
    /// ギルドメンバー情報
    async fn get_member(
        &self,
        guild_id: DiscordGuildId,
        user_id: DiscordUserId,
    ) -> Result<GuildMember, GatewayError>;

    /// ギルドロール一覧を取得する
    ///
    /// # Arguments
    ///
    /// * `guild_id` - ギルドID
    ///
    /// # Returns
    ///
    /// ギルドロール一覧
    async fn get_roles(&self, guild_id: DiscordGuildId) -> Result<Vec<GuildRole>, GatewayError>;

    /// ギルド絵文字一覧を取得する
    ///
    /// # Arguments
    ///
    /// * `guild_id` - ギルドID
    ///
    /// # Returns
    ///
    /// ギルド絵文字一覧
    async fn get_emojis(&self, guild_id: DiscordGuildId) -> Result<Vec<GuildEmoji>, GatewayError>;

    /// ギルドの全メンバーを取得する
    ///
    /// Server Members Intent が有効である必要がある。
    async fn list_members(
        &self,
        guild_id: DiscordGuildId,
    ) -> Result<Vec<GuildMemberSummary>, GatewayError>;

    /// bot自身のギルドメンバー情報を取得する
    async fn get_current_member(
        &self,
        guild_id: DiscordGuildId,
    ) -> Result<GuildMember, GatewayError>;

    /// メンバーにロールを付与する
    async fn add_member_role(
        &self,
        guild_id: DiscordGuildId,
        user_id: DiscordUserId,
        role_id: DiscordRoleId,
        audit_log_reason: Option<String>,
    ) -> Result<(), GatewayError>;

    /// メンバーからロールを剥奪する
    async fn remove_member_role(
        &self,
        guild_id: DiscordGuildId,
        user_id: DiscordUserId,
        role_id: DiscordRoleId,
        audit_log_reason: Option<String>,
    ) -> Result<(), GatewayError>;
}
