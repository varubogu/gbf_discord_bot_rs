//! ロール同期の差分計算
//!
//! 団員表・ロール設定・Discordの現状から、付与・剥奪の差分を計算する。
//! DBやDiscordには依存しない純粋なロジックとして実装し、単体テストで仕様を担保する。

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::types::discord::{DiscordGuildId, DiscordRoleId, DiscordUserId};

/// 団員表の1行
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleSyncMemberRow {
    /// 報告用の行ラベル（表示名、未設定時は行番号）
    pub label: String,
    /// DiscordユーザーID（セル内の生文字列）
    pub discord_user_ids: Option<String>,
    /// 所属団キー
    pub crew_key: Option<String>,
    /// 役職キー
    pub position_key: Option<String>,
}

/// ロール設定の1行
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleSyncMappingRow {
    /// 対象の所属団キー（Noneはすべて）
    pub crew_key: Option<String>,
    /// 対象の役職キー（Noneはすべて）
    pub position_key: Option<String>,
    /// 付与するロールID
    pub role_id: DiscordRoleId,
}

/// 差分計算に必要なギルドロール情報
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleSyncGuildRole {
    pub id: DiscordRoleId,
    pub name: String,
    pub position: i32,
    /// 連携サービス管理ロールか
    pub managed: bool,
}

/// 差分計算に必要なギルドメンバー情報
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleSyncGuildMember {
    pub user_id: DiscordUserId,
    pub display_name: String,
    pub roles: Vec<DiscordRoleId>,
    pub is_bot: bool,
}

/// Discord側の現状
#[derive(Debug, Clone)]
pub struct RoleSyncGuildState {
    pub guild_id: DiscordGuildId,
    pub roles: Vec<RoleSyncGuildRole>,
    pub members: Vec<RoleSyncGuildMember>,
    /// botが持つロールの最上位ポジション
    pub bot_highest_role_position: i32,
}

/// 1メンバー分のロール変更
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberRoleChange {
    pub user_id: DiscordUserId,
    pub display_name: String,
    pub add: Vec<DiscordRoleId>,
    pub remove: Vec<DiscordRoleId>,
}

/// 同期全体を中止しない警告
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoleSyncWarning {
    /// DiscordユーザーIDが空の行
    EmptyUserIds { row: String },
    /// DiscordユーザーIDの形式が不正
    InvalidUserId { row: String, value: String },
    /// 団員表に載っているがギルドに参加していない
    UserNotInGuild { row: String, user_id: DiscordUserId },
}

/// ロールを操作できない理由
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnmanageableRoleReason {
    /// @everyone ロール
    Everyone,
    /// 連携サービス管理ロール
    Integration,
    /// botの最上位ロール以上
    AboveBot,
}

/// 同期全体を中止する理由
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RoleSyncAbortReason {
    /// ロール設定が0件
    EmptyMappings,
    /// 団員表が0件
    EmptyMembers,
    /// ロール設定にある所属団の団員が0人
    CrewWithoutMembers { crew_key: String },
    /// ロールがギルドに存在しない
    RoleNotFound { role_id: DiscordRoleId },
    /// ロールをbotが操作できない
    RoleNotManageable {
        role_id: DiscordRoleId,
        role_name: String,
        reason: UnmanageableRoleReason,
    },
}

/// 差分計算結果
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoleSyncPlan {
    /// 変更のあるメンバーのみ（ユーザーID昇順）
    pub changes: Vec<MemberRoleChange>,
    pub warnings: Vec<RoleSyncWarning>,
    /// ロールID→ロール名（報告用）
    pub role_names: BTreeMap<DiscordRoleId, String>,
}

impl RoleSyncPlan {
    /// 付与件数
    pub fn add_count(&self) -> usize {
        self.changes.iter().map(|c| c.add.len()).sum()
    }

    /// 剥奪件数
    pub fn remove_count(&self) -> usize {
        self.changes.iter().map(|c| c.remove.len()).sum()
    }

