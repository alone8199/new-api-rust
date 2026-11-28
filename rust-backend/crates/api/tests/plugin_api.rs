//! 插件 `host.*` API 的端到端测试：真实 axum 服务器（监听回环端口）+
//! 真实 PluginManager（QuickJS 运行时）+ 真实 JWT 内部桥。
//!
//! 两条插件各自跑一轮 `selftest`：
//! - `full-access`：申请全部 `api:*` 细粒度权限，对真实业务端点做一轮
//!   增删改查（注册用户 → 调额度 → 删用户；建令牌 → 删；建兑换码 → 清单）；
//! - `limited`：只申请 `api:system`，验证越权调用被宿主拒绝。
//!
//! 与 facade 契约测试的分工：那边保证「打对端点」，这边保证
//! 「端点真的能跑通 + 权限闸门在真实桥上生效」。

use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use nac_api::{build_router, AppState};
use nac_auth::jwt::TokenKind;
use nac_auth::JwtManager;
use nac_billing::engine::BillingConfig;
use nac_billing::price::PriceTable;
use nac_billing::BillingEngine;
use nac_channel::{AbilityIndex, ChannelSelector, CircuitBreaker};
use nac_config::{Config, Secret};
use nac_core::constant::role;
use nac_core::model::User;
use nac_plugin::PluginManager;
use nac_relay::{ChannelCache, RelayService, UpstreamClient};
use nac_storage::{LogSink, Store};
use serde_json::{json, Value};
use tower::ServiceExt;

async fn app_state(store: Store, plugin_manager: Option<Arc<PluginManager>>) -> (Arc<AppState>, JwtManager) {
    let mut cfg = Config::default();
    cfg.security.session_secret = Secret::new("test-secret-key-for-plugin-e2e");
    cfg.redis.url = String::new();

    let prices = Arc::new(PriceTable::new(500_000.0));
    let billing = Arc::new(BillingEngine::new(prices, BillingConfig::default()));
    let selector = Arc::new(ChannelSelector::new(
        Arc::new(AbilityIndex::new()),
        Arc::new(CircuitBreaker::new(5, 30)),
    ));
    let channels = Arc::new(ChannelCache::new());
    let logs = Arc::new(LogSink::spawn(store.clone(), 32, 8, 50));
    let plugins: Arc<dyn nac_plugin::PluginHost> = Arc::new(nac_plugin::NoopHost);
    let relay = Arc::new(RelayService {
        client: Arc::new(UpstreamClient::new(&cfg.relay).expect("client")),
        selector: selector.clone(),
        billing: billing.clone(),
        store: store.clone(),
        plugins,
        logs,
        channels: channels.clone(),
        sse_idle_timeout: std::time::Duration::from_secs(5),
        max_retries: 1,
        passthrough_error: false,
    });
    let jwt = JwtManager::new("test-secret-key-for-plugin-e2e", 3600);
    let state = Arc::new(AppState {
        config: Arc::new(cfg),
        store: store.clone(),
        jwt: jwt.clone(),
        billing,
        selector,
        channels,
        relay,
        plugins: plugin_manager
            .clone()
            .map(|m| m as Arc<dyn nac_plugin::PluginHost>)
            .unwrap_or_else(|| Arc::new(nac_plugin::NoopHost)),
        plugin_manager,
        started_at: nac_core::types::now_ts(),
    });
    (state, jwt)
}

/// root 必须是 1 号用户：内部桥按 id=1 铸造凭证。
async fn seed_root(store: &Store) {
    let mut u = User {
        username: "root".into(),
        password: nac_auth::password::hash_password("Root#12345").unwrap(),
        display_name: "root".into(),
        role: role::ROOT,
        status: nac_core::constant::status::ENABLED,
        group: "default".into(),
        quota: 100_000_000,
        aff_code: nac_core::types::generate_aff_code(),
        ..Default::default()
    };
    u.created_at = nac_core::types::now_ts();
    store.create_user(&u).await.unwrap();
}

