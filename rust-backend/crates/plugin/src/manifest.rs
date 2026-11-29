//! 插件清单（`manifest.toml`）与校验。
//!
//! 阶段 7 的安装器直接使用本模块；提前定义是因为**清单字段是插件作者的契约**，
//! 必须与 Hook 标识一起先冻结，否则市场里的插件没法长期兼容。

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::hooks::Hook;
use crate::PluginError;

/// 能力声明。安装时逐项由管理员批准。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    /// 出站 HTTP（需域名白名单）。
    NetHttp,
    /// 键值存储。
    KvStore,
    /// 读数据库。
    DbRead,
    /// 写数据库。
    DbWrite,
    /// 读密钥。
    SecretsRead,
    /// 写日志。
    LogWrite,
    /// 打指标。
    MetricsWrite,
    /// 注入前端 UI。
    UiInject,
    /// `host.api` 总开关：可调用任意内部端点（含插件管理本身）。
    AdminApi,
    /// 登录 / 注册 / 自身会话（`/api/user/login`、`/register`、`self` 等）。
    ApiAuth,
    /// 用户与账号管理（`/api/user` 其余端点）。
    ApiUsers,
    /// 充值订单（`/api/topup*`、`/api/user/topup*`）。
    ApiTopup,
    /// 渠道管理（`/api/channel*`）。
    ApiChannels,
    /// 令牌管理（`/api/token*`）。
    ApiTokens,
    /// 日志查询（`/api/log*`）。
    ApiLogs,
    /// 兑换码（`/api/redemption*`）。
    ApiRedemption,
    /// 分组（`/api/group*`）。
    ApiGroups,
    /// 模型与定价（`/api/model*`、`/api/pricing`）。
    ApiModels,
    /// 系统设置（`/api/option*`）。
    ApiOptions,
    /// 用量统计（`/api/data*`）。
    ApiData,
    /// 公开站点信息（`/api/status`、`/api/notice`、`/api/about` 等）。
    ApiSystem,
    /// 注册定时任务。
    Cron,
    /// 启动后台 Worker。
    Worker,
}

impl Permission {
    pub fn as_str(self) -> &'static str {
        use Permission::*;
        match self {
            NetHttp => "net:http",
            KvStore => "kv:store",
            DbRead => "db:read",
            DbWrite => "db:write",
            SecretsRead => "secrets:read",
            LogWrite => "log:write",
            MetricsWrite => "metrics:write",
            UiInject => "ui:inject",
            AdminApi => "admin:api",
            ApiAuth => "api:auth",
            ApiUsers => "api:users",
            ApiTopup => "api:topup",
            ApiChannels => "api:channels",
            ApiTokens => "api:tokens",
            ApiLogs => "api:logs",
            ApiRedemption => "api:redemption",
            ApiGroups => "api:groups",
            ApiModels => "api:models",
            ApiOptions => "api:options",
            ApiData => "api:data",
            ApiSystem => "api:system",
            Cron => "cron",
            Worker => "worker",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        use Permission::*;
        Some(match s {
            "net:http" => NetHttp,
            "kv:store" => KvStore,
            "db:read" => DbRead,
            "db:write" => DbWrite,
            "secrets:read" => SecretsRead,
            "log:write" => LogWrite,
            "metrics:write" => MetricsWrite,
            "ui:inject" => UiInject,
            "admin:api" => AdminApi,
            "api:auth" => ApiAuth,
            "api:users" => ApiUsers,
            "api:topup" => ApiTopup,
            "api:channels" => ApiChannels,
            "api:tokens" => ApiTokens,
            "api:logs" => ApiLogs,
            "api:redemption" => ApiRedemption,
            "api:groups" => ApiGroups,
            "api:models" => ApiModels,
            "api:options" => ApiOptions,
            "api:data" => ApiData,
            "api:system" => ApiSystem,
            "cron" => Cron,
            "worker" => Worker,
            _ => return None,
        })
    }

