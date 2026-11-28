//! 用户仓储。

use nac_core::constant::{role, status, DEFAULT_QUOTA_PER_UNIT};
use nac_core::error::{AppError, ErrorCode, Result};
use nac_core::model::User;
use nac_core::types::now_ts;
use sqlx::Any;

use super::insert_returning_id;
use super::{get_i64, Store};
use crate::cache::keys;

impl Store {
    pub async fn create_user(&self, u: &User) -> Result<i64> {
        // 用户名唯一性由 `uk_users_username` 保证；这里先查询是为了给出可读错误，
        // 真正的并发安全依赖数据库约束（catch 唯一键冲突）。
        if self.find_user_by_username(&u.username).await?.is_some() {
            return Err(AppError::conflict("用户名已存在"));
        }
        let __id = insert_returning_id!(
            self,
            "INSERT INTO users (username, password, display_name, role, status, email, quota, \
             used_quota, request_count, group_name, aff_code, aff_count, aff_quota, \
             aff_history_quota, inviter_id, github_id, oidc_id, wechat_id, telegram_id, \
             linux_do_id, access_token, setting, remark, created_at, last_login_at, \
             auth_version, admin_permissions, deleted_at) \
             VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,0)",
            [
                &u.username,
                &u.password,
                &u.display_name,
                u.role,
                u.status,
                &u.email,
                u.quota,
                u.used_quota,
                u.request_count,
                &u.group,
                &u.aff_code,
                u.aff_count,
                u.aff_quota,
                u.aff_history_quota,
                u.inviter_id,
                &u.github_id,
                &u.oidc_id,
                &u.wechat_id,
                &u.telegram_id,
                &u.linux_do_id,
                &u.access_token,
                &u.setting,
                &u.remark,
                u.created_at,
                u.last_login_at,
                u.auth_version,
                &u.admin_permissions,
            ]
        );
        Ok(__id)
    }

    pub async fn find_user_by_id(&self, id: i64) -> Result<Option<User>> {
        let key = keys::user(id);
        if let Some(cached) = self.cache().get(&key).await {
            if let Ok(u) = serde_json::from_str::<User>(&cached) {
                return Ok(Some(u));
            }
        }
        let u = sqlx::query_as::<Any, User>("SELECT * FROM users WHERE id = ? AND deleted_at = 0")
            .bind(id)
            .fetch_optional(self.db().pool())
            .await
            .map_err(|e| self.db_err("find_user_by_id", e))?;
        if let Some(ref user) = u {
            self.cache()
                .set(
                    &key,
                    &serde_json::to_string(user).unwrap_or_default(),
                    std::time::Duration::from_secs(300),
                )
                .await;
        }
        Ok(u)
    }

    pub async fn find_user_by_username(&self, username: &str) -> Result<Option<User>> {
        sqlx::query_as::<Any, User>("SELECT * FROM users WHERE username = ? AND deleted_at = 0")
            .bind(username)
            .fetch_optional(self.db().pool())
            .await
            .map_err(|e| self.db_err("find_user_by_username", e))
    }

    pub async fn find_user_by_email(&self, email: &str) -> Result<Option<User>> {
        if email.is_empty() {
            return Ok(None);
        }
        sqlx::query_as::<Any, User>(
            "SELECT * FROM users WHERE email = ? AND deleted_at = 0 ORDER BY id LIMIT 1",
        )
        .bind(email)
        .fetch_optional(self.db().pool())
        .await
        .map_err(|e| self.db_err("find_user_by_email", e))
    }

    pub async fn find_user_by_oauth(
        &self,
        provider: &str,
        provider_id: &str,
    ) -> Result<Option<User>> {
        let col = match provider {
            "github" => "github_id",
            "oidc" => "oidc_id",
            "wechat" => "wechat_id",
            "telegram" => "telegram_id",
            "linuxdo" => "linux_do_id",
            _ => {
                return Err(AppError::new(
                    ErrorCode::InvalidRequest,
                    format!("未知 OAuth 提供方: {provider}"),
                ))
            }
        };
        let sql = format!("SELECT * FROM users WHERE {col} = ? AND deleted_at = 0 LIMIT 1");
        sqlx::query_as::<Any, User>(&sql)
            .bind(provider_id)
            .fetch_optional(self.db().pool())
            .await
            .map_err(|e| self.db_err("find_user_by_oauth", e))
    }

