//! 日志仓储 + 异步批量写入器。
//!
//! ## 为什么不逐条 INSERT
//!
//! 阶段 0 定位到的最大写入瓶颈（B-01）：原项目 `model/log.go:149` 每条请求一次同步
//! `INSERT`，在 1k QPS 下数据库 100% 时间在写日志。这里改为：
//!
//! ```text
//! 转发完成 ──try_send──> 有界 channel ──batch──> 单次多值 INSERT
//!                │(满)
//!                └──> 丢弃 + 计数（绝不阻塞转发）
//! ```
//!
//! 语义取舍：**允许丢日志，不允许拖慢转发**。丢弃量通过
//! `nac_log_dropped_total` 暴露，运维可据此调大 batch/容量。

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use nac_core::error::Result;
use nac_core::model::Log;
use nac_core::types::{now_ts, PageReq};
use sqlx::{Any, Row};
use tokio::sync::mpsc;

use super::{get_i64, get_str, Store};

/// 日志过滤器。所有字段可选，空值不参与条件。
#[derive(Debug, Clone, Default)]
pub struct LogFilter {
    pub start_ts: i64,
    pub end_ts: i64,
    pub user_id: Option<i64>,
    pub token_id: Option<i64>,
    pub channel_id: Option<i64>,
    pub log_type: Option<i32>,
    pub model: String,
    pub keyword: String,
    pub request_id: String,
}

impl LogFilter {
    pub fn with_range(start_ts: i64, end_ts: i64) -> Self {
        Self {
            start_ts,
            end_ts,
            ..Default::default()
        }
    }

    /// 构造 WHERE 片段与绑定值。绑定值用 `String` 统一承载，
    /// `Any` driver 的 bind 是泛型的，无法放进同一个 Vec，故此处返回 SQL + 顺序访问器。
    fn build(&self) -> (String, Vec<Bind>) {
        let mut sql = String::from(" WHERE 1=1");
        let mut binds: Vec<Bind> = Vec::new();
        if self.start_ts > 0 {
            sql.push_str(" AND created_at >= ?");
            binds.push(Bind::I64(self.start_ts));
        }
        if self.end_ts > 0 {
            sql.push_str(" AND created_at <= ?");
            binds.push(Bind::I64(self.end_ts));
        }
        if let Some(v) = self.user_id {
            sql.push_str(" AND user_id = ?");
            binds.push(Bind::I64(v));
        }
        if let Some(v) = self.token_id {
            sql.push_str(" AND token_id = ?");
            binds.push(Bind::I64(v));
        }
        if let Some(v) = self.channel_id {
            sql.push_str(" AND channel_id = ?");
            binds.push(Bind::I64(v));
        }
        if let Some(v) = self.log_type {
            sql.push_str(" AND type = ?");
            binds.push(Bind::I32(v));
        }
        if !self.model.trim().is_empty() {
            sql.push_str(" AND model_name = ?");
            binds.push(Bind::Str(self.model.trim().to_string()));
        }
        if !self.keyword.trim().is_empty() {
            sql.push_str(" AND (content LIKE ? OR username LIKE ? OR token_name LIKE ?)");
            let k = format!("%{}%", self.keyword.trim());
            binds.push(Bind::Str(k.clone()));
            binds.push(Bind::Str(k.clone()));
            binds.push(Bind::Str(k));
        }
        if !self.request_id.trim().is_empty() {
            sql.push_str(" AND request_id = ?");
            binds.push(Bind::Str(self.request_id.trim().to_string()));
        }
        (sql, binds)
    }
}

#[derive(Clone)]
enum Bind {
    I64(i64),
    I32(i32),
    Str(String),
}

/// 给 `sqlx::query`/`query_scalar` 顺序绑定。
macro_rules! bind_all {
    ($q:expr, $binds:expr) => {{
        let mut q = $q;
        for b in $binds {
            q = match b {
                Bind::I64(v) => q.bind(v),
                Bind::I32(v) => q.bind(v),
                Bind::Str(v) => q.bind(v),
            };
        }
        q
    }};
}