    /// 高危能力：安装时必须二次确认。
    ///
    /// 全部 `api:*` 细粒度权限都算高危：内部桥以宿主 root 身份铸造凭证，
    /// 拿到任何一个命名空间都等于拿到了该领域的管理员权限。
    /// 唯一例外是 `api:system` —— 它只覆盖公开只读端点。
    pub fn is_dangerous(self) -> bool {
        use Permission::*;
        match self {
            DbWrite | SecretsRead | AdminApi => true,
            ApiAuth | ApiUsers | ApiTopup | ApiChannels | ApiTokens | ApiLogs
            | ApiRedemption | ApiGroups | ApiModels | ApiOptions | ApiData => true,
            _ => false,
        }
    }
}

/// 前端注入点声明。
///
/// 九种 `kind`，覆盖「插件能对界面做什么」的全部入口：
///
/// | kind | 效果 | 关键字段 |
/// | --- | --- | --- |
/// | `sidebar_item` | 在侧边栏加一个菜单项 | `group` `title` `icon` `path` |
/// | `page` | 在 `path` 上挂一整页 | `path` `entry` |
/// | `slot` | 往已有页面的插槽里塞一块 | `slot` `entry` |
/// | `widget` | 仪表盘上的卡片 | `slot` `entry` |
/// | `header_item` | 顶栏按钮（可导航，也可弹自己的面板） | `title` `path` 或 `entry` |
/// | `user_menu_item` | 头像下拉菜单里加一项 | `title` `path` |
/// | `settings_section` | 系统设置 →「插件」下的一个设置页 | `title` `entry` |
/// | `style` | 往宿主注入一段 CSS（换皮/微调） | `entry`（`.css`） |
/// | `override` | 修改/删除/替换**原版**界面 | `target` `action` `entry` |
///
/// `sidebar_item` 与 `page` 常成对出现（菜单指向自己的页面），但不强制：
/// 也可以只加一个菜单项指向已有页面（比如带查询参数的日志筛选视图）。
///
/// 除 `style` 外，所有会渲染插件代码的 `kind` 都要求 `ui:inject` 权限；
/// `style` 直接改宿主样式，风险更高，同样要求 `ui:inject` 且由管理端显式批准。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiExtension {
    /// 扩展类型：`sidebar_item` / `page` / `slot` / `widget`。
    /// 缺省为 `slot`，兼容早期只声明插槽的插件。
    #[serde(default = "default_kind")]
    pub kind: String,
    /// 插槽名，对应前端 `<PluginSlot name="...">`。`slot`/`widget` 必填。
    #[serde(default)]
    pub slot: String,
    /// 该扩展的入口（相对插件包内的 `ui/` 目录）。
    #[serde(default)]
    pub entry: String,
    /// 渲染模式：`iframe`（沙箱，默认）或 `module`（同源，仅信任来源时使用）。
    #[serde(default = "default_render")]
    pub render: String,
    /// 触发条件（可选，如仅在渠道详情页显示）。
    #[serde(default)]
    pub when: Option<String>,

    // ---- 导航相关 ----
    /// 菜单标题（`sidebar_item` 必填）。
    #[serde(default)]
    pub title: String,
    /// 菜单图标名（前端 lucide 图标名，kebab-case，如 `puzzle`）。
    #[serde(default)]
    pub icon: String,
    /// 目标路径（`sidebar_item` / `page`）。约定以 `/p/` 开头，
    /// 让前端能一眼区分「插件页」与内核页。
    #[serde(default)]
    pub path: String,
    /// 侧边栏分组：`chat` / `general` / `personal` / `admin` / `plugin`。
    /// 默认 `plugin` —— 插件新增的东西不该混进内核的功能分组。
    #[serde(default = "default_group")]
    pub group: String,
    /// 显示所需的最低角色（0 = 所有登录用户可见）。
    #[serde(default)]
    pub required_role: i32,
    /// 同级排序，小的在前。默认 100，方便内核项排在前面。
    #[serde(default = "default_order")]
    pub order: i32,

    // ---- override 专用 ----
    /// 魔改目标，按前缀区分三类：
    /// - `menu:<路径>` —— 侧边栏 / 头像菜单里指向该路径的项；
    /// - `dom:<css 选择器>` —— 任意 DOM 元素；
    /// - `route:<路径>` —— 原版路由页（整页替换）。
    #[serde(default)]
    pub target: String,
    /// 对目标做什么：`hide`（删除）/ `replace`（换成插件页）/ `embed`（嵌入插件 iframe）。
    #[serde(default = "default_action")]
    pub action: String,
}

