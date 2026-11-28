//! 路由表。全部路径以原项目（new-api）为准，保证前端与第三方 SDK 无需改动。
//!
//! ## 三段式
//!
//! ```text
//! /healthz /readyz /metrics /api/about  → 运维面，无鉴权
//! /api/**                               → 管理面，JWT / Cookie，管理员再叠 AdminUser
//! /v1/**                                → 中继面，sk- 令牌 + OpenAI 兼容错误体
//! ```
//!
//! 中继面与管理面**错误体格式不同**（前者必须是 OpenAI `{"error":{...}}`），
//! 因此不能共用一套错误渲染：分组注册时各自挂 `.fallback()`。

use std::sync::Arc;

use axum::extract::DefaultBodyLimit;
use axum::http::{HeaderValue, Method};
use axum::routing::{delete, get, post, put};
use axum::Router;
use tower_http::catch_panic::CatchPanicLayer;
use tower_http::cors::{Any, CorsLayer};
use tower_http::timeout::TimeoutLayer;

use crate::handlers::{admin, auth, compat, oauth, ops, plugin, relay, resource, system};
use crate::middleware;
use crate::respond::{ApiError, RelayError};
use crate::state::AppState;

pub fn build_router(state: Arc<AppState>) -> Router {
    let cfg = state.config.clone();

    // ---- 运维面 ----
    let ops = Router::new()
        .route("/healthz", get(system::healthz))
        .route("/readyz", get(system::readyz))
        .route("/metrics", get(system::metrics))
        .route("/api/about", get(system::about));

    // ---- 管理面 ----
    let public = Router::new()
        .route("/api/user/login", post(auth::login))
        .route("/api/user/register", post(auth::register))
        .route("/api/status", get(resource::site_status))
        .route("/api/setup", get(system::setup_status))
        .route("/api/error_codes", get(resource::error_codes))
        // 公告对所有访客可见（登录页要展示维护通知）
        .route("/api/notice", get(ops::get_notice))
        // 邮箱验证码（注册/找回密码）
        .route("/api/verification", post(ops::send_verification))
        // 第三方登录
        .route("/api/oauth/providers", get(oauth::list_providers))
        .route("/api/oauth/{provider}", get(oauth::authorize))
        .route("/api/oauth/{provider}/callback", get(oauth::callback));

    let user = Router::new()
        .route("/api/user/logout", post(auth::logout))
        .route("/api/user/auth/refresh", post(auth::refresh))
        .route("/api/user/self", get(auth::self_info).put(auth::update_self))
        .route("/api/user/password", put(auth::change_password))
        .route("/api/user/token", post(auth::issue_access_token))
        // 令牌（路径别名在下方用 both() 追加）
        .route("/api/token/{id}", delete(resource::delete_token))
        .route("/api/token/batch", post(resource::batch_delete_tokens))
        // 日志
        .route("/api/log/self", get(resource::list_own_logs))
        .route("/api/log/self/stat", get(resource::own_log_stat))
        .route("/api/log/{id}", get(resource::log_detail))
        // 钱包
        // 前端既有 GET（查记录）也有 POST（兑换），只注册 POST 会 405
        .route(
            "/api/user/topup",
            get(resource::topup_records).post(resource::redeem),
        )
        .route("/api/user/topup/records", get(resource::topup_records))
        .route("/api/user/topup/info", get(compat::topup_info))
        .route("/api/log/stat", get(compat::log_stat))
        .route("/api/user/amount", post(compat::calc_amount))
        .route("/api/user/access_tokens", get(compat::access_tokens))
        .route(
            "/api/user/access_tokens/catalog",
            get(compat::access_token_catalog),
        )
        .route(
            "/api/user/access_tokens/scopes",
            get(compat::access_token_scopes),
        )
        .route("/api/user/2fa/status", get(compat::two_fa_status))
        .route("/api/user/passkey", get(compat::passkey_status))
        .route("/api/plugin/ui", get(plugin::ui_manifest))
        .route("/api/user/sessions", get(compat::login_sessions))
        .route(
            "/api/user/sessions/revoke-others",
            post(compat::revoke_other_sessions),
        )
        .route(
            "/api/user/sessions/{sid}",
            delete(compat::revoke_login_session),
        )
        .route("/api/user/pay", post(resource::create_topup))
        // 模型 / 分组
        .route("/api/user/models", get(compat::user_models))
        .route("/api/user/self/groups", get(compat::user_self_groups))
        // 邀请
        .route("/api/user/aff", get(ops::aff_info))
        .route("/api/user/aff/logs", get(ops::aff_logs));

    let user = both(
        user,
        "/api/token",
        get(resource::list_tokens)
            .post(resource::create_token)
            .put(resource::update_token),
    );
    let user = both(user, "/api/models", get(resource::list_models));
    let user = both(user, "/api/group", get(resource::available_groups));

    let admin_router = Router::new()
        // 渠道（路径别名在下方用 both() 追加）
        .route("/api/channel/ops", get(compat::channel_ops))
        .route("/api/channel/models_enabled", get(compat::channel_models_enabled))
        .route("/api/channel/default_base_urls", get(compat::channel_default_base_urls))
        .route("/api/channel/{id}", delete(admin::delete_channel))
        .route("/api/channel/{id}/status", post(admin::set_channel_status))
        .route("/api/channel/{id}/test", post(admin::test_channel))
        .route("/api/channel/health", get(admin::channel_health))
        // 模型探测：表单里还没保存的配置走 POST，已保存渠道走 GET .../{id}
        .route("/api/channel/fetch_models", post(admin::fetch_models))
        .route(
            "/api/channel/fetch_models/{id}",
            get(admin::fetch_models_saved),
        )
        // 用户（路径别名在下方用 both() 追加）
        .route("/api/user/{id}", delete(admin::delete_user))
        .route("/api/user/status", post(admin::set_user_status))
        .route("/api/user/quota", post(admin::adjust_quota))
        // 系统设置（别名在下方追加）
        .route("/api/dashboard", get(admin::dashboard))
        // 兑换码 / 订单 / 倍率 / 审计的别名在下方追加
        .route("/api/redemption/void", post(admin::void_redemptions))
        .route("/api/topup/complete", post(admin::complete_topup))
        .route("/api/model/{name}", delete(admin::delete_model))
        .route("/api/group/all", get(admin::list_groups))
        .route("/api/group/{name}", delete(admin::delete_group))
        // 运维：监控 / 日志导出 / 公告 / SMTP 测试
        .route("/api/monitor", get(ops::monitor))
        .route("/api/log/export", get(ops::export_logs))
        .route("/api/notice", put(ops::set_notice))
        .route("/api/option/smtp/test", post(ops::test_smtp))
        .route("/api/option/model_pricing/issues", get(compat::model_pricing_issues))
        .route(
            "/api/option/request_policy",
            get(compat::get_request_policy).patch(compat::save_request_policy),
        )
        .route(
            "/api/option/channel_affinity_cache",
            get(compat::channel_affinity_cache).delete(compat::clear_channel_affinity_cache),
        )
        .route("/api/log/channel_affinity_usage_cache", get(compat::channel_affinity_usage))
        // ---- 概览 / 统计 ----
        .route("/api/data", get(compat::data_all))
        .route("/api/data/self", get(compat::data_self))
        .route(
            "/api/data/perf-metrics/summary",
            get(compat::perf_metrics_summary),
        )
        .route("/api/uptime/status", get(compat::uptime_status))
        // ---- 定价 / 排行 / 厂商 ----
        .route("/api/pricing", get(compat::pricing))
        .route("/api/rankings", get(compat::rankings))
        .route("/api/authz/catalog", get(compat::authz_catalog))
        // ---- 系统信息 ----
        .route("/api/system-info/sync", get(compat::system_info_sync))
        .route("/api/system-info/instances", get(compat::system_info_instances))
        .route("/api/system-task/list", get(compat::system_task_list))
        // ---- 插件 ----
        .route("/api/plugin", get(plugin::list))
        .route("/api/plugin/rescan", post(plugin::rescan))
        // 插件 UI Kit：设计令牌 + 组件类，供插件页面直接引用
        .route("/api/plugin/ui-kit.css", get(plugin::ui_kit_css))
        // 插件运行时：通信垫片 + 主题同步 + 高度自适应
        .route("/api/plugin/runtime.js", get(plugin::runtime_js))
        .route("/api/plugin/{id}/assets/{*path}", get(plugin::asset))
        .route(
            "/api/plugin/{id}/rpc/{method}",
            post(plugin::rpc).get(plugin::rpc_get),
        )
        .route("/api/plugin/task", get(compat::plugin_task).post(compat::plugin_task_upload))
        .route(
            "/api/plugin/task/{key}",
            get(compat::plugin_task_detail).delete(compat::plugin_task_delete),
        )
        .route(
            "/api/plugin/task/{key}/versions",
            get(compat::plugin_task_versions),
        )
        .route(
            "/api/plugin/task/{key}/versions/{version}",
            delete(compat::plugin_task_delete_version),
        )
        .route(
            "/api/plugin/task/{key}/status",
            post(compat::plugin_task_status),
        )
        .route(
            "/api/plugin/task/{key}/activate",
            post(compat::plugin_task_activate),
        )
        .route(
            "/api/plugin/task/{key}/dryrun",
            post(compat::plugin_task_dryrun),
        )
        .route(
            "/api/plugin/task/marketplace/sources",
            get(compat::marketplace_sources).put(compat::update_marketplace_sources),
        )
        .route("/api/task_plugin_options", get(compat::task_plugin_options))
        .route(
            "/api/request_plugin/instances",
            get(compat::request_plugin_instances),
        )
        // ---- 订阅 ----
        .route("/api/subscription/plans", get(compat::subscription_plans))
        .route("/api/subscription/self", get(compat::subscription_self))
        .route(
            "/api/subscription/admin/plans",
            get(compat::subscription_admin_plans),
        );

    let admin_router = both(
        admin_router,
        "/api/channel",
        get(admin::list_channels)
            .post(admin::create_channel)
            .put(admin::update_channel),
    );
    let admin_router = both(
        admin_router,
        "/api/user",
        get(admin::list_users).put(admin::update_user),
    );
    let admin_router = both(admin_router, "/api/log", get(compat::logs));
    let admin_router = both(
        admin_router,
        "/api/option",
        get(admin::get_options).put(admin::set_options),
    );
    let admin_router = both(
        admin_router,
        "/api/redemption",
        get(admin::list_redemptions).post(admin::create_redemptions),
    );
    let admin_router = both(admin_router, "/api/topup", get(admin::list_topups));
    let admin_router = both(admin_router, "/api/model", put(admin::upsert_model));
    let admin_router = both(admin_router, "/api/group", put(admin::upsert_group));
    let admin_router = both(admin_router, "/api/audit", get(compat::audit));
    let admin_router = both(admin_router, "/api/vendors", get(compat::vendors));

    // 管理面的超时限制只挂在这里：`/v1/**` 的 SSE 流可能持续几分钟，
    // 全局 TimeoutLayer 会在中途把连接切断（且客户端看到的是「流正常结束」，
    // 极难排查）。中继的超时由 UpstreamClient 的连接超时 + 帧间空闲超时负责。
    let api = public
        .merge(user)
        .merge(admin_router)
        .layer(TimeoutLayer::with_status_code(
            axum::http::StatusCode::GATEWAY_TIMEOUT,
            std::time::Duration::from_secs(cfg.server.request_timeout_secs.max(1)),
        ));

    // ---- 中继面 ----
    let relay_router = Router::new()
        .route("/v1/models", get(relay::list_relay_models))
        .route("/v1/models/{model}", get(relay::relay_model))
        // 通配接管其余 `/v1/**`。
        // 不用 `Router::fallback` 的原因：merge 之后顶层 `fallback(api_not_found)`
        // 会覆盖子路由的 fallback，导致 `/v1/chat/completions` 返回管理面 404 体，
        // 而不是 OpenAI 风格的错误。
        .route("/v1/{*rest}", axum::routing::any(relay_entry_any))
        // 上游大包体：图片 / 音频 / 长上下文。默认 2MB 会误杀
        .layer(DefaultBodyLimit::max(cfg.server.max_body_bytes));

    let mut app = Router::new()
        .merge(ops)
        .merge(api)
        .merge(relay_router)
        .fallback(api_not_found);

    // 前端托管：设置 `NAC_STATIC_DIR` 后由后端直接服务前端构建产物，
    // 整个系统收缩成**一个端口**（部署 / 反代只需一条 upstream）。
    // 未设置时保持纯 API 形态，前端继续由开发服务器代理。
    if let Ok(dir) = std::env::var("NAC_STATIC_DIR") {
        if std::path::Path::new(&dir).is_dir() {
            // SPA 回退：/dashboard 这类客户端路由没有真实文件，
            // 都交给 index.html，由前端路由接管；`/api` 之外的
            // 静态资源（js/css/图标）按路径原样命中。
            let index = std::path::Path::new(&dir).join("index.html");
            let spa = tower_http::services::ServeDir::new(&dir)
                .append_index_html_on_directories(true)
                .fallback(tower_http::services::ServeFile::new(index));
            app = app.fallback_service(spa);
            tracing::info!(%dir, "前端静态托管已启用");
        } else {
            tracing::warn!(%dir, "NAC_STATIC_DIR 不是有效目录，前端托管未启用");
        }
    }

    // CORS
    if !cfg.server.cors_origins.is_empty() {
        app = app.layer(cors_layer(&cfg.server.cors_origins));
    }

    app.layer(axum::middleware::from_fn(middleware::request_id))
        .layer(axum::middleware::from_fn(middleware::access_log))
        .layer(CatchPanicLayer::new())
        .with_state(state)
}

