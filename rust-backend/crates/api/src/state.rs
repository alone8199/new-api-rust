//! 应用状态与共享依赖。

use std::sync::Arc;

use nac_auth::{JwtManager, PermissionSet};
use nac_billing::BillingEngine;
use nac_channel::ChannelSelector;
use nac_config::Config;
use nac_core::model::{Token, User};
use nac_relay::{ChannelCache, RelayService};
use nac_storage::Store;

/// 全局状态。所有 handler 通过 `State<Arc<AppState>>` 取得。
pub struct AppState {
    pub config: Arc<Config>,
    pub store: Store,
    pub jwt: JwtManager,
    pub billing: Arc<BillingEngine>,
    pub selector: Arc<ChannelSelector>,
    pub channels: Arc<ChannelCache>,
    pub relay: Arc<RelayService>,
    pub plugins: Arc<dyn nac_plugin::PluginHost>,
    /// 具体的管理器。插件管理页要用到 `ui_extensions()` / `asset_dir()` 这类
    /// 只有具体类型才有的方法，trait 对象给不了；`None` 表示插件被配置关闭。
    pub plugin_manager: Option<Arc<nac_plugin::PluginManager>>,
    pub started_at: i64,
}

impl AppState {
    pub fn permissions_of(&self, user: &User) -> PermissionSet {
        PermissionSet::from_user(user.role, &user.admin_permissions)
    }
}

/// 已鉴权的主体。请求生命周期内共享。
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub user: Arc<User>,
    /// 使用 API 令牌访问时为空。
    pub token: Option<Arc<Token>>,
    /// 通过哪种凭证鉴权：`session` / `access` / `token`。
    pub via: &'static str,
}

impl AuthUser {
    pub fn id(&self) -> i64 {
        self.user.id
    }
    pub fn is_admin(&self) -> bool {
        self.user.is_admin()
    }
    pub fn is_root(&self) -> bool {
        self.user.is_root()
    }
    pub fn permissions(&self, state: &AppState) -> PermissionSet {
        state.permissions_of(&self.user)
    }
}
