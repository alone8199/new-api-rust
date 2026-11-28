//! 插件 UI 公共资产的可达性与形状。
//!
//! `/api/plugin/ui-kit.css` 与 `/api/plugin/runtime.js` 不是业务接口，最容易
//! 在改路由时被漏掉 —— 而一旦漏掉，所有插件页面瞬间退回浏览器默认样式，
//! 或者 `napi` 不存在导致整页卡在「加载中」。所以单独盯这两个端点。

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
use nac_relay::{ChannelCache, RelayService, UpstreamClient};
use nac_storage::{LogSink, Store};
use tower::ServiceExt;

async fn app() -> (axum::Router, JwtManager) {
    let store = Store::in_memory().await.expect("内存库");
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

    let mut cfg = Config::default();
    cfg.security.session_secret = Secret::new("test-secret-key-assets");
    cfg.redis.url = String::new();

    let prices = Arc::new(PriceTable::new(500_000.0));
    let billing = Arc::new(BillingEngine::new(prices, BillingConfig::default()));
    let selector = Arc::new(ChannelSelector::new(
        Arc::new(AbilityIndex::new()),
        Arc::new(CircuitBreaker::new(5, 30)),
    ));
    let channels = Arc::new(ChannelCache::new());
    let logs = Arc::new(LogSink::spawn(store.clone(), 32, 8, 50));
    let relay = Arc::new(RelayService {
        client: Arc::new(UpstreamClient::new(&cfg.relay).expect("client")),
        selector: selector.clone(),
        billing: billing.clone(),
        store: store.clone(),
        plugins: Arc::new(nac_plugin::NoopHost),
        logs,
        channels: channels.clone(),
        sse_idle_timeout: std::time::Duration::from_secs(5),
        max_retries: 1,
        passthrough_error: false,
    });
    let jwt = JwtManager::new("test-secret-key-assets", 3600);
    let state = Arc::new(AppState {
        config: Arc::new(cfg),
        store,
        jwt: jwt.clone(),
        billing,
        selector,
        channels,
        relay,
        plugins: Arc::new(nac_plugin::NoopHost),
        plugin_manager: None,
        started_at: nac_core::types::now_ts(),
    });
    (build_router(state), jwt)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ui_kit_and_runtime_are_served() {
    let (router, jwt) = app().await;
    let token = jwt.issue(1, role::ROOT, 0, TokenKind::Access);

    for (path, needle, expected_ct) in [
        ("/api/plugin/ui-kit.css", "--nac-primary", "text/css"),
        ("/api/plugin/runtime.js", "plugin:ready", "javascript"),
    ] {
        let req = axum::http::Request::builder()
            .uri(path)
            .header("Authorization", format!("Bearer {token}"))
            .body(Body::empty())
            .unwrap();
        let resp = router.clone().oneshot(req).await.unwrap();
        assert_eq!(resp.status(), 200, "{path} 应可访问");
        let ct = resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_string();
        let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains(needle), "{path} 内容里应含 {needle}");
        assert!(
            ct.contains(expected_ct),
            "{path} 的 Content-Type 应为 {expected_ct}，实际 {ct}"
        );
    }
}

/// ui-kit 里必须定义插件真正会用到的令牌与组件类。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ui_kit_defines_documented_tokens() {
    let (router, jwt) = app().await;
    let token = jwt.issue(1, role::ROOT, 0, TokenKind::Access);
    let req = axum::http::Request::builder()
        .uri("/api/plugin/ui-kit.css")
        .header("Authorization", format!("Bearer {token}"))
        .body(Body::empty())
        .unwrap();
    let resp = router.oneshot(req).await.unwrap();
    let bytes = axum::body::to_bytes(resp.into_body(), 1 << 20).await.unwrap();
    let css = String::from_utf8_lossy(&bytes);

    for token in [
        "--nac-background",
        "--nac-foreground",
        "--nac-card",
        "--nac-primary",
        "--nac-muted-foreground",
        "--nac-border",
        "--nac-radius",
    ] {
        assert!(css.contains(token), "ui-kit 应定义 {token}");
    }
    for class in [
        ".nac-card",
        ".nac-btn",
        ".nac-input",
        ".nac-badge",
        ".nac-table",
        ".nac-alert",
    ] {
        assert!(css.contains(class), "ui-kit 应提供 {class}");
    }
    // 暗色块必须存在，否则切到暗色插件区域会白得刺眼
    assert!(
        css.contains("[data-nac-theme='dark']"),
        "ui-kit 缺少暗色令牌覆盖"
    );
}