impl Store {
    /// 单条写入（管理面操作日志、审计等低频场景）。
    pub async fn insert_log(&self, l: &Log) -> Result<i64> {
        let res = sqlx::query(
            "INSERT INTO logs (user_id, created_at, type, content, username, token_name, \
             model_name, quota, prompt_tokens, completion_tokens, use_time, is_stream, \
             channel_id, channel_name, token_id, group_name, ip, request_id, \
             upstream_request_id, other) VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
        )
        .bind(l.user_id)
        .bind(l.created_at)
        .bind(l.r#type)
        .bind(&l.content)
        .bind(&l.username)
        .bind(&l.token_name)
        .bind(&l.model_name)
        .bind(l.quota)
        .bind(l.prompt_tokens)
        .bind(l.completion_tokens)
        .bind(l.use_time)
        .bind(l.is_stream)
        .bind(l.channel_id)
        .bind(&l.channel_name)
        .bind(l.token_id)
        .bind(&l.group)
        .bind(&l.ip)
        .bind(&l.request_id)
        .bind(&l.upstream_request_id)
        .bind(&l.other)
        .execute(self.db().pool())
        .await
        .map_err(|e| self.db_err("insert_log", e))?;
        Ok(res.last_insert_id().unwrap_or(0) as i64)
    }

    /// 批量写入。单条多值 INSERT，N 条日志一次往返。
    ///
    /// 单批上限由调用方控制（建议 ≤ 500），过大将触及 PostgreSQL 的 65535 参数上限
    /// （20 列 × 500 = 10000，安全）。
    pub async fn insert_logs(&self, logs: &[Log]) -> Result<()> {
        if logs.is_empty() {
            return Ok(());
        }
        let mut sql = String::from(
            "INSERT INTO logs (user_id, created_at, type, content, username, token_name, \
             model_name, quota, prompt_tokens, completion_tokens, use_time, is_stream, \
             channel_id, channel_name, token_id, group_name, ip, request_id, \
             upstream_request_id, other) VALUES ",
        );
        let row = "(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)";
        sql.push_str(&vec![row; logs.len()].join(","));
        let mut q = sqlx::query(&sql);
        for l in logs {
            q = q
                .bind(l.user_id)
                .bind(l.created_at)
                .bind(l.r#type)
                .bind(&l.content)
                .bind(&l.username)
                .bind(&l.token_name)
                .bind(&l.model_name)
                .bind(l.quota)
                .bind(l.prompt_tokens)
                .bind(l.completion_tokens)
                .bind(l.use_time)
                .bind(l.is_stream)
                .bind(l.channel_id)
                .bind(&l.channel_name)
                .bind(l.token_id)
                .bind(&l.group)
                .bind(&l.ip)
                .bind(&l.request_id)
                .bind(&l.upstream_request_id)
                .bind(&l.other);
        }
        q.execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("insert_logs", e))?;
        Ok(())
    }

    /// 分页查询日志。
    pub async fn query_logs(&self, page: PageReq, f: &LogFilter) -> Result<(Vec<Log>, i64)> {
        let (where_sql, binds) = f.build();
        let __sql_0 = format!("SELECT count(*) FROM logs{where_sql}");
        let count_q = bind_all!(sqlx::query_scalar::<_, i64>(&__sql_0), binds.clone());
        let total = count_q
            .fetch_one(self.db().pool())
            .await
            .map_err(|e| self.db_err("count_logs", e))?;

        let (limit, offset) = super::limit_clause(page);
        let __sql_1 = format!("SELECT * FROM logs{where_sql} ORDER BY id DESC LIMIT ? OFFSET ?");
        let list_q = bind_all!(sqlx::query_as::<Any, Log>(&__sql_1), binds);
        let items = list_q
            .bind(limit)
            .bind(offset)
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("query_logs", e))?;
        Ok((items, total))
    }

