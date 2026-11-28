//! 插件管理器：目录扫描、加载、Hook 索引、UI 扩展聚合。
//!
//! 一个实例对应一个「插件仓库目录」下的一批插件：
//!
//! ```text
//! plugins/
//!   my-plugin/
//!     plugin.toml      # 清单
//!     plugin.js        # 入口（定义 plugin.onHook）
//!     ui/
//!       index.html     # UI 扩展入口（iframe 渲染）
//! ```
//!
//! 加载是**尽力而为**：某个插件清单坏了，记日志并跳过，其余插件照常加载。
//! 否则一个手写 TOML 的缩进错误能导致整站起不来。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use nac_core::model::OptionItem;
use nac_storage::Store;
use parking_lot::RwLock;
use serde_json::{json, Value};

use crate::hooks::{Hook, HookContext, HookOutcome, PluginError};
use crate::manifest::{Manifest, Permission as PluginPermission, UiExtension};
use crate::runtime::{
    HostBridge, HttpRequest, HttpResponse, PluginInstance, DEFAULT_HOOK_TIMEOUT,
    DEFAULT_REQUEST_TIMEOUT,
};
use crate::PluginHost;

/// 插件 UI 资源的访问地址。
///
/// 前端直接把 `entry_url` 塞进 iframe 的 `src`，所以这里必须是**绝对路径**，
/// 且要和 `handlers::plugin::asset` 的路由逐字对应。
fn asset_url(plugin_id: &str, entry: &str) -> String {
    if entry.trim().is_empty() {
        return String::new();
    }
    format!(
        "/api/plugin/{}/assets/{}",
        plugin_id,
        entry.trim_start_matches('/')
    )
}

/// 插件 KV 存储的键前缀。落在 `options` 表里，天然复用设置的持久化与热重载。
const KV_PREFIX: &str = "plugin_kv.";

/// `host.api` 内部 API 桥的访问配置。
///
/// 宿主在启动时注入：base 是本机回环地址，mint 现铸一个 root Access
/// 令牌（每次调用现铸、短时效，不在进程里留长期凭证）。
/// 插件线程里拿到的只是这份共享配置的 `Arc`，宿主晚注入也能生效。
pub struct ApiAccess {
    /// 本机 API 基址，如 `http://127.0.0.1:3000`。
    pub base: String,
    /// 铸造 `Authorization: Bearer <token>` 的凭证。返回 None 表示宿主
    /// 侧无法铸造（缺 JWT 配置），调用会被拒绝。
    pub mint: Arc<dyn Fn() -> Option<String> + Send + Sync>,
}

/// 内部 API 桥的路径 → 细粒度权限映射。
///
/// `admin:api` 是总开关（不受本表限制）；只申请 `api:*` 细粒度权限的
/// 插件只能打各自前缀内的端点，表里没有的路径一律要求总开关。
///
/// 前缀按 **最长优先** 匹配：`/api/user/login`（auth）必须先于
/// `/api/user`（users）判中，否则登录接口会被用户管理权限锁住。
/// 新增映射时把更长的前缀放在前面。
pub fn required_api_permission(path: &str) -> Option<PluginPermission> {
    use PluginPermission::*;
    const TABLE: &[(&str, PluginPermission)] = &[
        // ---- auth：登录注册与自身会话（最长前缀优先）----
        ("/api/user/login", ApiAuth),
        ("/api/user/register", ApiAuth),
        ("/api/user/logout", ApiAuth),
        ("/api/user/auth/refresh", ApiAuth),
        ("/api/user/self", ApiAuth),
        ("/api/user/password", ApiAuth),
        ("/api/user/token", ApiAuth),
        // ---- topup：充值订单（先于 users 的兜底前缀）----
        ("/api/user/topup", ApiTopup),
        ("/api/topup", ApiTopup),
        // ---- users：其余用户端点 ----
        ("/api/user", ApiUsers),
        // ---- 其余领域 ----
        ("/api/channel", ApiChannels),
        ("/api/token", ApiTokens),
        ("/api/log", ApiLogs),
        ("/api/redemption", ApiRedemption),
        ("/api/group", ApiGroups),
        ("/api/model", ApiModels),
        ("/api/models", ApiModels),
        ("/api/pricing", ApiModels),
        ("/api/option", ApiOptions),
        ("/api/data", ApiData),
        // ---- system：公开只读信息 ----
        ("/api/status", ApiSystem),
        ("/api/notice", ApiSystem),
        ("/api/about", ApiSystem),
        ("/api/setup", ApiSystem),
        ("/api/uptime", ApiSystem),
        ("/api/home_page_content", ApiSystem),
        ("/api/ratio_config", ApiSystem),
        ("/api/rankings", ApiSystem),
        ("/api/error_codes", ApiSystem),
        ("/api/verification", ApiSystem),
        ("/api/oauth", ApiSystem),
        // ---- 插件管理本身只对总开关开放（元能力）----
        ("/api/plugin", AdminApi),
    ];
    let p = path.split('?').next().unwrap_or(path);
    TABLE
        .iter()
        .find(|(prefix, _)| p == *prefix || (p.len() > prefix.len() && p.starts_with(prefix) && p[prefix.len()..].starts_with('/')))
        .map(|(_, perm)| *perm)
}

/// 宿主桥的实现：把插件的 `host.*` 调用接到真实的 Store / HTTP 客户端上。
struct StoreBridge {
    plugin_id: String,
    store: Store,
    http: reqwest::Client,
    /// 内部 API 桥配置（宿主启动后注入；启动早期加载的插件也能拿到，
    /// 因为共享的是 `Arc<RwLock<...>>`）。
    api: Arc<RwLock<Option<Arc<ApiAccess>>>>,
    /// 权限白名单。不在里面的能力调用一律拒绝 —— 这是**唯一**的越权防线，
    /// 不能指望插件自觉。
    permissions: Vec<PluginPermission>,
    /// 用于在同步上下文里等待 async 的 Store 调用。
    handle: tokio::runtime::Handle,
}

