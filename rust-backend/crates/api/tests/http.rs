//! HTTP 层集成测试：不打网络，直接对 Router 做 `oneshot`。
//!
//! 覆盖的是「路由 + 提取器 + 序列化 + 错误体」这条链，而不是业务逻辑
//! （业务逻辑在各自 crate 的单测里）。这样能在秒级验证接口契约不被改坏。

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use nac_api::{build_router, AppState};
use nac_auth::JwtManager;
use nac_billing::engine::BillingConfig;
use nac_billing::price::PriceTable;
use nac_billing::BillingEngine;
use nac_channel::{AbilityIndex, ChannelSelector, CircuitBreaker};
use nac_config::Config;
use nac_core::constant::role;
use nac_plugin::NoopHost;
use nac_relay::{ChannelCache, RelayService, UpstreamClient};
use nac_storage::{LogSink, Store};
use serde_json::Value;
use tower::ServiceExt;

struct Harness {
    state: Arc<AppState>,
    store: Store,
}

async fn harness() -> Harness {
    let store = Store::in_memory().await.expect("内存库");

    let mut cfg = Config::default();
    cfg.security.session_secret = nac_config::Secret::new("test-secret-key-for-integration");
    cfg.redis.url = String::new();

    let prices = Arc::new(PriceTable::new(500_000.0));
    let billing = Arc::new(BillingEngine::new(prices, BillingConfig::default()));
    let selector = Arc::new(ChannelSelector::new(
        Arc::new(AbilityIndex::new()),
        Arc::new(CircuitBreaker::new(5, 30)),
    ));
    let channels = Arc::new(ChannelCache::new());
    let logs = Arc::new(LogSink::spawn(store.clone(), 32, 8, 50));
    let plugins: Arc<dyn nac_plugin::PluginHost> = Arc::new(NoopHost);

    let relay = Arc::new(RelayService {
        client: Arc::new(UpstreamClient::new(&cfg.relay).expect("client")),
        selector: selector.clone(),
        billing: billing.clone(),
        store: store.clone(),
        plugins: plugins.clone(),
        logs,
        channels: channels.clone(),
        sse_idle_timeout: std::time::Duration::from_secs(5),
        max_retries: 1,
        passthrough_error: false,
    });

    let jwt = JwtManager::new("test-secret-key-for-integration", 3600);

    let state = Arc::new(AppState {
        config: Arc::new(cfg),
        store: store.clone(),
        jwt,
        billing,
        selector,
        channels,
        relay,
        plugins,
        plugin_manager: None,
        started_at: nac_core::types::now_ts(),
    });

    Harness { state, store }
}

fn req(method: &str, uri: &str) -> axum::http::request::Builder {
    Request::builder().method(method).uri(uri)
}

async fn body_json(resp: axum::response::Response) -> Value {
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap_or(Value::Null)
}

async fn create_user(store: &Store, username: &str, password: &str) -> i64 {
    use nac_core::model::User;
    let mut u = User {
        username: username.into(),
        password: nac_auth::password::hash_password(password).unwrap(),
        display_name: username.into(),
        role: role::ROOT,
        status: nac_core::constant::status::ENABLED,
        group: "default".into(),
        quota: 1_000_000,
        aff_code: nac_core::types::generate_aff_code(),
        ..Default::default()
    };
    u.created_at = nac_core::types::now_ts();
    store.create_user(&u).await.unwrap()
}