    pub async fn find_log_by_id(&self, id: i64) -> Result<Option<Log>> {
        sqlx::query_as::<Any, Log>("SELECT * FROM logs WHERE id = ?")
            .bind(id)
            .fetch_optional(self.db().pool())
            .await
            .map_err(|e| self.db_err("find_log_by_id", e))
    }

    /// 聚合统计：请求数、消耗额度、成功数（无错误日志视为成功）。
    pub async fn log_summary(&self, f: &LogFilter) -> Result<LogSummary> {
        let (where_sql, binds) = f.build();
        let __sql_2 = format!(
            "SELECT count(*) AS total, \
                         COALESCE(SUM(quota),0) AS quota, \
                         COALESCE(SUM(prompt_tokens),0) AS pt, \
                         COALESCE(SUM(completion_tokens),0) AS ct, \
                         COALESCE(AVG(use_time),0) AS avg_time FROM logs{where_sql}"
        );
        let q = bind_all!(sqlx::query(&__sql_2), binds);
        let row = q
            .fetch_one(self.db().pool())
            .await
            .map_err(|e| self.db_err("log_summary", e))?;
        Ok(LogSummary {
            total: get_i64(&row, "total").unwrap_or(0),
            quota: get_i64(&row, "quota").unwrap_or(0),
            prompt_tokens: get_i64(&row, "pt").unwrap_or(0),
            completion_tokens: get_i64(&row, "ct").unwrap_or(0),
            avg_use_time: row
                .try_get::<Option<f64>, _>("avg_time")
                .ok()
                .flatten()
                .unwrap_or(0.0),
        })
    }