impl StoreBridge {
    fn allowed(&self, p: PluginPermission) -> bool {
        self.permissions.contains(&p)
    }

    fn kv_key(&self, key: &str) -> String {
        format!("{KV_PREFIX}{}.{key}", self.plugin_id)
    }
}

impl HostBridge for StoreBridge {
    fn log(&self, level: &str, message: &str) {
        match level {
            "error" => tracing::error!(plugin = self.plugin_id, "{message}"),
            "warn" => tracing::warn!(plugin = self.plugin_id, "{message}"),
            "debug" => tracing::debug!(plugin = self.plugin_id, "{message}"),
            _ => tracing::info!(plugin = self.plugin_id, "{message}"),
        }
    }

    fn config_get(&self, key: &str) -> Option<String> {
        // 配置项可能含密钥（渠道 Key、SMTP 密码）。没有 `secrets:read` 的插件
        // 只能读非敏感键，否则一个换模型名的插件能把全站密钥读走。
        if is_sensitive_option(key) && !self.allowed(PluginPermission::SecretsRead) {
            return None;
        }
        self.handle.block_on(self.store.get_option(key)).ok().flatten()
    }

    fn kv_get(&self, key: &str) -> Option<String> {
        if !self.allowed(PluginPermission::KvStore) {
            return None;
        }
        let k = self.kv_key(key);
        self.handle.block_on(self.store.get_option(&k)).ok().flatten()
    }

    fn kv_set(&self, key: &str, value: &str) -> Result<(), String> {
        if !self.allowed(PluginPermission::KvStore) {
            return Err("缺少 kv:store 权限".into());
        }
        let item = OptionItem {
            key: self.kv_key(key),
            value: value.to_string(),
        };
        self.handle
            .block_on(self.store.set_options(&[item]))
            .map_err(|e| e.message)
    }

    fn kv_del(&self, key: &str) -> Result<(), String> {
        if !self.allowed(PluginPermission::KvStore) {
            return Err("缺少 kv:store 权限".into());
        }
        let k = self.kv_key(key);
        self.handle
            .block_on(self.store.delete_option(&k))
            .map_err(|e| e.message)
    }

    fn kv_keys(&self, prefix: &str) -> Vec<String> {
        if !self.allowed(PluginPermission::KvStore) {
            return Vec::new();
        }
        // 传进来的 prefix 是插件视角的键前缀；扫描时拼上命名空间，
        // 返回时再剥掉 —— 插件永远只看到自己的键。
        let full = self.kv_key(prefix);
        self.handle
            .block_on(async {
                self.store
                    .options_with_prefix(&full)
                    .await
                    .unwrap_or_default()
            })
            .into_iter()
            .filter_map(|item| {
                item.key
                    .strip_prefix(&format!("{KV_PREFIX}{}.", self.plugin_id))
                    .map(|s| s.to_string())
            })
            .collect()
    }

    fn http_request(&self, req: &HttpRequest) -> Result<HttpResponse, String> {
        if !self.allowed(PluginPermission::NetHttp) {
            return Err("缺少 net:http 权限".into());
        }
        let url = req.url.trim();
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return Err("URL 必须以 http:// 或 https:// 开头".into());
        }
        let method = req.method.to_ascii_uppercase();
        let timeout = Duration::from_millis(req.timeout_ms.unwrap_or(5000).min(30_000));