    /// 查「某第三方账号绑到了哪个本地用户」。
    ///
    /// 走 `user_oauth_bindings` 归一表，因此对任意自定义 provider 都成立
    /// （`users.github_id` 这类列只覆盖 5 个内置平台）。
    pub async fn find_user_id_by_binding(
        &self,
        provider: &str,
        provider_id: &str,
    ) -> Result<Option<i64>> {
        let row = sqlx::query(
            "SELECT user_id FROM user_oauth_bindings WHERE provider = ? AND provider_id = ? LIMIT 1",
        )
        .bind(provider)
        .bind(provider_id)
        .fetch_optional(self.db().pool())
        .await
        .map_err(|e| self.db_err("find_user_id_by_binding", e))?;
        Ok(row.and_then(|r| get_i64(&r, "user_id").ok()))
    }

    /// 建立绑定。已存在同 (provider, provider_id) 时不报错（幂等）。
    pub async fn bind_oauth(&self, user_id: i64, provider: &str, provider_id: &str) -> Result<()> {
        let res = sqlx::query(
            "INSERT INTO user_oauth_bindings (user_id, provider, provider_id, created_at) VALUES (?, ?, ?, ?)",
        )
        .bind(user_id)
        .bind(provider)
        .bind(provider_id)
        .bind(now_ts())
        .execute(self.db().pool())
        .await;
        match res {
            Ok(_) => Ok(()),
            // 唯一索引冲突 = 已经绑过，视为成功
            Err(e) if e.to_string().to_lowercase().contains("unique") => Ok(()),
            Err(e) => Err(self.db_err("bind_oauth", e)),
        }
    }

