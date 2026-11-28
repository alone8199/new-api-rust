//! 兼容层端点的契约测试。
//!
//! 这里盯的都是「前端按形状消费、后端改形状就静默坏掉」的接口：
//!
//! - `GET /api/task_plugin_options` 必须返回**扁平数组**。曾经返回
//!   `{plugins, options}` 对象，前端对对象调 `.filter` 直接抛类型错误，
//!   渠道弹窗里就显示成「加载插件失败」——接口却是 200，日志里什么都看不到。
//! - `POST /api/channel/fetch_models` 必须真的能探测上游。它一度没注册，
//!   请求落到 `/api/channel/{id}` 上返回 405，前端表现为「获取模型失败」。
//! - `/api/plugin/ui-kit.css` 与 `/api/plugin/runtime.js` 是插件页面的公共资产，
//!   不能因为「不是业务接口」就漏挂。

use std::sync::Arc;

use axum::body::Body;
use axum::routing::get;
use axum::Router;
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
use nac_relay::{ChannelCache, RelayService, UpstreamClient};
use nac_storage::{LogSink, Store};
use serde_json::{json, Value};
use tower::ServiceExt;

async fn app_state(store: Store) -> (Arc<AppState>, JwtManager) {
    let mut cfg = Config::default();
    cfg.security.session_secret = Secret::new("test-secret-key-compat");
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
    let jwt = JwtManager::new("test-secret-key-compat", 3600);
    let state = Arc::new(AppState {
        config: Arc::new(cfg),
        store: store.clone(),
        jwt: jwt.clone(),
        billing,
        selector,
        channels,
        relay,
        plugins: Arc::new(nac_plugin::NoopHost),
        plugin_manager: None,
        started_at: nac_core::types::now_ts(),
    });
    (state, jwt)
}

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
    store.create_user(&u).await.expect("root");
}

/// 起一个假上游，返回它的基址。
///
/// 只实现 `/v1/models`：这正是探测逻辑要打的路径。
async fn spawn_fake_upstream(status: u16, body: &'static str) -> String {
    let app = Router::new().route(
        "/v1/models",
        get(move || async move {
            (
                axum::http::StatusCode::from_u16(status).unwrap(),
                [("content-type", "application/json")],
                body,
            )
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    format!("http://{addr}")
}

async fn call(
    app: Router,
    method: &str,
    uri: &str,
    token: &str,
    body: Option<Value>,
) -> (u16, Value) {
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
    let resp = app.oneshot(b.body(payload).unwrap()).await.unwrap();
    let status = resp.status().as_u16();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    let v = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, v)
}

/// `task_plugin_options` 的 `data` 必须是数组 —— 前端直接对它 `.filter`。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn task_plugin_options_returns_array() {
    let store = Store::in_memory().await.expect("内存库");
    seed_root(&store).await;
    let (state, jwt) = app_state(store).await;
    let token = jwt.issue(1, role::ROOT, 0, TokenKind::Access);
    let app = build_router(state);

    let (status, body) = call(app, "GET", "/api/task_plugin_options", &token, None).await;
    assert_eq!(status, 200);
    assert_eq!(body["success"], true);
    assert!(
        body["data"].is_array(),
        "data 必须是数组（前端对它调 filter），实际: {}",
        body["data"]
    );
}

/// 探测上游模型：成功路径。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fetch_models_reads_openai_shaped_response() {
    let store = Store::in_memory().await.expect("内存库");
    seed_root(&store).await;
    let (state, jwt) = app_state(store).await;
    let token = jwt.issue(1, role::ROOT, 0, TokenKind::Access);
    let app = build_router(state);

    let base = spawn_fake_upstream(
        200,
        r#"{"data":[{"id":"gpt-4o-mini"},{"id":"gpt-4o"}]}"#,
    )
    .await;

    let (status, body) = call(
        app,
        "POST",
        "/api/channel/fetch_models",
        &token,
        Some(json!({ "base_url": base, "type": 1, "key": "sk-test" })),
    )
    .await;

    // 关键：不再是 405
    assert_eq!(status, 200, "fetch_models 必须已注册: {body}");
    assert_eq!(body["success"], true, "探测应成功: {body}");
    let models: Vec<String> = body["data"]
        .as_array()
        .expect("data 是数组")
        .iter()
        .map(|v| v.as_str().unwrap_or_default().to_string())
        .collect();
    assert_eq!(models, vec!["gpt-4o".to_string(), "gpt-4o-mini".to_string()]);
}

/// 探测上游模型：上游 401 时把原文带回来，而不是笼统的「获取失败」。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fetch_models_surfaces_upstream_error() {
    let store = Store::in_memory().await.expect("内存库");
    seed_root(&store).await;
    let (state, jwt) = app_state(store).await;
    let token = jwt.issue(1, role::ROOT, 0, TokenKind::Access);
    let app = build_router(state);

    let base = spawn_fake_upstream(401, r#"{"error":{"message":"invalid api key"}}"#).await;

    let (status, body) = call(
        app,
        "POST",
        "/api/channel/fetch_models",
        &token,
        Some(json!({ "base_url": base, "type": 1, "key": "sk-bad" })),
    )
    .await;

    assert_eq!(status, 200, "业务失败仍走 200，由前端展示 message");
    assert_eq!(body["success"], false);
    let message = body["message"].as_str().unwrap_or_default();
    assert!(message.contains("401"), "错误信息应含状态码: {message}");
    assert!(
        message.contains("invalid api key"),
        "错误信息应带上游原文: {message}"
    );
}

/// 空地址直接给可读的提示，而不是发一个必然失败的请求。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fetch_models_rejects_empty_base_url() {
    let store = Store::in_memory().await.expect("内存库");
    seed_root(&store).await;
    let (state, jwt) = app_state(store).await;
    let token = jwt.issue(1, role::ROOT, 0, TokenKind::Access);
    let app = build_router(state);

    let (status, body) = call(
        app,
        "POST",
        "/api/channel/fetch_models",
        &token,
        Some(json!({ "base_url": "", "type": 1, "key": "" })),
    )
    .await;

    assert_eq!(status, 200);
    assert_eq!(body["success"], false);
    assert!(
        body["message"].as_str().unwrap_or_default().contains("API 地址"),
        "应提示先填地址: {body}"
    );
}
