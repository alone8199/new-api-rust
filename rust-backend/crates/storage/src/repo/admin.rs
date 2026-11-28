//! 管理面仓储：系统设置、兑换码、订单、模型、分组、审计日志。

use nac_core::constant::{redemption_status, topup_status};
use nac_core::error::{AppError, ErrorCode, Result};
use nac_core::model::{AuditLog, GroupRatio, ModelMeta, OptionItem, Redemption, TopUp};
use nac_core::types::{now_ts, PageReq};
use sqlx::Any;

use super::insert_returning_id;
use super::{get_bool, get_i64, get_str, Store};
use crate::cache::keys;

const OPTION_TTL_SECS: u64 = 60;

// ============================================================================
// 系统设置
// ============================================================================

impl Store {
    pub async fn get_option(&self, key: &str) -> Result<Option<String>> {
        let ck = keys::option(key);
        if let Some(v) = self.cache().get(&ck).await {
            return Ok(Some(v));
        }
        let row = sqlx::query("SELECT option_value FROM options WHERE option_key = ?")
            .bind(key)
            .fetch_optional(self.db().pool())
            .await
            .map_err(|e| self.db_err("get_option", e))?;
        let v = match row {
            Some(r) => Some(get_str(&r, "option_value")?),
            None => None,
        };
        if let Some(ref val) = v {
            self.cache()
                .set(&ck, val, std::time::Duration::from_secs(OPTION_TTL_SECS))
                .await;
        }
        Ok(v)
    }

    /// 读取布尔设置，缺失时返回默认值。
    pub async fn get_option_bool(&self, key: &str, default: bool) -> bool {
        match self.get_option(key).await {
            Ok(Some(v)) => matches!(
                v.trim().to_ascii_lowercase().as_str(),
                "true" | "1" | "yes" | "on"
            ),
            _ => default,
        }
    }

    pub async fn get_option_i64(&self, key: &str, default: i64) -> i64 {
        self.get_option(key)
            .await
            .ok()
            .flatten()
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(default)
    }

    pub async fn get_option_f64(&self, key: &str, default: f64) -> f64 {
        self.get_option(key)
            .await
            .ok()
            .flatten()
            .and_then(|v| v.trim().parse::<f64>().ok())
            .unwrap_or(default)
    }

    /// 批量 upsert（设置页「保存」）。
    ///
    /// 用 `INSERT ... ON CONFLICT` 需要三库一致的语法：SQLite/PG 支持
    /// `ON CONFLICT(key) DO UPDATE`，MySQL 用 `ON DUPLICATE KEY UPDATE`。
    /// 这里改为「先 UPDATE，未命中再 INSERT」——两次往返但方言无关，且保存是低频操作。
    /// 删除单个设置项。插件卸载时清自己的 KV 用。
    pub async fn delete_option(&self, key: &str) -> Result<()> {
        sqlx::query("DELETE FROM options WHERE option_key = ?")
            .bind(key)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("delete_option", e))?;
        // 必须同步失效缓存：否则「删了还能读到」（插件 KV、密钥轮换都踩过）
        self.cache().del(&keys::option(key)).await;
        Ok(())
    }

    pub async fn set_options(&self, items: &[OptionItem]) -> Result<()> {
        let mut tx = self
            .db()
            .pool()
            .begin()
            .await
            .map_err(|e| self.db_err("set_options_begin", e))?;
        for it in items {
            let updated = sqlx::query("UPDATE options SET option_value = ? WHERE option_key = ?")
                .bind(&it.value)
                .bind(&it.key)
                .execute(&mut *tx)
                .await
                .map_err(|e| self.db_err("set_options_update", e))?;
            if updated.rows_affected() == 0 {
                sqlx::query("INSERT INTO options (option_key, option_value) VALUES (?, ?)")
                    .bind(&it.key)
                    .bind(&it.value)
                    .execute(&mut *tx)
                    .await
                    .map_err(|e| self.db_err("set_options_insert", e))?;
            }
        }
        tx.commit()
            .await
            .map_err(|e| self.db_err("set_options_commit", e))?;
        for it in items {
            self.cache().del(&keys::option(&it.key)).await;
        }
        Ok(())
    }

    pub async fn all_options(&self) -> Result<Vec<OptionItem>> {
        sqlx::query_as::<Any, OptionItem>(
            "SELECT option_key, option_value FROM options ORDER BY option_key",
        )
        .fetch_all(self.db().pool())
        .await
        .map_err(|e| self.db_err("all_options", e))
    }

    /// 按前缀读取（设置页分区加载，减少一次返回几百个键）。
    pub async fn options_with_prefix(&self, prefix: &str) -> Result<Vec<OptionItem>> {
        let like = format!("{prefix}%");
        sqlx::query_as::<Any, OptionItem>(
            "SELECT option_key, option_value FROM options WHERE option_key LIKE ? ORDER BY option_key",
        )
        .bind(&like)
        .fetch_all(self.db().pool())
        .await
        .map_err(|e| self.db_err("options_with_prefix", e))
    }
}

