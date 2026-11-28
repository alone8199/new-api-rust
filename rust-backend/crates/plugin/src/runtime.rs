//! 插件 JS 运行时：一个插件一条线程，一个独立 realm。
//!
//! ## 为什么是「一条线程一个插件」
//!
//! QuickJS 的 `Runtime`/`Context` 是 `!Send`，不能跨线程共享；但更重要的是
//! **隔离**：插件是第三方代码，一次死循环不该拖住整个进程。把每个插件钉在
//! 自己的线程上，主线程只用 `recv_timeout` 等结果 —— 超时就当它挂了，
//! 该实例标记为中毒并重建，中继链路继续走「跳过插件」的降级路径。
//!
//! 另一个好处是**插件之间不能互相污染**：各自的 `globalThis`、各自的
//! `__plugin__` 命名空间，连内存上限都是分开设的。
//!
//! ## 同步 vs 异步
//!
//! 插件脚本是**同步**的（`v1` 契约）：`onHook` 接收上下文、返回结果，
//! 不允许 `await`。这样宿主调用的语义最简单（一次调用 = 一次返回值），
//! 也不会出现「插件里挂着 100 个未完成的 Promise 占住线程」。
//! 需要网络时用 `host.http.request()`，它在插件线程里阻塞，不阻塞 tokio。

use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Arc;
use std::time::Duration;

use rquickjs::{Context, Function, Runtime};
use serde_json::Value;

use crate::hooks::{Hook, HookContext, HookOutcome, PluginError};
use crate::manifest::Manifest;

/// 单次 Hook 调用的默认超时。
///
/// 取 50ms 而不是「宽松点给 1 秒」：Hook 挂在中继热路径上，一次请求会过
/// 5-10 个 Hook。如果每个都能花 1 秒，P99 直接爆掉。插件要做的应该是
/// 轻量变换（改模型名、调 header），重活该走异步 worker。
pub const DEFAULT_HOOK_TIMEOUT: Duration = Duration::from_millis(50);

/// 插件自定义请求（`onRequest`）的超时预算。
///
/// 比 Hook 宽两个数量级：里面可能有出站 HTTP、可能查库。但也不能无限等，
/// 否则一个死循环的插件会把一个 tokio 请求永久挂住。
pub const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

/// 插件可用内存上限。8MB 足够存几百条消息体，也能挡住「死循环里 push 数组」。
pub const MEMORY_LIMIT_BYTES: usize = 8 * 1024 * 1024;

/// 宿主能力桥。插件通过 `host.*` 调用到 Rust，实现方负责权限检查。
///
/// 全部是同步方法：调用发生在插件线程上，它本来就是阻塞的。
/// 实现方内部用 `Handle::block_on` 回到 async 世界。
pub trait HostBridge: Send + Sync + 'static {
    /// `host.log(level, message)`。
    fn log(&self, level: &str, message: &str);
    /// `host.config.get(key)` —— 只读系统设置。
    fn config_get(&self, key: &str) -> Option<String>;
    /// `host.kv.get/set/del` —— 插件私有存储，命名空间由宿主加前缀隔离。
    fn kv_get(&self, key: &str) -> Option<String>;
    fn kv_set(&self, key: &str, value: &str) -> Result<(), String>;
    fn kv_del(&self, key: &str) -> Result<(), String>;
    /// `host.http.request(req)` —— 出站 HTTP，需 `net:http` 权限。
    fn http_request(&self, req: &HttpRequest) -> Result<HttpResponse, String>;
    /// `host.db.query(sql, params)` —— 需 `db:read`；写操作需 `db:write`。
    fn db_query(&self, sql: &str, params: &[String]) -> Result<String, String>;
    /// `host.api.request({method, path, body})` —— 以宿主 root 身份调用
    /// 本机 HTTP API（登录注册、用户管理、渠道管理……全部端点）。
    /// 需 `admin:api` 权限；返回 `{"status":200,"body":"..."}` JSON 文本。
    fn api_call(&self, method: &str, path: &str, body: &str) -> Result<String, String>;
    /// `host.ui.register(spec)` —— 运行时追加 UI 扩展。
    fn ui_register(&self, spec: &Value) -> Result<(), String>;
}