fn default_action() -> String {
    "hide".into()
}

fn default_render() -> String {
    "iframe".into()
}

fn default_kind() -> String {
    "slot".into()
}

fn default_group() -> String {
    "plugin".into()
}

fn default_order() -> i32 {
    100
}

impl UiExtension {
    /// 所有已知的 `kind`。前端与运行时注册共用同一份清单，
    /// 免得三处各写一遍、加类型时漏改。
    pub const KINDS: [&'static str; 9] = [
        "sidebar_item",
        "page",
        "slot",
        "widget",
        "header_item",
        "user_menu_item",
        "settings_section",
        "style",
        "override",
    ];

    /// 运行时 `host.ui.register` 只允许这四类 —— 其余必须写进清单，
    /// 因为它们在安装时就该被管理员看到并批准。
    pub const RUNTIME_KINDS: [&'static str; 4] =
        ["sidebar_item", "page", "slot", "widget"];

    /// 基本校验：不同类型要求的字段不同，缺了就在加载时报错，
    /// 而不是等到用户点进去看到空白页。
    pub fn validate(&self) -> Result<(), String> {
        match self.kind.as_str() {
            "sidebar_item" => {
                if self.title.trim().is_empty() {
                    return Err("sidebar_item 缺少 title".into());
                }
                if !self.path.starts_with('/') {
                    return Err("sidebar_item 的 path 必须以 / 开头".into());
                }
            }
            "page" => {
                if !self.path.starts_with('/') {
                    return Err("page 的 path 必须以 / 开头".into());
                }
                if self.entry.trim().is_empty() {
                    return Err("page 缺少 entry".into());
                }
            }
            "slot" | "widget" => {
                if self.slot.trim().is_empty() {
                    return Err(format!("{} 缺少 slot", self.kind));
                }
                if self.entry.trim().is_empty() {
                    return Err(format!("{} 缺少 entry", self.kind));
                }
            }
            "header_item" => {
                if self.title.trim().is_empty() {
                    return Err("header_item 缺少 title".into());
                }
                // 两种形态：跳转到某个页面，或自带一个面板。
                if self.path.is_empty() && self.entry.trim().is_empty() {
                    return Err("header_item 需要 path 或 entry 之一".into());
                }
                if !self.path.is_empty() && !self.path.starts_with('/') {
                    return Err("header_item 的 path 必须以 / 开头".into());
                }
            }
            "user_menu_item" => {
                if self.title.trim().is_empty() {
                    return Err("user_menu_item 缺少 title".into());
                }
                if !self.path.starts_with('/') {
                    return Err("user_menu_item 的 path 必须以 / 开头".into());
                }
            }
            "settings_section" => {
                if self.title.trim().is_empty() {
                    return Err("settings_section 缺少 title".into());
                }
                if self.entry.trim().is_empty() {
                    return Err("settings_section 缺少 entry".into());
                }
            }
            "override" => {
                // 目标语法：menu:<路径> / dom:<选择器> / route:<路径>
                let target = self.target.trim();
                let (prefix, rest) = match target.split_once(':') {
                    Some(p) => p,
                    None => {
                        return Err(
                            "override 的 target 必须以 menu: / dom: / route: 之一开头".into()
                        )
                    }
                };
                if !matches!(prefix, "menu" | "dom" | "route") {
                    return Err(format!("override 的 target 前缀 {prefix}: 不认识"));
                }
                if rest.trim().is_empty() {
                    return Err(format!("override 的 target 缺少 {prefix}: 后面的值"));
                }
                if prefix == "route" && !rest.starts_with('/') {
                    return Err("override 的 route: 目标必须以 / 开头".into());
                }
                match self.action.as_str() {
                    "hide" => {}
                    // replace / embed 要渲染插件资源，必须带 entry
                    "replace" | "embed" => {
                        if self.entry.trim().is_empty() {
                            return Err(format!(
                                "override 的 {} 动作缺少 entry",
                                self.action
                            ));
                        }
                    }
                    other => return Err(format!("override 的 action 不认识: {other}")),
                }
                if prefix == "dom" && self.action == "replace" {
                    // dom: 的整块替换用 embed 语义；replace 留给整页路由
                    return Err("dom: 目标请用 hide 或 embed，整页替换用 route:".into());
                }
            }
            "style" => {
                if self.entry.trim().is_empty() {
                    return Err("style 缺少 entry".into());
                }
                if !self.entry.ends_with(".css") {
                    return Err("style 的 entry 必须是 .css 文件".into());
                }
            }
            other => return Err(format!("未知的 ui 扩展类型: {other}")),
        }
        Ok(())
    }
}

/// 插件清单。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    /// 插件 API 版本，当前只支持 `1`。
    pub api_version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub license: String,
    #[serde(default)]
    pub homepage: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
    /// 声明的能力（字符串形式，便于手写 TOML）。
    #[serde(default)]
    pub permissions: Vec<String>,
    /// 挂载的 Hook（字符串形式）。
    #[serde(default)]
    pub hooks: Vec<String>,
    /// 配置表单的 JSON Schema。
    #[serde(default)]
    pub config_schema: Value,
    #[serde(default)]
    pub ui_extensions: Vec<UiExtension>,
    #[serde(default)]
    pub dependencies: HashMap<String, String>,
    #[serde(default)]
    pub min_core_version: String,
    #[serde(default)]
    pub signature: Option<String>,
    /// 入口文件（JS 模块）。
    #[serde(default = "default_entry")]
    pub entrypoint: String,
}