// ============================================================================
// 兑换码
// ============================================================================

impl Store {
    pub async fn create_redemptions(&self, items: &[Redemption]) -> Result<usize> {
        if items.is_empty() {
            return Ok(0);
        }
        let mut tx = self
            .db()
            .pool()
            .begin()
            .await
            .map_err(|e| self.db_err("create_redemptions_begin", e))?;
        let mut n = 0;
        for r in items {
            sqlx::query(
                "INSERT INTO redemptions (user_id, redemption_key, status, name, quota, \
                 created_time, redeemed_time, count, used_user_id, expired_time, deleted_at) \
                 VALUES (?,?,?,?,?,?,?,?,?,?,0)",
            )
            .bind(r.user_id)
            .bind(&r.key)
            .bind(redemption_status::UNUSED)
            .bind(&r.name)
            .bind(r.quota)
            .bind(r.created_time)
            .bind(0)
            .bind(0)
            .bind(0)
            .bind(r.expired_time)
            .execute(&mut *tx)
            .await
            .map_err(|e| self.db_err("create_redemption_row", e))?;
            n += 1;
        }
        tx.commit()
            .await
            .map_err(|e| self.db_err("create_redemptions_commit", e))?;
        Ok(n)
    }

    /// 核销兑换码。
    ///
    /// 并发安全：用 `UPDATE ... WHERE status = 未使用` 的条件更新抢占，
    /// 影响行数为 1 才继续加额度。两个请求同时核销同一码时只有一个会成功。
    pub async fn redeem(&self, key: &str, user_id: i64) -> Result<i64> {
        let mut tx = self
            .db()
            .pool()
            .begin()
            .await
            .map_err(|e| self.db_err("redeem_begin", e))?;

        let row =
            sqlx::query("SELECT * FROM redemptions WHERE redemption_key = ? AND deleted_at = 0")
                .bind(key)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| self.db_err("redeem_find", e))?
                .ok_or_else(|| AppError::not_found("兑换码不存在"))?;

        let st = get_i64(&row, "status")? as i32;
        let quota = get_i64(&row, "quota")?;
        let expired = get_i64(&row, "expired_time")?;
        if st != redemption_status::UNUSED {
            return Err(AppError::conflict("兑换码已被使用"));
        }
        if expired != -1 && expired < now_ts() {
            return Err(AppError::new(ErrorCode::ValidationFailed, "兑换码已过期"));
        }

        let upd = sqlx::query(
            "UPDATE redemptions SET status = ?, redeemed_time = ?, used_user_id = ?, \
             count = count + 1 WHERE redemption_key = ? AND status = ? AND deleted_at = 0",
        )
        .bind(redemption_status::USED)
        .bind(now_ts())
        .bind(user_id)
        .bind(key)
        .bind(redemption_status::UNUSED)
        .execute(&mut *tx)
        .await
        .map_err(|e| self.db_err("redeem_claim", e))?;
        if upd.rows_affected() == 0 {
            return Err(AppError::conflict("兑换码已被使用"));
        }

        sqlx::query("UPDATE users SET quota = quota + ? WHERE id = ?")
            .bind(quota)
            .bind(user_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| self.db_err("redeem_add_quota", e))?;

