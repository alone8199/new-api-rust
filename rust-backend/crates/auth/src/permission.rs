//! 细粒度权限点。
//!
//! 三类角色（用户 / 管理员 / 根用户）之外，管理员可被授予**部分**管理权限。
//! 原项目用 Casbin 表达式串；这里改为显式权限点集合：
//!
//! - 前端可直接拿到字符串数组渲染菜单与按钮；
//! - 后端校验是纯集合查找，无表达式求值开销；
//! - 权限点一旦发布即为契约（存于 `users.admin_permissions` JSON），只增不改名。

use std::collections::BTreeSet;

use nac_core::constant::role;
use serde::{Deserialize, Serialize};

/// 全部权限点。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    ChannelRead,
    ChannelWrite,
    ChannelDelete,
    ChannelTest,
    UserRead,
    UserWrite,
    UserDelete,
    UserQuota,
    TokenRead,
    TokenWrite,
    TokenDelete,
    RedemptionRead,
    RedemptionWrite,
    TopupRead,
    TopupWrite,
    LogRead,
    LogExport,
    LogDelete,
    ModelRead,
    ModelWrite,
    GroupRead,
    GroupWrite,
    OptionRead,
    OptionWrite,
    NoticeRead,
    NoticeWrite,
    AuditRead,
    PluginRead,
    PluginWrite,
    PluginInstall,
    SystemRead,
    SystemRestart,
}

impl Permission {
    pub const ALL: &'static [Permission] = &[
        Permission::ChannelRead,
        Permission::ChannelWrite,
        Permission::ChannelDelete,
        Permission::ChannelTest,
        Permission::UserRead,
        Permission::UserWrite,
        Permission::UserDelete,
        Permission::UserQuota,
        Permission::TokenRead,
        Permission::TokenWrite,
        Permission::TokenDelete,
        Permission::RedemptionRead,
        Permission::RedemptionWrite,
        Permission::TopupRead,
        Permission::TopupWrite,
        Permission::LogRead,
        Permission::LogExport,
        Permission::LogDelete,
        Permission::ModelRead,
        Permission::ModelWrite,
        Permission::GroupRead,
        Permission::GroupWrite,
        Permission::OptionRead,
        Permission::OptionWrite,
        Permission::NoticeRead,
        Permission::NoticeWrite,
        Permission::AuditRead,
        Permission::PluginRead,
        Permission::PluginWrite,
        Permission::PluginInstall,
        Permission::SystemRead,
        Permission::SystemRestart,
    ];

    pub fn as_str(self) -> &'static str {
        use Permission::*;
        match self {
            ChannelRead => "channel.read",
            ChannelWrite => "channel.write",
            ChannelDelete => "channel.delete",
            ChannelTest => "channel.test",
            UserRead => "user.read",
            UserWrite => "user.write",
            UserDelete => "user.delete",
            UserQuota => "user.quota",
            TokenRead => "token.read",
            TokenWrite => "token.write",
            TokenDelete => "token.delete",
            RedemptionRead => "redemption.read",
            RedemptionWrite => "redemption.write",
            TopupRead => "topup.read",
            TopupWrite => "topup.write",
            LogRead => "log.read",
            LogExport => "log.export",
            LogDelete => "log.delete",
            ModelRead => "model.read",
            ModelWrite => "model.write",
            GroupRead => "group.read",
            GroupWrite => "group.write",
            OptionRead => "option.read",
            OptionWrite => "option.write",
            NoticeRead => "notice.read",
            NoticeWrite => "notice.write",
            AuditRead => "audit.read",
            PluginRead => "plugin.read",
            PluginWrite => "plugin.write",
            PluginInstall => "plugin.install",
            SystemRead => "system.read",
            SystemRestart => "system.restart",
        }
    }

    /// 按资源聚合的权限目录，供前端「权限分配」多选组渲染。
    ///
    /// 从 `ALL` 派生而不是手写清单：新增权限点时前端自动出现，不会出现
    /// 「后端加了但界面上勾不到」的情况。
    pub fn catalog() -> Vec<(String, Vec<String>)> {
        use std::collections::BTreeMap;
        let mut map: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for p in Permission::ALL {
            let full = p.as_str();
            // 约定：`resource.action`，取第一段作为资源名
            let (res, act) = full.split_once('.').unwrap_or((full, full));
            map.entry(res.to_string()).or_default().push(act.to_string());
        }
        map.into_iter().collect()
    }

    pub fn parse(s: &str) -> Option<Self> {
        Permission::ALL.iter().copied().find(|p| p.as_str() == s)
    }

    /// 是否属于「破坏性 / 高影响」操作，需要二次确认并强制审计。
    pub fn is_destructive(self) -> bool {
        use Permission::*;
        matches!(
            self,
            ChannelDelete
                | UserDelete
                | TokenDelete
                | LogDelete
                | PluginInstall
                | SystemRestart
                | OptionWrite
        )
    }
}

