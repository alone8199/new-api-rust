//! 厂商仓储。
//!
//! 厂商是价目页与模型编辑器里的「品牌」维度（OpenAI / Anthropic / 智谱…），
//! 与渠道（具体的上游账号）不是一个概念：一个厂商可以有多条渠道。

use nac_core::error::Result;
use nac_core::types::PageReq;

use super::{get_i64, get_str, Store};

/// 厂商行。字段少，没必要单独建模型结构体污染 `nac-core`。
#[derive(Debug, Clone)]
pub struct VendorRow {
    pub id: i64,
    pub name: String,
    pub icon: String,
    pub description: String,
    pub status: i64,
    pub sort: i64,
}

impl Store {
    pub async fn list_vendors(&self, page: PageReq) -> Result<(Vec<VendorRow>, i64)> {
        let total: i64 = sqlx::query("SELECT COUNT(*) AS c FROM vendors")
            .fetch_one(self.db().pool())
            .await
            .map_err(|e| self.db_err("count_vendors", e))
            .map(|r| get_i64(&r, "c").unwrap_or(0))?;

        let rows = sqlx::query(
            "SELECT id, name, icon, description, status, sort FROM vendors \
             ORDER BY sort ASC, id ASC LIMIT ? OFFSET ?",
        )
        .bind(page.page_size as i64)
        .bind(page.offset())
        .fetch_all(self.db().pool())
        .await
        .map_err(|e| self.db_err("list_vendors", e))?;

        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push(VendorRow {
                id: get_i64(&r, "id")?,
                name: get_str(&r, "name")?,
                icon: get_str(&r, "icon").unwrap_or_default(),
                description: get_str(&r, "description").unwrap_or_default(),
                status: get_i64(&r, "status").unwrap_or(1),
                sort: get_i64(&r, "sort").unwrap_or(0),
            });
        }
        Ok((out, total))
    }

    /// 有启用渠道实际覆盖到的模型名去重集合。
    ///
    /// 与 `list_models` 的区别：那个是**价目表**（人工维护，可能含尚未接入的模型），
    /// 这个是**当前真能调通的**，前端用它给下拉框做过滤。
    pub async fn list_enabled_channel_models(&self) -> Result<Vec<String>> {
        let rows = sqlx::query(
            "SELECT models FROM channels WHERE status = 1 AND deleted_at = 0",
        )
        .fetch_all(self.db().pool())
        .await
        .map_err(|e| self.db_err("list_enabled_channel_models", e))?;

        let mut set = std::collections::BTreeSet::new();
        for r in rows {
            let raw = get_str(&r, "models").unwrap_or_default();
            for m in raw.split(',') {
                let m = m.trim();
                if !m.is_empty() {
                    set.insert(m.to_string());
                }
            }
        }
        Ok(set.into_iter().collect())
    }
}