        tx.commit()
            .await
            .map_err(|e| self.db_err("redeem_commit", e))?;
        self.cache().del(&keys::user(user_id)).await;
        Ok(quota)
    }

    pub async fn list_redemptions(
        &self,
        page: PageReq,
        keyword: &str,
        status_filter: Option<i32>,
    ) -> Result<(Vec<Redemption>, i64)> {
        let kw = format!("%{}%", keyword.trim());
        let has_kw = !keyword.trim().is_empty();
        let mut where_sql = String::from(" WHERE deleted_at = 0");
        if has_kw {
            where_sql.push_str(" AND (redemption_key LIKE ? OR name LIKE ?)");
        }
        if status_filter.is_some() {
            where_sql.push_str(" AND status = ?");
        }
        let __sql_0 = format!("SELECT count(*) FROM redemptions{where_sql}");
        let mut cq = sqlx::query_scalar::<_, i64>(&__sql_0);
        let __sql_1 =
            format!("SELECT * FROM redemptions{where_sql} ORDER BY id DESC LIMIT ? OFFSET ?");
        let mut lq = sqlx::query_as::<Any, Redemption>(&__sql_1);
        if has_kw {
            cq = cq.bind(&kw).bind(&kw);
            lq = lq.bind(&kw).bind(&kw);
        }
        if let Some(s) = status_filter {
            cq = cq.bind(s);
            lq = lq.bind(s);
        }
        let total = cq
            .fetch_one(self.db().pool())
            .await
            .map_err(|e| self.db_err("count_redemptions", e))?;
        let (limit, offset) = super::limit_clause(page);
        let items = lq
            .bind(limit)
            .bind(offset)
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("list_redemptions", e))?;
        Ok((items, total))
    }

    pub async fn void_redemptions(&self, ids: &[i64]) -> Result<u64> {
        if ids.is_empty() {
            return Ok(0);
        }
        let ph = vec!["?"; ids.len()].join(",");
        let sql = format!("UPDATE redemptions SET status = ? WHERE id IN ({ph}) AND status = ?");
        let mut q = sqlx::query(&sql).bind(redemption_status::EXPIRED);
        for id in ids {
            q = q.bind(id);
        }
        let res = q
            .bind(redemption_status::UNUSED)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("void_redemptions", e))?;
        Ok(res.rows_affected())
    }
}

// ============================================================================
// 充值订单
// ============================================================================

impl Store {
    pub async fn create_topup(&self, t: &TopUp) -> Result<i64> {
        let __id = insert_returning_id!(
            self,
            "INSERT INTO top_ups (user_id, amount, money, trade_no, payment_method, \
             payment_provider, create_time, complete_time, status) VALUES (?,?,?,?,?,?,?,?,?)",
            [
                t.user_id,
                t.amount,
                t.money,
                &t.trade_no,
                &t.payment_method,
                &t.payment_provider,
                t.create_time,
                0,
                topup_status::PENDING,
            ]
        );
        Ok(__id)
    }

    /// 支付回调：置订单为成功并加额度。
    ///
    /// **幂等**：以 `status = PENDING` 为条件更新，重复回调（支付平台常见）不会重复加额度。
    pub async fn complete_topup(&self, trade_no: &str) -> Result<i64> {
        let mut tx = self
            .db()
            .pool()
            .begin()
            .await
            .map_err(|e| self.db_err("complete_topup_begin", e))?;

        let row = sqlx::query("SELECT * FROM top_ups WHERE trade_no = ?")
            .bind(trade_no)
            .fetch_optional(&mut *tx)
            .await
            .map_err(|e| self.db_err("complete_topup_find", e))?
            .ok_or_else(|| AppError::not_found("订单不存在"))?;

        let user_id = get_i64(&row, "user_id")?;
        let amount = get_i64(&row, "amount")?;

        let upd = sqlx::query(
            "UPDATE top_ups SET status = ?, complete_time = ? WHERE trade_no = ? AND status = ?",
        )
        .bind(topup_status::SUCCESS)
        .bind(now_ts())
        .bind(trade_no)
        .bind(topup_status::PENDING)
        .execute(&mut *tx)
        .await
        .map_err(|e| self.db_err("complete_topup_claim", e))?;
        if upd.rows_affected() == 0 {
            // 已处理过：幂等返回 0，调用方据此不重复加额度
            return Ok(0);
        }

        sqlx::query("UPDATE users SET quota = quota + ? WHERE id = ?")
            .bind(amount)
            .bind(user_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| self.db_err("complete_topup_add", e))?;

        tx.commit()
            .await
            .map_err(|e| self.db_err("complete_topup_commit", e))?;
        self.cache().del(&keys::user(user_id)).await;
        Ok(amount)
    }

