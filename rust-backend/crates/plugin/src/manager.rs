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
        if !self.allowed(PluginPermission::AdminApi) {
            return Err("缺少 admin:api 权限".into());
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
    /// 已加载实例，`id -> instance`。
    instances: RwLock<Vec<Arc<PluginInstance>>>,
    /// `hook -> [插件 id]`，按 `order` 排好序。热路径只读这个。
    index: RwLock<HashMap<Hook, Vec<Arc<PluginInstance>>>>,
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

    /// 重新扫描目录。新增的加载、消失的卸载、清单变更的重载。
    pub fn rescan(&self) {
        let entries = match std::fs::read_dir(&self.dir) {
            Ok(e) => e,
            Err(_) => {
                tracing::info!(dir = %self.dir.display(), "插件目录不存在，跳过加载");
                return;
            }
        };

        let mut loaded = Vec::new();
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
            let manifest = match Manifest::parse(&text) {
                Ok(m) => m,
                Err(e) => {
                    tracing::warn!(path = %manifest_path.display(), error = %e, "插件清单非法，已跳过");
                    continue;
                }
            };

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
        self.instances
            .read()
            .iter()
            .map(|i| {
                let m = &i.manifest;
                let poisoned = i.is_poisoned();
                json!({
                    // parts：前端按 task / channel(transform) / request processing
                    // 分页签展示。QuickJS 插件统一归入「Task」页签，
                    // 其余三个部分显式 false，避免被当成渠道适配器。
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
                    "source": "override",
                    "enabled": !poisoned,
                    "active": true,
                    // 清单里没有内容哈希，用版本号当占位：同版本视为未变更
                    "source_hash": format!("v{}", m.version),
                    "has_icon": false,
                    "remark": m.description,
                    "runtime_status": if poisoned { "compile_failed" } else { "registered" },
                    "runtime_error": Value::Null,
                    "channel_count": 0,
                    "in_flight_count": 0,
                })
            })
            .collect()
    }

    /// 单个插件的一条版本记录（`GET /api/plugin/task/{key}/versions`）。
    pub fn task_version(&self, id: &str) -> Option<Value> {
        self.instances.read().iter().find(|i| i.id() == id).map(|i| {
            let m = &i.manifest;
            json!({
                "id": 1,
                "key": m.id,
                "api_version": 1,
                "version": m.version,
                "source": "override",
                "source_hash": format!("v{}", m.version),
                "enabled": !i.is_poisoned(),
                "active": true,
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
        let inst = self.instances.read().iter().find(|i| i.id() == id).cloned()?;
        let m = &inst.manifest;
        let poisoned = inst.is_poisoned();
        // 源码直接读磁盘上的入口文件；读不到给空串而不是让详情页崩溃
        let source = std::fs::read_to_string(inst.dir.join(&m.entrypoint))
            .unwrap_or_default();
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
            "enabled": !poisoned,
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
    pub fn summaries(&self) -> Vec<Value> {        self.instances
            .read()
            .iter()
            .map(|i| {
                let m = &i.manifest;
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
                    "poisoned": i.is_poisoned(),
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
    pub fn asset_dir(&self, id: &str) -> Option<PathBuf> {
        self.instances
            .read()
            .iter()
            .find(|i| i.id() == id)
            .map(|i| i.dir.join("ui"))
    }

    pub fn has(&self, id: &str) -> bool {
        self.instances.read().iter().any(|i| i.id() == id)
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
        self.summaries()
    }

    fn instances(&self) -> Vec<Value> {
        self.summaries()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