    /// 按模型聚合（仪表盘「模型分布」）。
    pub async fn log_by_model(&self, f: &LogFilter) -> Result<Vec<(String, i64, i64)>> {
        let (where_sql, binds) = f.build();
        let __sql_3 = format!(
            "SELECT model_name, count(*) AS c, COALESCE(SUM(quota),0) AS q \
                         FROM logs{where_sql} GROUP BY model_name ORDER BY q DESC LIMIT 20"
        );
        let q = bind_all!(sqlx::query(&__sql_3), binds);
        let rows = q
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("log_by_model", e))?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push((
                super::get_str(&r, "model_name")?,
                get_i64(&r, "c")?,
                get_i64(&r, "q")?,
            ));
        }
        Ok(out)
    }

    /// 时间序列（按小时/天分桶）。SQLite 用 `strftime`，MySQL 用 `FROM_UNIXTIME`，
    /// 这里统一在应用层分桶，避免方言分支——日志量在查询窗口内有限，代价可接受。
    pub async fn log_timeseries(
        &self,
        f: &LogFilter,
        bucket_secs: i64,
    ) -> Result<Vec<(i64, i64, i64)>> {
        let (where_sql, binds) = f.build();
        let __sql_4 =
            format!("SELECT created_at, quota FROM logs{where_sql} ORDER BY created_at ASC");
        let q = bind_all!(sqlx::query(&__sql_4), binds);
        let rows = q
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("log_timeseries", e))?;
        let bucket = bucket_secs.max(60);
        let mut map: std::collections::BTreeMap<i64, (i64, i64)> =
            std::collections::BTreeMap::new();
        for r in rows {
            let ts = get_i64(&r, "created_at")?;
            let quota = get_i64(&r, "quota")?;
            let b = ts / bucket * bucket;
            let e = map.entry(b).or_insert((0, 0));
            e.0 += 1;
            e.1 += quota;
        }
        Ok(map.into_iter().map(|(k, (c, q))| (k, c, q)).collect())
    }

    /// 清空聚合：按「时间桶 × 模型」统计请求数与额度。
    ///
    /// 概览页的消费曲线是**双维度**的（横轴时间、系列模型），`log_timeseries`
    /// 只给时间维度、`log_by_model` 只给模型维度，都不够用。这里一次扫表
    /// 在内存里分桶，避免 N 个模型发 N 次查询。
    ///
    /// 返回 `(bucket_ts, model_name, requests, quota, prompt_tokens, completion_tokens)`。
    pub async fn log_bucket_by_model(
        &self,
        f: &LogFilter,
        bucket_secs: i64,
    ) -> Result<Vec<(i64, String, i64, i64, i64, i64)>> {
        let (where_sql, binds) = f.build();
        let sql = format!(
            "SELECT created_at, model_name, quota, prompt_tokens, completion_tokens \
             FROM logs{where_sql} ORDER BY created_at ASC"
        );
        let q = bind_all!(sqlx::query(&sql), binds);
        let rows = q
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("log_bucket_by_model", e))?;
        let bucket = bucket_secs.max(60);
        let mut map: std::collections::BTreeMap<(i64, String), (i64, i64, i64, i64)> =
            std::collections::BTreeMap::new();
        for r in rows {
            let ts = get_i64(&r, "created_at")?;
            let model = get_str(&r, "model_name").unwrap_or_default();
            let quota = get_i64(&r, "quota").unwrap_or(0);
            let pt = get_i64(&r, "prompt_tokens").unwrap_or(0);
            let ct = get_i64(&r, "completion_tokens").unwrap_or(0);
            let e = map.entry((ts / bucket * bucket, model)).or_insert((0, 0, 0, 0));
            e.0 += 1;
            e.1 += quota;
            e.2 += pt;
            e.3 += ct;
        }
        Ok(map
            .into_iter()
            .map(|((ts, m), (c, q, pt, ct))| (ts, m, c, q, pt, ct))
            .collect())
    }

    /// 清理旧日志。返回删除行数。
    pub async fn purge_logs_before(&self, ts: i64) -> Result<u64> {
        let res = sqlx::query("DELETE FROM logs WHERE created_at < ?")
            .bind(ts)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("purge_logs", e))?;
        Ok(res.rows_affected())
    }

    pub async fn count_logs(&self) -> Result<i64> {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM logs")
            .fetch_one(self.db().pool())
            .await
            .map_err(|e| self.db_err("count_logs", e))
    }

    /// 导出用游标读取，避免一次性把十万行读进内存。
    pub async fn scan_logs(&self, f: &LogFilter, after_id: i64, limit: i64) -> Result<Vec<Log>> {
        let (where_sql, binds) = f.build();
        let sql = format!("SELECT * FROM logs{where_sql} AND id > ? ORDER BY id ASC LIMIT ?");
        let q = bind_all!(sqlx::query_as::<Any, Log>(&sql), binds);
        q.bind(after_id)
            .bind(limit.clamp(1, 5000))
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("scan_logs", e))
    }
}

#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
pub struct LogSummary {
    pub total: i64,
    pub quota: i64,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub avg_use_time: f64,
}

// ============================================================================
// 异步批量写入器
// ============================================================================

/// 日志异步落库器。持有有界队列，队列满时丢弃并计数。
pub struct LogSink {
    tx: mpsc::Sender<Log>,
    dropped: Arc<AtomicU64>,
    written: Arc<AtomicU64>,
}