    pub async fn list_topups(
        &self,
        page: PageReq,
        user_id: Option<i64>,
        status_filter: Option<i32>,
    ) -> Result<(Vec<TopUp>, i64)> {
        let mut where_sql = String::from(" WHERE 1=1");
        if user_id.is_some() {
            where_sql.push_str(" AND user_id = ?");
        }
        if status_filter.is_some() {
            where_sql.push_str(" AND status = ?");
        }
        let __sql_2 = format!("SELECT count(*) FROM top_ups{where_sql}");
        let mut cq = sqlx::query_scalar::<_, i64>(&__sql_2);
        let __sql_3 = format!("SELECT * FROM top_ups{where_sql} ORDER BY id DESC LIMIT ? OFFSET ?");
        let mut lq = sqlx::query_as::<Any, TopUp>(&__sql_3);
        if let Some(u) = user_id {
            cq = cq.bind(u);
            lq = lq.bind(u);
        }
        if let Some(s) = status_filter {
            cq = cq.bind(s);
            lq = lq.bind(s);
        }
        let total = cq
            .fetch_one(self.db().pool())
            .await
            .map_err(|e| self.db_err("count_topups", e))?;
        let (limit, offset) = super::limit_clause(page);
        let items = lq
            .bind(limit)
            .bind(offset)
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("list_topups", e))?;
        Ok((items, total))
    }
}

// ============================================================================
// 模型与分组
// ============================================================================

impl Store {
    pub async fn list_models(&self, keyword: &str) -> Result<Vec<ModelMeta>> {
        if keyword.trim().is_empty() {
            sqlx::query_as::<Any, ModelMeta>("SELECT * FROM models ORDER BY model_name")
                .fetch_all(self.db().pool())
                .await
                .map_err(|e| self.db_err("list_models", e))
        } else {
            let like = format!("%{}%", keyword.trim());
            sqlx::query_as::<Any, ModelMeta>(
                "SELECT * FROM models WHERE model_name LIKE ? ORDER BY model_name",
            )
            .bind(like)
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("list_models_kw", e))
        }
    }

    /// 模型 upsert（按 model_name 唯一键）。
    pub async fn upsert_model(&self, m: &ModelMeta) -> Result<()> {
        let updated = sqlx::query(
            "UPDATE models SET ratio = ?, completion_ratio = ?, by_times = ?, price_per_time = ?, \
             group_names = ?, description = ?, vendor_id = ?, status = ? WHERE model_name = ?",
        )
        .bind(m.ratio)
        .bind(m.completion_ratio)
        .bind(m.by_times)
        .bind(m.price_per_time)
        .bind(&m.groups)
        .bind(&m.description)
        .bind(m.vendor_id)
        .bind(m.status)
        .bind(&m.model_name)
        .execute(self.db().pool())
        .await
        .map_err(|e| self.db_err("upsert_model_update", e))?;
        if updated.rows_affected() == 0 {
            sqlx::query(
                "INSERT INTO models (model_name, ratio, completion_ratio, by_times, \
                 price_per_time, group_names, description, vendor_id, status, created_time) \
                 VALUES (?,?,?,?,?,?,?,?,?,?)",
            )
            .bind(&m.model_name)
            .bind(m.ratio)
            .bind(m.completion_ratio)
            .bind(m.by_times)
            .bind(m.price_per_time)
            .bind(&m.groups)
            .bind(&m.description)
            .bind(m.vendor_id)
            .bind(m.status)
            .bind(now_ts())
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("upsert_model_insert", e))?;
        }
        Ok(())
    }

    pub async fn delete_model(&self, name: &str) -> Result<u64> {
        let res = sqlx::query("DELETE FROM models WHERE model_name = ?")
            .bind(name)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("delete_model", e))?;
        Ok(res.rows_affected())
    }

    pub async fn list_groups(&self) -> Result<Vec<GroupRatio>> {
        sqlx::query_as::<Any, GroupRatio>("SELECT * FROM groups ORDER BY sort ASC, id ASC")
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("list_groups", e))
    }

    pub async fn upsert_group(&self, g: &GroupRatio) -> Result<()> {
        if g.group_name.trim().is_empty() {
            return Err(AppError::validation("分组名不能为空"));
        }
        let updated = sqlx::query(
            "UPDATE groups SET ratio = ?, models = ?, is_default = ?, sort = ?, \
             description = ? WHERE group_name = ?",
        )
        .bind(g.ratio)
        .bind(&g.models)
        .bind(g.is_default)
        .bind(g.sort)
        .bind(&g.description)
        .bind(&g.group_name)
        .execute(self.db().pool())
        .await
        .map_err(|e| self.db_err("upsert_group_update", e))?;
        if updated.rows_affected() == 0 {
            sqlx::query(
                "INSERT INTO groups (group_name, ratio, models, is_default, sort, description) \
                 VALUES (?,?,?,?,?,?)",
            )
            .bind(&g.group_name)
            .bind(g.ratio)
            .bind(&g.models)
            .bind(g.is_default)
            .bind(g.sort)
            .bind(&g.description)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("upsert_group_insert", e))?;
        }
        Ok(())
    }

    pub async fn delete_group(&self, name: &str) -> Result<u64> {
        // 默认分组不可删：删除会导致新用户无归属分组
        let row = sqlx::query("SELECT is_default FROM groups WHERE group_name = ?")
            .bind(name)
            .fetch_optional(self.db().pool())
            .await
            .map_err(|e| self.db_err("delete_group_find", e))?;
        if let Some(r) = row {
            if get_bool(&r, "is_default")? {
                return Err(AppError::conflict("默认分组不可删除"));
            }
        }
        let res = sqlx::query("DELETE FROM groups WHERE group_name = ?")
            .bind(name)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("delete_group", e))?;
        Ok(res.rows_affected())
    }
}