#[derive(Debug, Clone, Default, serde::Deserialize)]
pub struct HttpRequest {
    #[serde(default = "default_method")]
    pub method: String,
    pub url: String,
    #[serde(default)]
    pub headers: std::collections::HashMap<String, String>,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub timeout_ms: Option<u64>,
}

fn default_method() -> String {
    "GET".into()
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
    pub headers: std::collections::HashMap<String, String>,
}

/// 发给插件线程的任务。
///
/// 两种形态共用一条线程与一个 realm：
/// - `Hook`：TEE 热路径上的切面，超时预算极短（默认 50ms）；
/// - `Request`：插件自己的 UI 调后台，属于用户主动触发的操作，
///   预算按秒算（默认 5s），否则一次 HTTP 出站就被判超时。
enum Task {
    Hook {
        hook: Hook,
        /// 上下文已序列化成 JSON —— 跨线程只能传 `Send` 的东西。
        ctx: String,
        reply: mpsc::Sender<Result<String, String>>,
    },
    Request {
        method: String,
        /// `{ payload, user }`，同样序列化后跨线程。
        body: String,
        reply: mpsc::Sender<Result<String, String>>,
    },
}

/// 一个已加载的插件实例。
pub struct PluginInstance {
    pub manifest: Manifest,
    pub dir: PathBuf,
    tx: mpsc::Sender<Task>,
    /// 中毒标记：某次调用超时后置位，之后所有调用直接跳过，直到 [`Self::restart`]。
    poisoned: Arc<std::sync::atomic::AtomicBool>,
    timeout: Duration,
    /// 运行时额外注册的 UI 扩展（`host.ui.register` 产生的）。
    runtime_ui: Arc<parking_lot::Mutex<Vec<Value>>>,
}

impl std::fmt::Debug for PluginInstance {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginInstance")
            .field("id", &self.manifest.id)
            .field("poisoned", &self.is_poisoned())
            .finish()
    }
}

impl PluginInstance {
    /// 在专用线程上加载并执行插件脚本。
    ///
    /// 加载失败（语法错误、`onHook` 未导出）会立刻返回错误 —— 让问题暴露在
    /// 启动日志里，而不是等第一个请求进来才发现。
    pub fn load(
        manifest: Manifest,
        dir: PathBuf,
        bridge: Arc<dyn HostBridge>,
        timeout: Duration,
    ) -> Result<Self, PluginError> {
        let (tx, rx) = mpsc::channel::<Task>();
        let poisoned = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let runtime_ui: Arc<parking_lot::Mutex<Vec<Value>>> =
            Arc::new(parking_lot::Mutex::new(Vec::new()));

        let entry = dir.join(&manifest.entrypoint);
        let source = std::fs::read_to_string(&entry).map_err(|e| {
            PluginError::InvalidManifest(format!("读取入口 {} 失败: {e}", entry.display()))
        })?;

        let m = manifest.clone();
        let p = poisoned.clone();
        let ui = runtime_ui.clone();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();

        let handle = std::thread::Builder::new()
            .name(format!("plugin-{}", manifest.id))
            .stack_size(512 * 1024)
            .spawn(move || {
                run_plugin_thread(m, source, bridge, rx, p, ui, ready_tx);
            })
            .map_err(|e| PluginError::Runtime { plugin: manifest.id.clone(), message: format!("创建插件线程失败: {e}") })?;

        // 等加载结果。给 5 秒：加载包含脚本解析，比单次 Hook 宽松得多。
        match ready_rx.recv_timeout(Duration::from_secs(5)) {
            Ok(Ok(())) => {}
            Ok(Err(e)) => return Err(PluginError::InvalidManifest(e)),
            Err(_) => {
                return Err(PluginError::Timeout {
                    plugin: manifest.id.clone(),
                    timeout_ms: 5000,
                })
            }
        }

        // 线程句柄不 join：插件常驻，进程退出时随进程结束。
        // 显式 drop 以免被误认为泄漏（其实是有意的）。
        drop(handle);

        Ok(Self {
            manifest,
            dir,
            tx,
            poisoned,
            timeout,
            runtime_ui,
        })
    }

    pub fn id(&self) -> &str {
        &self.manifest.id
    }