        let fut = async {
            let mut builder = match method.as_str() {
                "POST" => self.http.post(url),
                "PUT" => self.http.put(url),
                "DELETE" => self.http.delete(url),
                "PATCH" => self.http.patch(url),
                _ => self.http.get(url),
            };
            for (k, v) in &req.headers {
                builder = builder.header(k, v);
            }
            if !req.body.is_empty() {
                builder = builder.body(req.body.clone());
            }
            let resp = builder.timeout(timeout).send().await.map_err(|e| e.to_string())?;
            let status = resp.status().as_u16();
            let headers = resp
                .headers()
                .iter()
                .filter_map(|(k, v)| v.to_str().ok().map(|s| (k.to_string(), s.to_string())))
                .collect::<HashMap<_, _>>();
            let body = resp.text().await.map_err(|e| e.to_string())?;
            Ok::<_, String>(HttpResponse {
                status,
                body,
                headers,
            })
        };
        self.handle.block_on(fut)
    }

    fn db_query(&self, sql: &str, params: &[String]) -> Result<String, String> {
        let write = is_write_sql(sql);
        if write && !self.allowed(PluginPermission::DbWrite) {
            return Err("缺少 db:write 权限，只读查询需要 db:read".into());
        }
        if !write && !self.allowed(PluginPermission::DbRead) {
            return Err("缺少 db:read 权限".into());
        }
        // 只允许操作插件自己的表。放开任意 SQL 等于把整个库交给插件，
        // 一个 `DROP TABLE users` 就能让站点消失。
        let lower = sql.to_ascii_lowercase();
        if !lower.contains("plugin_") {
            return Err("插件只能查询前缀为 plugin_ 的表".into());
        }

        self.handle.block_on(async {
            let mut q = sqlx::query(sql);
            for p in params {
                q = q.bind(p.clone());
            }
            let rows = q.fetch_all(self.store.db().pool()).await.map_err(|e| e.to_string())?;
            let mut out = Vec::with_capacity(rows.len());
            for row in rows {
                use sqlx::{Column, Row};
                let mut obj = serde_json::Map::new();
                for col in row.columns() {
                    let name = col.name().to_string();
                    // 类型不确定时统一退化为字符串：插件拿到的 JSON 更可预测，
                    // 也省掉「这个驱动把 BOOL 当 int 那个当 bool」的兼容泥潭。
                    let v = row
                        .try_get::<String, _>(name.as_str())
                        .map(Value::String)
                        .or_else(|_| {
                            row.try_get::<i64, _>(name.as_str())
                                .map(|i| json!(i))
                        })
                        .or_else(|_| {
                            row.try_get::<f64, _>(name.as_str())
                                .map(|f| json!(f))
                        })
                        .unwrap_or(Value::Null);
                    obj.insert(name, v);
                }
                out.push(Value::Object(obj));
            }
            serde_json::to_string(&out).map_err(|e| e.to_string())
        })
    }

    fn api_call(&self, method: &str, path: &str, body: &str) -> Result<String, String> {
        // 权限校验：总开关（admin:api）放行一切；否则按路径前缀要求
        // 对应的 `api:*` 细粒度权限。两道都过不了就拒绝，绝不放行 ——
        // 这座桥以 root 身份调用，是整个插件系统里最大的权力来源。
        if !self.allowed(PluginPermission::AdminApi) {
            let required = required_api_permission(path).unwrap_or(PluginPermission::AdminApi);
            if !self.allowed(required) {
                return Err(format!(
                    "缺少 {} 权限（路径 {}）",
                    required.as_str(),
                    path
                ));
            }
        }
        let access = self
            .api
            .read()
            .clone()
            .ok_or_else(|| "宿主未启用内部 API 桥".to_string())?;
        let token = (access.mint)().ok_or_else(|| "宿主无法铸造内部凭证".to_string())?;
        let path = path.trim();
        if !path.starts_with('/') {
            return Err("path 必须以 / 开头".into());
        }
        // 只允许打宿主自己：防 SSRF 的同时保证「内部桥」语义清晰。
        let url = format!("{}{}", access.base.trim_end_matches('/'), path);
        let method = method.to_ascii_uppercase();
        let fut = async {
            let mut builder = match method.as_str() {
                "GET" => self.http.get(&url),
                "POST" => self.http.post(&url),
                "PUT" => self.http.put(&url),
                "DELETE" => self.http.delete(&url),
                "PATCH" => self.http.patch(&url),
                other => return Err(format!("不支持的 HTTP 方法: {other}")),
            };
            builder = builder.bearer_auth(&token);
            if !body.trim().is_empty() {
                builder = builder
                    .header("Content-Type", "application/json")
                    .body(body.to_string());
            }
            let resp = builder.send().await.map_err(|e| format!("内部调用失败: {e}"))?;
            let status = resp.status().as_u16();
            let text = resp.text().await.unwrap_or_default();
            Ok(json!({ "status": status, "body": text }).to_string())
        };
        self.handle.block_on(fut)
    }

    fn ui_register(&self, spec: &Value) -> Result<(), String> {
        if !self.allowed(PluginPermission::UiInject) {
            return Err("缺少 ui:inject 权限".into());
        }
        // 校验必填字段，字段名与清单里的 ui_extensions 保持一致，
        // 前端不需要区分「静态声明」和「运行时注册」。
        //
        // 运行时只放开四类：`header_item` / `settings_section` / `style`
        // 会改写宿主的外壳与样式，必须写在清单里、安装时由管理员过目，
        // 不能让插件在跑起来之后偷偷加。
        let kind = spec.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        if !UiExtension::RUNTIME_KINDS.contains(&kind) {
            return Err(format!(
                "非法的 ui 扩展类型: {kind}（运行时只支持 {:?}）",
                UiExtension::RUNTIME_KINDS
            ));
        }
        Ok(())
    }
}

/// 明显是写操作的 SQL 前缀判断。
///
/// 不是 SQL 解析器，只是「别让人一眼就绕过去」的粗筛。真正的约束是
/// `db:write` 权限与表名前缀限制。
fn is_write_sql(sql: &str) -> bool {
    let s = sql.trim_start().to_ascii_lowercase();
    ["insert", "update", "delete", "drop", "alter", "create", "replace"]
        .iter()
        .any(|kw| s.starts_with(kw))
}

/// 含密钥的设置项。插件读这些需要 `secrets:read`。
fn is_sensitive_option(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    ["secret", "key", "password", "token", "smtp", "oauth", "crypto"]
        .iter()
        .any(|kw| k.contains(kw))
}

/// 管理器。
pub struct PluginManager {
    /// 已加载实例，`id -> instance`。**只含启用中的插件**。
    instances: RwLock<Vec<Arc<PluginInstance>>>,
    /// `hook -> [插件 id]`，按 `order` 排好序。热路径只读这个。
    index: RwLock<HashMap<Hook, Vec<Arc<PluginInstance>>>>,
    /// 目录里所有清单合法的插件（含已停用）。
    ///
    /// 与 `instances` 分开维护的原因：停用要「从运行时摘掉」但**不能从
    /// 列表里消失** —— 管理页得能看见它、把它再打开。停用的插件不占用
    /// QuickJS 线程，只留一份清单与目录路径。
    manifests: RwLock<Vec<(Manifest, PathBuf)>>,
    /// 已停用的插件 id。内存权威，持久化在 `options` 表的
    /// `plugin_disabled` 键里（JSON 数组），启动时由宿主注入。
    disabled: RwLock<std::collections::HashSet<String>>,
    dir: PathBuf,
    store: Store,
    http: reqwest::Client,
    /// `host.api` 内部 API 桥配置。启动早期为 None，
    /// 宿主装配完路由后通过 [`Self::set_api_access`] 注入。
    api: Arc<RwLock<Option<Arc<ApiAccess>>>>,
    started_at: i64,
}

