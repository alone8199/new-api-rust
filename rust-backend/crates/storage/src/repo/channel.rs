//! 渠道仓储 + 能力索引（abilities）重建。
//!
//! ## 能力索引的意义
//!
//! 一次转发需要回答「哪个分组下有哪些渠道能跑 gpt-4o」。若每次都 `LIKE '%gpt-4o%'`
//! 扫 `channels.models`，请求量一大就是全表扫描。原项目的做法是把
//! (group, model, channel) 三元组铺成 `abilities` 表，一次全量加载进内存。
//!
//! 这里保留该设计，但重建改为 **增量差分**：只增删变化的行，而不是
//! 「先 DELETE 全表再 INSERT」（原项目 `channel_cache.go` 的全量重建会持有写锁阻塞全站，
//! 见阶段 0 瓶颈 B-02）。

use std::time::Duration;

use nac_core::constant::channel_status;
use nac_core::error::{AppError, Result};
use nac_core::model::{Ability, Channel};
use nac_core::types::{now_ts, PageReq};
use sqlx::{Any, Row};

use super::insert_returning_id;
use super::{get_i64, Store};
use crate::cache::keys;

/// 能力索引缓存 TTL。短 TTL + 写操作主动失效，兼顾多实例一致性。
const ABILITY_TTL_SECS: u64 = 30;

impl Store {
    pub async fn create_channel(&self, c: &Channel) -> Result<i64> {
        let id = insert_returning_id!(
            self,
            "INSERT INTO channels (type, channel_key, openai_organization, test_model, status, \
             name, weight, created_time, test_time, response_time, base_url, other, balance, \
             balance_updated_time, models, group_name, used_quota, model_mapping, \
             status_code_mapping, priority, auto_ban, other_info, tag, setting, param_override, \
             header_override, remark, deleted_at) \
             VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,0)",
            [
                c.r#type,
                &c.key,
                &c.openai_organization,
                &c.test_model,
                c.status,
                &c.name,
                c.weight,
                c.created_time,
                c.test_time,
                c.response_time,
                &c.base_url,
                &c.other,
                c.balance,
                c.balance_updated_time,
                &c.models,
                &c.group,
                c.used_quota,
                &c.model_mapping,
                &c.status_code_mapping,
                c.priority,
                c.auto_ban,
                &c.other_info,
                &c.tag,
                &c.setting,
                &c.param_override,
                &c.header_override,
                &c.remark,
            ]
        );
        self.rebuild_abilities().await?;
        Ok(id)
    }