    pub fn is_poisoned(&self) -> bool {
        self.poisoned.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// 运行时通过 `host.ui.register` 追加的 UI 扩展。
    pub fn runtime_ui(&self) -> Vec<Value> {
        self.runtime_ui.lock().clone()
    }

    /// 执行一次 Hook。
    ///
    /// 返回 `HookOutcome::Skip` 表示「插件没处理，按原样继续」，
    /// 任何错误（超时、异常、中毒）都降级为 `Skip` —— 中继不该因为插件挂掉而失败。
    pub fn call(&self, hook: Hook, ctx: &HookContext) -> HookOutcome {
        if self.is_poisoned() {
            return HookOutcome::Skip;
        }
        let payload = match serde_json::to_string(ctx) {
            Ok(v) => v,
            Err(_) => return HookOutcome::Skip,
        };
        let (reply_tx, reply_rx) = mpsc::channel();
        if self
            .tx
            .send(Task::Hook {
                hook,
                ctx: payload,
                reply: reply_tx,
            })
            .is_err()
        {
            // 线程已退出（插件崩溃），标记中毒避免后续每次都要等超时
            self.poisoned
                .store(true, std::sync::atomic::Ordering::Relaxed);
            return HookOutcome::Skip;
        }

        match reply_rx.recv_timeout(self.timeout) {
            Ok(Ok(json)) => parse_outcome(&json),
            Ok(Err(err)) => {
                tracing::warn!(plugin = self.id(), hook = hook.as_str(), error = %err, "插件 Hook 抛错");
                HookOutcome::Skip
            }
            Err(RecvTimeoutError::Timeout) => {
                // 超时说明插件里有死循环或阻塞 IO。标记中毒：继续用这个实例
                // 会不断累积「还在跑的调用」，最终把线程栈和内存吃光。
                self.poisoned
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                tracing::error!(
                    plugin = self.id(),
                    hook = hook.as_str(),
                    timeout_ms = self.timeout.as_millis(),
                    "插件 Hook 超时，已停用该实例"
                );
                HookOutcome::Skip
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.poisoned
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                HookOutcome::Skip
            }
        }
    }

    /// 执行一次插件自定义请求（`plugin.onRequest`）。
    ///
    /// 这是插件 UI 的唯一服务端入口：iframe 里的页面通过宿主的
    /// `bridge.request(method, payload)` 打到这里，插件用自己声明的
    /// 能力（`net:http` / `kv:store` / `db:*`）真正干活。
    ///
    /// 与 Hook 的三点不同：
    /// 1. 超时预算按秒算 —— 里面可能有出站 HTTP；
    /// 2. 失败**不降级**，而是把错误抛回调用方（用户点了按钮，得知道为什么没反应）；
    /// 3. 超时仍然标记中毒：卡死的是同一个 realm，Hook 也不能再用。
    pub fn request(&self, method: &str, body: &str, timeout: Duration) -> Result<String, String> {
        if self.is_poisoned() {
            return Err(format!("插件 {} 因先前的超时已被停用", self.id()));
        }
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(Task::Request {
                method: method.to_string(),
                body: body.to_string(),
                reply: reply_tx,
            })
            .map_err(|_| format!("插件 {} 的线程已退出", self.id()))?;

        match reply_rx.recv_timeout(timeout) {
            Ok(Ok(json)) => Ok(json),
            Ok(Err(err)) => Err(err),
            Err(RecvTimeoutError::Timeout) => {
                self.poisoned
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                tracing::error!(
                    plugin = self.id(),
                    method = %method,
                    timeout_ms = timeout.as_millis(),
                    "插件请求超时，已停用该实例"
                );
                Err(format!("插件请求超时（{}ms）", timeout.as_millis()))
            }
            Err(RecvTimeoutError::Disconnected) => {
                self.poisoned
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                Err("插件线程异常退出".into())
            }
        }
    }
}

/// 把插件返回的 JSON 解释成 `HookOutcome`。
///
/// 契约（`v1`）：
/// - `null` / `undefined` / `{action:"continue"}` → 继续
/// - `{action:"skip"}` → 跳过
/// - `{action:"replace", payload:{...}}` → 替换上下文
/// - `{action:"reject", message:"..."}` → 拒绝请求
///
/// 认不出的形状一律当 `Continue`：插件写错了不该让请求失败。
fn parse_outcome(json: &str) -> HookOutcome {
    let Ok(v) = serde_json::from_str::<Value>(json) else {
        return HookOutcome::Continue;
    };
    if v.is_null() {
        return HookOutcome::Continue;
    }
    match v.get("action").and_then(|a| a.as_str()) {
        Some("skip") => HookOutcome::Skip,
        Some("replace") => match v.get("payload") {
            Some(p) => HookOutcome::Modified(p.clone()),
            None => HookOutcome::Continue,
        },
        Some("reject") => {
            let message = v
                .get("message")
                .and_then(|m| m.as_str())
                .unwrap_or("请求被插件拒绝");
            let status = v
                .get("status")
                .and_then(|s| s.as_u64())
                .unwrap_or(403) as u16;
            HookOutcome::ShortCircuit(crate::hooks::ShortCircuitResponse::json(
                status,
                serde_json::json!({ "error": { "message": message, "type": "plugin_rejected" } })
                    .to_string(),
            ))
        }
        _ => HookOutcome::Continue,
    }
}

/// 插件线程主体。循环接收任务直到通道关闭。
fn run_plugin_thread(
    manifest: Manifest,
    source: String,
    bridge: Arc<dyn HostBridge>,
    rx: mpsc::Receiver<Task>,
    poisoned: Arc<std::sync::atomic::AtomicBool>,
    runtime_ui: Arc<parking_lot::Mutex<Vec<Value>>>,
    ready: mpsc::Sender<Result<(), String>>,
) {
    let rt = match Runtime::new() {
        Ok(r) => r,
        Err(e) => {
            let _ = ready.send(Err(format!("创建 Runtime 失败: {e}")));
            return;
        }
    };
    rt.set_memory_limit(MEMORY_LIMIT_BYTES);
    // 栈上限挡住深递归；超了 QuickJS 抛 RangeError 而不是段错误。
    rt.set_max_stack_size(256 * 1024);

    let ctx = match Context::full(&rt) {
        Ok(c) => c,
        Err(e) => {
            let _ = ready.send(Err(format!("创建 Context 失败: {e}")));
            return;
        }
    };

    let loaded = ctx.with(|ctx| -> Result<(), String> {
        install_host(&ctx, bridge, runtime_ui).map_err(|e| format!("注入 host 失败: {e}"))?;
        ctx.eval::<(), _>(PREAMBLE)
            .map_err(|e| format!("执行前置脚本失败: {e}"))?;
        ctx.eval::<(), _>(source.as_bytes())
            .map_err(|e| format!("执行插件入口失败: {e}"))?;
        // 校验契约：必须定义 `plugin.onHook`
        let ok: bool = ctx
            .eval::<bool, _>("typeof plugin === 'object' && typeof plugin.onHook === 'function'")
            .unwrap_or(false);
        if !ok {
            return Err(format!(
                "插件 {} 未导出 onHook()，v1 契约要求 `plugin = {{ onHook(hook, ctx) {{...}} }}`",
                manifest.id
            ));
        }
        Ok(())
    });

    if let Err(e) = loaded {
        let _ = ready.send(Err(e));
        return;
    }
    let _ = ready.send(Ok(()));

    while let Ok(task) = rx.recv() {
        // 每次调用前清中毒标记由 restart 负责；这里只管执行
        let (out, reply) = match task {
            Task::Hook {
                hook,
                ctx: payload,
                reply,
            } => {
                let out = ctx.with(|c| -> Result<String, String> {
                    let call = format!(
                        "JSON.stringify((function(){{ try {{ return plugin.onHook({hook:?}, {payload}); }} \
                         catch (e) {{ return {{ action: 'continue', __error: String(e) }}; }} }})())",
                        hook = hook.as_str(),
                        payload = payload
                    );
                    c.eval::<String, _>(call.as_bytes())
                        .map_err(|e| format!("{e}"))
                });
                (out, reply)
            }
            Task::Request {
                method,
                body,
                reply,
            } => {
                let out = ctx.with(|c| -> Result<String, String> {
                    // `onRequest` 是可选契约：没实现就明确告诉调用方，
                    // 而不是返回 null 让它自己猜。
                    let call = format!(
                        "JSON.stringify((function(){{ \
                           if (typeof plugin.onRequest !== 'function') \
                             return {{ __error: '插件未实现 onRequest' }}; \
                           try {{ return {{ data: plugin.onRequest({method:?}, {body}) }}; }} \
                           catch (e) {{ return {{ __error: String(e) }}; }} \
                         }})())",
                        method = method,
                        body = body
                    );
                    c.eval::<String, _>(call.as_bytes())
                        .map_err(|e| format!("{e}"))
                });
                // 把 `{data}` / `{__error}` 拆开：调用方要的是数据本身
                let out = out.and_then(|json| match serde_json::from_str::<Value>(&json) {
                    Ok(v) => match v.get("__error").and_then(|e| e.as_str()) {
                        Some(err) => Err(err.to_string()),
                        None => Ok(v.get("data").cloned().unwrap_or(Value::Null).to_string()),
                    },
                    Err(e) => Err(format!("返回值不是合法 JSON: {e}")),
                });
                (out, reply)
            }
        };
        let _ = reply.send(out);
    }

    let _ = poisoned; // 线程正常退出（通道关闭）时无需额外处理
}

/// 注入到 JS 全局的前置脚本。
///
/// 提供 `plugin` 的默认骨架与几个便利函数。插件只需要覆盖 `onHook`。
const PREAMBLE: &str = r#"
// v1 契约：插件必须定义 plugin.onHook(hook, ctx)。
// 返回 null / undefined 表示「不干预」，宿主按原样继续。
var plugin = {
  meta: {},
  onHook: function () { return null; },
  // 可选：插件 UI 通过 bridge.request(method, payload) 打过来时执行。
  // 返回值会被 JSON 序列化后原样回给 iframe。
  onRequest: null
};
// 宿主版本，插件可据此做兼容分支
var PLUGIN_API_VERSION = 1;
"#;

/// 把 `host.*` 注入到 JS 全局。
fn install_host(
    ctx: &rquickjs::Ctx<'_>,
    bridge: Arc<dyn HostBridge>,
    runtime_ui: Arc<parking_lot::Mutex<Vec<Value>>>,
) -> Result<(), rquickjs::Error> {
    let g = ctx.globals();

    // ---- host.log ----
    let b = bridge.clone();
    g.set(
        "__host_log",
        Function::new(ctx.clone(), move |level: String, msg: String| {
            b.log(&level, &msg);
        })?,
    )?;

    // ---- host.config.get ----
    let b = bridge.clone();
    g.set(
        "__host_config_get",
        Function::new(ctx.clone(), move |key: String| -> Option<String> {
            b.config_get(&key)
        })?,
    )?;

    // ---- host.kv ----
    let b = bridge.clone();
    g.set(
        "__host_kv_get",
        Function::new(ctx.clone(), move |key: String| -> Option<String> {
            b.kv_get(&key)
        })?,
    )?;
    let b = bridge.clone();
    g.set(
        "__host_kv_set",
        Function::new(ctx.clone(), move |key: String, val: String| -> bool {
            b.kv_set(&key, &val).is_ok()
        })?,
    )?;
    let b = bridge.clone();
    g.set(
        "__host_kv_del",
        Function::new(ctx.clone(), move |key: String| -> bool {
            b.kv_del(&key).is_ok()
        })?,
    )?;

    // ---- host.http.request ----
    // 参数用 JSON 字符串传：QuickJS 逐字段转换一个对象要写十几个包装函数，
    // 而且类型不匹配时的报错信息很难懂。JSON 一步到位，插件侧用
    // `JSON.stringify` / `JSON.parse` 也很自然。
    let b = bridge.clone();
    g.set(
        "__host_http",
        Function::new(ctx.clone(), move |req_json: String| -> String {
            let req: HttpRequest = match serde_json::from_str(&req_json) {
                Ok(r) => r,
                Err(e) => return err_json(&format!("请求参数非法: {e}")),
            };
            match b.http_request(&req) {
                Ok(resp) => serde_json::to_string(&resp).unwrap_or_else(|_| "{}".into()),
                Err(e) => err_json(&e),
            }
        })?,
    )?;

    // ---- host.db.query ----
    let b = bridge.clone();
    g.set(
        "__host_db",
        Function::new(ctx.clone(), move |sql: String, params_json: String| -> String {
            let params: Vec<String> = serde_json::from_str(&params_json).unwrap_or_default();
            match b.db_query(&sql, &params) {
                Ok(v) => v,
                Err(e) => err_json(&e),
            }
        })?,
    )?;

    // ---- host.api.request ----
    // 内部 API 桥：插件理论上可以用它实现一整套自己的「子 new-api」
    // （登录注册、用户管理、渠道管理都走宿主现成的端点）。
    let b = bridge.clone();
    g.set(
        "__host_api",
        Function::new(ctx.clone(), move |method: String, path: String, body: String| -> String {
            match b.api_call(&method, &path, &body) {
                Ok(v) => v,
                Err(e) => err_json(&e),
            }
        })?,
    )?;

    // ---- host.ui.register ----
    let b = bridge.clone();
    g.set(
        "__host_ui_register",
        Function::new(ctx.clone(), move |spec_json: String| -> bool {
            let Ok(v) = serde_json::from_str::<Value>(&spec_json) else {
                return false;
            };
            if b.ui_register(&v).is_err() {
                return false;
            }
            runtime_ui.lock().push(v);
            true
        })?,
    )?;

    // ---- 面向插件的门面 ----
    ctx.eval::<(), _>(HOST_FACADE)?;
    Ok(())
}

fn err_json(msg: &str) -> String {
    serde_json::json!({ "error": msg }).to_string()
}

/// `host.*` 的门面。把底层 `__host_*` 包成插件看到的形状。
///
/// 单独一层是为了**以后能改内部实现而不动插件代码**：哪天把 HTTP 换成
/// 异步或加上重试，只改这里。
const HOST_FACADE: &str = r#"
var host = {
  log: function (level, msg) { __host_log(String(level), String(msg)); },
  config: {
    get: function (key) { return __host_config_get(String(key)); }
  },
  kv: {
    get: function (key) { return __host_kv_get(String(key)); },
    set: function (key, val) { return __host_kv_set(String(key), String(val)); },
    del: function (key) { return __host_kv_del(String(key)); }
  },
  http: {
    request: function (req) { return JSON.parse(__host_http(JSON.stringify(req))); }
  },
  db: {
    query: function (sql, params) {
      return JSON.parse(__host_db(String(sql), JSON.stringify(params || [])));
    }
  },
  api: {
    // 以宿主身份调用本机 API。body 可为对象 / null；返回 {status, body}，
    // body 是宿主响应的原文（一般是 JSON 字符串，需要时自行 JSON.parse）。
    request: function (req) {
      req = req || {}
      return JSON.parse(__host_api(
        String(req.method || 'GET'),
        String(req.path || '/'),
        req.body === undefined || req.body === null ? '' : JSON.stringify(req.body)
      ));
    }
  },
  ui: {
    register: function (spec) { return __host_ui_register(JSON.stringify(spec)); }
  }
};
"#;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outcome_parsing() {
        assert!(matches!(parse_outcome("null"), HookOutcome::Continue));
        assert!(matches!(parse_outcome("\"\""), HookOutcome::Continue));
        assert!(matches!(
            parse_outcome(r#"{"action":"skip"}"#),
            HookOutcome::Skip
        ));
        match parse_outcome(r#"{"action":"replace","payload":{"model":"x"}}"#) {
            HookOutcome::Modified(v) => assert_eq!(v["model"], "x"),
            other => panic!("期望 Modified，得到 {other:?}"),
        }
        match parse_outcome(r#"{"action":"reject","message":"no"}"#) {
            HookOutcome::ShortCircuit(r) => {
                assert_eq!(r.status, 403);
                assert!(String::from_utf8_lossy(&r.body).contains("no"));
            }
            other => panic!("期望 ShortCircuit，得到 {other:?}"),
        }
        // 认不出的形状不该让请求失败
        assert!(matches!(
            parse_outcome(r#"{"action":"unknown"}"#),
            HookOutcome::Continue
        ));
    }
}