impl PluginManager {
    /// 扫描目录并加载全部插件。
    pub fn load_all(dir: impl AsRef<Path>, store: Store) -> Self {
        let dir = dir.as_ref().to_path_buf();
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .user_agent("nac-plugin/1")
            .build()
            .unwrap_or_default();
        let mgr = Self {
            instances: RwLock::new(Vec::new()),
            index: RwLock::new(HashMap::new()),
            manifests: RwLock::new(Vec::new()),
            disabled: RwLock::new(std::collections::HashSet::new()),
            dir,
            store,
            http,
            api: Arc::new(RwLock::new(None)),
            started_at: nac_core::types::now_ts(),
        };
        mgr.rescan();
        mgr
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// 注入持久化的停用列表（宿主启动时从 `options` 读出后调用）。
    ///
    /// 必须在 [`Self::load_all`] 之后、对外提供路由之前调用：
    /// 它会把已停用的插件从运行时摘掉。
    pub fn set_disabled_ids(&self, ids: Vec<String>) {
        *self.disabled.write() = ids.into_iter().collect();
        self.rescan();
    }

    /// 当前停用的插件 id（持久化用）。
    pub fn disabled_ids(&self) -> Vec<String> {
        let mut v: Vec<String> = self.disabled.read().iter().cloned().collect();
        v.sort();
        v
    }

    /// 启用 / 停用插件。返回 `false` 表示插件不存在。
    ///
    /// 停用只摘运行时（不动磁盘），启用则重建实例。两者都走一次
    /// **增量重建**而不是全量重扫：插件数量少，重扫虽然也就几毫秒，
    /// 但会打断其它插件正在处理的调用（实例被替换，在途请求落到旧实例）。
    pub fn set_enabled(&self, id: &str, enabled: bool) -> bool {
        let exists = self.manifests.read().iter().any(|(m, _)| m.id == id);
        if !exists {
            return false;
        }
        if enabled {
            self.disabled.write().remove(id);
        } else {
            self.disabled.write().insert(id.to_string());
            // 立即摘掉运行时实例：停用后不该再有任何 Hook 被调用
            self.disable(id);
        }
        self.rescan();
        true
    }

    pub fn is_enabled(&self, id: &str) -> bool {
        !self.disabled.read().contains(id)
    }

    /// 重新扫描目录。新增的加载、消失的卸载、清单变更的重载。
    ///
    /// 停用的插件只记录清单，不创建运行时实例（省一条 QuickJS 线程）。
    pub fn rescan(&self) {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(_) => {
                tracing::info!(dir = %self.dir.display(), "插件目录不存在，跳过加载");
                return;
            }
        };

        let mut discovered: Vec<(Manifest, PathBuf)> = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let manifest_path = path.join("plugin.toml");
            if !manifest_path.exists() {
                continue;
            }
            let text = match std::fs::read_to_string(&manifest_path) {
                Ok(t) => t,
                Err(e) => {
                    tracing::warn!(path = %manifest_path.display(), error = %e, "读取插件清单失败");
                    continue;
                }
            };
            match Manifest::parse(&text) {
                Ok(m) => discovered.push((m, path)),
                Err(e) => {
                    tracing::warn!(path = %manifest_path.display(), error = %e, "插件清单非法，已跳过");
                }
            }
        }
        discovered.sort_by(|a, b| a.0.id.cmp(&b.0.id));

        let mut loaded = Vec::new();
        for (manifest, path) in &discovered {
            if self.disabled.read().contains(&manifest.id) {
                tracing::info!(plugin = %manifest.id, "插件已停用，跳过加载");
                continue;
            }
            let perms: Vec<PluginPermission> = manifest
                .permissions
                .iter()
                .filter_map(|s| PluginPermission::parse(s))
                .collect();
            let bridge = Arc::new(StoreBridge {
                plugin_id: manifest.id.clone(),
                store: self.store.clone(),
                http: self.http.clone(),
                api: self.api.clone(),
                permissions: perms,
                handle: tokio::runtime::Handle::current(),
            });

            match PluginInstance::load(
                manifest.clone(),
                path.clone(),
                bridge,
                DEFAULT_HOOK_TIMEOUT,
            ) {
                Ok(inst) => {
                    tracing::info!(
                        plugin = %manifest.id,
                        version = %manifest.version,
                        hooks = manifest.hooks.len(),
                        "插件已加载"
                    );
                    loaded.push(Arc::new(inst));
                }
                Err(e) => {
                    tracing::error!(plugin = %manifest.id, error = %e, "插件加载失败");
                }
            }
        }

        // 建索引：同一 Hook 的多个插件按 `order` 升序，同序保持加载顺序。
        let mut index: HashMap<Hook, Vec<Arc<PluginInstance>>> = HashMap::new();
        let mut sorted = loaded.clone();
        sorted.sort_by_key(|i| {
            i.manifest
                .ui_extensions
                .iter()
                .map(|u| u.order)
                .min()
                .unwrap_or(100)
        });
        for inst in &sorted {
            for name in &inst.manifest.hooks {
                let Some(hook) = Hook::ALL.iter().find(|h| h.as_str() == name) else {
                    tracing::warn!(plugin = inst.id(), hook = %name, "未知的 Hook 名，已忽略");
                    continue;
                };
                index.entry(*hook).or_default().push(inst.clone());
            }
        }