impl LogSink {
    /// 启动后台刷盘任务。
    ///
    /// - `capacity`：队列容量，建议 = batch_size × 20，可吸收 20 个批次的瞬时峰值；
    /// - `batch_size`：单次 INSERT 的行数；
    /// - `interval_ms`：最长等待时间，保证低流量时日志也能及时落库。
    pub fn spawn(store: Store, capacity: usize, batch_size: usize, interval_ms: u64) -> Self {
        let (tx, mut rx) = mpsc::channel::<Log>(capacity.max(1));
        let dropped = Arc::new(AtomicU64::new(0));
        let written = Arc::new(AtomicU64::new(0));
        let written2 = written.clone();
        let batch = batch_size.clamp(1, 500);
        let interval = Duration::from_millis(interval_ms.max(50));

        tokio::spawn(async move {
            let mut buf: Vec<Log> = Vec::with_capacity(batch);
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    maybe = rx.recv() => {
                        match maybe {
                            Some(l) => {
                                buf.push(l);
                                if buf.len() >= batch {
                                    flush(&store, &mut buf, &written2).await;
                                }
                            }
                            // 所有发送端已释放：把剩余刷完退出
                            None => {
                                flush(&store, &mut buf, &written2).await;
                                break;
                            }
                        }
                    }
                    _ = ticker.tick() => {
                        if !buf.is_empty() {
                            flush(&store, &mut buf, &written2).await;
                        }
                    }
                }
            }
            tracing::info!(
                written = written2.load(Ordering::Relaxed),
                "日志刷盘任务退出"
            );
        });

        Self {
            tx,
            dropped,
            written,
        }
    }

    /// 非阻塞投递。转发路径**永不等待**，队列满即丢弃。
    pub fn try_send(&self, log: Log) {
        if let Err(mpsc::error::TrySendError::Full(_)) = self.tx.try_send(log) {
            let n = self.dropped.fetch_add(1, Ordering::Relaxed);
            // 采样告警：每 1000 条提示一次，避免日志风暴
            if n.is_multiple_of(1000) {
                tracing::warn!(dropped_total = n + 1, "日志队列已满，正在丢弃日志");
            }
        }
    }

    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    pub fn written(&self) -> u64 {
        self.written.load(Ordering::Relaxed)
    }

    /// 优雅停机：等待队列排空（最多 5 秒）。
    pub async fn shutdown(&self) {
        // 通过关闭发送端让后台任务 flush 后退出；Store 侧持有的是 Arc<LogSink>，
        // 这里只需要给后台任务一点时间。
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while !self.tx.is_closed() && tokio::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(50)).await;
            if self.tx.capacity() == self.tx.max_capacity() {
                break; // 队列已空
            }
        }
    }
}

async fn flush(store: &Store, buf: &mut Vec<Log>, written: &Arc<AtomicU64>) {
    if buf.is_empty() {
        return;
    }
    let batch = std::mem::take(buf);
    let n = batch.len();
    match store.insert_logs(&batch).await {
        Ok(()) => {
            written.fetch_add(n as u64, Ordering::Relaxed);
        }
        Err(e) => {
            // 一次重试：常见原因是 SQLITE_BUSY 或瞬时连接失败
            tracing::warn!(error = %e, count = n, "批量写日志失败，重试一次");
            if let Err(e2) = store.insert_logs(&batch).await {
                tracing::error!(error = %e2, count = n, "批量写日志最终失败，本批丢弃");
            }
        }
    }
    buf.reserve(batch.len().min(200));
}