fn write_plugin(dir: &PathBuf, id: &str, entrypoint: &str, permissions: &[&str]) {
    std::fs::create_dir_all(dir).unwrap();
    let perms = permissions
        .iter()
        .map(|p| format!("\"{p}\""))
        .collect::<Vec<_>>()
        .join(", ");
    std::fs::write(
        dir.join("plugin.toml"),
        format!(
            "id = \"{id}\"\n\
             name = \"e2e\"\n\
             version = \"1.0.0\"\n\
             api_version = \"1\"\n\
             permissions = [{perms}]\n\
             entrypoint = \"{entrypoint}\"\n"
        ),
    )
    .unwrap();
    let source = match id {
        "full-access" => include_str!("fixtures/e2e-selftest.js"),
        _ => include_str!("fixtures/e2e-limited.js"),
    };
    std::fs::write(dir.join(entrypoint), source).unwrap();
}

async fn step_results(mgr: &Arc<PluginManager>, id: &str) -> Vec<Value> {
    let raw = mgr
        .request(id, "selftest", json!({}), json!({"id": 1}))
        .unwrap_or_else(|e| panic!("{id} selftest 执行失败: {e}"));
    // manager.request 已把插件返回值解析成 Value；selftest 返回步骤数组
    let arr = raw
        .as_array()
        .unwrap_or_else(|| panic!("{id} selftest 返回应为步骤数组: {raw}"));
    arr.clone()
}

