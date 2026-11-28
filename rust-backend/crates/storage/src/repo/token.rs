//! 令牌仓储。令牌是最高频的鉴权入口，缓存命中率直接影响 P99。

use nac_core::constant::token_status;
use nac_core::error::{AppError, Result};
use nac_core::model::Token;
use nac_core::types::{now_ts, PageReq};
use sqlx::Any;

use super::insert_returning_id;
use super::{get_i64, get_str, Store};
use crate::cache::keys;

/// 令牌缓存 TTL。取 5 分钟：额度变更后最多 5 分钟不一致，但每次消费都会
/// 主动淘汰缓存（见 `settle_token_quota`），实际不一致窗口只有并发请求之间。
const TOKEN_TTL_SECS: u64 = 300;

impl Store {
    pub async fn create_token(&self, t: &Token) -> Result<i64> {
        let __id =
            insert_returning_id!(self,
            "INSERT INTO tokens (user_id, token_key, status, name, created_time, accessed_time, \
             expired_time, remain_quota, unlimited_quota, model_limits_enabled, model_limits, \
             allow_ips, used_quota, group_name, cross_group_retry, auto_groups, \
             allow_user_quota_query, deleted_at) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,0)",
            [
            t.user_id,
            &t.key,
            t.status,
            &t.name,
            t.created_time,
            t.accessed_time,
            t.expired_time,
            t.remain_quota,
            t.unlimited_quota,
            t.model_limits_enabled,
            &t.model_limits,
            &t.allow_ips,
            t.used_quota,
            &t.group,
            t.cross_group_retry,
            &t.auto_groups,
            t.allow_user_quota_query,
            ]
        );
        Ok(__id)
    }

    /// 按 Key 查令牌。中继每次请求都会调用，必须先查缓存。
    pub async fn find_token_by_key(&self, key: &str) -> Result<Option<Token>> {
        let ck = keys::token(key);
        if let Some(cached) = self.cache().get(&ck).await {
            match serde_json::from_str::<Token>(&cached) {
                Ok(t) => return Ok(Some(t)),
                Err(_) => self.cache().del(&ck).await, // 结构变更后旧缓存失效
            }
        }
        let t = sqlx::query_as::<Any, Token>(
            "SELECT * FROM tokens WHERE token_key = ? AND deleted_at = 0",
        )
        .bind(key)
        .fetch_optional(self.db().pool())
        .await
        .map_err(|e| self.db_err("find_token_by_key", e))?;
        if let Some(ref tok) = t {
            if let Ok(json) = serde_json::to_string(tok) {
                self.cache()
                    .set(&ck, &json, std::time::Duration::from_secs(TOKEN_TTL_SECS))
                    .await;
            }
        }
        Ok(t)
    }

    pub async fn find_token_by_id(&self, id: i64) -> Result<Option<Token>> {
        sqlx::query_as::<Any, Token>("SELECT * FROM tokens WHERE id = ? AND deleted_at = 0")
            .bind(id)
            .fetch_optional(self.db().pool())
            .await
            .map_err(|e| self.db_err("find_token_by_id", e))
    }