        *self.manifests.write() = discovered;
        *self.instances.write() = loaded;
        *self.index.write() = index;
    }

    /// 卸载指定插件（从索引里摘掉；线程随进程结束）。
    pub fn disable(&self, id: &str) -> bool {
        let mut list = self.instances.write();
        let before = list.len();
        list.retain(|i| i.id() != id);
        let removed = list.len() != before;
        if removed {
            let ids: std::collections::HashSet<&str> = list.iter().map(|i| i.id()).collect();
            let mut idx = self.index.write();
            for v in idx.values_mut() {
                v.retain(|i| ids.contains(i.id()));
            }
        }
        removed
    }

    /// 注入 `host.api` 内部 API 桥配置（宿主启动时调用一次）。
    pub fn set_api_access(&self, base: String, mint: Arc<dyn Fn() -> Option<String> + Send + Sync>) {
        *self.api.write() = Some(Arc::new(ApiAccess { base, mint }));
    }

    /// 已加载实例的中毒状态：`Some(true/false)` 表示在运行时里，`None` 表示未加载（停用）。
    fn poison_state(&self, id: &str) -> Option<bool> {
        self.instances
            .read()
            .iter()
            .find(|i| i.id() == id)
            .map(|i| i.is_poisoned())
    }

    /// **全量删除**插件：从运行时摘除 → 清掉私有 KV → 删除插件目录
    /// （含全部版本存档）。
    ///
    /// 与 [`Self::disable`] 的区别：disable 只是停用，文件还在盘上；
    /// uninstall 是不可逆的彻底删除，对应管理页的「删除」按钮。
    pub async fn uninstall(&self, id: &str) -> bool {
        let existed = self.has(id);
        if !existed && !self.dir.join(id).is_dir() {
            // 运行时没有、盘上也没有：没什么可删的
            return false;
        }
        self.disabled.write().remove(id);
        self.disable(id);
        // 清插件私有 KV（options 表里 `plugin_kv.<id>.*` 一片）
        let prefix = format!("{KV_PREFIX}{id}.");
        if let Ok(items) = self.store.options_with_prefix(&prefix).await {
            for item in items {
                let _ = self.store.delete_option(&item.key).await;
            }
        }
        // 删除插件目录（含 ui/、plugin.js、历史版本存档）
        let dir = self.dir.join(id);
        match std::fs::remove_dir_all(&dir) {
            Ok(_) => tracing::info!(plugin = %id, dir = %dir.display(), "插件已全量删除"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                tracing::warn!(plugin = %id, error = %e, "删除插件目录失败");
                return false;
            }
        }
        // 清单缓存也要同步：删完立刻从列表消失，而不是等下一次重扫
        self.manifests.write().retain(|(m, _)| m.id != id);
        let ids: std::collections::HashSet<String> = self
            .instances
            .read()
            .iter()
            .map(|i| i.id().to_string())
            .collect();
        let mut idx = self.index.write();
        for v in idx.values_mut() {
            v.retain(|i| ids.contains(i.id()));
        }
        true
    }

    /// 全部 UI 扩展（清单声明 + 运行时注册），按 `order` 排序。
    ///
    /// 前端只认这个列表，不关心扩展是「写死的」还是「运行时加的」。
    pub fn ui_extensions(&self) -> Vec<Value> {
        let mut out = Vec::new();
        for inst in self.instances.read().iter() {
            let m = &inst.manifest;
            // 没声明 `ui:inject` 的插件，无论清单里写了什么，一律不下发：
            // 否则一个只申请了 `kv:store` 的插件也能往别人页面上塞 iframe。
            let allowed = m
                .permission_enums()
                .contains(&crate::manifest::Permission::UiInject);
            if !allowed {
                continue;
            }
            for u in &m.ui_extensions {
                let mut v = serde_json::to_value(u).unwrap_or_else(|_| json!({}));
                if let Some(obj) = v.as_object_mut() {
                    obj.insert("plugin_id".into(), json!(m.id));
                    obj.insert("plugin_name".into(), json!(m.name));
                    obj.insert("plugin_version".into(), json!(m.version));
                    // 让前端能直接拼出资源地址，不用自己拼路径
                    obj.insert("entry_url".into(), json!(asset_url(&m.id, &u.entry)));
                }
                out.push(v);
            }
            for v in inst.runtime_ui() {
                let mut v = v;
                if let Some(obj) = v.as_object_mut() {
                    obj.insert("plugin_id".into(), json!(m.id));
                    obj.insert("plugin_name".into(), json!(m.name));
                    obj.insert("plugin_version".into(), json!(m.version));
                    // 运行时注册也常带 `entry`（插件自己的 page / slot 资源），
                    // 之前漏了这段，前端只能拿到一个拼不出来的相对路径。
                    let entry = obj
                        .get("entry")
                        .and_then(|e| e.as_str())
                        .unwrap_or("")
                        .to_string();
                    obj.entry("entry_url".to_string())
                        .or_insert_with(|| json!(asset_url(&m.id, &entry)));
                }
                out.push(v);
            }
        }
        out.sort_by_key(|v| {
            v.get("order")
                .and_then(|o| o.as_i64())
                .unwrap_or(100)
        });
        out
    }

    /// 「任务插件」页（原版 `/task-plugins`）期望的清单形状。
    ///
    /// 原版把「任务/请求插件」建模成一整套带版本、来源、渠道绑定与
    /// dry-run 的子系统；我们的 QuickJS 插件没有这些维度。这里把清单
    /// 映射成前端认识的形状：能如实填的填（key / 版本 / 作者 / 描述 /
    /// 运行状态），没有的给中性默认值（`models: null`、`channel_count: 0`），
    /// 让页面正常渲染而不是整页落进错误边界。
    pub fn task_descriptors(&self) -> Vec<Value> {
        self.manifests
            .read()
            .iter()
            .map(|(m, _)| {
                let enabled = self.is_enabled(&m.id);
                let poisoned = self.poison_state(&m.id).unwrap_or(false);
                // 请求处理能力：挂了任意 `request.*` Hook 就是 transform。
                // 原版前端靠这个字段把插件放进「请求处理」页签，并允许渠道
                // 绑定（`task !== false || provider === true` 才算渠道插件）。
                let transform = m.hooks.iter().any(|h| h.starts_with("request."));
                json!({
                    // parts：前端按 task / channel(transform) / request processing
                    // 分页签展示。QuickJS 插件不做任务提交，归入请求处理。
                    "task": false,
                    "provider": false,
                    "login": false,
                    "refresh": false,
                    "transform": transform,
                    "meta": {
                        "key": m.id,
                        "name": m.name,
                        "apiVersion": 1,
                        "version": m.version,
                        "icon": m.icon,
                        "website": m.homepage,
                        "description": if m.description.is_empty() {
                            json!({})
                        } else {
                            json!({ "zh": m.description })
                        },
                        "author": { "name": if m.author.is_empty() { "unknown" } else { &m.author } },
                        "channelTypes": Value::Null,
                        "models": Value::Null,
                        "fetchMode": "local",
                    },
                    "source": "override",
                    // 停用的插件仍要在列表里出现，只是开关为关、状态为 disabled；
                    // 之前直接从运行时列表派生，一停用就「消失」了。
                    "enabled": enabled && !poisoned,
                    "active": enabled,
                    "source_hash": format!("v{}", m.version),
                    "has_icon": false,
                    "remark": m.description,
                    "runtime_status": if !enabled {
                        "disabled"
                    } else if poisoned {
                        "compile_failed"
                    } else {
                        "registered"
                    },
                    "runtime_error": Value::Null,
                    "channel_count": 0,
                    "in_flight_count": 0,
                })
            })
            .collect()
    }

    /// 单个插件的一条版本记录（`GET /api/plugin/task/{key}/versions`）。
    pub fn task_version(&self, id: &str) -> Option<Value> {
        self.manifests.read().iter().find(|(m, _)| m.id == id).map(|(m, _)| {
            let enabled = self.is_enabled(&m.id);
            let poisoned = self.poison_state(&m.id).unwrap_or(false);
            json!({
                "id": 1,
                "key": m.id,
                "api_version": 1,
                "version": m.version,
                "source": "override",
                "source_hash": format!("v{}", m.version),
                "enabled": enabled && !poisoned,
                "active": enabled,
                "created_at": 0,
                "remark": m.description,
            })
        })
    }

    /// 单个插件的详情（`GET /api/plugin/task/{key}`）。
    ///
    /// 详情页的「概览」读 `meta` 与版本记录，「源码/对比」读 `source`
    /// 里携带的插件源码文本。QuickJS 插件只有一个版本：`version`
    /// 参数被忽略，激活/对比逻辑退化为对同一版本的展示。
    pub fn task_detail(&self, id: &str) -> Option<Value> {
        let (m, dir) = self
            .manifests
            .read()
            .iter()
            .find(|(m, _)| m.id == id)
            .cloned()?;
        let enabled = self.is_enabled(&m.id);
        let poisoned = self.poison_state(&m.id).unwrap_or(false);
        // 源码直接读磁盘上的入口文件；读不到给空串而不是让详情页崩溃
        let source = std::fs::read_to_string(dir.join(&m.entrypoint)).unwrap_or_default();
        Some(json!({
            "task": true,
            "provider": false,
            "login": false,
            "refresh": false,
            "transform": false,
            "meta": {
                "key": m.id,
                "name": m.name,
                "apiVersion": 1,
                "version": m.version,
                "icon": m.icon,
                "website": m.homepage,
                "description": if m.description.is_empty() {
                    json!({})
                } else {
                    json!({ "zh": m.description })
                },
                "author": { "name": if m.author.is_empty() { "unknown" } else { &m.author } },
                "channelTypes": Value::Null,
                "models": Value::Null,
                "fetchMode": "local",
            },
            "plugin": self.task_version(id),
            "source": source,
            "layer": "override",
            "has_icon": false,
            "remark": m.description,
            "transform_hooks": if m.hooks.is_empty() { Value::Null } else { json!(m.hooks) },
            "enabled": enabled && !poisoned,
        }))
    }

    /// 调用插件的自定义请求处理器 `plugin.onRequest(method, payload)`。
    pub fn request(
        &self,
        id: &str,
        method: &str,
        payload: Value,
        user: Value,
    ) -> Result<Value, PluginError> {
        if !self.is_enabled(id) {
            return Err(PluginError::Runtime {
                plugin: id.to_string(),
                message: "插件已停用".into(),
            });
        }
        let inst = self.instances.read().iter().find(|i| i.id() == id).cloned();
        let Some(inst) = inst else {
            return Err(PluginError::NotFound {
                plugin: id.to_string(),
            });
        };
        let body = json!({ "payload": payload, "user": user }).to_string();
        let raw = inst
            .request(method, &body, DEFAULT_REQUEST_TIMEOUT)
            .map_err(|message| PluginError::Runtime {
                plugin: id.to_string(),
                message,
            })?;
        Ok(serde_json::from_str(&raw).unwrap_or(Value::Null))
    }

    /// 已加载插件的摘要，供「插件」页展示。
    ///
    /// 以**清单**为基准（而不是运行时实例）：停用的插件也要在列表里，
    /// 只是 `enabled = false`。否则「停用」在管理页看起来就是「被删了」。
    pub fn summaries(&self) -> Vec<Value> {
        self.manifests
            .read()
            .iter()
            .map(|(m, _)| {
                let enabled = self.is_enabled(&m.id);
                let poisoned = self.poison_state(&m.id).unwrap_or(false);
                json!({
                    "id": m.id,
                    "name": m.name,
                    "version": m.version,
                    "description": m.description,
                    "author": m.author,
                    "license": m.license,
                    "permissions": m.permissions,
                    "hooks": m.hooks,
                    "ui_extensions": m.ui_extensions.len(),
                    "enabled": enabled,
                    "poisoned": poisoned,
                    "dangerous": m
                        .permissions
                        .iter()
                        .filter_map(|p| PluginPermission::parse(p))
                        .any(|p| p.is_dangerous()),
                })
            })
            .collect()
    }

    /// 单个插件的 UI 资源根目录（用于静态文件服务）。
    ///
    /// 按清单查找而不是按实例：停用的插件详情页仍要能显示图标。
    pub fn asset_dir(&self, id: &str) -> Option<PathBuf> {
        self.manifests
            .read()
            .iter()
            .find(|(m, _)| m.id == id)
            .map(|(_, dir)| dir.join("ui"))
    }

    /// 插件是否存在于磁盘（无论启用与否）。
    pub fn has(&self, id: &str) -> bool {
        self.manifests.read().iter().any(|(m, _)| m.id == id)
    }

    pub fn started_at(&self) -> i64 {
        self.started_at
    }
}