    /// 変更がないか
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

/// セル内のDiscordユーザーID文字列を分解する
///
/// 改行を正とし、カンマ・空白も区切りとして扱う。
/// 戻り値は（有効なID一覧, 不正な値一覧）。
pub fn parse_discord_user_ids(raw: &str) -> (Vec<DiscordUserId>, Vec<String>) {
    let mut ids = Vec::new();
    let mut invalid = Vec::new();

    for token in raw
        .split(|c: char| c == ',' || c == '、' || c.is_whitespace())
        .map(str::trim)
        .filter(|t| !t.is_empty())
    {
        match parse_snowflake(token) {
            Some(id) => {
                let id = DiscordUserId::new(id);
                if !ids.contains(&id) {
                    ids.push(id);
                }
            }
            None => invalid.push(token.to_string()),
        }
    }

    (ids, invalid)
}

/// Discordのスノーフレークとして妥当な数値か判定して変換する
fn parse_snowflake(token: &str) -> Option<u64> {
    // Discord IDは17〜20桁の数字
    if !(17..=20).contains(&token.len()) || !token.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    token.parse::<u64>().ok().filter(|id| *id > 0)
}

/// キーの正規化（前後空白を除去し、空文字はNoneとする）
fn normalize_key(key: Option<&str>) -> Option<&str> {
    key.map(str::trim).filter(|k| !k.is_empty())
}

/// ロール設定行が団員表行に一致するか
///
/// ロール設定側の空欄でない列すべてが一致する場合に一致とする。
fn mapping_matches(mapping: &RoleSyncMappingRow, member: &RoleSyncMemberRow) -> bool {
    let crew_ok = match normalize_key(mapping.crew_key.as_deref()) {
        Some(crew) => normalize_key(member.crew_key.as_deref()) == Some(crew),
        None => true,
    };
    let position_ok = match normalize_key(mapping.position_key.as_deref()) {
        Some(position) => normalize_key(member.position_key.as_deref()) == Some(position),
        None => true,
    };
    crew_ok && position_ok
}

/// 管理対象ロールの検証
fn validate_managed_roles(
    managed_role_ids: &BTreeSet<DiscordRoleId>,
    state: &RoleSyncGuildState,
) -> Result<BTreeMap<DiscordRoleId, String>, RoleSyncAbortReason> {
    let roles_by_id: HashMap<DiscordRoleId, &RoleSyncGuildRole> =
        state.roles.iter().map(|r| (r.id, r)).collect();
    let everyone_role_id = DiscordRoleId::new(state.guild_id.get());

    let mut role_names = BTreeMap::new();
    for role_id in managed_role_ids {
        let Some(role) = roles_by_id.get(role_id) else {
            return Err(RoleSyncAbortReason::RoleNotFound { role_id: *role_id });
        };

        let reason = if *role_id == everyone_role_id {
            Some(UnmanageableRoleReason::Everyone)
        } else if role.managed {
            Some(UnmanageableRoleReason::Integration)
        } else if role.position >= state.bot_highest_role_position {
            Some(UnmanageableRoleReason::AboveBot)
        } else {
            None
        };

        if let Some(reason) = reason {
            return Err(RoleSyncAbortReason::RoleNotManageable {
                role_id: *role_id,
                role_name: role.name.clone(),
                reason,
            });
        }

        role_names.insert(*role_id, role.name.clone());
    }

    Ok(role_names)
}

/// ロール同期の差分を計算する
///
/// 検証で中止条件に該当した場合は `Err` を返し、Discordへの変更は一切行わない前提とする。
/// 剥奪件数の上限判定は実行モードに依存するため、呼び出し側で行う。
pub fn plan_role_sync(
    member_rows: &[RoleSyncMemberRow],
    mapping_rows: &[RoleSyncMappingRow],
    state: &RoleSyncGuildState,
) -> Result<RoleSyncPlan, RoleSyncAbortReason> {
    if mapping_rows.is_empty() {
        return Err(RoleSyncAbortReason::EmptyMappings);
    }
    if member_rows.is_empty() {
        return Err(RoleSyncAbortReason::EmptyMembers);
    }

    // 一方の団の取り込みだけが失敗したケースを検知する
    let member_crews: HashSet<&str> = member_rows
        .iter()
        .filter_map(|row| normalize_key(row.crew_key.as_deref()))
        .collect();
    let mapping_crews: BTreeSet<&str> = mapping_rows
        .iter()
        .filter_map(|row| normalize_key(row.crew_key.as_deref()))
        .collect();
    if let Some(crew) = mapping_crews
        .into_iter()
        .find(|crew| !member_crews.contains(crew))
    {
        return Err(RoleSyncAbortReason::CrewWithoutMembers {
            crew_key: crew.to_string(),
        });
    }

    let managed_role_ids: BTreeSet<DiscordRoleId> =
        mapping_rows.iter().map(|row| row.role_id).collect();
    let role_names = validate_managed_roles(&managed_role_ids, state)?;

    let mut warnings = Vec::new();
    let guild_member_ids: HashSet<DiscordUserId> =
        state.members.iter().map(|m| m.user_id).collect();

    // あるべきロール（ユーザーID → ロール集合）
    let mut desired: HashMap<DiscordUserId, BTreeSet<DiscordRoleId>> = HashMap::new();
    for row in member_rows {
        let raw = row.discord_user_ids.as_deref().unwrap_or("");
        let (user_ids, invalid) = parse_discord_user_ids(raw);

        for value in invalid {
            warnings.push(RoleSyncWarning::InvalidUserId {
                row: row.label.clone(),
                value,
            });
        }

        if user_ids.is_empty() {
            if raw.trim().is_empty() {
                warnings.push(RoleSyncWarning::EmptyUserIds {
                    row: row.label.clone(),
                });
            }
            continue;
        }

        let roles: BTreeSet<DiscordRoleId> = mapping_rows
            .iter()
            .filter(|mapping| mapping_matches(mapping, row))
            .map(|mapping| mapping.role_id)
            .collect();

        for user_id in user_ids {
            if !guild_member_ids.contains(&user_id) {
                warnings.push(RoleSyncWarning::UserNotInGuild {
                    row: row.label.clone(),
                    user_id,
                });
                continue;
            }
            desired.entry(user_id).or_default().extend(roles.iter());
        }
    }

    let mut changes = Vec::new();
    for member in &state.members {
        if member.is_bot {
            continue;
        }

        let current: BTreeSet<DiscordRoleId> = member
            .roles
            .iter()
            .filter(|role| managed_role_ids.contains(role))
            .copied()
            .collect();
        let empty = BTreeSet::new();
        let wanted = desired.get(&member.user_id).unwrap_or(&empty);

        let add: Vec<DiscordRoleId> = wanted.difference(&current).copied().collect();
        let remove: Vec<DiscordRoleId> = current.difference(wanted).copied().collect();

        if !add.is_empty() || !remove.is_empty() {
            changes.push(MemberRoleChange {
                user_id: member.user_id,
                display_name: member.display_name.clone(),
                add,
                remove,
            });
        }
    }
    changes.sort_by_key(|c| c.user_id.get());

    Ok(RoleSyncPlan {
        changes,
        warnings,
        role_names,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const GUILD: u64 = 100_000_000_000_000_000;
    const ROLE_MEMBER: u64 = 200_000_000_000_000_001;
    const ROLE_CREW_A: u64 = 200_000_000_000_000_002;
    const ROLE_CREW_B: u64 = 200_000_000_000_000_003;
    const ROLE_LEADER: u64 = 200_000_000_000_000_004;
    const ROLE_UNMANAGED: u64 = 200_000_000_000_000_005;
    const USER_1: u64 = 300_000_000_000_000_001;
    const USER_2: u64 = 300_000_000_000_000_002;
    const USER_3: u64 = 300_000_000_000_000_003;
    const USER_BOT: u64 = 300_000_000_000_000_009;

    fn role(id: u64, position: i32) -> RoleSyncGuildRole {
        RoleSyncGuildRole {
            id: DiscordRoleId::new(id),
            name: format!("role{id}"),
            position,
            managed: false,
        }
    }

    fn member(id: u64, roles: &[u64]) -> RoleSyncGuildMember {
        RoleSyncGuildMember {
            user_id: DiscordUserId::new(id),
            display_name: format!("user{id}"),
            roles: roles.iter().map(|r| DiscordRoleId::new(*r)).collect(),
            is_bot: false,
        }
    }

    fn row(ids: &str, crew: Option<&str>, position: Option<&str>) -> RoleSyncMemberRow {
        RoleSyncMemberRow {
            label: format!("row:{ids}"),
            discord_user_ids: Some(ids.to_string()),
            crew_key: crew.map(str::to_string),
            position_key: position.map(str::to_string),
        }
    }

    fn mapping(crew: Option<&str>, position: Option<&str>, role_id: u64) -> RoleSyncMappingRow {
        RoleSyncMappingRow {
            crew_key: crew.map(str::to_string),
            position_key: position.map(str::to_string),
            role_id: DiscordRoleId::new(role_id),
        }
    }

    fn state(members: Vec<RoleSyncGuildMember>) -> RoleSyncGuildState {
        RoleSyncGuildState {
            guild_id: DiscordGuildId::new(GUILD),
            roles: vec![
                role(GUILD, 0),
                role(ROLE_MEMBER, 1),
                role(ROLE_CREW_A, 2),
                role(ROLE_CREW_B, 3),
                role(ROLE_LEADER, 4),
                role(ROLE_UNMANAGED, 5),
            ],
            members,
            bot_highest_role_position: 10,
        }
    }

    fn two_crew_mappings() -> Vec<RoleSyncMappingRow> {
        vec![
            mapping(None, None, ROLE_MEMBER),
            mapping(Some("A"), None, ROLE_CREW_A),
            mapping(Some("B"), None, ROLE_CREW_B),
            mapping(None, Some("leader"), ROLE_LEADER),
        ]
    }

    fn change_for(plan: &RoleSyncPlan, user: u64) -> Option<&MemberRoleChange> {
        plan.changes.iter().find(|c| c.user_id.get() == user)
    }

    fn ids(values: &[u64]) -> Vec<DiscordRoleId> {
        values.iter().map(|v| DiscordRoleId::new(*v)).collect()
    }

    #[test]
    fn parse_discord_user_ids_accepts_newline_comma_and_space() {
        let raw = format!("{USER_1}\n{USER_2}, {USER_3}  {USER_1}");
        let (ids, invalid) = parse_discord_user_ids(&raw);
        assert_eq!(
            ids,
            vec![
                DiscordUserId::new(USER_1),
                DiscordUserId::new(USER_2),
                DiscordUserId::new(USER_3)
            ]
        );
        assert!(invalid.is_empty());
    }

    #[test]
    fn parse_discord_user_ids_reports_invalid_tokens() {
        let raw = format!("{USER_1}\nabc\n1.23457E+17\n123");
        let (ids, invalid) = parse_discord_user_ids(&raw);
        assert_eq!(ids, vec![DiscordUserId::new(USER_1)]);
        assert_eq!(invalid, vec!["abc", "1.23457E+17", "123"]);
    }

    #[test]
    fn grants_roles_by_crew_and_position() {
        let members = vec![
            row(&USER_1.to_string(), Some("A"), Some("leader")),
            row(&USER_2.to_string(), Some("B"), Some("member")),
        ];
        let state = state(vec![member(USER_1, &[]), member(USER_2, &[])]);

        let plan = plan_role_sync(&members, &two_crew_mappings(), &state).unwrap();

        assert_eq!(
            change_for(&plan, USER_1).unwrap().add,
            ids(&[ROLE_MEMBER, ROLE_CREW_A, ROLE_LEADER])
        );
        assert_eq!(
            change_for(&plan, USER_2).unwrap().add,
            ids(&[ROLE_MEMBER, ROLE_CREW_B])
        );
        assert_eq!(plan.add_count(), 5);
        assert_eq!(plan.remove_count(), 0);
    }

    #[test]
    fn combined_crew_and_position_mapping_requires_both() {
        let mappings = vec![
            mapping(Some("A"), None, ROLE_CREW_A),
            mapping(Some("B"), None, ROLE_CREW_B),
            mapping(Some("A"), Some("leader"), ROLE_LEADER),
        ];
        let members = vec![
            row(&USER_1.to_string(), Some("A"), Some("leader")),
            row(&USER_2.to_string(), Some("B"), Some("leader")),
        ];
        let state = state(vec![member(USER_1, &[]), member(USER_2, &[])]);

        let plan = plan_role_sync(&members, &mappings, &state).unwrap();

        assert_eq!(
            change_for(&plan, USER_1).unwrap().add,
            ids(&[ROLE_CREW_A, ROLE_LEADER])
        );
        assert_eq!(change_for(&plan, USER_2).unwrap().add, ids(&[ROLE_CREW_B]));
    }

    #[test]
    fn removes_managed_roles_from_members_not_listed() {
        let members = vec![
            row(&USER_1.to_string(), Some("A"), None),
            row(&USER_3.to_string(), Some("B"), None),
        ];
        // USER_2 は団員表にいない（脱退）。管理対象外ロールは残す
        let state = state(vec![
            member(USER_1, &[ROLE_MEMBER, ROLE_CREW_A]),
            member(USER_2, &[ROLE_MEMBER, ROLE_CREW_B, ROLE_UNMANAGED]),
            member(USER_3, &[ROLE_MEMBER, ROLE_CREW_B]),
        ]);

        let plan = plan_role_sync(&members, &two_crew_mappings(), &state).unwrap();

        assert!(change_for(&plan, USER_1).is_none());
        let removed = change_for(&plan, USER_2).unwrap();
        assert!(removed.add.is_empty());
        assert_eq!(removed.remove, ids(&[ROLE_MEMBER, ROLE_CREW_B]));
    }

    #[test]
    fn moving_between_crews_swaps_crew_role() {
        let members = vec![
            row(&USER_1.to_string(), Some("B"), None),
            row(&USER_2.to_string(), Some("A"), None),
        ];
        let state = state(vec![
            member(USER_1, &[ROLE_MEMBER, ROLE_CREW_A]),
            member(USER_2, &[ROLE_MEMBER, ROLE_CREW_A]),
        ]);

        let plan = plan_role_sync(&members, &two_crew_mappings(), &state).unwrap();

        let moved = change_for(&plan, USER_1).unwrap();
        assert_eq!(moved.add, ids(&[ROLE_CREW_B]));
        assert_eq!(moved.remove, ids(&[ROLE_CREW_A]));
    }

    #[test]
    fn multiple_accounts_in_one_cell_receive_same_roles() {
        let members = vec![
            row(&format!("{USER_1}\n{USER_2}"), Some("A"), None),
            row(&USER_3.to_string(), Some("B"), None),
        ];
        let state = state(vec![
            member(USER_1, &[]),
            member(USER_2, &[]),
            member(USER_3, &[]),
        ]);

        let plan = plan_role_sync(&members, &two_crew_mappings(), &state).unwrap();

        assert_eq!(
            change_for(&plan, USER_1).unwrap().add,
            ids(&[ROLE_MEMBER, ROLE_CREW_A])
        );
        assert_eq!(
            change_for(&plan, USER_2).unwrap().add,
            ids(&[ROLE_MEMBER, ROLE_CREW_A])
        );
    }

    #[test]
    fn duplicate_user_across_rows_gets_union() {
        let members = vec![
            row(&USER_1.to_string(), Some("A"), None),
            row(&USER_1.to_string(), Some("B"), None),
        ];
        let state = state(vec![member(USER_1, &[])]);

        let plan = plan_role_sync(&members, &two_crew_mappings(), &state).unwrap();

        assert_eq!(
            change_for(&plan, USER_1).unwrap().add,
            ids(&[ROLE_MEMBER, ROLE_CREW_A, ROLE_CREW_B])
        );
    }

    #[test]
    fn bots_are_excluded() {
        let members = vec![row(&USER_1.to_string(), None, None)];
        let mut bot = member(USER_BOT, &[ROLE_MEMBER]);
        bot.is_bot = true;
        let state = state(vec![member(USER_1, &[ROLE_MEMBER]), bot]);

        let plan = plan_role_sync(&members, &[mapping(None, None, ROLE_MEMBER)], &state).unwrap();

        assert!(plan.is_empty());
    }

    #[test]
    fn warnings_do_not_abort() {
        let members = vec![
            RoleSyncMemberRow {
                label: "empty".to_string(),
                discord_user_ids: None,
                crew_key: None,
                position_key: None,
            },
            row("not-an-id", None, None),
            row(&USER_3.to_string(), None, None),
            row(&USER_1.to_string(), None, None),
        ];
        let state = state(vec![member(USER_1, &[])]);

        let plan = plan_role_sync(&members, &[mapping(None, None, ROLE_MEMBER)], &state).unwrap();

        assert_eq!(plan.add_count(), 1);
        assert_eq!(
            plan.warnings,
            vec![
                RoleSyncWarning::EmptyUserIds {
                    row: "empty".to_string()
                },
                RoleSyncWarning::InvalidUserId {
                    row: "row:not-an-id".to_string(),
                    value: "not-an-id".to_string()
                },
                RoleSyncWarning::UserNotInGuild {
                    row: format!("row:{USER_3}"),
                    user_id: DiscordUserId::new(USER_3)
                },
            ]
        );
    }

    #[test]
    fn aborts_when_mappings_or_members_are_empty() {
        let state = state(vec![member(USER_1, &[ROLE_MEMBER])]);
        let members = vec![row(&USER_1.to_string(), None, None)];

        assert_eq!(
            plan_role_sync(&members, &[], &state),
            Err(RoleSyncAbortReason::EmptyMappings)
        );
        assert_eq!(
            plan_role_sync(&[], &[mapping(None, None, ROLE_MEMBER)], &state),
            Err(RoleSyncAbortReason::EmptyMembers)
        );
    }

    #[test]
    fn aborts_when_a_crew_has_no_members() {
        // B団の取り込みだけが失敗したケース
        let members = vec![row(&USER_1.to_string(), Some("A"), None)];
        let state = state(vec![
            member(USER_1, &[ROLE_MEMBER, ROLE_CREW_A]),
            member(USER_2, &[ROLE_MEMBER, ROLE_CREW_B]),
        ]);

        assert_eq!(
            plan_role_sync(&members, &two_crew_mappings(), &state),
            Err(RoleSyncAbortReason::CrewWithoutMembers {
                crew_key: "B".to_string()
            })
        );
    }

    #[test]
    fn aborts_when_role_is_missing_or_unmanageable() {
        let members = vec![row(&USER_1.to_string(), None, None)];
        let base = state(vec![member(USER_1, &[])]);

        let missing = 200_000_000_000_000_099;
        assert_eq!(
            plan_role_sync(&members, &[mapping(None, None, missing)], &base),
            Err(RoleSyncAbortReason::RoleNotFound {
                role_id: DiscordRoleId::new(missing)
            })
        );

        assert!(matches!(
            plan_role_sync(&members, &[mapping(None, None, GUILD)], &base),
            Err(RoleSyncAbortReason::RoleNotManageable {
                reason: UnmanageableRoleReason::Everyone,
                ..
            })
        ));

        let mut integration = base.clone();
        integration.roles[1].managed = true;
        assert!(matches!(
            plan_role_sync(&members, &[mapping(None, None, ROLE_MEMBER)], &integration),
            Err(RoleSyncAbortReason::RoleNotManageable {
                reason: UnmanageableRoleReason::Integration,
                ..
            })
        ));

        let mut above = base.clone();
        above.bot_highest_role_position = 1;
        assert!(matches!(
            plan_role_sync(&members, &[mapping(None, None, ROLE_MEMBER)], &above),
            Err(RoleSyncAbortReason::RoleNotManageable {
                reason: UnmanageableRoleReason::AboveBot,
                ..
            })
        ));
    }

    #[test]
    fn keys_are_trimmed_and_blank_means_any() {
        let members = vec![row(&USER_1.to_string(), Some(" A "), Some(""))];
        let mappings = vec![
            mapping(Some("A"), Some("  "), ROLE_CREW_A),
            mapping(None, Some("leader"), ROLE_LEADER),
        ];
        let state = state(vec![member(USER_1, &[])]);

        let plan = plan_role_sync(&members, &mappings, &state).unwrap();

        assert_eq!(change_for(&plan, USER_1).unwrap().add, ids(&[ROLE_CREW_A]));
    }
}