#[tokio::test]
async fn health_and_ready_are_public() {
    let h = harness().await;
    let app = build_router(h.state.clone());
    let resp = app
        .clone()
        .oneshot(req("GET", "/healthz").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);

    let resp = app
        .oneshot(req("GET", "/readyz").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let v = body_json(resp).await;
    assert_eq!(v["status"], "ready");
}

#[tokio::test]
async fn unknown_path_returns_admin_error_shape() {
    let h = harness().await;
    let app = build_router(h.state.clone());
    let resp = app
        .oneshot(req("GET", "/api/nope").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let v = body_json(resp).await;
    // 管理面错误体：{success,message,code}
    assert_eq!(v["success"], false);
    assert!(v["message"].is_string());
}

#[tokio::test]
async fn login_then_self_info_then_logout() {
    let h = harness().await;
    create_user(&h.store, "alice", "Str0ngPass!").await;
    let app = build_router(h.state.clone());

    let resp = app
        .clone()
        .oneshot(
            req("POST", "/api/user/login")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"username":"alice","password":"Str0ngPass!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    // 会话 Cookie 必须带上，前端刷新页面靠它恢复登录态
    assert!(resp.headers().get(http::header::SET_COOKIE).is_some());
    let v = body_json(resp).await;
    let jwt = v["data"]["access_token"].as_str().unwrap().to_string();
    assert_eq!(v["data"]["user"]["username"], "alice");
    assert!(v["data"]["user"]["permissions"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p == "channel.write"));

    let resp = app
        .clone()
        .oneshot(
            req("GET", "/api/user/self")
                .header("authorization", format!("Bearer {jwt}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(body_json(resp).await["data"]["username"], "alice");

    // 未带凭证必须 401
    let resp = app
        .oneshot(req("GET", "/api/user/self").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn wrong_password_is_generic_and_401() {
    let h = harness().await;
    create_user(&h.store, "bob", "Str0ngPass!").await;
    let app = build_router(h.state.clone());
    let resp = app
        .oneshot(
            req("POST", "/api/user/login")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"username":"bob","password":"bad"}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let v = body_json(resp).await;
    // 不区分「用户不存在」与「密码错误」，避免账号枚举
    assert_eq!(v["message"], "用户名或密码错误");
}

#[tokio::test]
async fn token_lifecycle() {
    let h = harness().await;
    create_user(&h.store, "carol", "Str0ngPass!").await;
    let app = build_router(h.state.clone());

    let resp = app
        .clone()
        .oneshot(
            req("POST", "/api/user/login")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"username":"carol","password":"Str0ngPass!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let jwt = body_json(resp).await["data"]["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    let auth = format!("Bearer {jwt}");

    // 建令牌：返回一次性明文 full_key
    let resp = app
        .clone()
        .oneshot(
            req("POST", "/api/token/")
                .header("authorization", &auth)
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"name":"ci","unlimited_quota":true,"expired_time":-1}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let v = body_json(resp).await;
    let key = v["data"]["full_key"].as_str().unwrap().to_string();
    assert!(key.starts_with("sk-"));
    // 列表里默认打码
    let masked = v["data"]["key"].as_str().unwrap();
    assert!(!masked.contains(&key[8..]), "列表不应泄漏完整 key: {masked}");

    // 用该 key 访问中继面
    let resp = app
        .clone()
        .oneshot(
            req("GET", "/v1/models")
                .header("authorization", format!("Bearer {key}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert_eq!(body_json(resp).await["object"], "list");

    // 无 key 访问中继面：必须是 OpenAI 风格错误体
    let resp = app
        .clone()
        .oneshot(req("GET", "/v1/models").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let v = body_json(resp).await;
    assert_eq!(v["error"]["type"], "authentication_error");

    // 删除
    let resp = app
        .clone()
        .oneshot(
            req("DELETE", "/api/token/1")
                .header("authorization", &auth)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let (rows, total) = h.store.list_tokens_by_user(1, Default::default(), "").await.unwrap();
    assert!(rows.is_empty() && total == 0, "令牌应已删除");
}

#[tokio::test]
async fn relay_rejects_non_sk_credential_with_openai_body() {
    let h = harness().await;
    let app = build_router(h.state.clone());
    let resp = app
        .oneshot(
            req("POST", "/v1/chat/completions")
                .header("authorization", "Bearer not-a-key")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"model":"gpt-4o","messages":[]}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::UNAUTHORIZED);
    let v = body_json(resp).await;
    assert_eq!(v["error"]["code"], "invalid_api_key");
}

#[tokio::test]
async fn missing_model_field_is_400() {
    let h = harness().await;
    create_user(&h.store, "dave", "Str0ngPass!").await;
    let app = build_router(h.state.clone());
    let resp = app
        .clone()
        .oneshot(
            req("POST", "/api/user/login")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"username":"dave","password":"Str0ngPass!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let jwt = body_json(resp).await["data"]["access_token"]
        .as_str()
        .unwrap()
        .to_string();
    let resp = app
        .clone()
        .oneshot(
            req("POST", "/api/token/")
                .header("authorization", format!("Bearer {jwt}"))
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"name":"t","unlimited_quota":true,"expired_time":-1}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let key = body_json(resp).await["data"]["full_key"]
        .as_str()
        .unwrap()
        .to_string();

    let resp = app
        .oneshot(
            req("POST", "/v1/chat/completions")
                .header("authorization", format!("Bearer {key}"))
                .header("content-type", "application/json")
                .body(Body::from(r#"{"messages":[]}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
    // OpenAI 的 code 用 `invalid_request_error`（与原项目一致，SDK 依赖这个字符串）
    assert_eq!(
        body_json(resp).await["error"]["code"],
        "invalid_request_error"
    );
}

#[tokio::test]
async fn admin_only_routes_reject_common_user() {
    let h = harness().await;
    // 普通用户
    let mut u = nac_core::model::User {
        username: "normal".into(),
        password: nac_auth::password::hash_password("Str0ngPass!").unwrap(),
        role: role::COMMON,
        status: nac_core::constant::status::ENABLED,
        group: "default".into(),
        created_at: nac_core::types::now_ts(),
        ..Default::default()
    };
    u.aff_code = nac_core::types::generate_aff_code();
    h.store.create_user(&u).await.unwrap();

    let app = build_router(h.state.clone());
    let resp = app
        .clone()
        .oneshot(
            req("POST", "/api/user/login")
                .header("content-type", "application/json")
                .body(Body::from(
                    r#"{"username":"normal","password":"Str0ngPass!"}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    let jwt = body_json(resp).await["data"]["access_token"]
        .as_str()
        .unwrap()
        .to_string();

    let resp = app
        .oneshot(
            req("GET", "/api/channel/")
                .header("authorization", format!("Bearer {jwt}"))
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::FORBIDDEN);
    assert_eq!(body_json(resp).await["message"], "需要管理员权限");
}

#[tokio::test]
async fn metrics_endpoint_exposes_prometheus_text() {
    let h = harness().await;
    let app = build_router(h.state.clone());
    // 先打一次请求，确保有样本
    let _ = app
        .clone()
        .oneshot(req("GET", "/healthz").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let resp = app
        .oneshot(req("GET", "/metrics").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let ct = resp
        .headers()
        .get(http::header::CONTENT_TYPE)
        .unwrap()
        .to_str()
        .unwrap()
        .to_string();
    assert!(ct.starts_with("text/plain"));
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("nac_http_requests_total"));
    assert!(text.contains(r#"route="/healthz""#));
}