    /// 用户自己的令牌列表（脱敏在 API 层做，仓储返回原样）。
    pub async fn list_tokens_by_user(
        &self,
        user_id: i64,
        page: PageReq,
        keyword: &str,
    ) -> Result<(Vec<Token>, i64)> {
        let kw = format!("%{}%", keyword.trim());
        let has_kw = !keyword.trim().is_empty();
        let where_sql = if has_kw {
            " WHERE user_id = ? AND deleted_at = 0 AND (name LIKE ? OR token_key LIKE ?)"
        } else {
            " WHERE user_id = ? AND deleted_at = 0"
        };
        let __sql_0 = format!("SELECT count(*) FROM tokens{where_sql}");
        let mut cq = sqlx::query_scalar::<_, i64>(&__sql_0).bind(user_id);
        let __sql_1 = format!("SELECT * FROM tokens{where_sql} ORDER BY id DESC LIMIT ? OFFSET ?");
        let mut lq = sqlx::query_as::<Any, Token>(&__sql_1).bind(user_id);
        if has_kw {
            cq = cq.bind(&kw).bind(&kw);
            lq = lq.bind(&kw).bind(&kw);
        }
        let total = cq
            .fetch_one(self.db().pool())
            .await
            .map_err(|e| self.db_err("count_tokens", e))?;
        let (limit, offset) = super::limit_clause(page);
        let items = lq
            .bind(limit)
            .bind(offset)
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("list_tokens", e))?;
        Ok((items, total))
    }

    /// 管理员视角：跨用户查询。
    pub async fn list_all_tokens(
        &self,
        page: PageReq,
        user_id: Option<i64>,
        keyword: &str,
    ) -> Result<(Vec<Token>, i64)> {
        let kw = format!("%{}%", keyword.trim());
        let has_kw = !keyword.trim().is_empty();
        let mut where_sql = String::from(" WHERE deleted_at = 0");
        if user_id.is_some() {
            where_sql.push_str(" AND user_id = ?");
        }
        if has_kw {
            where_sql.push_str(" AND (name LIKE ? OR token_key LIKE ?)");
        }
        let __sql_2 = format!("SELECT count(*) FROM tokens{where_sql}");
        let mut cq = sqlx::query_scalar::<_, i64>(&__sql_2);
        let __sql_3 = format!("SELECT * FROM tokens{where_sql} ORDER BY id DESC LIMIT ? OFFSET ?");
        let mut lq = sqlx::query_as::<Any, Token>(&__sql_3);
        if let Some(uid) = user_id {
            cq = cq.bind(uid);
            lq = lq.bind(uid);
        }
        if has_kw {
            cq = cq.bind(&kw).bind(&kw);
            lq = lq.bind(&kw).bind(&kw);
        }
        let total = cq
            .fetch_one(self.db().pool())
            .await
            .map_err(|e| self.db_err("count_all_tokens", e))?;
        let (limit, offset) = super::limit_clause(page);
        let items = lq
            .bind(limit)
            .bind(offset)
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("list_all_tokens", e))?;
        Ok((items, total))
    }

    pub async fn update_token(&self, t: &Token) -> Result<()> {
        sqlx::query(
            "UPDATE tokens SET name = ?, status = ?, expired_time = ?, remain_quota = ?, \
             unlimited_quota = ?, model_limits_enabled = ?, model_limits = ?, allow_ips = ?, \
             group_name = ?, cross_group_retry = ?, auto_groups = ?, allow_user_quota_query = ? \
             WHERE id = ? AND user_id = ?",
        )
        .bind(&t.name)
        .bind(t.status)
        .bind(t.expired_time)
        .bind(t.remain_quota)
        .bind(t.unlimited_quota)
        .bind(t.model_limits_enabled)
        .bind(&t.model_limits)
        .bind(&t.allow_ips)
        .bind(&t.group)
        .bind(t.cross_group_retry)
        .bind(&t.auto_groups)
        .bind(t.allow_user_quota_query)
        .bind(t.id)
        .bind(t.user_id)
        .execute(self.db().pool())
        .await
        .map_err(|e| self.db_err("update_token", e))?;
        self.cache().del(&keys::token(&t.key)).await;
        Ok(())
    }

    pub async fn set_token_status(&self, id: i64, user_id: Option<i64>, st: i32) -> Result<u64> {
        if ![
            token_status::ENABLED,
            token_status::DISABLED,
            token_status::EXPIRED,
            token_status::EXHAUSTED,
        ]
        .contains(&st)
        {
            return Err(AppError::validation("非法令牌状态"));
        }
        let res = match user_id {
            Some(uid) => {
                sqlx::query("UPDATE tokens SET status = ? WHERE id = ? AND user_id = ?")
                    .bind(st)
                    .bind(id)
                    .bind(uid)
                    .execute(self.db().pool())
                    .await
            }
            None => {
                sqlx::query("UPDATE tokens SET status = ? WHERE id = ?")
                    .bind(st)
                    .bind(id)
                    .execute(self.db().pool())
                    .await
            }
        }
        .map_err(|e| self.db_err("set_token_status", e))?;
        if let Some(t) = self.find_token_by_id(id).await? {
            self.cache().del(&keys::token(&t.key)).await;
        }
        Ok(res.rows_affected())
    }

    /// 软删令牌。保留日志关联（`logs.token_id` 仍可回溯）。
    pub async fn delete_token(&self, id: i64, user_id: Option<i64>) -> Result<u64> {
        let res = match user_id {
            Some(uid) => {
                sqlx::query(
                    "UPDATE tokens SET deleted_at = ?, status = ? WHERE id = ? AND user_id = ?",
                )
                .bind(now_ts())
                .bind(token_status::DISABLED)
                .bind(id)
                .bind(uid)
                .execute(self.db().pool())
                .await
            }
            None => {
                sqlx::query("UPDATE tokens SET deleted_at = ?, status = ? WHERE id = ?")
                    .bind(now_ts())
                    .bind(token_status::DISABLED)
                    .bind(id)
                    .execute(self.db().pool())
                    .await
            }
        }
        .map_err(|e| self.db_err("delete_token", e))?;
        if let Some(t) = self.find_token_by_id(id).await? {
            self.cache().del(&keys::token(&t.key)).await;
        }
        Ok(res.rows_affected())
    }

    /// 令牌维度结算：累加 used_quota，扣减 remain_quota（无限额度则不动）。
    ///
    /// 两条语句保证「不扣成负数」：`remain_quota >= ?` 作为条件。
    pub async fn settle_token_quota(&self, token_id: i64, quota: i64) -> Result<()> {
        if quota <= 0 {
            return Ok(());
        }
        sqlx::query(
            "UPDATE tokens SET used_quota = used_quota + ?, \
             remain_quota = CASE WHEN unlimited_quota = ? THEN remain_quota \
             ELSE CASE WHEN remain_quota >= ? THEN remain_quota - ? ELSE 0 END END \
             WHERE id = ?",
        )
        .bind(quota)
        .bind(1i64)
        .bind(quota)
        .bind(quota)
        .bind(token_id)
        .execute(self.db().pool())
        .await
        .map_err(|e| self.db_err("settle_token_quota", e))?;

        if let Some(t) = self.find_token_by_id(token_id).await? {
            self.cache().del(&keys::token(&t.key)).await;
            // 额度耗尽立即置为 exhausted，避免后续请求继续打上游
            if t.unlimited_quota == 0 && t.remain_quota <= 0 && t.status == token_status::ENABLED {
                let _ = sqlx::query("UPDATE tokens SET status = ? WHERE id = ?")
                    .bind(token_status::EXHAUSTED)
                    .bind(token_id)
                    .execute(self.db().pool())
                    .await;
            }
        }
        Ok(())
    }

    /// 重置已用额度（管理员操作）。
    pub async fn reset_token_used_quota(&self, id: i64) -> Result<()> {
        sqlx::query("UPDATE tokens SET used_quota = 0, remain_quota = ? WHERE id = ?")
            .bind(0)
            .bind(id)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("reset_token_used", e))?;
        if let Some(t) = self.find_token_by_id(id).await? {
            self.cache().del(&keys::token(&t.key)).await;
        }
        Ok(())
    }

    /// 批量删除。返回实际删除条数。
    pub async fn batch_delete_tokens(&self, ids: &[i64], user_id: Option<i64>) -> Result<u64> {
        if ids.is_empty() {
            return Ok(0);
        }
        let placeholders = vec!["?"; ids.len()].join(",");
        let sql = match user_id {
            Some(_) => format!(
                "UPDATE tokens SET deleted_at = ?, status = ? WHERE id IN ({placeholders}) AND user_id = ?"
            ),
            None => {
                format!("UPDATE tokens SET deleted_at = ?, status = ? WHERE id IN ({placeholders})")
            }
        };
        let mut q = sqlx::query(&sql)
            .bind(now_ts())
            .bind(token_status::DISABLED);
        for id in ids {
            q = q.bind(id);
        }
        if let Some(uid) = user_id {
            q = q.bind(uid);
        }
        let res = q
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("batch_delete_tokens", e))?;
        Ok(res.rows_affected())
    }

    /// 统计某用户的令牌数（用于配额限制与展示）。
    pub async fn count_tokens_of_user(&self, user_id: i64) -> Result<i64> {
        let row =
            sqlx::query("SELECT count(*) AS c FROM tokens WHERE user_id = ? AND deleted_at = 0")
                .bind(user_id)
                .fetch_one(self.db().pool())
                .await
                .map_err(|e| self.db_err("count_tokens_of_user", e))?;
        get_i64(&row, "c")
    }

    /// 令牌的展示用掩码值（列表接口返回，避免明文暴露）。
    pub fn masked_key(key: &str) -> String {
        let _ = get_str;
        nac_core::types::mask_secret(key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn store_with_token() -> (Store, i64, i64) {
        let s = super::super::test_store().await;
        let uid = s
            .create_user(&nac_core::model::User {
                username: "tokuser".into(),
                status: 1,
                role: 1,
                group: "default".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        let key = nac_core::types::generate_token_key();
        let tid = s
            .create_token(&Token {
                user_id: uid,
                key: key.clone(),
                status: token_status::ENABLED,
                name: "test".into(),
                created_time: now_ts(),
                expired_time: -1,
                remain_quota: 1000,
                ..Default::default()
            })
            .await
            .unwrap();
        (s, uid, tid)
    }

    #[tokio::test]
    async fn create_and_lookup_by_key_uses_cache() {
        let (s, _, tid) = store_with_token().await;
        let t = s.find_token_by_id(tid).await.unwrap().unwrap();
        let hit1 = s.find_token_by_key(&t.key).await.unwrap().unwrap();
        assert_eq!(hit1.id, tid);
        // 第二次应命中缓存（即使把库里的行改掉也能读到旧值）
        sqlx::query("UPDATE tokens SET name = 'changed' WHERE id = ?")
            .bind(tid)
            .execute(s.db().pool())
            .await
            .unwrap();
        let hit2 = s.find_token_by_key(&t.key).await.unwrap().unwrap();
        assert_eq!(hit2.name, "test", "缓存未生效");
    }

    #[tokio::test]
    async fn settle_reduces_remain_and_sets_exhausted() {
        let (s, _, tid) = store_with_token().await;
        s.settle_token_quota(tid, 400).await.unwrap();
        let t = s.find_token_by_id(tid).await.unwrap().unwrap();
        assert_eq!(t.used_quota, 400);
        assert_eq!(t.remain_quota, 600);

        s.settle_token_quota(tid, 5000).await.unwrap();
        let t = s.find_token_by_id(tid).await.unwrap().unwrap();
        assert_eq!(t.remain_quota, 0, "扣减不能为负");
        assert_eq!(t.status, token_status::EXHAUSTED);
    }

    #[tokio::test]
    async fn unlimited_token_does_not_touch_remain() {
        let (s, _, tid) = store_with_token().await;
        sqlx::query("UPDATE tokens SET unlimited_quota = ?, remain_quota = 0 WHERE id = ?")
            .bind(1i64)
            .bind(tid)
            .execute(s.db().pool())
            .await
            .unwrap();
        s.settle_token_quota(tid, 999).await.unwrap();
        let t = s.find_token_by_id(tid).await.unwrap().unwrap();
        assert_eq!(t.remain_quota, 0);
        assert_eq!(t.used_quota, 999);
        assert_eq!(
            t.status,
            token_status::ENABLED,
            "无限额度令牌不应被置为耗尽"
        );
    }

    #[tokio::test]
    async fn user_scoped_delete_cannot_touch_others() {
        let (s, uid, tid) = store_with_token().await;
        let other = uid + 100;
        assert_eq!(s.delete_token(tid, Some(other)).await.unwrap(), 0);
        assert_eq!(s.delete_token(tid, Some(uid)).await.unwrap(), 1);
        assert!(s.find_token_by_id(tid).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn batch_delete() {
        let (s, uid, tid) = store_with_token().await;
        let ids = vec![tid];
        assert_eq!(s.batch_delete_tokens(&ids, Some(uid)).await.unwrap(), 1);
    }

    #[tokio::test]
    async fn list_pagination() {
        let (s, uid, _) = store_with_token().await;
        let (rows, total) = s
            .list_tokens_by_user(uid, PageReq::new(1, 10), "")
            .await
            .unwrap();
        assert_eq!(total, 1);
        assert_eq!(rows.len(), 1);
    }

    #[test]
    fn mask_key_hides_middle() {
        let m = Store::masked_key("sk-1234567890abcdef");
        assert!(m.starts_with("sk-1"));
        assert!(!m.contains("567890abcd"));
    }
}