fn default_entry() -> String {
    "plugin.js".into()
}

/// 当前支持的插件 API 版本。
pub const SUPPORTED_API_VERSION: &str = "1";

impl Manifest {
    /// 解析并校验。
    pub fn parse(text: &str) -> Result<Self, PluginError> {
        let m: Manifest = toml::from_str(text)
            .map_err(|e| PluginError::InvalidManifest(format!("TOML 解析失败: {e}")))?;
        m.validate()?;
        Ok(m)
    }

    /// 校验规则。所有失败都返回可读原因——安装器要把它展示给管理员。
    pub fn validate(&self) -> Result<(), PluginError> {
        if self.id.trim().is_empty() {
            return Err(PluginError::InvalidManifest("id 不能为空".into()));
        }
        if !is_valid_id(&self.id) {
            return Err(PluginError::InvalidManifest(format!(
                "id 只能包含小写字母、数字、`.`、`-`、`_`，且以字母开头：{}",
                self.id
            )));
        }
        if self.name.trim().is_empty() {
            return Err(PluginError::InvalidManifest("name 不能为空".into()));
        }
        if parse_semver(&self.version).is_none() {
            return Err(PluginError::InvalidManifest(format!(
                "version 不是合法 semver：{}",
                self.version
            )));
        }
        if self.api_version != SUPPORTED_API_VERSION {
            return Err(PluginError::InvalidManifest(format!(
                "不支持的 api_version: {}（当前支持 {SUPPORTED_API_VERSION}）",
                self.api_version
            )));
        }
        for h in &self.hooks {
            if Hook::parse(h).is_none() {
                return Err(PluginError::InvalidManifest(format!("未知 Hook: {h}")));
            }
        }
        for p in &self.permissions {
            if Permission::parse(p).is_none() {
                return Err(PluginError::InvalidManifest(format!("未知权限: {p}")));
            }
        }
        for d in self.dependencies.values() {
            if parse_semver_req(d).is_none() {
                return Err(PluginError::InvalidManifest(format!(
                    "非法依赖版本约束: {d}"
                )));
            }
        }
        for u in &self.ui_extensions {
            // 按 kind 分别校验：`sidebar_item` 不需要 slot，
            // 早期代码要求二者都非空，会把「只加一个菜单项」的插件误判为非法。
            if let Err(msg) = u.validate() {
                return Err(PluginError::InvalidManifest(msg));
            }
            if u.render != "module" && u.render != "iframe" {
                return Err(PluginError::InvalidManifest(format!(
                    "render 只能是 module 或 iframe：{}",
                    u.render
                )));
            }
        }
        if self.entrypoint.contains("..") {
            return Err(PluginError::InvalidManifest(
                "entrypoint 不能包含 ..".into(),
            ));
        }
        Ok(())
    }

