//! 插件管理 API 与前端 UI 扩展清单。

use std::sync::Arc;

use axum::extract::{Path, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde_json::{json, Value};

use crate::respond::{ok, ApiError, ApiResult};
use crate::state::{AppState, AuthUser};
use crate::AdminUser;

/// `GET /api/plugin/runtime.js` —— 插件页面用的运行时（通信 + 主题 + 自适应高度）。
///
/// 插件作者此前要自己抄一份 80 行的 `bridge.js` 才能和宿主通信，抄漏一条
/// 消息就出现「点了没反应」。这里由宿主托管一份，插件一行 `<script>` 引入，
/// 顺带把设计令牌与高度自适应也接上。
pub async fn runtime_js() -> Response {
    const JS: &str = include_str!("../../assets/plugin-runtime.js");
    (
        [
            (header::CONTENT_TYPE, "application/javascript; charset=utf-8"),
            (header::CACHE_CONTROL, "public, max-age=300"),
        ],
        JS,
    )
        .into_response()
}

/// `GET /api/plugin/ui-kit.css` —— 插件页面用的设计系统样式表。
///
/// 插件页面是 iframe，拿不到宿主主文档里的 CSS 变量，于是最容易出现的
/// 问题就是「插件区域一看就是外挂的」。这里给出一份自包含的样式表：
/// 令牌值复制自宿主主题，组件类用 `.nac-*` 前缀避免与插件自身样式冲突。
///
/// 宿主还会在 iframe 加载后把**当前生效**的主题变量 postMessage 进来
/// （见 `plugin-frame.tsx`），所以用户换主题色 / 切暗色时插件区域跟着变。
///
/// 不鉴权：内容只有样式，且浏览器缓存 iframe 文档时也走这条路径。
pub async fn ui_kit_css() -> Response {
    const CSS: &str = include_str!("../../assets/plugin-ui-kit.css");
    (
        [
            (header::CONTENT_TYPE, "text/css; charset=utf-8"),
            // 短缓存：样式表随版本更新，5 分钟足够让同一会话复用
            (header::CACHE_CONTROL, "public, max-age=300"),
        ],
        CSS,
    )
        .into_response()
}

/// `GET /api/plugin`：已加载插件列表（管理页）。
pub async fn list(State(state): State<Arc<AppState>>) -> ApiResult<Response> {
    match &state.plugin_manager {
        Some(m) => Ok(ok(json!({
            "items": m.summaries(),
            "dir": m.dir().to_string_lossy(),
            "count": nac_plugin::PluginHost::plugin_count(m.as_ref()),
        }))),
        None => Ok(ok(json!({
            "items": Vec::<serde_json::Value>::new(),
            "dir": "",
            "count": 0,
            "disabled": true,
        }))),
    }
}

/// `GET /api/plugin/ui`：前端渲染所需的 UI 扩展清单。
///
/// **登录即可访问**，不要求管理员：普通用户也需要看到插件加的菜单项。
/// 服务端按当前用户角色过滤 `required_role`（admin 专属项不下发给普通
/// 用户 —— 前端也会再筛一遍，但清单本身就不该把权限外的项泄露出去）。
pub async fn ui_manifest(
    State(state): State<Arc<AppState>>,
    // 清单里有插件名、路径、页面标题：不该让未登录的人枚举出来
    auth: AuthUser,
) -> ApiResult<Response> {
    let role = auth.user.role;
    let Some(m) = &state.plugin_manager else {
        return Ok(ok(json!({ "extensions": Vec::<serde_json::Value>::new() })));
    };
    let exts: Vec<Value> = m
        .ui_extensions()
        .into_iter()
        .filter(|e| role >= e.get("required_role").and_then(|r| r.as_i64()).unwrap_or(0) as i32)
        .collect();
    Ok(ok(json!({ "extensions": exts })))
}

/// `POST /api/plugin/rescan`：重新扫描插件目录。
pub async fn rescan(
    State(state): State<Arc<AppState>>,
    _admin: AdminUser,
) -> ApiResult<Response> {
    let Some(m) = &state.plugin_manager else {
        return Err(ApiError(nac_core::error::AppError::validation(
            "插件系统已在配置中关闭",
        )));
    };
    m.rescan();
    Ok(ok(json!({ "count": m.summaries().len() })))
}

/// `POST /api/plugin/{id}/rpc/{method}`：调用插件自己的后端逻辑。
///
/// 插件 UI 在 iframe 里跑，拿不到宿主的 access token；它通过
/// `bridge.request(method, payload)` 把调用转给宿主的 `api` 客户端，
/// 由宿主带上凭证打这个端点 —— 插件因此永远看不见令牌。
///
/// 登录即可调用，权限边界由插件自己声明的能力决定（`net:http` / `db:*` …），
/// 而不是由这个端点决定。
pub async fn rpc(
    State(state): State<Arc<AppState>>,
    Path((id, method)): Path<(String, String)>,
    auth: AuthUser,
    body: Option<Json<Value>>,
) -> ApiResult<Response> {
    let payload = body.map(|Json(v)| v).unwrap_or(Value::Null);
    let user = json!({
        "id": auth.id(),
        "username": auth.user.username,
        "role": auth.user.role,
    });
    call_plugin(state, id, method, payload, user).await
}

/// `GET /api/plugin/{id}/rpc/{method}`：RPC 的 GET 形态。
///
/// 查询参数整体作为 payload 传给插件，方便 iframe 页用纯链接跳转
/// （`<a href="/api/plugin/x/rpc/detail?id=3">`）而不必发 POST。
pub async fn rpc_get(
    State(state): State<Arc<AppState>>,
    Path((id, method)): Path<(String, String)>,
    auth: AuthUser,
    axum::extract::Query(params): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> ApiResult<Response> {
    let payload = if params.is_empty() {
        Value::Null
    } else {
        json!(params)
    };
    let user = json!({
        "id": auth.id(),
        "username": auth.user.username,
        "role": auth.user.role,
    });
    call_plugin(state, id, method, payload, user).await
}

/// RPC 公共实现：`onRequest` 是同步的、可能阻塞（出站 HTTP），
/// 必须让出 tokio worker。
async fn call_plugin(
    state: Arc<AppState>,
    id: String,
    method: String,
    payload: Value,
    user: Value,
) -> ApiResult<Response> {
    let Some(m) = &state.plugin_manager else {
        return Err(ApiError(nac_core::error::AppError::not_found("插件系统已关闭")));
    };
    let mgr = m.clone();
    let data = tokio::task::spawn_blocking(move || mgr.request(&id, &method, payload, user))
        .await
        .map_err(|e| ApiError(nac_core::error::AppError::internal(format!("插件调用失败: {e}"))))?
        .map_err(|e| ApiError(nac_core::error::AppError::internal(e.to_string())))?;
    Ok(ok(data))
}

/// `GET /api/plugin/{id}/assets/{*path}`：插件 UI 静态资源。
///
/// 手写而不用 `ServeDir`：目录要在**请求时**按插件 id 解析（插件可热重载，
/// 路径会变），而且必须挡住 `..` —— 一个能读 `/etc/passwd` 的插件资源路由
/// 等于给整台机器开了后门。
pub async fn asset(
    State(state): State<Arc<AppState>>,
    Path((id, path)): Path<(String, String)>,
) -> Response {
    let Some(m) = &state.plugin_manager else {
        return (StatusCode::NOT_FOUND, "插件系统已关闭").into_response();
    };
    let Some(root) = m.asset_dir(&id) else {
        return (StatusCode::NOT_FOUND, "插件不存在").into_response();
    };

    // 规范化后必须仍在 ui 目录内
    let rel = path.trim_start_matches('/');
    if rel.split('/').any(|seg| seg == ".." || seg.is_empty()) {
        return (StatusCode::BAD_REQUEST, "非法路径").into_response();
    }
    let full = root.join(rel);
    let Ok(canonical) = full.canonicalize() else {
        return (StatusCode::NOT_FOUND, "资源不存在").into_response();
    };
    let Ok(root_canonical) = root.canonicalize() else {
        return (StatusCode::NOT_FOUND, "插件资源目录不存在").into_response();
    };
    if !canonical.starts_with(&root_canonical) {
        return (StatusCode::FORBIDDEN, "越界访问").into_response();
    }

    let Ok(bytes) = tokio::fs::read(&canonical).await else {
        return (StatusCode::NOT_FOUND, "资源不存在").into_response();
    };
    let mime = mime_of(&canonical);
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, mime),
            // 插件资源随版本变更，但文件名不变，用 no-cache 而不是长缓存：
            // 否则插件升级后用户浏览器还拿着旧 JS，表现为「更新了没生效」。
            (header::CACHE_CONTROL, "no-cache"),
            // iframe 里加载的插件页面需要读取自己的资源，禁止被别处嵌入
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response()
}

fn mime_of(p: &std::path::Path) -> &'static str {
    match p.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "woff2" => "font/woff2",
        _ => "application/octet-stream",
    }
}