// ============================================================================
// 审计日志
// ============================================================================

impl Store {
    /// 写审计日志。**失败不影响主流程**——审计是旁路，不能让管理员操作因它失败。
    pub async fn audit(&self, a: AuditLog) {
        let res = sqlx::query(
            "INSERT INTO audit_logs (created_at, actor_id, actor_name, action, target_type, \
             target_id, detail, ip, success, error) VALUES (?,?,?,?,?,?,?,?,?,?)",
        )
        .bind(if a.created_at == 0 {
            now_ts()
        } else {
            a.created_at
        })
        .bind(a.actor_id)
        .bind(&a.actor_name)
        .bind(&a.action)
        .bind(&a.target_type)
        .bind(&a.target_id)
        .bind(&a.detail)
        .bind(&a.ip)
        .bind(a.success)
        .bind(&a.error)
        .execute(self.db().pool())
        .await;
        if let Err(e) = res {
            tracing::error!(error = %e, action = %a.action, "写审计日志失败");
        }
    }

    pub async fn list_audit_logs(
        &self,
        page: PageReq,
        keyword: &str,
        action: &str,
        start_ts: i64,
        end_ts: i64,
    ) -> Result<(Vec<AuditLog>, i64)> {
        let mut where_sql = String::from(" WHERE 1=1");
        let mut binds: Vec<(u8, String)> = Vec::new();
        if !keyword.trim().is_empty() {
            where_sql.push_str(" AND (actor_name LIKE ? OR target_id LIKE ?)");
            let k = format!("%{}%", keyword.trim());
            binds.push((0, k.clone()));
            binds.push((0, k));
        }
        if !action.trim().is_empty() {
            where_sql.push_str(" AND action = ?");
            binds.push((0, action.trim().to_string()));
        }
        if start_ts > 0 {
            where_sql.push_str(" AND created_at >= ?");
            binds.push((1, start_ts.to_string()));
        }
        if end_ts > 0 {
            where_sql.push_str(" AND created_at <= ?");
            binds.push((1, end_ts.to_string()));
        }
        let __sql_4 = format!("SELECT count(*) FROM audit_logs{where_sql}");
        let mut cq = sqlx::query_scalar::<_, i64>(&__sql_4);
        let __sql_5 =
            format!("SELECT * FROM audit_logs{where_sql} ORDER BY id DESC LIMIT ? OFFSET ?");
        let mut lq = sqlx::query_as::<Any, AuditLog>(&__sql_5);
        for (kind, v) in binds {
            if kind == 0 {
                cq = cq.bind(v.clone());
                lq = lq.bind(v);
            } else {
                let n: i64 = v.parse().unwrap_or(0);
                cq = cq.bind(n);
                lq = lq.bind(n);
            }
        }
        let total = cq
            .fetch_one(self.db().pool())
            .await
            .map_err(|e| self.db_err("count_audit", e))?;
        let (limit, offset) = super::limit_clause(page);
        let items = lq
            .bind(limit)
            .bind(offset)
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("list_audit", e))?;
        Ok((items, total))
    }
}

// ============================================================================
// 全局统计（看板）
// ============================================================================

#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct SystemStats {
    pub users: i64,
    pub channels: i64,
    pub tokens: i64,
    pub today_requests: i64,
    pub today_quota: i64,
    pub total_quota_balance: i64,
}

