//! ギルド単位のロール同期排他制御
//!
//! 同一guildでロール同期が同時に走ると、差分計算と反映が競合するため、
//! プロセス内で同一guildの同期は同時に1つまでとする。

use std::collections::HashSet;
use std::sync::{LazyLock, Mutex};

static RUNNING_GUILDS: LazyLock<Mutex<HashSet<i64>>> = LazyLock::new(|| Mutex::new(HashSet::new()));

/// ロール同期の実行権（ドロップ時に解放される）
#[derive(Debug)]
pub struct RoleSyncGuildLock {
    guild_id: i64,
}

impl RoleSyncGuildLock {
    /// 実行権の取得を試みる（実行中の場合はNone）
    pub fn try_acquire(guild_id: i64) -> Option<Self> {
        let mut running = RUNNING_GUILDS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if running.insert(guild_id) {
            Some(Self { guild_id })
        } else {
            None
        }
    }
}

impl Drop for RoleSyncGuildLock {
    fn drop(&mut self) {
        let mut running = RUNNING_GUILDS
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        running.remove(&self.guild_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_is_exclusive_per_guild_and_released_on_drop() {
        let guild_a = 9_000_000_000_000_001;
        let guild_b = 9_000_000_000_000_002;

        let lock_a = RoleSyncGuildLock::try_acquire(guild_a).expect("初回は取得できる");
        assert!(RoleSyncGuildLock::try_acquire(guild_a).is_none());
        // 他guildには影響しない
        let lock_b = RoleSyncGuildLock::try_acquire(guild_b);
        assert!(lock_b.is_some());

        drop(lock_a);
        assert!(RoleSyncGuildLock::try_acquire(guild_a).is_some());
    }
}
