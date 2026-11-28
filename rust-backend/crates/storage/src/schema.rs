//! 跨方言 DDL 生成。
//!
//! 一份 `schema.sql` 模板 + 方言替换，避免维护三份几乎相同的 DDL。
//! 只替换 DDL 里出现的类型/默认值占位符，不做通用 SQL 转译——DDL 之外的查询由
//! `sqlx::Any` 负责方言差异。

use nac_config::DbKind;

/// 生成指定方言的建表脚本。
pub fn ddl(kind: DbKind) -> String {
    let tpl = include_str!("../migrations/schema.sql");
    let (pk, boolean, real, longtext, ts, t, f) = match kind {
        DbKind::Sqlite => (
            "INTEGER PRIMARY KEY AUTOINCREMENT",
            "INTEGER",
            "REAL",
            "TEXT",
            "INTEGER",
            "1",
            "0",
        ),
        DbKind::MySql => (
            "BIGINT NOT NULL AUTO_INCREMENT PRIMARY KEY",
            "TINYINT(1)",
            "DOUBLE",
            "LONGTEXT",
            "BIGINT",
            "1",
            "0",
        ),
        DbKind::Postgres => (
            "BIGSERIAL PRIMARY KEY",
            "BOOLEAN",
            "DOUBLE PRECISION",
            "TEXT",
            "BIGINT",
            "TRUE",
            "FALSE",
        ),
    };
    tpl.replace("{PK}", pk)
        .replace("{BOOL}", boolean)
        .replace("{REAL}", real)
        .replace("{LONGTEXT}", longtext)
        .replace("{TS}", ts)
        .replace("{TRUE}", t)
        .replace("{FALSE}", f)
}

/// 把脚本切成可逐条执行的语句（去掉纯注释行与空语句）。
pub fn statements(script: &str) -> Vec<String> {
    script
        .split(';')
        .map(|s| {
            s.lines()
                .filter(|l| !l.trim_start().starts_with("--"))
                .collect::<Vec<_>>()
                .join("\n")
        })
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// 某些方言不支持 `CREATE INDEX IF NOT EXISTS`（MySQL），重复执行会报错。
/// 迁移是幂等的，这类错误视为已存在而跳过。
pub fn is_duplicate_object_error(msg: &str) -> bool {
    let m = msg.to_ascii_lowercase();
    m.contains("already exists")
        || m.contains("duplicate key name")
        || m.contains("duplicate column")
        || m.contains("errno 1061")
        || m.contains("42p07")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_fully_replaced() {
        for k in [DbKind::Sqlite, DbKind::MySql, DbKind::Postgres] {
            let d = ddl(k);
            assert!(!d.contains('{'), "{:?} 仍有未替换占位符", k);
        }
    }

    #[test]
    fn postgres_uses_boolean_defaults() {
        let d = ddl(DbKind::Postgres);
        assert!(d.contains("NOT NULL DEFAULT FALSE"), "PG 布尔默认值应为 FALSE");
        assert!(d.contains("BIGSERIAL PRIMARY KEY"));
        assert!(d.contains("DOUBLE PRECISION"));
    }

    #[test]
    fn sqlite_uses_autoincrement() {
        let d = ddl(DbKind::Sqlite);
        assert!(d.contains("INTEGER PRIMARY KEY AUTOINCREMENT"));
        assert!(!d.contains("AUTO_INCREMENT,"));
    }

    #[test]
    fn all_tables_present() {
        let d = ddl(DbKind::Sqlite);
        let n = d.matches("CREATE TABLE IF NOT EXISTS").count();
        // 加表时同步这里：数量断言的价值在于「DDL 被误删/漏合并」时立刻红
        assert_eq!(n, 40, "建表语句数量应为 40，实际 {n}");
    }

    #[test]
    fn statement_splitting_drops_comments() {
        let d = ddl(DbKind::Sqlite);
        let s = statements(&d);
        assert!(s.len() > 40);
        assert!(s.iter().all(|x| !x.trim_start().starts_with("--")));
        assert!(s.iter().all(|x| !x.ends_with(';')));
    }

    #[test]
    fn duplicate_error_detection() {
        assert!(is_duplicate_object_error("index idx_x already exists"));
        assert!(is_duplicate_object_error("Duplicate key name 'uk_x'"));
        assert!(!is_duplicate_object_error("syntax error"));
    }
}