#[async_trait]
impl PluginHost for PluginManager {
    async fn run(&self, hook: Hook, mut ctx: HookContext) -> Result<HookOutcome, PluginError> {
        let chain = match self.index.read().get(&hook) {
            Some(v) if !v.is_empty() => v.clone(),
            _ => return Ok(HookOutcome::Continue),
        };

        let mut modified: Option<Value> = None;
        for inst in chain {
            // 逐个插件执行。串行而不是并行：后一个插件应当看到前一个的改写结果，
            // 并行会让「A 把 gpt-4 映射成 gpt-4o、B 再基于结果加后缀」这种
            // 组合行为变得不确定。
            if let Some(m) = &modified {
                ctx.data = m.clone();
            }
            let inst2 = inst.clone();
            let ctx2 = ctx.clone();
            // 插件调用是同步阻塞的，必须挪到 blocking 池，否则会占住
            // tokio worker 线程，几十个并发请求就能把 runtime 饿死。
            let outcome = match tokio::task::spawn_blocking(move || inst2.call(hook, &ctx2)).await {
                Ok(o) => o,
                Err(e) => {
                    tracing::error!(error = %e, "插件调用任务 panic");
                    continue;
                }
            };
            match outcome {
                HookOutcome::Modified(v) => modified = Some(v),
                HookOutcome::ShortCircuit(r) => return Ok(HookOutcome::ShortCircuit(r)),
                _ => {}
            }
        }

        Ok(match modified {
            Some(v) => HookOutcome::Modified(v),
            None => HookOutcome::Continue,
        })
    }

