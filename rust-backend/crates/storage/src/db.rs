//! 数据库连接、迁移与健康检查。
//!
//! ## 为什么用 `sqlx::Any`
//!
//! 三种数据库（SQLite / MySQL / PostgreSQL）若各写一套查询，代码量三倍且易漂移。
//! `Any` driver 让同一份 SQL 跑三库，代价是值需要装箱（略高于静态类型 driver）与
//! 不支持方言特有类型（jsonb、数组）。本项目的取舍：
//!
//! - **中继热路径不查库**——令牌/渠道/用户全部走内存缓存（见 `cache` 模块），
//!   因此 `Any` 的装箱成本不在 P99 关键路径上；
//! - 管理面查询是低频操作，多一次装箱无感；
//! - JSON 列统一存 `LONGTEXT`/`TEXT`，不用 `jsonb`，牺牲了 JSON 索引换跨库一致。
//!
//! 若将来某个查询成为瓶颈，可下沉为方言专用实现（`Pool<MySql>` 等），
//! 仓储层已按 trait 隔离，替换不影响上层。

use std::time::Duration;

use nac_config::{DatabaseSection, DbKind};
use nac_core::error::{AppError, ErrorCode, Result};
use sqlx::any::AnyPoolOptions;
use sqlx::{AnyPool, Row};

use crate::schema;