    /// 解析后的 Hook 列表。
    pub fn hook_enums(&self) -> Vec<Hook> {
        self.hooks.iter().filter_map(|h| Hook::parse(h)).collect()
    }

    /// 解析后的权限列表。
    pub fn permission_enums(&self) -> Vec<Permission> {
        self.permissions
            .iter()
            .filter_map(|p| Permission::parse(p))
            .collect()
    }

    /// 高危权限清单，供安装弹窗高亮。
    pub fn dangerous_permissions(&self) -> Vec<Permission> {
        self.permission_enums()
            .into_iter()
            .filter(|p| p.is_dangerous())
            .collect()
    }

    /// 依赖环检测。`available` 为当前已安装插件及其依赖关系。
    ///
    /// 返回环上的插件 ID 序列（含自身），无环返回空。
    pub fn detect_cycle(&self, installed: &HashMap<String, Vec<String>>) -> Vec<String> {
        let mut path: Vec<String> = Vec::new();
        let mut visited: std::collections::HashSet<String> = std::collections::HashSet::new();
        if let Some(cycle) = dfs(
            &self.id,
            &self.dependencies,
            installed,
            &mut path,
            &mut visited,
        ) {
            return cycle;
        }
        Vec::new()
    }
}

fn dfs(
    current: &str,
    deps: &HashMap<String, String>,
    installed: &HashMap<String, Vec<String>>,
    path: &mut Vec<String>,
    visited: &mut std::collections::HashSet<String>,
) -> Option<Vec<String>> {
    if path.iter().any(|p| p == current) {
        path.push(current.to_string());
        return Some(path.clone());
    }
    if !visited.insert(current.to_string()) {
        return None;
    }
    path.push(current.to_string());
    let empty: Vec<String> = Vec::new();
    let next = if deps.is_empty() {
        installed.get(current).unwrap_or(&empty)
    } else {
        // 尚未安装时，用清单里声明的依赖名作为图的边
        &deps.keys().cloned().collect::<Vec<_>>()
    };
    for d in next {
        if let Some(c) = dfs(d, &HashMap::new(), installed, path, visited) {
            return Some(c);
        }
    }
    path.pop();
    None
}

fn is_valid_id(id: &str) -> bool {
    let mut chars = id.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() => {}
        _ => return false,
    }
    id.len() <= 128
        && id.chars().all(|c| {
            c.is_ascii_lowercase() || c.is_ascii_digit() || c == '.' || c == '-' || c == '_'
        })
}