    pub async fn update_channel(&self, c: &Channel) -> Result<()> {
        sqlx::query(
            "UPDATE channels SET type = ?, channel_key = ?, openai_organization = ?, test_model = ?, \
             status = ?, name = ?, weight = ?, base_url = ?, other = ?, models = ?, group_name = ?, \
             model_mapping = ?, status_code_mapping = ?, priority = ?, auto_ban = ?, other_info = ?, \
             tag = ?, setting = ?, param_override = ?, header_override = ?, remark = ? WHERE id = ?",
        )
        .bind(c.r#type)
        .bind(&c.key)
        .bind(&c.openai_organization)
        .bind(&c.test_model)
        .bind(c.status)
        .bind(&c.name)
        .bind(c.weight)
        .bind(&c.base_url)
        .bind(&c.other)
        .bind(&c.models)
        .bind(&c.group)
        .bind(&c.model_mapping)
        .bind(&c.status_code_mapping)
        .bind(c.priority)
        .bind(c.auto_ban)
        .bind(&c.other_info)
        .bind(&c.tag)
        .bind(&c.setting)
        .bind(&c.param_override)
        .bind(&c.header_override)
        .bind(&c.remark)
        .bind(c.id)
        .execute(self.db().pool())
        .await
        .map_err(|e| self.db_err("update_channel", e))?;
        self.rebuild_abilities().await?;
        Ok(())
    }

    pub async fn find_channel_by_id(&self, id: i64) -> Result<Option<Channel>> {
        sqlx::query_as::<Any, Channel>("SELECT * FROM channels WHERE id = ? AND deleted_at = 0")
            .bind(id)
            .fetch_optional(self.db().pool())
            .await
            .map_err(|e| self.db_err("find_channel_by_id", e))
    }

    /// 删除渠道并清理其能力行。
    pub async fn delete_channel(&self, id: i64) -> Result<()> {
        sqlx::query("UPDATE channels SET deleted_at = ? WHERE id = ?")
            .bind(now_ts())
            .bind(id)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("delete_channel", e))?;
        sqlx::query("DELETE FROM abilities WHERE channel_id = ?")
            .bind(id)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("delete_channel_abilities", e))?;
        self.invalidate_abilities().await;
        Ok(())
    }

    pub async fn list_channels(
        &self,
        page: PageReq,
        keyword: &str,
        type_filter: Option<i32>,
        status_filter: Option<i32>,
        group: &str,
    ) -> Result<(Vec<Channel>, i64)> {
        let kw = format!("%{}%", keyword.trim());
        let has_kw = !keyword.trim().is_empty();
        let mut where_sql = String::from(" WHERE deleted_at = 0");
        if has_kw {
            where_sql.push_str(" AND (name LIKE ? OR models LIKE ? OR IFNULL(tag,'') LIKE ?)");
        }
        if type_filter.is_some() {
            where_sql.push_str(" AND type = ?");
        }
        if status_filter.is_some() {
            where_sql.push_str(" AND status = ?");
        }
        if !group.is_empty() {
            where_sql.push_str(" AND group_name LIKE ?");
        }
        let __sql_0 = format!("SELECT count(*) FROM channels{where_sql}");
        let mut cq = sqlx::query_scalar::<_, i64>(&__sql_0);
        let __sql_1 = format!(
            "SELECT * FROM channels{where_sql} ORDER BY priority DESC, id ASC LIMIT ? OFFSET ?"
        );
        let mut lq = sqlx::query_as::<Any, Channel>(&__sql_1);
        if has_kw {
            cq = cq.bind(&kw).bind(&kw).bind(&kw);
            lq = lq.bind(&kw).bind(&kw).bind(&kw);
        }
        if let Some(t) = type_filter {
            cq = cq.bind(t);
            lq = lq.bind(t);
        }
        if let Some(s) = status_filter {
            cq = cq.bind(s);
            lq = lq.bind(s);
        }
        if !group.is_empty() {
            let g = format!("%{group}%");
            cq = cq.bind(g.clone());
            lq = lq.bind(g);
        }
        let total = cq
            .fetch_one(self.db().pool())
            .await
            .map_err(|e| self.db_err("count_channels", e))?;
        let (limit, offset) = super::limit_clause(page);
        let items = lq
            .bind(limit)
            .bind(offset)
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("list_channels", e))?;
        Ok((items, total))
    }

    pub async fn set_channel_status(&self, id: i64, st: i32) -> Result<()> {
        if ![
            channel_status::ENABLED,
            channel_status::MANUALLY_DISABLED,
            channel_status::AUTO_DISABLED,
        ]
        .contains(&st)
        {
            return Err(AppError::validation("非法渠道状态"));
        }
        sqlx::query("UPDATE channels SET status = ? WHERE id = ?")
            .bind(st)
            .bind(id)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("set_channel_status", e))?;
        // 启停直接影响路由可用性，必须同步 abilities 与缓存
        sqlx::query("UPDATE abilities SET enabled = ? WHERE channel_id = ?")
            .bind(nac_core::types::boolserde::i(st == channel_status::ENABLED))
            .bind(id)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("sync_ability_status", e))?;
        self.invalidate_abilities().await;
        self.cache().del(&keys::channel(id)).await;
        Ok(())
    }

    /// 记录测试结果（连通性测试、余额查询后回写）。
    pub async fn update_channel_health(
        &self,
        id: i64,
        response_time_ms: i64,
        balance: Option<f64>,
    ) -> Result<()> {
        sqlx::query(
            "UPDATE channels SET test_time = ?, response_time = ?, \
             balance = COALESCE(?, balance), balance_updated_time = ? WHERE id = ?",
        )
        .bind(now_ts())
        .bind(response_time_ms)
        .bind(balance)
        .bind(now_ts())
        .bind(id)
        .execute(self.db().pool())
        .await
        .map_err(|e| self.db_err("update_channel_health", e))?;
        self.cache().del(&keys::channel(id)).await;
        Ok(())
    }

    /// 渠道维度消费统计（用于成本分摊与「渠道消耗」展示）。
    pub async fn add_channel_used_quota(&self, id: i64, quota: i64) -> Result<()> {
        if quota <= 0 {
            return Ok(());
        }
        sqlx::query("UPDATE channels SET used_quota = used_quota + ? WHERE id = ?")
            .bind(quota)
            .bind(id)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("add_channel_used_quota", e))?;
        Ok(())
    }

    /// 自动禁用（上游连续失败触发）。
    pub async fn auto_disable_channel(&self, id: i64) -> Result<()> {
        sqlx::query("UPDATE channels SET status = ? WHERE id = ? AND auto_ban = 1")
            .bind(channel_status::AUTO_DISABLED)
            .bind(id)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("auto_disable_channel", e))?;
        sqlx::query("UPDATE abilities SET enabled = ? WHERE channel_id = ?")
            .bind(0i64)
            .bind(id)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("auto_disable_ability", e))?;
        self.invalidate_abilities().await;
        Ok(())
    }

    /// 读取全部启用渠道，供启动预热与定时刷新使用。
    pub async fn load_enabled_channels(&self) -> Result<Vec<Channel>> {
        sqlx::query_as::<Any, Channel>("SELECT * FROM channels WHERE status = ? AND deleted_at = 0")
            .bind(channel_status::ENABLED)
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("load_enabled_channels", e))
    }

    /// 全量重建能力索引（差分）。
    ///
    /// 步骤：
    /// 1. 读出所有启用渠道，计算期望的 (group, model, channel) 集合；
    /// 2. 读出当前 abilities 集合；
    /// 3. 只 DELETE 多余行、INSERT 缺失行，UPDATE 优先级/权重变化的行。
    ///
    /// 相比「TRUNCATE + 全量 INSERT」，行数变化通常是个位数，锁持有时间从秒级降到毫秒级。
    pub async fn rebuild_abilities(&self) -> Result<()> {
        let channels =
            sqlx::query_as::<Any, Channel>("SELECT * FROM channels WHERE deleted_at = 0")
                .fetch_all(self.db().pool())
                .await
                .map_err(|e| self.db_err("rebuild_abilities_load", e))?;

        let mut expected: Vec<Ability> = Vec::new();
        for c in &channels {
            let enabled = c.status == channel_status::ENABLED;
            for g in c.group_list() {
                for m in c.model_list() {
                    expected.push(Ability {
                        group: g.to_string(),
                        model: m.to_string(),
                        channel_id: c.id,
                        enabled: nac_core::types::boolserde::i(enabled),
                        priority: c.priority,
                        weight: c.weight,
                        tag: c.tag.clone(),
                    });
                }
            }
        }

        let existing = sqlx::query_as::<Any, Ability>("SELECT * FROM abilities")
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("rebuild_abilities_existing", e))?;

        let key = |a: &Ability| (a.group.clone(), a.model.clone(), a.channel_id);
        let existing_map: std::collections::HashMap<_, _> =
            existing.iter().map(|a| (key(a), a)).collect();
        let expected_map: std::collections::HashMap<_, _> =
            expected.iter().map(|a| (key(a), a)).collect();

        // 删除多余
        for (k, a) in existing_map.iter() {
            if !expected_map.contains_key(k) {
                sqlx::query(
                    "DELETE FROM abilities WHERE group_name = ? AND model = ? AND channel_id = ?",
                )
                .bind(&a.group)
                .bind(&a.model)
                .bind(a.channel_id)
                .execute(self.db().pool())
                .await
                .map_err(|e| self.db_err("rebuild_abilities_delete", e))?;
            }
        }

        // 新增或更新
        let mut touched = 0usize;
        for (k, a) in expected_map.iter() {
            match existing_map.get(k) {
                None => {
                    sqlx::query(
                        "INSERT INTO abilities (group_name, model, channel_id, enabled, priority, \
                         weight, tag) VALUES (?,?,?,?,?,?,?)",
                    )
                    .bind(&a.group)
                    .bind(&a.model)
                    .bind(a.channel_id)
                    .bind(a.enabled)
                    .bind(a.priority)
                    .bind(a.weight)
                    .bind(&a.tag)
                    .execute(self.db().pool())
                    .await
                    .map_err(|e| self.db_err("rebuild_abilities_insert", e))?;
                    touched += 1;
                }
                Some(old) => {
                    if old.enabled != a.enabled
                        || old.priority != a.priority
                        || old.weight != a.weight
                    {
                        sqlx::query(
                            "UPDATE abilities SET enabled = ?, priority = ?, weight = ? \
                             WHERE group_name = ? AND model = ? AND channel_id = ?",
                        )
                        .bind(a.enabled)
                        .bind(a.priority)
                        .bind(a.weight)
                        .bind(&a.group)
                        .bind(&a.model)
                        .bind(a.channel_id)
                        .execute(self.db().pool())
                        .await
                        .map_err(|e| self.db_err("rebuild_abilities_update", e))?;
                        touched += 1;
                    }
                }
            }
        }

        tracing::debug!(
            expected = expected.len(),
            existing = existing.len(),
            touched,
            "abilities 差分重建完成"
        );
        self.invalidate_abilities().await;
        Ok(())
    }

    /// 读取能力索引（带缓存）。返回按 (group, model) 分组的可用渠道。
    pub async fn load_abilities(&self) -> Result<Vec<Ability>> {
        let ck = keys::abilities();
        if let Some(cached) = self.cache().get(&ck).await {
            if let Ok(v) = serde_json::from_str::<Vec<Ability>>(&cached) {
                return Ok(v);
            }
        }
        let rows = sqlx::query_as::<Any, Ability>("SELECT * FROM abilities WHERE enabled = ?")
            .bind(1i64)
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("load_abilities", e))?;
        if let Ok(json) = serde_json::to_string(&rows) {
            self.cache()
                .set(&ck, &json, Duration::from_secs(ABILITY_TTL_SECS))
                .await;
        }
        Ok(rows)
    }

    pub async fn invalidate_abilities(&self) {
        self.cache().del(&keys::abilities()).await;
    }

    /// 渠道类型分布（管理看板用）。
    pub async fn channel_type_stats(&self) -> Result<Vec<(i32, i64)>> {
        let rows = sqlx::query(
            "SELECT type, count(*) AS c FROM channels WHERE deleted_at = 0 GROUP BY type",
        )
        .fetch_all(self.db().pool())
        .await
        .map_err(|e| self.db_err("channel_type_stats", e))?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push((super::get_i32(&r, "type")?, get_i64(&r, "c")?));
        }
        Ok(out)
    }

    /// 渠道健康分布：启用 / 手动禁用 / 自动禁用。
    pub async fn channel_health_stats(&self) -> Result<(i64, i64, i64)> {
        let row = sqlx::query(
            "SELECT \
             SUM(CASE WHEN status = 1 THEN 1 ELSE 0 END) AS enabled, \
             SUM(CASE WHEN status = 2 THEN 1 ELSE 0 END) AS manual, \
             SUM(CASE WHEN status = 3 THEN 1 ELSE 0 END) AS auto_disabled \
             FROM channels WHERE deleted_at = 0",
        )
        .fetch_one(self.db().pool())
        .await
        .map_err(|e| self.db_err("channel_health_stats", e))?;
        let enabled = row
            .try_get::<Option<i64>, _>("enabled")
            .ok()
            .flatten()
            .unwrap_or(0);
        let manual = row
            .try_get::<Option<i64>, _>("manual")
            .ok()
            .flatten()
            .unwrap_or(0);
        let auto = row
            .try_get::<Option<i64>, _>("auto_disabled")
            .ok()
            .flatten()
            .unwrap_or(0);
        Ok((enabled, manual, auto))
    }

    /// 渠道余额汇总（美元）。
    pub async fn total_channel_balance(&self) -> Result<f64> {
        let row = sqlx::query("SELECT SUM(balance) AS s FROM channels WHERE deleted_at = 0")
            .fetch_one(self.db().pool())
            .await
            .map_err(|e| self.db_err("total_channel_balance", e))?;
        Ok(row
            .try_get::<Option<f64>, _>("s")
            .ok()
            .flatten()
            .unwrap_or(0.0))
    }

    /// 前端下拉用的渠道简要列表（只取必要列，避免把 Key 带到前端）。
    pub async fn list_channel_brief(&self) -> Result<Vec<(i64, String)>> {
        let rows = sqlx::query("SELECT id, name FROM channels WHERE deleted_at = 0 ORDER BY id")
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("list_channel_brief", e))?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push((get_i64(&r, "id")?, super::get_str(&r, "name")?));
        }
        Ok(out)
    }

    fn _unused(&self, _: f64) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chan(name: &str, models: &str, group: &str, priority: i64) -> Channel {
        Channel {
            r#type: 1,
            key: "sk-upstream".into(),
            status: channel_status::ENABLED,
            name: name.into(),
            models: models.into(),
            group: group.into(),
            priority,
            weight: 1,
            created_time: now_ts(),
            auto_ban: 1,
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn create_channel_builds_abilities() {
        let s = super::super::test_store().await;
        s.create_channel(&chan("c1", "gpt-4o,gpt-4o-mini", "default,vip", 10))
            .await
            .unwrap();
        let abs = s.load_abilities().await.unwrap();
        // 2 模型 × 2 分组 = 4 条
        assert_eq!(abs.len(), 4);
        assert!(abs.iter().all(|a| a.enabled != 0));
    }

    #[tokio::test]
    async fn disable_channel_removes_from_route() {
        let s = super::super::test_store().await;
        let id = s
            .create_channel(&chan("c1", "m1", "default", 0))
            .await
            .unwrap();
        s.set_channel_status(id, channel_status::MANUALLY_DISABLED)
            .await
            .unwrap();
        let abs = s.load_abilities().await.unwrap();
        assert!(abs.is_empty(), "禁用渠道不应出现在可用索引中");
    }

    #[tokio::test]
    async fn model_change_updates_abilities_incrementally() {
        let s = super::super::test_store().await;
        let id = s
            .create_channel(&chan("c1", "m1,m2", "default", 0))
            .await
            .unwrap();
        assert_eq!(s.load_abilities().await.unwrap().len(), 2);

        let mut c = s.find_channel_by_id(id).await.unwrap().unwrap();
        c.models = "m2,m3".into();
        s.update_channel(&c).await.unwrap();

        let mut models: Vec<String> = s
            .load_abilities()
            .await
            .unwrap()
            .into_iter()
            .map(|a| a.model)
            .collect();
        models.sort();
        assert_eq!(models, vec!["m2", "m3"], "应新增 m3 并移除 m1");
    }

    #[tokio::test]
    async fn delete_channel_cleans_abilities() {
        let s = super::super::test_store().await;
        let id = s
            .create_channel(&chan("c1", "m1", "default", 0))
            .await
            .unwrap();
        s.delete_channel(id).await.unwrap();
        assert!(s.load_abilities().await.unwrap().is_empty());
        assert!(s.find_channel_by_id(id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn health_stats() {
        let s = super::super::test_store().await;
        let id = s
            .create_channel(&chan("c1", "m1", "default", 0))
            .await
            .unwrap();
        s.create_channel(&chan("c2", "m1", "default", 0))
            .await
            .unwrap();
        s.auto_disable_channel(id).await.unwrap();
        let (enabled, _manual, auto) = s.channel_health_stats().await.unwrap();
        assert_eq!(enabled, 1);
        assert_eq!(auto, 1);
    }

    #[tokio::test]
    async fn list_filters() {
        let s = super::super::test_store().await;
        s.create_channel(&chan("alpha", "m1", "default", 0))
            .await
            .unwrap();
        s.create_channel(&chan("beta", "m2", "vip", 0))
            .await
            .unwrap();
        let (rows, total) = s
            .list_channels(PageReq::new(1, 10), "alpha", None, None, "")
            .await
            .unwrap();
        assert_eq!(total, 1);
        assert_eq!(rows[0].name, "alpha");
    }

    #[tokio::test]
    async fn balance_update_roundtrip() {
        let s = super::super::test_store().await;
        let id = s
            .create_channel(&chan("c1", "m1", "default", 0))
            .await
            .unwrap();
        s.update_channel_health(id, 123, Some(9.5)).await.unwrap();
        let c = s.find_channel_by_id(id).await.unwrap().unwrap();
        assert_eq!(c.response_time, 123);
        assert!((c.balance - 9.5).abs() < 1e-9);
    }
}
