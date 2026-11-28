//! 仓储层。所有 SQL 集中在此，上层（auth/billing/api）不写裸 SQL。

pub mod admin;
pub mod channel;
pub mod log;
pub mod session;
pub mod token;
pub mod user;
pub mod vendor;

use std::sync::Arc;

use nac_core::error::{AppError, ErrorCode, Result};
use sqlx::any::AnyRow;
use sqlx::Row;

use crate::cache::Cache;
use crate::db::Database;

/// 数据访问门面。持有连接池与缓存，克隆成本极低。
#[derive(Clone)]
pub struct Store {
    db: Database,
    cache: Arc<dyn Cache>,
}

impl Store {
    pub fn new(db: Database, cache: Arc<dyn Cache>) -> Self {
        Self { db, cache }
    }

    /// 建一个内存 SQLite 库（已建表）。
    ///
    /// 供集成测试与「本地零配置试跑」使用。**不可用于生产**：数据随进程消失，
    /// 且单连接（SQLite 内存库的多个连接看到的是不同数据库）。
    pub async fn in_memory() -> Result<Self> {
        use crate::cache::MemoryCache;
        use nac_config::DatabaseSection;

        let cfg = DatabaseSection {
            dsn: "sqlite::memory:".into(),
            max_connections: 1,
            min_connections: 1,
            ..Default::default()
        };
        let db = Database::connect(&cfg).await?;
        db.migrate().await?;
        Ok(Self::new(db, Arc::new(MemoryCache::new())))
    }

    pub fn db(&self) -> &Database {
        &self.db
    }

    pub fn cache(&self) -> &Arc<dyn Cache> {
        &self.cache
    }

    /// 统一把 `sqlx::Error` 折叠成 500，并保留原始信息到日志（不回传给客户端）。
    pub(crate) fn db_err(&self, ctx: &str, e: sqlx::Error) -> AppError {
        tracing::error!(context = ctx, error = %e, "database error");
        AppError::new(ErrorCode::DatabaseError, format!("{ctx}: {e}"))
    }
}

/// 插入并取回自增主键。
///
/// `sqlx::Any` 的 `last_insert_id()` 在 SQLite 下恒为 `None`（驱动未实现），
/// 因此不能用「执行后取 last_insert_id」这一套。这里按方言分流：
/// - SQLite / PostgreSQL：`INSERT ... RETURNING id`（原生支持，一次往返）；
/// - MySQL：事务内 `INSERT` + `SELECT LAST_INSERT_ID()`（必须同连接，故走事务）。
macro_rules! insert_returning_id {
    ($store:expr, $sql:expr, [$($bind:expr),* $(,)?]) => {{
        let __kind = $store.db().kind();
        if __kind == nac_config::DbKind::MySql {
            let mut __tx = $store
                .db()
                .pool()
                .begin()
                .await
                .map_err(|e| $store.db_err("insert_begin", e))?;
            #[allow(unused_mut)]
            let mut __q = sqlx::query($sql);
            $( __q = __q.bind($bind); )*
            __q.execute(&mut *__tx)
                .await
                .map_err(|e| $store.db_err("insert", e))?;
            let __id: i64 = sqlx::query_scalar("SELECT LAST_INSERT_ID()")
                .fetch_one(&mut *__tx)
                .await
                .map_err(|e| $store.db_err("last_insert_id", e))?;
            __tx.commit()
                .await
                .map_err(|e| $store.db_err("insert_commit", e))?;
            __id
        } else {
            let __sql = format!("{} RETURNING id", $sql);
            #[allow(unused_mut)]
            let mut __q = sqlx::query_scalar::<_, i64>(&__sql);
            $( __q = __q.bind($bind); )*
            __q.fetch_one($store.db().pool())
                .await
                .map_err(|e| $store.db_err("insert_returning", e))?
        }
    }};
}

pub(crate) use insert_returning_id;

// ---------------------------------------------------------------- 取值助手
//
// `sqlx::Any` 的行取值是运行时按列名查找，缺失列会返回 Error 而不是 panic。
// 这些助手把「列名拼错」从运行时 500 变成启动/测试期就能发现的问题。

pub(crate) fn get_i64(row: &AnyRow, col: &str) -> Result<i64> {
    row.try_get::<i64, _>(col)
        .or_else(|_| row.try_get::<i32, _>(col).map(|v| v as i64))
        .map_err(|e| AppError::new(ErrorCode::DatabaseError, format!("列 {col}: {e}")))
}

pub(crate) fn get_i32(row: &AnyRow, col: &str) -> Result<i32> {
    row.try_get::<i32, _>(col)
        .or_else(|_| row.try_get::<i64, _>(col).map(|v| v as i32))
        .map_err(|e| AppError::new(ErrorCode::DatabaseError, format!("列 {col}: {e}")))
}

pub(crate) fn get_str(row: &AnyRow, col: &str) -> Result<String> {
    row.try_get::<String, _>(col)
        .or_else(|_| {
            row.try_get::<Option<String>, _>(col)
                .map(|v| v.unwrap_or_default())
        })
        .map_err(|e| AppError::new(ErrorCode::DatabaseError, format!("列 {col}: {e}")))
}

/// 布尔取值：兼容 SQLite 的 0/1、MySQL 的 TINYINT、PG 的 BOOLEAN。
/// 不依赖 `sqlx::Any` 对 bool 的跨库支持，避免方言差异导致运行时解码失败。
pub(crate) fn get_bool(row: &AnyRow, col: &str) -> Result<bool> {
    if let Ok(v) = row.try_get::<i64, _>(col) {
        return Ok(v != 0);
    }
    if let Ok(v) = row.try_get::<bool, _>(col) {
        return Ok(v);
    }
    if let Ok(v) = row.try_get::<i32, _>(col) {
        return Ok(v != 0);
    }
    Err(AppError::new(
        ErrorCode::DatabaseError,
        format!("布尔列 {col} 解码失败"),
    ))
}

/// 分页 SQL 片段构造：`LIMIT ? OFFSET ?`。
/// 三库语法一致（MySQL 也支持 `LIMIT n OFFSET m`），无需方言分支。
pub(crate) fn limit_clause(req: nac_core::types::PageReq) -> (i64, i64) {
    (req.limit(), req.offset())
}

#[cfg(test)]
pub(crate) async fn test_store() -> Store {
    use crate::cache::MemoryCache;
    use nac_config::DatabaseSection;

    let cfg = DatabaseSection {
        dsn: "sqlite::memory:".into(),
        max_connections: 1,
        min_connections: 1,
        ..Default::default()
    };
    let db = Database::connect(&cfg).await.expect("connect");
    db.migrate().await.expect("migrate");
    Store::new(db, Arc::new(MemoryCache::new()))
}
