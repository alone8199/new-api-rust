//! 会话仓储。
//!
//! 一次登录写一行；refresh 只更新 `last_active_at`，不换 `sid`
//! （换 sid 会让所有标签页的会话同步逻辑误判为「登录了另一个账号」）。

use nac_core::error::Result;
use nac_core::model::UserSession;
use nac_core::types::now_ts;
use sqlx::any::AnyRow;

use super::{get_i64, get_str, Store};

fn map_session(row: &AnyRow) -> Result<UserSession> {
    Ok(UserSession {
        id: get_i64(row, "id")?,
        sid: get_str(row, "sid")?,
        user_id: get_i64(row, "user_id")?,
        token_hash: get_str(row, "token_hash")?,
        login_method: get_str(row, "login_method")?,
        ip: get_str(row, "ip")?,
        user_agent: get_str(row, "user_agent")?,
        created_at: get_i64(row, "created_at")?,
        last_active_at: get_i64(row, "last_active_at")?,
        expires_at: get_i64(row, "expires_at")?,
        revoked: get_i64(row, "revoked")?,
    })
}

impl Store {
    /// 新建会话，返回自增主键。
    pub async fn create_session(&self, s: &UserSession) -> Result<i64> {
        let r = sqlx::query(
            "INSERT INTO user_sessions (sid, user_id, token_hash, login_method, ip, user_agent, \
             created_at, last_active_at, expires_at, revoked) VALUES (?,?,?,?,?,?,?,?,?,0)",
        )
        .bind(&s.sid)
        .bind(s.user_id)
        .bind(&s.token_hash)
        .bind(&s.login_method)
        .bind(&s.ip)
        .bind(&s.user_agent)
        .bind(s.created_at)
        .bind(s.last_active_at)
        .bind(s.expires_at)
        .execute(self.db().pool())
        .await
        .map_err(|e| self.db_err("create_session", e))?;
        Ok(r.last_insert_id().unwrap_or(0) as i64)
    }

    /// 按 `sid` 查会话。refresh 与「退出指定设备」都走这里。
    pub async fn find_session_by_sid(&self, sid: &str) -> Result<Option<UserSession>> {
        let row = sqlx::query("SELECT * FROM user_sessions WHERE sid = ?")
            .bind(sid)
            .fetch_optional(self.db().pool())
            .await
            .map_err(|e| self.db_err("find_session_by_sid", e))?;
        match row {
            Some(r) => Ok(Some(map_session(&r)?)),
            None => Ok(None),
        }
    }

    /// 按 refresh 凭证哈希查会话。凭证轮换后旧哈希立即失效。
    pub async fn find_session_by_hash(&self, hash: &str) -> Result<Option<UserSession>> {
        let row = sqlx::query("SELECT * FROM user_sessions WHERE token_hash = ?")
            .bind(hash)
            .fetch_optional(self.db().pool())
            .await
            .map_err(|e| self.db_err("find_session_by_hash", e))?;
        match row {
            Some(r) => Ok(Some(map_session(&r)?)),
            None => Ok(None),
        }
    }

    /// 刷新时把「最近活跃」推到现在。失败不影响登录态，调用方可忽略。
    pub async fn touch_session(&self, sid: &str) -> Result<()> {
        sqlx::query("UPDATE user_sessions SET last_active_at = ? WHERE sid = ?")
            .bind(now_ts())
            .bind(sid)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("touch_session", e))?;
        Ok(())
    }

    /// 把 refresh 凭证换新（滑动过期）。旧哈希立刻作废，防止凭证被重放。
    pub async fn rotate_session_token(&self, sid: &str, new_hash: &str, expires_at: i64) -> Result<()> {
        sqlx::query(
            "UPDATE user_sessions SET token_hash = ?, expires_at = ?, last_active_at = ? \
             WHERE sid = ?",
        )
        .bind(new_hash)
        .bind(expires_at)
        .bind(now_ts())
        .bind(sid)
        .execute(self.db().pool())
        .await
        .map_err(|e| self.db_err("rotate_session_token", e))?;
        Ok(())
    }

    pub async fn revoke_session(&self, sid: &str) -> Result<()> {
        sqlx::query("UPDATE user_sessions SET revoked = 1 WHERE sid = ?")
            .bind(sid)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("revoke_session", e))?;
        Ok(())
    }

    /// 「退出所有设备」。改密码、封号、重置 2FA 后必须调用。
    pub async fn revoke_all_sessions(&self, user_id: i64) -> Result<u64> {
        let r = sqlx::query("UPDATE user_sessions SET revoked = 1 WHERE user_id = ? AND revoked = 0")
            .bind(user_id)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("revoke_all_sessions", e))?;
        Ok(r.rows_affected())
    }

    /// 用户自己的登录设备列表（前端「账号安全」页展示）。
    /// 是否「当前设备」由调用方按 `sid` 判定，不在这里伪装成字段。
    pub async fn list_user_sessions(&self, user_id: i64) -> Result<Vec<UserSession>> {
        let rows = sqlx::query(
            "SELECT * FROM user_sessions WHERE user_id = ? AND revoked = 0 AND expires_at > ? \
             ORDER BY last_active_at DESC LIMIT 50",
        )
        .bind(user_id)
        .bind(now_ts())
        .fetch_all(self.db().pool())
        .await
        .map_err(|e| self.db_err("list_user_sessions", e))?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push(map_session(&r)?);
        }
        Ok(out)
    }
}

impl Store {
    /// 二次验证状态。`two_fas` 表按 user_id 唯一。
    pub async fn two_fa_status(&self, user_id: i64) -> Result<(bool, i64)> {
        let row = sqlx::query("SELECT enabled FROM two_fas WHERE user_id = ?")
            .bind(user_id)
            .fetch_optional(self.db().pool())
            .await
            .map_err(|e| self.db_err("two_fa_status", e))?;
        match row {
            Some(r) => {
                let enabled = get_i64(&r, "enabled").unwrap_or(0) != 0;
                // 备份码剩余数量：前端据此提醒「快用完了」
                let remaining: i64 = sqlx::query(
                    "SELECT COUNT(*) AS c FROM two_fa_backup_codes WHERE user_id = ? AND used = 0",
                )
                .bind(user_id)
                .fetch_one(self.db().pool())
                .await
                .map(|r| get_i64(&r, "c").unwrap_or(0))
                .unwrap_or(0);
                Ok((enabled, remaining))
            }
            None => Ok((false, 0)),
        }
    }

    /// 已注册的通行密钥数量。
    pub async fn passkey_count(&self, user_id: i64) -> Result<i64> {
        sqlx::query("SELECT COUNT(*) AS c FROM passkey_credentials WHERE user_id = ?")
            .bind(user_id)
            .fetch_one(self.db().pool())
            .await
            .map(|r| get_i64(&r, "c").unwrap_or(0))
            .map_err(|e| self.db_err("passkey_count", e))
    }
}