/// `/v1/**` 的通配入口：把 method / uri / headers / body 原样交给中继层。
async fn relay_entry_any(
    state: axum::extract::State<Arc<AppState>>,
    auth: crate::extract::RelayAuth,
    req: axum::extract::Request,
) -> Result<axum::response::Response, RelayError> {
    let (parts, body) = req.into_parts();
    let bytes = axum::body::to_bytes(body, state.config.server.max_body_bytes)
        .await
        .map_err(|_| {
            RelayError(nac_core::error::AppError::new(
                nac_core::error::ErrorCode::InvalidRequest,
                "请求体读取失败或超出大小限制",
            ))
        })?;
    relay::relay_entry(
        state,
        auth,
        parts.method,
        parts.uri,
        parts.headers,
        bytes,
    )
    .await
}

/// 管理面 404。中继面由自己的 fallback 处理，输出 OpenAI 风格错误。
async fn api_not_found() -> ApiError {
    resource::not_found()
}

fn cors_layer(origins: &[String]) -> CorsLayer {
    let base = CorsLayer::new()
        .allow_methods([
            Method::GET,
            Method::POST,
            Method::PUT,
            Method::DELETE,
            Method::OPTIONS,
        ])
        .allow_headers(Any)
        .allow_credentials(true);

    if origins.iter().any(|o| o == "*") {
        // 通配 + 携带凭证在浏览器侧非法，这里退化为「回显 Origin」
        base.allow_origin(axum::http::HeaderValue::from_static("*"))
            .allow_credentials(false)
    } else {
        let list: Vec<HeaderValue> = origins
            .iter()
            .filter_map(|o| HeaderValue::from_str(o).ok())
            .collect();
        base.allow_origin(list)
    }
}

/// 暴露给 server 的健康检查路径（文档与告警规则用）。
pub const HEALTH_PATHS: [&str; 3] = ["/healthz", "/readyz", "/metrics"];

/// 同一条路由注册两份：带尾斜杠与不带。
///
/// 原版前端对同一资源两种写法都有（`/api/log` 与 `/api/log/`、
/// `/api/models` 与 `/api/models/`），axum 把二者当作不同路径，不注册就 404。
///
/// 没有用 `NormalizePathLayer`：它是**外层 Service**，而路由匹配发生在
/// Router 内部，包在 `Router::layer()` 里（路由匹配之后）改路径已经来不及；
/// 包在最外层则要改 `build_router` 的返回类型与 `axum::serve` 的调用方式，
/// 为了一个尾斜杠把服务启动路径改复杂，不划算。
fn both(
    router: Router<Arc<AppState>>,
    path: &str,
    methods: axum::routing::MethodRouter<Arc<AppState>>,
) -> Router<Arc<AppState>> {
    let trailing = format!("{path}/");
    router.route(path, methods.clone()).route(&trailing, methods)
}