/// 全部步骤必须 ok；单个失败时把整份报告打出来方便定位。
fn assert_all_ok(report: Vec<Value>, label: &str) {
    let failures: Vec<&Value> = report
        .iter()
        .filter(|s| s["ok"].as_bool() != Some(true))
        .collect();
    assert!(
        failures.is_empty(),
        "{label} 有 {} 步失败:\n{}",
        failures.len(),
        serde_json::to_string_pretty(&report).unwrap()
    );
    assert!(!report.is_empty(), "{label} 报告为空");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_access_plugin_drives_real_endpoints() {
    let store = Store::in_memory().await.expect("内存库");
    seed_root(&store).await;
    let (state, jwt) = app_state(store.clone(), None).await;

    // ---- 真实监听端口（内部桥要打回环 HTTP）----
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server_state = state.clone();
    tokio::spawn(async move {
        axum::serve(listener, build_router(server_state)).await.unwrap();
    });

    // ---- 插件管理器 ----
    let dir = std::env::temp_dir().join(format!("nac-plugin-e2e-{}", std::process::id()));
    let full_dir = dir.join("full-access");
    let limited_dir = dir.join("limited");
    write_plugin(
        &full_dir,
        "full-access",
        "plugin.js",
        &[
            "api:system",
            "api:auth",
            "api:users",
            "api:tokens",
            "api:channels",
            "api:redemption",
            "api:topup",
            "api:groups",
            "api:models",
            "api:options",
            "api:data",
            "api:logs",
            "kv:store",
        ],
    );
    write_plugin(&limited_dir, "limited", "plugin.js", &["api:system", "kv:store"]);

    let mgr = Arc::new(PluginManager::load_all(&dir, store.clone()));
    // 预先取 root 的 (id, role, auth_version)：内存库是单连接 SQLite，
    // 不能在插件线程里另起 runtime 回来查库（生产文件库无此约束）。
    let root = store
        .find_user_by_id(1)
        .await
        .expect("查 root")
        .expect("root 必须是 1 号用户");
    let jwt_for_plugins = jwt.clone();
    mgr.set_api_access(
        format!("http://127.0.0.1:{port}"),
        Arc::new(move || {
            Some(jwt_for_plugins.issue(root.id, root.role, root.auth_version, TokenKind::Access))
        }),
    );

    assert!(mgr.has("full-access"), "full-access 应加载成功");
    assert!(mgr.has("limited"), "limited 应加载成功");

    // ---- 全权限插件：真实端点增删改查 ----
    let report = step_results(&mgr, "full-access").await;
    assert_all_ok(report, "full-access");

    // ---- 受限插件：api:system 放行公开端点，越权调用被拒 ----
    let report = step_results(&mgr, "limited").await;
    let failures: Vec<&Value> = report
        .iter()
        .filter(|s| s["ok"].as_bool() != Some(true))
        .collect();
    assert!(
        failures.is_empty(),
        "limited 插件的预期（公开端点通、越权拒）没达成:\n{}",
        serde_json::to_string_pretty(&report).unwrap()
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// 沿用 http.rs 的路由冒烟思路：插件桥打过去的是标准 JSON 响应。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn status_endpoint_shape_is_standard() {
    let store = Store::in_memory().await.expect("内存库");
    seed_root(&store).await;
    let (state, _jwt) = app_state(store, None).await;
    let app = build_router(state);
    let resp = app
        .oneshot(
            axum::http::Request::builder()
                .method("GET")
                .uri("/api/status")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    let v: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(v["success"], true, "公开状态端点应为标准成功形状: {v}");
}

/// 启停的 HTTP 语义：「停用」必须只下线、不从管理页消失，且状态持久化。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn disable_keeps_plugin_listed_and_persists() {
    let store = Store::in_memory().await.expect("内存库");
    seed_root(&store).await;

    // 一个带侧边栏入口的插件
    let dir = std::env::temp_dir().join(format!("nac-plugin-toggle-{}", std::process::id()));
    let pdir = dir.join("toggle-demo");
    std::fs::create_dir_all(pdir.join("ui")).unwrap();
    std::fs::write(
        pdir.join("plugin.toml"),
        "id = \"toggle-demo\"\n\
         name = \"开关演示\"\n\
         version = \"1.0.0\"\n\
         api_version = \"1\"\n\
         permissions = [\"ui:inject\"]\n\
         entrypoint = \"plugin.js\"\n\
         [[ui_extensions]]\n\
         kind = \"sidebar_item\"\n\
         title = \"开关演示\"\n\
         path = \"/p/toggle\"\n",
    )
    .unwrap();
    std::fs::write(
        pdir.join("plugin.js"),
        "plugin = { onHook: function () { return null } }",
    )
    .unwrap();
    std::fs::write(pdir.join("ui").join("index.html"), "<html></html>").unwrap();

    let mgr = Arc::new(PluginManager::load_all(&dir, store.clone()));
    let (state, jwt) = app_state(store.clone(), Some(mgr.clone())).await;
    let token = jwt.issue(1, role::ROOT, 0, TokenKind::Access);
    let app = build_router(state);

    let call = |method: &'static str, uri: String, body: Option<Value>| {
        let app = app.clone();
        let token = token.clone();
        async move {
            let mut b = axum::http::Request::builder()
                .method(method)
                .uri(uri)
                .header("Authorization", format!("Bearer {token}"));
            let payload = match body {
                Some(v) => {
                    b = b.header("Content-Type", "application/json");
                    Body::from(v.to_string())
                }
                None => Body::empty(),
            };
            app.oneshot(b.body(payload).unwrap()).await.unwrap()
        }
    };

    // 初始：列表里有、UI 已下发
    let resp = call("GET", "/api/plugin/task".into(), None).await;
    assert_eq!(resp.status(), 200);
    let v: Value = serde_json::from_slice(
        &axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap(),
    )
    .unwrap();
    assert!(
        v["data"].as_array().unwrap().iter().any(|p| p["meta"]["key"] == "toggle-demo"),
        "初始应列出插件"
    );

    // 停用
    let resp = call(
        "POST",
        "/api/plugin/task/toggle-demo/status".into(),
        Some(json!({ "enabled": false })),
    )
    .await;
    assert_eq!(resp.status(), 200, "停用接口应成功");

    // 1) 列表仍在，开关为关
    let resp = call("GET", "/api/plugin/task".into(), None).await;
    let v: Value = serde_json::from_slice(
        &axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap(),
    )
    .unwrap();
    let item = v["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["meta"]["key"] == "toggle-demo")
        .expect("停用后插件不能从列表消失");
    assert_eq!(item["enabled"], false);
    assert_eq!(item["runtime_status"], "disabled");

    // 2) UI 扩展已下线
    let resp = call("GET", "/api/plugin/ui".into(), None).await;
    let v: Value = serde_json::from_slice(
        &axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap(),
    )
    .unwrap();
    let list = v["data"]["extensions"].as_array().cloned().unwrap_or_default();
    assert!(
        !list.iter().any(|e| e["plugin_id"] == "toggle-demo"),
        "停用后不应再下发 UI 扩展: {v}"
    );

    // 3) 状态已落库
    assert_eq!(
        store.get_option("plugin_disabled").await.unwrap().as_deref(),
        Some("[\"toggle-demo\"]"),
        "停用列表应持久化"
    );

    // 4) 重新启用：UI 回来、状态清空
    let resp = call(
        "POST",
        "/api/plugin/task/toggle-demo/status".into(),
        Some(json!({ "enabled": true })),
    )
    .await;
    assert_eq!(resp.status(), 200);
    let resp = call("GET", "/api/plugin/ui".into(), None).await;
    let v: Value = serde_json::from_slice(
        &axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap(),
    )
    .unwrap();
    assert!(
        v["data"]["extensions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["plugin_id"] == "toggle-demo"),
        "启用后 UI 扩展应恢复"
    );
    assert_eq!(
        store.get_option("plugin_disabled").await.unwrap().as_deref(),
        Some("[]")
    );

    let _ = std::fs::remove_dir_all(&dir);
}

/// `GET /api/task_plugin_options` 必须把**有请求处理能力**的插件列出来。
///
/// 这条曾经是空的：内部把插件摘要（`summaries()`）当成描述符返回，于是
/// 端点里读不到 `meta.key` 与 `transform`，所有插件都被过滤掉。接口 200、
/// 数组为空，渠道弹窗只是「没有可选插件」——不报错，也没人会发现。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_plugin_options_lists_bindable_plugins() {
    let store = Store::in_memory().await.expect("内存库");
    seed_root(&store).await;

    let dir = std::env::temp_dir().join(format!("nac-plugin-options-{}", std::process::id()));
    let pdir = dir.join("guard-demo");
    std::fs::create_dir_all(pdir.join("ui")).unwrap();
    std::fs::write(
        pdir.join("plugin.toml"),
        "id = \"guard-demo\"\n\
         name = \"脱敏演示\"\n\
         version = \"1.0.0\"\n\
         api_version = \"1\"\n\
         permissions = [\"ui:inject\"]\n\
         hooks = [\"request.body_rewrite\"]\n\
         entrypoint = \"plugin.js\"\n",
    )
    .unwrap();
    std::fs::write(
        pdir.join("plugin.js"),
        "plugin = { onHook: function () { return null } }",
    )
    .unwrap();

    let mgr = Arc::new(PluginManager::load_all(&dir, store.clone()));
    let (state, jwt) = app_state(store.clone(), Some(mgr.clone())).await;
    let token = jwt.issue(1, role::ROOT, 0, TokenKind::Access);
    let app = build_router(state);

    let req = axum::http::Request::builder()
        .uri("/api/task_plugin_options")
        .header("Authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), 200);
    let v: Value =
        serde_json::from_slice(&axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap())
            .unwrap();
    let items = v["data"].as_array().expect("data 是数组");
    let item = items
        .iter()
        .find(|i| i["key"] == "guard-demo")
        .unwrap_or_else(|| panic!("应列出 guard-demo，实际: {v}"));
    assert_eq!(item["transform"], true, "挂了 request.* Hook 应算 transform");
    assert_eq!(item["task"], false);
    assert!(item["models"].is_array(), "models 必须是数组，前端会直接 map");

    let _ = std::fs::remove_dir_all(&dir);
}