/// 权限集合。判定为 O(log n) 的 BTreeSet 查找。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PermissionSet {
    perms: BTreeSet<Permission>,
    /// 是否来自根用户（根用户绕过全部检查，含未来新增权限点）。
    is_root: bool,
}

impl PermissionSet {
    pub fn empty() -> Self {
        Self::default()
    }

    pub fn all() -> Self {
        Self {
            perms: Permission::ALL.iter().copied().collect(),
            is_root: true,
        }
    }

    /// 由角色 + 显式权限点构造。
    ///
    /// - 根用户：全部权限；
    /// - 管理员：`admin_permissions` 为空时给全部**非高危**权限（与原项目默认一致），
    ///   非空时严格按清单授予；
    /// - 普通用户：空集合。
    pub fn from_user(role_id: i32, admin_permissions_json: &str) -> Self {
        if role_id >= role::ROOT {
            return Self::all();
        }
        if role_id < role::ADMIN {
            return Self::empty();
        }
        let explicit: Vec<String> =
            serde_json::from_str(admin_permissions_json).unwrap_or_default();
        if explicit.is_empty() {
            // 未显式配置：授予除「高危」外的全部权限
            let perms = Permission::ALL
                .iter()
                .copied()
                .filter(|p| !p.is_destructive())
                .collect();
            return Self {
                perms,
                is_root: false,
            };
        }
        let perms = explicit
            .iter()
            .filter_map(|s| Permission::parse(s))
            .collect();
        Self {
            perms,
            is_root: false,
        }
    }

    pub fn contains(&self, p: Permission) -> bool {
        self.is_root || self.perms.contains(&p)
    }

    pub fn is_empty(&self) -> bool {
        !self.is_root && self.perms.is_empty()
    }

    pub fn to_vec(&self) -> Vec<&'static str> {
        self.perms.iter().map(|p| p.as_str()).collect()
    }

    /// 校验，失败返回 403。用于 handler 内联检查。
    pub fn require(&self, p: Permission) -> Result<(), nac_core::error::AppError> {
        if self.contains(p) {
            Ok(())
        } else {
            Err(nac_core::error::AppError::forbidden(format!(
                "缺少权限: {}",
                p.as_str()
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn root_has_everything() {
        let s = PermissionSet::from_user(role::ROOT, "");
        for p in Permission::ALL {
            assert!(s.contains(*p), "根用户缺少 {}", p.as_str());
        }
    }

    #[test]
    fn common_user_has_nothing() {
        let s = PermissionSet::from_user(role::COMMON, r#"["channel.read"]"#);
        assert!(s.is_empty(), "普通用户即使 JSON 里有权限点也应为空");
        assert!(!PermissionSet::from_user(role::COMMON, "").contains(Permission::LogRead));
    }

    #[test]
    fn admin_default_excludes_destructive() {
        let s = PermissionSet::from_user(role::ADMIN, "");
        assert!(s.contains(Permission::ChannelRead));
        assert!(s.contains(Permission::ChannelWrite));
        assert!(!s.contains(Permission::ChannelDelete));
        assert!(!s.contains(Permission::UserDelete));
        assert!(!s.contains(Permission::PluginInstall));
    }

    #[test]
    fn admin_explicit_list_is_authoritative() {
        let s = PermissionSet::from_user(role::ADMIN, r#"["channel.read","log.read"]"#);
        assert!(s.contains(Permission::ChannelRead));
        assert!(s.contains(Permission::LogRead));
        assert!(
            !s.contains(Permission::UserRead),
            "未列出的权限不得隐含授予"
        );
        assert_eq!(s.to_vec(), vec!["channel.read", "log.read"]);
    }

    #[test]
    fn unknown_permission_ignored() {
        let s = PermissionSet::from_user(role::ADMIN, r#"["channel.read","nope.read"]"#);
        assert_eq!(s.to_vec(), vec!["channel.read"]);
    }

    #[test]
    fn require_returns_403() {
        let s = PermissionSet::from_user(role::ADMIN, r#"["channel.read"]"#);
        assert!(s.require(Permission::ChannelRead).is_ok());
        let e = s.require(Permission::ChannelDelete).unwrap_err();
        assert_eq!(e.status, http::StatusCode::FORBIDDEN);
    }

    #[test]
    fn permission_strings_are_stable() {
        // 这些字符串存进了数据库与前端，改名即为破坏性变更
        assert_eq!(Permission::ChannelRead.as_str(), "channel.read");
        assert_eq!(Permission::PluginInstall.as_str(), "plugin.install");
        assert_eq!(
            Permission::parse("system.restart"),
            Some(Permission::SystemRestart)
        );
        assert_eq!(Permission::parse("nope"), None);
    }
}