/// 构造一条消费日志的便捷函数，减少调用点样板。
/// 构造一条消费日志。
///
/// 参数多是有意的：调用方（中继结算）手上正好是这些字段，改成结构体会让热路径
/// 多一次构造与移动，且字段顺序与 `logs` 表列序一致，便于对照。
#[allow(clippy::too_many_arguments)]
pub fn consume_log(
    user_id: i64,
    username: &str,
    token_id: i64,
    token_name: &str,
    model: &str,
    quota: i64,
    prompt_tokens: i32,
    completion_tokens: i32,
    use_time: f64,
    is_stream: bool,
    channel_id: i64,
    channel_name: &str,
    group: &str,
    ip: &str,
    request_id: &str,
) -> Log {
    Log {
        user_id,
        created_at: now_ts(),
        r#type: nac_core::constant::log_type::CONSUME,
        content: String::new(),
        username: username.to_string(),
        token_name: token_name.to_string(),
        model_name: model.to_string(),
        quota,
        prompt_tokens,
        completion_tokens,
        use_time,
        is_stream: nac_core::types::boolserde::i(is_stream),
        channel_id,
        channel_name: channel_name.to_string(),
        token_id,
        group: group.to_string(),
        ip: ip.to_string(),
        request_id: request_id.to_string(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nac_core::constant::log_type;

    async fn seed(s: &Store, n: usize) {
        for i in 0..n {
            s.insert_log(&Log {
                user_id: 1,
                created_at: 1000 + i as i64,
                r#type: log_type::CONSUME,
                model_name: if i % 2 == 0 {
                    "gpt-4o".into()
                } else {
                    "claude".into()
                },
                quota: 10,
                prompt_tokens: 5,
                completion_tokens: 5,
                use_time: 0.5,
                ..Default::default()
            })
            .await
            .unwrap();
        }
    }

    #[tokio::test]
    async fn insert_and_query() {
        let s = super::super::test_store().await;
        seed(&s, 5).await;
        let (rows, total) = s
            .query_logs(PageReq::new(1, 10), &LogFilter::default())
            .await
            .unwrap();
        assert_eq!(total, 5);
        assert_eq!(rows.len(), 5);
        // 默认按 id 倒序
        assert_eq!(
            rows[0].model_name, "gpt-4o",
            "id 倒序：最后插入的是 i=4（偶数 → gpt-4o）"
        );
    }

    #[tokio::test]
    async fn batch_insert_counts_match() {
        let s = super::super::test_store().await;
        let logs: Vec<Log> = (0..50)
            .map(|i| Log {
                user_id: 1,
                created_at: 2000 + i,
                r#type: log_type::CONSUME,
                ..Default::default()
            })
            .collect();
        s.insert_logs(&logs).await.unwrap();
        assert_eq!(s.count_logs().await.unwrap(), 50);
    }

    #[tokio::test]
    async fn filter_by_model_and_time() {
        let s = super::super::test_store().await;
        seed(&s, 10).await;
        let f = LogFilter {
            model: "gpt-4o".into(),
            start_ts: 1000,
            end_ts: 2000,
            ..Default::default()
        };
        let (_, total) = s.query_logs(PageReq::new(1, 10), &f).await.unwrap();
        assert_eq!(total, 5);
    }

    #[tokio::test]
    async fn keyword_searches_content() {
        let s = super::super::test_store().await;
        s.insert_log(&Log {
            created_at: 1,
            r#type: log_type::CONSUME,
            content: "upstream returned 429".into(),
            ..Default::default()
        })
        .await
        .unwrap();
        let f = LogFilter {
            keyword: "429".into(),
            ..Default::default()
        };
        let (rows, total) = s.query_logs(PageReq::new(1, 10), &f).await.unwrap();
        assert_eq!(total, 1);
        assert!(rows[0].content.contains("429"));
    }

    #[tokio::test]
    async fn summary_aggregates() {
        let s = super::super::test_store().await;
        seed(&s, 4).await;
        let sum = s.log_summary(&LogFilter::default()).await.unwrap();
        assert_eq!(sum.total, 4);
        assert_eq!(sum.quota, 40);
        assert_eq!(sum.prompt_tokens, 20);
    }

    #[tokio::test]
    async fn timeseries_buckets() {
        let s = super::super::test_store().await;
        seed(&s, 4).await;
        let ts = s.log_timeseries(&LogFilter::default(), 3600).await.unwrap();
        assert_eq!(ts.len(), 1, "1000~1003 秒应落在同一小时桶");
        assert_eq!(ts[0].1, 4);
    }

    #[tokio::test]
    async fn purge_removes_old() {
        let s = super::super::test_store().await;
        seed(&s, 4).await;
        let n = s.purge_logs_before(1002).await.unwrap();
        assert_eq!(n, 2);
        assert_eq!(s.count_logs().await.unwrap(), 2);
    }

    #[tokio::test]
    async fn sink_writes_asynchronously() {
        let s = super::super::test_store().await;
        let sink = LogSink::spawn(s.clone(), 100, 10, 50);
        for i in 0..25 {
            sink.try_send(Log {
                created_at: 5000 + i,
                r#type: log_type::CONSUME,
                ..Default::default()
            });
        }
        // 等待刷盘（50ms 间隔 + 余量）
        for _ in 0..40 {
            if s.count_logs().await.unwrap() >= 25 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        assert_eq!(s.count_logs().await.unwrap(), 25);
        assert_eq!(sink.dropped(), 0);
        assert_eq!(sink.written(), 25);
    }
}
