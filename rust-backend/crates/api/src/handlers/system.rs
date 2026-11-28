//! 系统端点：健康检查、就绪探针、指标、站点信息。

use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::json;

use crate::state::AppState;

/// `GET /healthz`：进程存活。不做任何 IO，K8s liveness 用。
pub async fn healthz() -> Response {
    (StatusCode::OK, "ok").into_response()
}

/// `GET /readyz`：依赖就绪（DB 可查询）。K8s readiness 用。
///
/// 与 `/healthz` 分开是必要的：DB 短暂抖动时进程还活着（不该被重启），
/// 但不应继续接流量（该被摘除）。
pub async fn readyz(State(state): State<Arc<AppState>>) -> Response {
    let db_ok = state.store.db().health().await;
    let backend = state.store.cache().backend_name();
    let body = json!({
        "status": if db_ok { "ready" } else { "degraded" },
        "db": db_ok,
        "cache": backend,
        "plugins": state.plugins.plugin_count(),
        "uptime_secs": nac_core::types::now_ts() - state.started_at,
    });
    let code = if db_ok {
        StatusCode::OK
    } else {
        StatusCode::SERVICE_UNAVAILABLE
    };
    (code, axum::Json(body)).into_response()
}

/// `GET /metrics`：Prometheus 文本格式。
pub async fn metrics(State(state): State<Arc<AppState>>) -> Response {
    // 每次抓取时刷新「瞬时量」类指标，避免守护进程侧还要额外 push
    let stats = state.store.db().pool_stats();
    nac_observability::METRICS
        .gauge(nac_observability::names::DB_POOL, &[("state", "size")])
        .store(stats.size as i64, std::sync::atomic::Ordering::Relaxed);
    nac_observability::METRICS
        .gauge(nac_observability::names::DB_POOL, &[("state", "idle")])
        .store(stats.idle as i64, std::sync::atomic::Ordering::Relaxed);

    let text = nac_observability::METRICS.render();
    (
        StatusCode::OK,
        [(
            http::header::CONTENT_TYPE,
            "text/plain; version=0.0.4; charset=utf-8",
        )],
        text,
    )
        .into_response()
}

/// `GET /api/about`：版本与构建信息（前端页脚展示）。
pub async fn about(State(state): State<Arc<AppState>>) -> Response {
    axum::Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "engine": "rust",
        "started_at": state.started_at,
        "uptime_secs": nac_core::types::now_ts() - state.started_at,
    }))
    .into_response()
}

/// `GET /api/setup`：安装状态。
///
/// 前端在**未登录时**就会调它（`/sign-in` 挂载即请求），所以这个接口不能要鉴权。
/// 它泄露的信息仅限于「装没装过」和「root 建没建」—— 这两件事本来就通过
/// 「能不能登录」暴露了。
///
/// 字段名是前端 `SetupStatus` 的契约：`status` 是「是否已初始化」，
/// `root_init` 是「root 账号是否已创建」。两者分开是因为存在
/// 「库已初始化但 root 被别人抢先注册」的中间态，此时前端应显示「已安装」而不是向导。
pub async fn setup_status(State(state): State<Arc<AppState>>) -> Response {
    let user_count = state
        .store
        .list_users(nac_core::types::PageReq::default(), "", "", None)
        .await
        .map(|(_, total)| total)
        .unwrap_or(0);
    let root_exists = state
        .store
        .find_user_by_username("root")
        .await
        .ok()
        .flatten()
        .is_some();
    axum::Json(json!({
        "success": true,
        "message": "",
        "data": {
            "status": user_count > 0,
            "root_init": root_exists,
            "database_type": state.store.db().kind().as_str(),
        }
    }))
    .into_response()
}