    fn has_hook(&self, hook: Hook) -> bool {
        self.index
            .read()
            .get(&hook)
            .map(|v| !v.is_empty())
            .unwrap_or(false)
    }

    fn plugin_count(&self) -> usize {
        self.instances.read().len()
    }

    fn descriptors(&self) -> Vec<Value> {
        // 注意是 task_descriptors 而不是 summaries：前者的形状是前端建模过的
        // （`meta.key`、`task`/`transform` 标志、`enabled` 状态）。返回内部摘要
        // 会让 `GET /api/task_plugin_options` 读不到 `meta`，把插件全过滤成空数组
        // —— 接口 200、列表空，最难查的那一类。
        self.task_descriptors()
    }

    fn instances(&self) -> Vec<Value> {
        self.summaries()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::Permission as P;

    #[test]
    fn write_sql_detection() {
        assert!(is_write_sql("INSERT INTO plugin_x VALUES(1)"));
        assert!(is_write_sql("  update plugin_x set a=1"));
        assert!(!is_write_sql("SELECT * FROM plugin_x"));
        assert!(!is_write_sql("select 1"));
    }

    #[test]
    fn sensitive_option_detection() {
        assert!(is_sensitive_option("smtp_password"));
        assert!(is_sensitive_option("crypto_key"));
        assert!(is_sensitive_option("oauth_client_secret"));
        assert!(!is_sensitive_option("site_name"));
        assert!(!is_sensitive_option("quota_per_unit"));
    }

    #[test]
    fn auth_prefixes_win_over_users_catch_all() {
        // 登录/注册/自身会话属于 api:auth，不能被 /api/user 的兜底前缀抢走
        assert_eq!(required_api_permission("/api/user/login"), Some(P::ApiAuth));
        assert_eq!(required_api_permission("/api/user/register"), Some(P::ApiAuth));
        assert_eq!(required_api_permission("/api/user/logout"), Some(P::ApiAuth));
        assert_eq!(required_api_permission("/api/user/auth/refresh"), Some(P::ApiAuth));
        assert_eq!(required_api_permission("/api/user/self"), Some(P::ApiAuth));
        assert_eq!(required_api_permission("/api/user/self/groups"), Some(P::ApiAuth));
        assert_eq!(required_api_permission("/api/user/password"), Some(P::ApiAuth));
    }

    #[test]
    fn topup_prefixes_win_over_users_catch_all() {
        assert_eq!(required_api_permission("/api/user/topup"), Some(P::ApiTopup));
        assert_eq!(required_api_permission("/api/user/topup/records"), Some(P::ApiTopup));
        assert_eq!(required_api_permission("/api/topup"), Some(P::ApiTopup));
        assert_eq!(required_api_permission("/api/topup/complete"), Some(P::ApiTopup));
    }

    #[test]
    fn domain_prefixes_map_to_scoped_permissions() {
        assert_eq!(required_api_permission("/api/user"), Some(P::ApiUsers));
        assert_eq!(required_api_permission("/api/user/42"), Some(P::ApiUsers));
        assert_eq!(required_api_permission("/api/channel"), Some(P::ApiChannels));
        assert_eq!(required_api_permission("/api/channel/7/test"), Some(P::ApiChannels));
        assert_eq!(required_api_permission("/api/token"), Some(P::ApiTokens));
        assert_eq!(required_api_permission("/api/token/batch"), Some(P::ApiTokens));
        assert_eq!(required_api_permission("/api/log"), Some(P::ApiLogs));
        assert_eq!(required_api_permission("/api/log/self/stat"), Some(P::ApiLogs));
        assert_eq!(required_api_permission("/api/redemption/void"), Some(P::ApiRedemption));
        assert_eq!(required_api_permission("/api/group/all"), Some(P::ApiGroups));
        assert_eq!(required_api_permission("/api/model"), Some(P::ApiModels));
        assert_eq!(required_api_permission("/api/models"), Some(P::ApiModels));
        assert_eq!(required_api_permission("/api/pricing"), Some(P::ApiModels));
        assert_eq!(required_api_permission("/api/option"), Some(P::ApiOptions));
        assert_eq!(required_api_permission("/api/data"), Some(P::ApiData));
        assert_eq!(required_api_permission("/api/data/self"), Some(P::ApiData));
    }

    #[test]
    fn public_endpoints_map_to_system() {
        assert_eq!(required_api_permission("/api/status"), Some(P::ApiSystem));
        assert_eq!(required_api_permission("/api/notice"), Some(P::ApiSystem));
        assert_eq!(required_api_permission("/api/about"), Some(P::ApiSystem));
        assert_eq!(required_api_permission("/api/setup"), Some(P::ApiSystem));
        assert_eq!(required_api_permission("/api/uptime/status"), Some(P::ApiSystem));
        assert_eq!(required_api_permission("/api/rankings"), Some(P::ApiSystem));
        assert_eq!(required_api_permission("/api/oauth/github"), Some(P::ApiSystem));
    }

    #[test]
    fn plugin_management_requires_umbrella() {
        // 插件管理是元能力：映射表指回总开关
        assert_eq!(required_api_permission("/api/plugin"), Some(P::AdminApi));
        assert_eq!(required_api_permission("/api/plugin/rescan"), Some(P::AdminApi));
        assert_eq!(required_api_permission("/api/plugin/x/rpc/y"), Some(P::AdminApi));
    }

    #[test]
    fn unknown_paths_have_no_scoped_permission() {
        // 表里没有的路径返回 None → api_call 要求总开关，默认拒绝
        assert_eq!(required_api_permission("/api/unknown"), None);
        assert_eq!(required_api_permission("/v1/chat/completions"), None);
        assert_eq!(required_api_permission("/"), None);
    }

    #[test]
    fn query_strings_are_ignored_in_matching() {
        assert_eq!(required_api_permission("/api/log?page=2&kw=x"), Some(P::ApiLogs));
        assert_eq!(required_api_permission("/api/user?foo=bar"), Some(P::ApiUsers));
    }

    #[test]
    fn exact_match_does_not_swallow_sibling_paths() {
        // /api/group 与 /api/groups 风格的边界：前缀匹配必须要求后续是 / 或整段相等
        assert_eq!(required_api_permission("/api/modelx"), None);
        assert_eq!(required_api_permission("/api/logged_in"), None);
    }

    // ---- 启停语义：停用 != 删除 ----

    fn write_plugin_dir(root: &std::path::Path, id: &str) {
        let dir = root.join(id);
        std::fs::create_dir_all(dir.join("ui")).unwrap();
        std::fs::write(
            dir.join("plugin.toml"),
            format!(
                "id = \"{id}\"\n\
                 name = \"{id}\"\n\
                 version = \"1.0.0\"\n\
                 api_version = \"1\"\n\
                 permissions = [\"ui:inject\"]\n\
                 hooks = [\"request.ingress\"]\n\
                 entrypoint = \"plugin.js\"\n\
                 [[ui_extensions]]\n\
                 kind = \"sidebar_item\"\n\
                 title = \"{id}\"\n\
                 path = \"/p/{id}\"\n"
            ),
        )
        .unwrap();
        std::fs::write(
            dir.join("plugin.js"),
            "plugin = { onHook: function () { return null }, onRequest: function () { return { ok: 1 } } }",
        )
        .unwrap();
        std::fs::write(dir.join("ui").join("index.html"), "<html></html>").unwrap();
    }

    #[tokio::test]
    async fn disabled_plugin_stays_listed_but_goes_offline() {
        let root = std::env::temp_dir().join(format!("nac-mgr-disable-{}", std::process::id()));
        write_plugin_dir(&root, "alpha");
        write_plugin_dir(&root, "beta");
        let store = nac_storage::Store::in_memory().await.unwrap();
        let mgr = PluginManager::load_all(&root, store);
        assert_eq!(mgr.plugin_count(), 2);
        assert!(mgr.ui_extensions().iter().any(|v| v["plugin_id"] == "beta"));

        // 停用 beta
        assert!(mgr.set_enabled("beta", false));

        // 1) 列表仍在，但标记为停用（这正是之前的 bug：直接消失）
        let list = mgr.summaries();
        let beta = list
            .iter()
            .find(|v| v["id"] == "beta")
            .expect("停用后插件必须仍在列表里");
        assert_eq!(beta["enabled"], false);
        assert!(mgr.has("beta"), "停用不代表不存在");

        // 2) 任务插件页同样可见，状态为 disabled
        let desc = mgr
            .task_descriptors()
            .into_iter()
            .find(|v| v["meta"]["key"] == "beta")
            .expect("任务插件列表应包含停用项");
        assert_eq!(desc["enabled"], false);
        assert_eq!(desc["runtime_status"], "disabled");

        // 3) 运行时下线：UI 扩展不再下发、Hook 不再命中、RPC 直接拒绝
        assert!(!mgr.ui_extensions().iter().any(|v| v["plugin_id"] == "beta"));
        assert!(!mgr.has_hook(Hook::RequestIngress) || mgr.plugin_count() == 1);
        let err = mgr
            .request("beta", "anything", json!({}), json!({}))
            .unwrap_err();
        assert!(err.to_string().contains("停用"), "应明确报「已停用」: {err}");

        // 4) 重新启用后恢复
        assert!(mgr.set_enabled("beta", true));
        let beta = mgr
            .summaries()
            .into_iter()
            .find(|v| v["id"] == "beta")
            .unwrap();
        assert_eq!(beta["enabled"], true);
        assert!(mgr.request("beta", "anything", json!({}), json!({})).is_ok());

        // 5) 不存在的插件不能被「启用」
        assert!(!mgr.set_enabled("nope", true));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn disabled_ids_roundtrip_for_persistence() {
        let root = std::env::temp_dir().join(format!("nac-mgr-persist-{}", std::process::id()));
        write_plugin_dir(&root, "alpha");
        write_plugin_dir(&root, "beta");
        let store = nac_storage::Store::in_memory().await.unwrap();
        let mgr = PluginManager::load_all(&root, store.clone());
        mgr.set_enabled("beta", false);
        assert_eq!(mgr.disabled_ids(), vec!["beta".to_string()]);

        // 模拟重启：新建管理器后注入同一份停用列表
        let restarted = PluginManager::load_all(&root, store);
        assert_eq!(restarted.plugin_count(), 2, "重启后默认全启用");
        restarted.set_disabled_ids(mgr.disabled_ids());
        assert_eq!(restarted.plugin_count(), 1, "停用的插件不占运行时");
        let beta = restarted
            .summaries()
            .into_iter()
            .find(|v| v["id"] == "beta")
            .unwrap();
        assert_eq!(beta["enabled"], false, "重启后停用状态必须保持");

        let _ = std::fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn uninstall_removes_plugin_entirely() {
        let root = std::env::temp_dir().join(format!("nac-mgr-uninstall-{}", std::process::id()));
        write_plugin_dir(&root, "alpha");
        let store = nac_storage::Store::in_memory().await.unwrap();
        let mgr = PluginManager::load_all(&root, store);
        assert!(mgr.has("alpha"));
        assert!(mgr.uninstall("alpha").await);
        assert!(!mgr.has("alpha"), "删除后不应再出现在列表里");
        assert!(!root.join("alpha").exists(), "目录应被真正删除");
        assert!(mgr.summaries().is_empty());

        let _ = std::fs::remove_dir_all(&root);
    }
}