/// 自定义 OAuth 提供方（`custom_oauth_providers` 表）。
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct CustomOauth {
    pub slug: String,
    pub name: String,
    pub client_id: String,
    pub client_secret: String,
    pub authorize_url: String,
    pub token_url: String,
    pub userinfo_url: String,
    pub scopes: String,
    #[sqlx(rename = "enabled")]
    pub enabled: i64,
}

impl Store {
    /// 按 slug 取自定义提供方（含停用的，由调用方判断 `enabled`）。
    pub async fn find_custom_oauth(&self, slug: &str) -> Result<Option<CustomOauth>> {
        sqlx::query_as::<Any, CustomOauth>(
            "SELECT slug, name, client_id, client_secret, authorize_url, token_url, userinfo_url, scopes, enabled
             FROM custom_oauth_providers WHERE slug = ? LIMIT 1",
        )
        .bind(slug)
        .fetch_optional(self.db().pool())
        .await
        .map_err(|e| self.db_err("find_custom_oauth", e))
    }

    /// 所有启用的自定义提供方 `(slug, name)`，登录页展示用。
    pub async fn list_enabled_custom_oauth(&self) -> Result<Vec<(String, String)>> {
        let rows = sqlx::query_as::<Any, (String, String)>(
            "SELECT slug, name FROM custom_oauth_providers WHERE enabled = 1 ORDER BY id",
        )
        .fetch_all(self.db().pool())
        .await
        .map_err(|e| self.db_err("list_enabled_custom_oauth", e))?;
        Ok(rows)
    }