/// 数据库句柄。克隆开销极低（`AnyPool` 内部是 `Arc`）。
#[derive(Clone)]
pub struct Database {
    pool: AnyPool,
    kind: DbKind,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Database")
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl Database {
    /// 建立连接池。SQLite 会自动创建文件并开启 WAL。
    pub async fn connect(cfg: &DatabaseSection) -> Result<Self> {
        sqlx::any::install_default_drivers();
        let kind = cfg.kind();

        let mut opts = AnyPoolOptions::new()
            .max_connections(cfg.max_connections.max(1))
            .min_connections(cfg.min_connections)
            .acquire_timeout(Duration::from_secs(cfg.acquire_timeout_secs.max(1)))
            .idle_timeout(Some(Duration::from_secs(600)))
            .test_before_acquire(true);

        // SQLite 是单写者：连接数过大只会加剧 SQLITE_BUSY。
        if kind == DbKind::Sqlite {
            opts = opts.max_connections(cfg.max_connections.clamp(1, 8));
        }

        let dsn = normalize_dsn(&cfg.dsn, kind);
        let pool = opts
            // PRAGMA 是**连接级**的：只在池上执行一次，后续新建的连接仍是默认值
            // （`synchronous=FULL` 每次提交都 fsync，写路径吞吐会掉一个数量级）。
            // 因此必须挂在 `after_connect` 上，每条连接建立时都执行。
            .after_connect(move |conn, _meta| {
                Box::pin(async move {
                    if kind != DbKind::Sqlite {
                        return Ok(());
                    }
                    // journal_mode 返回一行结果，必须 query 而不是 execute
                    if let Ok(Some(row)) = sqlx::query("PRAGMA journal_mode=WAL")
                        .fetch_optional(&mut *conn)
                        .await
                    {
                        let _ = sqlx::Row::try_get::<String, _>(&row, 0);
                    }
                    for stmt in [
                        // WAL 下 NORMAL 已能保证崩溃一致性，且不必每次提交 fsync
                        "PRAGMA synchronous=NORMAL",
                        // 写锁等待上限：小于 acquire_timeout，让 DB 层自己排队而不是报错
                        "PRAGMA busy_timeout=5000",
                        // 与原项目一致：不使用外键约束（迁移旧库时不会被历史脏数据卡住）
                        "PRAGMA foreign_keys=OFF",
                        "PRAGMA temp_store=MEMORY",
                        // 负值 = 按页数上限自动 checkpoint，避免 WAL 无限增长
                        "PRAGMA wal_autocheckpoint=1000",
                    ] {
                        let _ = sqlx::query(stmt).execute(&mut *conn).await;
                    }
                    Ok(())
                }) as std::pin::Pin<Box<dyn std::future::Future<Output = std::result::Result<(), sqlx::Error>> + Send>>
            })
            .connect(&dsn)
            .await
            .map_err(|e| AppError::new(ErrorCode::DatabaseError, format!("连接数据库失败: {e}")))?;

        let db = Self { pool, kind };
        db.bootstrap_pragmas().await?;
        Ok(db)
    }

    /// 建池后确认一次全局状态（`journal_mode` 是库级持久设置，只需设一次）。
    ///
    /// 连接级 PRAGMA 已由 `after_connect` 保证，这里只做校验与日志。
    async fn bootstrap_pragmas(&self) -> Result<()> {
        if self.kind != DbKind::Sqlite {
            return Ok(());
        }
        let row = sqlx::query("PRAGMA journal_mode")
            .fetch_optional(&self.pool)
            .await
            .ok()
            .flatten();
        let mode: String = row
            .and_then(|r| r.try_get::<String, _>(0).ok())
            .unwrap_or_else(|| "unknown".into());
        if mode.eq_ignore_ascii_case("wal") {
            tracing::debug!(journal_mode = %mode, "sqlite 已启用 WAL");
        } else {
            // 内存库或网络盘可能不支持 WAL，功能不受影响，但并发写会退化
            tracing::warn!(journal_mode = %mode, "sqlite 未启用 WAL，并发写入性能会下降");
        }
        Ok(())
    }

    /// 执行建表脚本（幂等）。逐条执行，索引重复创建的错误被忽略。
    pub async fn migrate(&self) -> Result<()> {
        let script = schema::ddl(self.kind);
        let stmts = schema::statements(&script);
        let total = stmts.len();
        let mut skipped = 0usize;
        for sql in stmts {
            match sqlx::query(&sql).execute(&self.pool).await {
                Ok(_) => {}
                Err(e) => {
                    let msg = e.to_string();
                    if schema::is_duplicate_object_error(&msg) {
                        skipped += 1;
                        continue;
                    }
                    return Err(AppError::new(
                        ErrorCode::DatabaseError,
                        format!("迁移失败: {msg}\n语句: {}", truncate(&sql, 200)),
                    ));
                }
            }
        }
        tracing::info!(kind = self.kind.as_str(), total, skipped, "schema migrated");
        Ok(())
    }

    pub fn pool(&self) -> &AnyPool {
        &self.pool
    }

    pub fn kind(&self) -> DbKind {
        self.kind
    }

    /// 就绪探针：`SELECT 1` + 连接池统计。`/readyz` 使用。
    pub async fn health(&self) -> bool {
        sqlx::query("SELECT 1")
            .fetch_optional(&self.pool)
            .await
            .is_ok()
    }

    /// 供 `/api/status` 展示的池状态。
    pub fn pool_stats(&self) -> PoolStats {
        PoolStats {
            size: self.pool.size(),
            idle: self.pool.num_idle() as u32,
            max: self.pool.options().get_max_connections(),
        }
    }
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct PoolStats {
    pub size: u32,
    pub idle: u32,
    pub max: u32,
}

/// 补齐 DSN 中容易遗漏的参数，避免「本地能跑、容器里报 unable to open database file」。
///
/// **注意**：sqlx 0.8 的 SQLite DSN 解析器只接受 `mode` / `cache` / `immutable` / `vfs`
/// 四个参数，其余（`journal_mode`、`synchronous`、`busy_timeout`、`foreign_keys`）
/// 一律报 `unknown query parameter` 并直接启动失败。它们只能在连接后通过 PRAGMA 设置
/// （见 [`Database::bootstrap_pragmas`]）。
/// sqlx 0.8 的 SQLite DSN 解析器**只**接受这四个查询参数。
const SQLITE_DSN_PARAMS: [&str; 4] = ["mode", "cache", "immutable", "vfs"];

fn normalize_dsn(dsn: &str, kind: DbKind) -> String {
    if kind != DbKind::Sqlite {
        return dsn.to_string();
    }
    // 内存库没有文件、也不需要创建模式
    if dsn.contains(":memory:") {
        return dsn.to_string();
    }

    let (base, query) = match dsn.split_once('?') {
        Some((b, q)) => (b, q),
        None => (dsn, ""),
    };

    // 过滤掉 sqlx 不认的参数。旧项目的 DSN 里常带 journal_mode / busy_timeout，
    // 直接透传会让进程在启动阶段以 "unknown query parameter" 退出。
    let mut kept: Vec<&str> = Vec::new();
    let mut dropped: Vec<&str> = Vec::new();
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let name = pair.split('=').next().unwrap_or("");
        if SQLITE_DSN_PARAMS.contains(&name) {
            kept.push(pair);
        } else {
            dropped.push(name);
        }
    }
    if !dropped.is_empty() {
        tracing::debug!(
            dropped = %dropped.join(","),
            "DSN 中含 sqlx 不支持的参数，已剔除（改用 PRAGMA 设置）"
        );
    }
    if !kept.iter().any(|p| p.starts_with("mode=")) {
        kept.push("mode=rwc");
    }

    format!("{base}?{}", kept.join("&"))
}

fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n).collect::<String>() + "…"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sqlite_dsn_gets_required_params() {
        let d = normalize_dsn("sqlite://a.db", DbKind::Sqlite);
        assert!(d.contains("mode=rwc"));
        assert!(
            !d.contains("journal_mode"),
            "sqlx 0.8 的 SQLite DSN 只接受 mode/cache/immutable/vfs，journal_mode 必须走 PRAGMA"
        );
        assert!(
            !d.contains("busy_timeout"),
            "sqlx DSN 不接受 busy_timeout，须用 PRAGMA"
        );
    }

    #[test]
    fn memory_dsn_untouched() {
        let dsn = "sqlite::memory:";
        assert_eq!(normalize_dsn(dsn, DbKind::Sqlite), dsn);
    }

    #[test]
    fn unsupported_params_are_stripped() {
        // 旧项目 DSN 常见写法：sqlite 不认 journal_mode / busy_timeout，
        // 直接透传会让进程启动就退出，这里必须剔除。
        let d = normalize_dsn(
            "sqlite://a.db?mode=rwc&journal_mode=WAL&busy_timeout=5000&cache=shared",
            DbKind::Sqlite,
        );
        assert!(d.contains("mode=rwc"), "{d}");
        assert!(d.contains("cache=shared"), "合法参数应保留: {d}");
        assert!(!d.contains("journal_mode"), "{d}");
        assert!(!d.contains("busy_timeout"), "{d}");
        assert_eq!(d.matches("mode=").count(), 1, "mode 不应重复: {d}");
    }

    #[test]
    fn bare_dsn_gets_mode_rwc() {
        assert_eq!(normalize_dsn("sqlite://a.db", DbKind::Sqlite), "sqlite://a.db?mode=rwc");
    }

    #[test]
    fn mysql_dsn_untouched() {
        let dsn = "mysql://u:p@localhost/db";
        assert_eq!(normalize_dsn(dsn, DbKind::MySql), dsn);
    }

    #[tokio::test]
    async fn sqlite_migrate_and_health() {
        let cfg = DatabaseSection {
            dsn: "sqlite::memory:".into(),
            max_connections: 1,
            min_connections: 1,
            ..Default::default()
        };
        let db = Database::connect(&cfg).await.expect("connect");
        db.migrate().await.expect("migrate");
        assert!(db.health().await);
        // 二次迁移必须幂等
        db.migrate().await.expect("migrate idempotent");

        let n: i64 = sqlx::query_scalar("SELECT count(*) FROM sqlite_master WHERE type='table'")
            .fetch_one(db.pool())
            .await
            .unwrap();
        assert!(n >= 38, "建表数量不足: {n}");
    }
}