/// 极简 semver 解析：`MAJOR.MINOR.PATCH[-pre][+build]`。
pub fn parse_semver(v: &str) -> Option<(u64, u64, u64)> {
    let core = v.split(['-', '+']).next()?;
    let mut it = core.split('.');
    let major = it.next()?.parse().ok()?;
    let minor = it.next()?.parse().ok()?;
    let patch = it.next()?.parse().ok()?;
    if it.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

/// 极简版本约束解析：支持 `^x.y.z`、`~x.y.z`、`>=x.y.z`、`x.y.z`。
pub fn parse_semver_req(req: &str) -> Option<(&'static str, (u64, u64, u64))> {
    let r = req.trim();
    let (op, rest) = if let Some(s) = r.strip_prefix(">=") {
        (">=", s)
    } else if let Some(s) = r.strip_prefix('^') {
        ("^", s)
    } else if let Some(s) = r.strip_prefix('~') {
        ("~", s)
    } else if let Some(s) = r.strip_prefix('=') {
        ("=", s)
    } else {
        ("=", r)
    };
    parse_semver(rest).map(|v| (op, v))
}

/// 判断 `version` 是否满足 `req`。
pub fn satisfies(version: &str, req: &str) -> bool {
    let Some(v) = parse_semver(version) else {
        return false;
    };
    let Some((op, r)) = parse_semver_req(req) else {
        return false;
    };
    match op {
        ">=" => v >= r,
        "^" => v.0 == r.0 && v >= r,
        "~" => v.0 == r.0 && v.1 == r.1 && v >= r,
        _ => v == r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_toml() -> String {
        r#"
id = "com.example.request-log"
name = "请求日志增强"
version = "1.2.0"
api_version = "1"
author = "example"
description = "在日志落库前注入自定义字段"
license = "MIT"
permissions = ["log:write", "db:read"]
hooks = ["response.log_before", "system.startup"]
entrypoint = "plugin.js"
min_core_version = "0.1.0"

[config_schema]
type = "object"

[[ui_extensions]]
slot = "log-detail-extra"
entry = "ui/index.js"
render = "iframe"
"#
        .to_string()
    }

    #[test]
    fn valid_manifest_parses() {
        let m = Manifest::parse(&valid_toml()).unwrap();
        assert_eq!(m.id, "com.example.request-log");
        assert_eq!(m.hook_enums().len(), 2);
        assert_eq!(m.permission_enums().len(), 2);
        assert_eq!(m.ui_extensions[0].render, "iframe");
    }

    #[test]
    fn rejects_unknown_hook() {
        let t = valid_toml().replace("\"system.startup\"", "\"system.nonexistent\"");
        let e = Manifest::parse(&t).unwrap_err();
        assert!(e.to_string().contains("未知 Hook"));
    }

    #[test]
    fn rejects_unknown_permission() {
        let t = valid_toml().replace("\"db:read\"", "\"db:drop\"");
        assert!(Manifest::parse(&t).is_err());
    }

    #[test]
    fn rejects_bad_version() {
        let t = valid_toml().replace("version = \"1.2.0\"", "version = \"1.2\"");
        assert!(Manifest::parse(&t).is_err());
    }

    #[test]
    fn rejects_unsupported_api_version() {
        let t = valid_toml().replace("api_version = \"1\"", "api_version = \"2\"");
        let e = Manifest::parse(&t).unwrap_err();
        assert!(e.to_string().contains("api_version"));
    }

    #[test]
    fn rejects_path_traversal() {
        let t = valid_toml().replace(
            "entrypoint = \"plugin.js\"",
            "entrypoint = \"../../etc/passwd\"",
        );
        let e = Manifest::parse(&t).unwrap_err();
        assert!(e.to_string().contains(".."));
    }

    #[test]
    fn rejects_bad_id() {
        let t = valid_toml().replace("com.example.request-log", "Bad ID!");
        assert!(Manifest::parse(&t).is_err());
    }

    #[test]
    fn dangerous_permissions_flagged() {
        let mut m = Manifest::parse(&valid_toml()).unwrap();
        m.permissions = vec!["db:write".into(), "secrets:read".into(), "log:write".into()];
        let d = m.dangerous_permissions();
        assert_eq!(d.len(), 2);
        assert!(d.contains(&Permission::DbWrite));
    }

    #[test]
    fn accepts_extended_ui_kinds() {
        for (kind, extra) in [
            ("header_item", "title = \"t\"\npath = \"/p/x\""),
            ("user_menu_item", "title = \"t\"\npath = \"/p/x\""),
            (
                "settings_section",
                "title = \"t\"\nentry = \"settings.html\"",
            ),
            ("style", "entry = \"skin.css\""),
        ] {
            let t = format!(
                "{}\n[[ui_extensions]]\nkind = \"{kind}\"\n{extra}\n",
                valid_toml().split("[[ui_extensions]]").next().unwrap()
            );
            let m = Manifest::parse(&t).unwrap_or_else(|e| panic!("{kind} 应通过校验: {e}"));
            assert_eq!(m.ui_extensions[0].kind, kind);
        }
    }

    #[test]
    fn rejects_incomplete_extended_kinds() {
        // 顶栏按钮既没有 path 也没有 entry：点了没反应，属于清单错误
        let header = format!(
            "{}\n[[ui_extensions]]\nkind = \"header_item\"\ntitle = \"t\"\n",
            valid_toml().split("[[ui_extensions]]").next().unwrap()
        );
        assert!(Manifest::parse(&header).is_err());

        // style 只能是 css
        let style = format!(
            "{}\n[[ui_extensions]]\nkind = \"style\"\nentry = \"skin.js\"\n",
            valid_toml().split("[[ui_extensions]]").next().unwrap()
        );
        assert!(Manifest::parse(&style).is_err());
    }

    #[test]
    fn rejects_unknown_ui_kind() {
        let t = format!(
            "{}\n[[ui_extensions]]\nkind = \"hijack_everything\"\nentry = \"a.html\"\n",
            valid_toml().split("[[ui_extensions]]").next().unwrap()
        );
        let e = Manifest::parse(&t).unwrap_err();
        assert!(e.to_string().contains("未知的 ui 扩展类型"));
    }

    #[test]
    fn semver_parsing() {
        assert_eq!(parse_semver("1.2.3"), Some((1, 2, 3)));
        assert_eq!(parse_semver("1.2.3-beta.1"), Some((1, 2, 3)));
        assert_eq!(parse_semver("1.2.3+build5"), Some((1, 2, 3)));
        assert_eq!(parse_semver("1.2"), None);
        assert_eq!(parse_semver("1.2.3.4"), None);
    }

    #[test]
    fn version_constraints() {
        assert!(satisfies("1.2.3", "^1.0.0"));
        assert!(!satisfies("2.0.0", "^1.0.0"));
        assert!(satisfies("1.2.5", "~1.2.0"));
        assert!(!satisfies("1.3.0", "~1.2.0"));
        assert!(satisfies("1.5.0", ">=1.2.0"));
        assert!(satisfies("1.2.0", "1.2.0"));
    }

    #[test]
    fn dependency_cycle_detected() {
        let m = Manifest::parse(&valid_toml().replace(
            "entrypoint = \"plugin.js\"",
            "entrypoint = \"plugin.js\"\n[dependencies]\na = \"^1.0.0\"",
        ))
        .unwrap();
        let mut installed = HashMap::new();
        installed.insert("a".to_string(), vec!["a".to_string()]);
        let cycle = m.detect_cycle(&installed);
        assert!(!cycle.is_empty(), "自依赖应被检出环");
    }

    #[test]
    fn no_cycle_for_clean_graph() {
        let m = Manifest::parse(&valid_toml()).unwrap();
        let installed: HashMap<String, Vec<String>> = HashMap::new();
        assert!(m.detect_cycle(&installed).is_empty());
    }
}