    /// 把内置平台 ID 写回 `users` 对应列（保持与原项目数据兼容）。
    pub async fn set_oauth_id(&self, user_id: i64, provider: &str, provider_id: &str) -> Result<()> {
        let col = match provider {
            "github" => "github_id",
            "oidc" => "oidc_id",
            "wechat" => "wechat_id",
            "telegram" => "telegram_id",
            "linuxdo" => "linux_do_id",
            // 自定义 provider 只写归一表，users 表没有对应列
            _ => return Ok(()),
        };
        let sql = format!("UPDATE users SET {col} = ? WHERE id = ?");
        sqlx::query(&sql)
            .bind(provider_id)
            .bind(user_id)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("set_oauth_id", e))?;
        Ok(())
    }

    /// 登录成功后的副作用：记录时间与 IP。不阻塞登录流程（失败仅告警）。
    pub async fn touch_user_login(&self, id: i64, _ip: &str) {
        let now = now_ts();
        if let Err(e) = sqlx::query("UPDATE users SET last_login_at = ? WHERE id = ?")
            .bind(now)
            .bind(id)
            .execute(self.db().pool())
            .await
        {
            tracing::warn!(error = %e, user_id = id, "更新登录时间失败");
        }
        self.cache().del(&keys::user(id)).await;
    }

    /// 原子增减额度。`delta` 为负即扣费。
    ///
    /// 用 `quota = quota + ?` 而非「读-改-写」，避免并发请求把余额改错。
    /// 同时校验不为负：`WHERE quota + ? >= 0`，扣成负数时影响行数为 0。
    pub async fn add_user_quota(&self, id: i64, delta: i64) -> Result<bool> {
        let res = if delta >= 0 {
            sqlx::query("UPDATE users SET quota = quota + ? WHERE id = ?")
                .bind(delta)
                .bind(id)
                .execute(self.db().pool())
                .await
        } else {
            sqlx::query("UPDATE users SET quota = quota + ? WHERE id = ? AND quota + ? >= 0")
                .bind(delta)
                .bind(id)
                .bind(delta)
                .execute(self.db().pool())
                .await
        }
        .map_err(|e| self.db_err("add_user_quota", e))?;
        self.cache().del(&keys::user(id)).await;
        Ok(res.rows_affected() > 0)
    }

    /// 结算：扣额度 + 累加已用 + 累加请求数（一次往返，避免三次更新）。
    pub async fn consume_user_quota(&self, id: i64, delta: i64) -> Result<bool> {
        if delta <= 0 {
            return Ok(true);
        }
        let res = sqlx::query(
            "UPDATE users SET quota = quota - ?, used_quota = used_quota + ?, \
             request_count = request_count + 1 WHERE id = ? AND quota >= ?",
        )
        .bind(delta)
        .bind(delta)
        .bind(id)
        .bind(delta)
        .execute(self.db().pool())
        .await
        .map_err(|e| self.db_err("consume_user_quota", e))?;
        self.cache().del(&keys::user(id)).await;
        Ok(res.rows_affected() > 0)
    }

    pub async fn update_user(&self, u: &User) -> Result<()> {
        sqlx::query(
            "UPDATE users SET display_name = ?, email = ?, role = ?, status = ?, group_name = ?, \
             quota = ?, remark = ?, admin_permissions = ?, auth_version = ? WHERE id = ?",
        )
        .bind(&u.display_name)
        .bind(&u.email)
        .bind(u.role)
        .bind(u.status)
        .bind(&u.group)
        .bind(u.quota)
        .bind(&u.remark)
        .bind(&u.admin_permissions)
        .bind(u.auth_version)
        .bind(u.id)
        .execute(self.db().pool())
        .await
        .map_err(|e| self.db_err("update_user", e))?;
        self.cache().del(&keys::user(u.id)).await;
        Ok(())
    }

    pub async fn update_user_password(&self, id: i64, hash: &str) -> Result<()> {
        // auth_version 自增：旧 JWT 立即失效，无需维护黑名单
        sqlx::query("UPDATE users SET password = ?, auth_version = auth_version + 1 WHERE id = ?")
            .bind(hash)
            .bind(id)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("update_user_password", e))?;
        self.cache().del(&keys::user(id)).await;
        Ok(())
    }

    pub async fn set_user_status(&self, id: i64, st: i32) -> Result<()> {
        if st != status::ENABLED && st != status::DISABLED {
            return Err(AppError::validation("非法状态值"));
        }
        // 封禁同时自增 auth_version，让在线会话立即失效
        sqlx::query("UPDATE users SET status = ?, auth_version = auth_version + 1 WHERE id = ?")
            .bind(st)
            .bind(id)
            .execute(self.db().pool())
            .await
            .map_err(|e| self.db_err("set_user_status", e))?;
        self.cache().del(&keys::user(id)).await;
        Ok(())
    }

    /// 软删除：保留日志与订单的外键语义（原项目同样使用 `deleted_at`）。
    pub async fn soft_delete_user(&self, id: i64) -> Result<()> {
        let suffix = format!("#deleted_{id}_{}", now_ts());
        // 释放用户名与邮箱占用，避免管理员删除后无法新建同名账号
        sqlx::query(
            "UPDATE users SET deleted_at = ?, status = ?, username = username || ?, \
             email = CASE WHEN email = '' THEN '' ELSE email || ? END, \
             auth_version = auth_version + 1 WHERE id = ?",
        )
        .bind(now_ts())
        .bind(status::DISABLED)
        .bind(&suffix)
        .bind(&suffix)
        .bind(id)
        .execute(self.db().pool())
        .await
        .map_err(|e| self.db_err("soft_delete_user", e))?;
        self.cache().del(&keys::user(id)).await;
        Ok(())
    }

    /// 分页列表。`keyword` 匹配用户名/显示名/邮箱。
    pub async fn list_users(
        &self,
        page: nac_core::types::PageReq,
        keyword: &str,
        group: &str,
        st: Option<i32>,
    ) -> Result<(Vec<User>, i64)> {
        let kw = format!("%{}%", keyword.trim());
        let has_kw = !keyword.trim().is_empty();
        let has_group = !group.is_empty();
        let mut where_sql = String::from(" WHERE deleted_at = 0");
        if has_kw {
            where_sql.push_str(" AND (username LIKE ? OR display_name LIKE ? OR email LIKE ?)");
        }
        if has_group {
            where_sql.push_str(" AND group_name = ?");
        }
        if st.is_some() {
            where_sql.push_str(" AND status = ?");
        }

        let __sql_0 = format!("SELECT count(*) FROM users{where_sql}");
        let mut count_q = sqlx::query_scalar::<_, i64>(&__sql_0);
        let __sql_1 = format!("SELECT * FROM users{where_sql} ORDER BY id DESC LIMIT ? OFFSET ?");
        let mut list_q = sqlx::query_as::<Any, User>(&__sql_1);
        if has_kw {
            count_q = count_q.bind(&kw).bind(&kw).bind(&kw);
            list_q = list_q.bind(&kw).bind(&kw).bind(&kw);
        }
        if has_group {
            count_q = count_q.bind(group);
            list_q = list_q.bind(group);
        }
        if let Some(s) = st {
            count_q = count_q.bind(s);
            list_q = list_q.bind(s);
        }
        let (limit, offset) = super::limit_clause(page);
        let total = count_q
            .fetch_one(self.db().pool())
            .await
            .map_err(|e| self.db_err("count_users", e))?;
        let items = list_q
            .bind(limit)
            .bind(offset)
            .fetch_all(self.db().pool())
            .await
            .map_err(|e| self.db_err("list_users", e))?;
        Ok((items, total))
    }

    /// 邀请返利：给邀请人加额度并累加统计。
    pub async fn reward_inviter(&self, inviter_id: i64, quota: i64) -> Result<()> {
        if inviter_id <= 0 || quota <= 0 {
            return Ok(());
        }
        sqlx::query(
            "UPDATE users SET aff_quota = aff_quota + ?, aff_history_quota = aff_history_quota + ?, \
             aff_count = aff_count + 1 WHERE id = ?",
        )
        .bind(quota)
        .bind(quota)
        .bind(inviter_id)
        .execute(self.db().pool())
        .await
        .map_err(|e| self.db_err("reward_inviter", e))?;
        self.cache().del(&keys::user(inviter_id)).await;
        Ok(())
    }

    pub async fn find_user_by_aff_code(&self, code: &str) -> Result<Option<User>> {
        if code.is_empty() {
            return Ok(None);
        }
        sqlx::query_as::<Any, User>("SELECT * FROM users WHERE aff_code = ? AND deleted_at = 0")
            .bind(code)
            .fetch_optional(self.db().pool())
            .await
            .map_err(|e| self.db_err("find_user_by_aff_code", e))
    }

    /// 是否存在任意用户（首次启动判定是否进入安装向导）。
    pub async fn user_count(&self) -> Result<i64> {
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM users WHERE deleted_at = 0")
            .fetch_one(self.db().pool())
            .await
            .map_err(|e| self.db_err("user_count", e))
    }

    /// 用户视为「有可用余额」的判定，用于快速拒绝。
    pub fn can_afford(u: &User, cost: i64, quota_per_unit: f64) -> bool {
        if u.is_admin() {
            return true;
        }
        let _ = quota_per_unit;
        u.quota >= cost
    }

    pub fn default_quota_of(_role: i32) -> i64 {
        // 注册赠送额度来自设置项，此处返回 0，由 auth 层按 options 覆盖
        let _ = DEFAULT_QUOTA_PER_UNIT;
        0
    }

    pub fn is_root_role(r: i32) -> bool {
        r >= role::ROOT
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nac_core::types::PageReq;

    fn new_user(name: &str) -> User {
        User {
            username: name.into(),
            password: "hash".into(),
            display_name: name.into(),
            role: role::COMMON,
            status: status::ENABLED,
            group: "default".into(),
            created_at: now_ts(),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn create_and_find() {
        let s = super::super::test_store().await;
        let id = s.create_user(&new_user("alice")).await.unwrap();
        assert!(id > 0);
        let u = s.find_user_by_id(id).await.unwrap().unwrap();
        assert_eq!(u.username, "alice");
        assert_eq!(u.group, "default");
    }

    #[tokio::test]
    async fn duplicate_username_rejected() {
        let s = super::super::test_store().await;
        s.create_user(&new_user("bob")).await.unwrap();
        let err = s.create_user(&new_user("bob")).await.unwrap_err();
        assert_eq!(err.code, nac_core::error::ErrorCode::Conflict);
    }

    #[tokio::test]
    async fn quota_cannot_go_negative() {
        let s = super::super::test_store().await;
        let mut u = new_user("carol");
        u.quota = 100;
        let id = s.create_user(&u).await.unwrap();

        assert!(s.add_user_quota(id, -60).await.unwrap());
        assert!(
            !s.add_user_quota(id, -60).await.unwrap(),
            "余额不足时必须拒绝"
        );
        let after = s.find_user_by_id(id).await.unwrap().unwrap();
        assert_eq!(after.quota, 40, "失败的扣减不能改动余额");
    }

    #[tokio::test]
    async fn consume_updates_counters() {
        let s = super::super::test_store().await;
        let mut u = new_user("dave");
        u.quota = 1000;
        let id = s.create_user(&u).await.unwrap();
        assert!(s.consume_user_quota(id, 200).await.unwrap());
        let after = s.find_user_by_id(id).await.unwrap().unwrap();
        assert_eq!(after.quota, 800);
        assert_eq!(after.used_quota, 200);
        assert_eq!(after.request_count, 1);
    }

    #[tokio::test]
    async fn soft_delete_frees_username() {
        let s = super::super::test_store().await;
        let id = s.create_user(&new_user("erin")).await.unwrap();
        s.soft_delete_user(id).await.unwrap();
        assert!(s.find_user_by_username("erin").await.unwrap().is_none());
        // 同名可重建
        s.create_user(&new_user("erin")).await.unwrap();
    }

    #[tokio::test]
    async fn list_with_filters() {
        let s = super::super::test_store().await;
        for n in ["u1", "u2", "u3"] {
            let mut u = new_user(n);
            u.email = format!("{n}@x.com");
            s.create_user(&u).await.unwrap();
        }
        let (rows, total) = s
            .list_users(PageReq::new(1, 10), "u2", "", None)
            .await
            .unwrap();
        assert_eq!(total, 1);
        assert_eq!(rows[0].username, "u2");
    }

    #[tokio::test]
    async fn password_change_bumps_auth_version() {
        let s = super::super::test_store().await;
        let id = s.create_user(&new_user("frank")).await.unwrap();
        s.update_user_password(id, "new-hash").await.unwrap();
        let u = s.find_user_by_id(id).await.unwrap().unwrap();
        assert_eq!(u.password, "new-hash");
        assert_eq!(u.auth_version, 1);
    }
}