    /// 新增/更新自定义提供方（按 slug 覆盖）。`secret` 应由调用方先用 AEAD 加密。
    pub async fn upsert_custom_oauth(&self, p: &CustomOauth) -> Result<()> {
        if p.slug.trim().is_empty() {
            return Err(AppError::validation("slug 不能为空"));
        }
        let existing = sqlx::query("SELECT id FROM custom_oauth_providers WHERE slug = ?")
            .bind(&p.slug)
            .fetch_optional(self.db().pool())
            .await
            .map_err(|e| self.db_err("upsert_custom_oauth_find", e))?;
        if existing.is_some() {
            sqlx::query(
                "UPDATE custom_oauth_providers SET name=?, client_id=?, client_secret=?, authorize_url=?,
                 token_url=?, userinfo_url=?, scopes=?, enabled=? WHERE slug=?",
            )
            .bind(&p.name)
            .bind(&p.client_id)
            .bind(&p.client_secret)
            .bind(&p.authorize_url)
            .bind(&p.token_url)
            .bind(&p.userinfo_url)
            .bind(&p.scopes)
            .bind(p.enabled)
            .bind(&p.slug)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("upsert_custom_oauth_update", e))?;
        } else {
            sqlx::query(
                "INSERT INTO custom_oauth_providers (name, slug, client_id, client_secret, authorize_url,
                 token_url, userinfo_url, scopes, enabled, created_time) VALUES (?,?,?,?,?,?,?,?,?,?)",
            )
            .bind(&p.name)
            .bind(&p.slug)
            .bind(&p.client_id)
            .bind(&p.client_secret)
            .bind(&p.authorize_url)
            .bind(&p.token_url)
            .bind(&p.userinfo_url)
            .bind(&p.scopes)
            .bind(p.enabled)
            .bind(now_ts())
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("upsert_custom_oauth_insert", e))?;
        }
        Ok(())
    }

    pub async fn delete_custom_oauth(&self, slug: &str) -> Result<()> {
        sqlx::query("DELETE FROM custom_oauth_providers WHERE slug = ?")
            .bind(slug)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("delete_custom_oauth", e))?;
        Ok(())
    }

    pub async fn system_stats(&self) -> Result<SystemStats> {
        let pool = self.db().pool();
        let users = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM users WHERE deleted_at = 0")
            .fetch_one(pool)
            .await
            .map_err(|e| self.db_err("stats_users", e))?;
        let channels =
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM channels WHERE deleted_at = 0")
                .fetch_one(pool)
                .await
                .map_err(|e| self.db_err("stats_channels", e))?;
        let tokens =
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM tokens WHERE deleted_at = 0")
                .fetch_one(pool)
                .await
                .map_err(|e| self.db_err("stats_tokens", e))?;
        let balance = sqlx::query_scalar::<_, Option<i64>>(
            "SELECT SUM(quota) FROM users WHERE deleted_at = 0",
        )
        .fetch_one(pool)
        .await
        .map_err(|e| self.db_err("stats_balance", e))?
        .unwrap_or(0);

        // 今日零点（UTC）：与原项目一致按 UTC 切分
        let day_start = now_ts() / 86400 * 86400;
        let row = sqlx::query(
            "SELECT count(*) AS c, COALESCE(SUM(quota),0) AS q FROM logs \
             WHERE created_at >= ? AND type = ?",
        )
        .bind(day_start)
        .bind(nac_core::constant::log_type::CONSUME)
        .fetch_one(pool)
        .await
        .map_err(|e| self.db_err("stats_today", e))?;

        Ok(SystemStats {
            users,
            channels,
            tokens,
            today_requests: get_i64(&row, "c").unwrap_or(0),
            today_quota: get_i64(&row, "q").unwrap_or(0),
            total_quota_balance: balance,
        })
    }

    /// Top 用户（按消耗额度）。
    pub async fn top_users(&self, start_ts: i64, limit: i64) -> Result<Vec<(String, i64)>> {
        let rows = sqlx::query(
            "SELECT username, COALESCE(SUM(quota),0) AS q FROM logs \
             WHERE created_at >= ? AND type = ? GROUP BY username ORDER BY q DESC LIMIT ?",
        )
        .bind(start_ts)
        .bind(nac_core::constant::log_type::CONSUME)
        .bind(limit.clamp(1, 50))
        .fetch_all(self.db().pool())
        .await
        .map_err(|e| self.db_err("top_users", e))?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push((get_str(&r, "username")?, get_i64(&r, "q")?));
        }
        Ok(out)
    }

    /// 用户增长（按天）。
    pub async fn user_growth(&self, days: i64) -> Result<Vec<(i64, i64)>> {
        let start = now_ts() - days.clamp(1, 365) * 86400;
        let rows = sqlx::query(
            "SELECT created_at FROM users WHERE deleted_at = 0 AND created_at >= ? ORDER BY created_at",
        )
        .bind(start)
        .fetch_all(self.db().pool())
        .await
        .map_err(|e| self.db_err("user_growth", e))?;
        let mut map: std::collections::BTreeMap<i64, i64> = std::collections::BTreeMap::new();
        for r in rows {
            let ts = get_i64(&r, "created_at")?;
            *map.entry(ts / 86400 * 86400).or_insert(0) += 1;
        }
        Ok(map.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn options_upsert_and_cache() {
        let s = super::super::test_store().await;
        s.set_options(&[OptionItem {
            key: "site_name".into(),
            value: "New API".into(),
        }])
        .await
        .unwrap();
        assert_eq!(
            s.get_option("site_name").await.unwrap().as_deref(),
            Some("New API")
        );
        // 覆盖写
        s.set_options(&[OptionItem {
            key: "site_name".into(),
            value: "NAC".into(),
        }])
        .await
        .unwrap();
        assert_eq!(
            s.get_option("site_name").await.unwrap().as_deref(),
            Some("NAC")
        );
        // 缓存必须失效，否则读到旧值
        assert_eq!(s.all_options().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn option_typed_helpers() {
        let s = super::super::test_store().await;
        s.set_options(&[
            OptionItem {
                key: "flag".into(),
                value: "true".into(),
            },
            OptionItem {
                key: "num".into(),
                value: "42".into(),
            },
            OptionItem {
                key: "price".into(),
                value: "1.5".into(),
            },
        ])
        .await
        .unwrap();
        assert!(s.get_option_bool("flag", false).await);
        assert_eq!(s.get_option_i64("num", 0).await, 42);
        assert!((s.get_option_f64("price", 0.0).await - 1.5).abs() < 1e-9);
        assert_eq!(s.get_option_i64("missing", -1).await, -1);
    }

    #[tokio::test]
    async fn redeem_happy_path() {
        let s = super::super::test_store().await;
        let uid = s
            .create_user(&nac_core::model::User {
                username: "r1".into(),
                status: 1,
                role: 1,
                group: "default".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        s.create_redemptions(&[Redemption {
            key: "AAAA-BBBB".into(),
            quota: 500,
            expired_time: -1,
            created_time: now_ts(),
            name: "test".into(),
            ..Default::default()
        }])
        .await
        .unwrap();

        let got = s.redeem("AAAA-BBBB", uid).await.unwrap();
        assert_eq!(got, 500);
        let u = s.find_user_by_id(uid).await.unwrap().unwrap();
        assert_eq!(u.quota, 500);
    }

    #[tokio::test]
    async fn redeem_twice_rejected() {
        let s = super::super::test_store().await;
        let uid = s
            .create_user(&nac_core::model::User {
                username: "r2".into(),
                status: 1,
                group: "default".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        s.create_redemptions(&[Redemption {
            key: "CCCC-DDDD".into(),
            quota: 100,
            expired_time: -1,
            created_time: now_ts(),
            ..Default::default()
        }])
        .await
        .unwrap();
        s.redeem("CCCC-DDDD", uid).await.unwrap();
        let err = s.redeem("CCCC-DDDD", uid).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Conflict);
        let u = s.find_user_by_id(uid).await.unwrap().unwrap();
        assert_eq!(u.quota, 100, "重复核销不得重复加额度");
    }

    #[tokio::test]
    async fn redeem_expired_rejected() {
        let s = super::super::test_store().await;
        s.create_redemptions(&[Redemption {
            key: "EEEE-FFFF".into(),
            quota: 100,
            expired_time: 1000,
            ..Default::default()
        }])
        .await
        .unwrap();
        let err = s.redeem("EEEE-FFFF", 1).await.unwrap_err();
        assert_eq!(err.code, ErrorCode::ValidationFailed);
    }

    #[tokio::test]
    async fn topup_completion_is_idempotent() {
        let s = super::super::test_store().await;
        let uid = s
            .create_user(&nac_core::model::User {
                username: "t1".into(),
                status: 1,
                group: "default".into(),
                ..Default::default()
            })
            .await
            .unwrap();
        s.create_topup(&TopUp {
            user_id: uid,
            amount: 1000,
            money: 0.002,
            trade_no: "TRADE-1".into(),
            payment_method: "alipay".into(),
            create_time: now_ts(),
            ..Default::default()
        })
        .await
        .unwrap();

        assert_eq!(s.complete_topup("TRADE-1").await.unwrap(), 1000);
        // 支付平台重复回调
        assert_eq!(s.complete_topup("TRADE-1").await.unwrap(), 0);
        let u = s.find_user_by_id(uid).await.unwrap().unwrap();
        assert_eq!(u.quota, 1000);
    }

    #[tokio::test]
    async fn group_default_protected() {
        let s = super::super::test_store().await;
        s.upsert_group(&GroupRatio {
            group_name: "default".into(),
            ratio: 1.0,
            is_default: 1,
            ..Default::default()
        })
        .await
        .unwrap();
        let err = s.delete_group("default").await.unwrap_err();
        assert_eq!(err.code, ErrorCode::Conflict);
    }

    #[tokio::test]
    async fn model_upsert_updates_ratio() {
        let s = super::super::test_store().await;
        s.upsert_model(&ModelMeta {
            model_name: "gpt-4o".into(),
            ratio: 2.5,
            completion_ratio: 4.0,
            ..Default::default()
        })
        .await
        .unwrap();
        s.upsert_model(&ModelMeta {
            model_name: "gpt-4o".into(),
            ratio: 3.0,
            completion_ratio: 4.0,
            ..Default::default()
        })
        .await
        .unwrap();
        let ms = s.list_models("").await.unwrap();
        assert_eq!(ms.len(), 1);
        assert!((ms[0].ratio - 3.0).abs() < 1e-9);
    }

    #[tokio::test]
    async fn stats_reflect_data() {
        let s = super::super::test_store().await;
        s.create_user(&nac_core::model::User {
            username: "s1".into(),
            status: 1,
            group: "default".into(),
            ..Default::default()
        })
        .await
        .unwrap();
        let st = s.system_stats().await.unwrap();
        assert_eq!(st.users, 1);
        assert_eq!(st.channels, 0);
    }

    #[tokio::test]
    async fn audit_write_never_blocks() {
        let s = super::super::test_store().await;
        s.audit(AuditLog {
            actor_id: 1,
            actor_name: "root".into(),
            action: "channel.delete".into(),
            target_type: "channel".into(),
            target_id: "7".into(),
            success: 1,
            ..Default::default()
        })
        .await;
        let (rows, total) = s
            .list_audit_logs(PageReq::new(1, 10), "", "", 0, 0)
            .await
            .unwrap();
        assert_eq!(total, 1);
        assert_eq!(rows[0].action, "channel.delete");
    }
}
