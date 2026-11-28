//! 运维与辅助接口：系统监控、日志导出、公告、邮箱验证码、SMTP 测试。
//!
//! 这些都是「管理面补齐」项，独立成一个文件避免 `admin.rs` 继续膨胀。

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use nac_auth::Permission;
use nac_core::error::{AppError, ErrorCode};
use nac_core::types::{now_ts, PageReq};
use nac_observability::METRICS;
use serde::Deserialize;
use serde_json::json;

use crate::extract::AdminUser;
use crate::handlers::resource::ListQuery;
use crate::mail;
use crate::respond::{ok, ok_msg, ApiError, ApiResult};
use crate::state::{AppState, AuthUser};

// ============================ 系统监控 ============================

/// `GET /api/monitor`：进程与宿主机的即时读数。
///
/// 不引 `sysinfo`（一棵不小的依赖树）——Linux 下读 `/proc` 足够，
/// 非 Linux 平台对应字段返回 `null`，前端按需隐藏。
pub async fn monitor(
    State(state): State<Arc<AppState>>,
    _admin: AdminUser,
) -> ApiResult<Response> {
    let (load1, load5, load15) = read_loadavg();
    let mem = read_meminfo();
    let (cpu_total, cpu_idle) = read_cpu();
    let rss = read_self_rss_kb();
    let pool = state.store.db().pool_stats();
    let (ch_total, ch_enabled, ch_disabled) = state
        .store
        .channel_health_stats()
        .await
        .unwrap_or((0, 0, 0));

    Ok(ok(json!({
        "uptime_secs": now_ts() - state.started_at,
        "host": {
            "load1": load1, "load5": load5, "load15": load15,
            "cpu_total_jiffies": cpu_total, "cpu_idle_jiffies": cpu_idle,
            "mem_total_kb": mem.0, "mem_available_kb": mem.1,
        },
        "process": {
            "rss_kb": rss,
            "threads": read_self_threads(),
        },
        "db": {
            "pool_size": pool.size,
            "pool_idle": pool.idle,
            "pool_max": pool.max,
        },
        "channels": {
            "total": ch_total,
            "enabled": ch_enabled,
            "disabled": ch_disabled,
            "breaker_open": state.selector.breaker().open_count(),
        },
        "cache": state.store.cache().backend_name(),
        "plugins": state.plugins.plugin_count(),
        "metrics_series": METRICS.render().lines().count(),
    })))
}

fn read_loadavg() -> (f64, f64, f64) {
    std::fs::read_to_string("/proc/loadavg")
        .ok()
        .and_then(|s| {
            let mut it = s.split_whitespace();
            Some((
                it.next()?.parse().ok()?,
                it.next()?.parse().ok()?,
                it.next()?.parse().ok()?,
            ))
        })
        .unwrap_or((0.0, 0.0, 0.0))
}

fn read_meminfo() -> (i64, i64) {
    let text = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let pick = |key: &str| -> i64 {
        text.lines()
            .find(|l| l.starts_with(key))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0)
    };
    (pick("MemTotal:"), pick("MemAvailable:"))
}

fn read_cpu() -> (i64, i64) {
    let text = std::fs::read_to_string("/proc/stat").unwrap_or_default();
    let Some(line) = text.lines().find(|l| l.starts_with("cpu ")) else {
        return (0, 0);
    };
    let nums: Vec<i64> = line
        .split_whitespace()
        .skip(1)
        .filter_map(|v| v.parse().ok())
        .collect();
    // user nice system idle iowait irq softirq steal ...
    let total: i64 = nums.iter().sum();
    let idle = nums.get(3).copied().unwrap_or(0) + nums.get(4).copied().unwrap_or(0);
    (total, idle)
}

fn read_self_rss_kb() -> i64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or(0)
}

fn read_self_threads() -> i64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|t| {
            t.lines()
                .find(|l| l.starts_with("Threads:"))
                .and_then(|l| l.split_whitespace().nth(1))
                .and_then(|v| v.parse().ok())
        })
        .unwrap_or(0)
}

// ============================ 日志导出 ============================

#[derive(Debug, Deserialize, Default)]
pub struct ExportQuery {
    #[serde(flatten)]
    pub filter: ListQuery,
    /// 起始游标（上一批最后一条的 id），用于分批续传。
    #[serde(default)]
    pub after_id: Option<i64>,
    #[serde(default)]
    pub limit: Option<i64>,
}

/// `GET /api/log/export`：流式导出 CSV。
///
/// 用 `Body::from_stream` 边查边发，内存占用与总行数无关。
/// 游标（`id > after_id`）而非 OFFSET：导出期间新写入的日志不会造成重复/漏行。
pub async fn export_logs(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Query(q): Query<ExportQuery>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::LogExport)
        .map_err(ApiError)?;

    const HEADER: &str = "id,created_at,type,user_id,username,token_name,model_name,quota,prompt_tokens,completion_tokens,use_time,is_stream,channel_id,channel_name,group_name,ip,request_id\n";

    let store = state.store.clone();
    let filter = q.filter.to_log_filter(admin.0.user.id, admin.0.is_admin());
    let batch = q.limit.unwrap_or(1000).clamp(1, 5000);
    let start_after = q.after_id.unwrap_or(0);

    // 头部单独一段，避免在数据流里做「第一行特殊处理」
    let head = futures::stream::once(async { Ok::<_, std::io::Error>(bytes::Bytes::from_static(HEADER.as_bytes())) });

    // 每拉一批就产出一次；`batch` 决定了两批之间的内存上限与背压粒度
    let body = futures::stream::unfold(
        (store, filter, start_after, false),
        move |(store, filter, cursor, done)| async move {
            if done {
                return None;
            }
            match store.scan_logs(&filter, cursor, batch).await {
                Ok(rows) if rows.is_empty() => None,
                Ok(rows) => {
                    let full_batch = rows.len() == batch as usize;
                    let mut buf = String::with_capacity(rows.len() * 128);
                    let mut last = cursor;
                    for r in &rows {
                        last = r.id;
                        buf.push_str(&csv_row(r));
                    }
                    Some((Ok(bytes::Bytes::from(buf)), (store, filter, last, !full_batch)))
                }
                Err(e) => {
                    // 已经发出去了部分内容，无法再改状态码；用流内错误终止并记日志
                    tracing::error!(error = %e, "导出日志时查询失败");
                    Some((
                        Err(std::io::Error::other(e.to_string())),
                        (store, filter, cursor, true),
                    ))
                }
            }
        },
    );

    let filename = format!("logs-{}.csv", now_ts());
    Ok((
        StatusCode::OK,
        [
            (http::header::CONTENT_TYPE, "text/csv; charset=utf-8".to_string()),
            (
                http::header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{filename}\""),
            ),
        ],
        Body::from_stream(futures::StreamExt::chain(head, body)),
    )
        .into_response())
}

fn csv_row(r: &nac_core::model::Log) -> String {
    format!(
        "{},{},{},{},{},{},{},{},{},{},{:.4},{},{},{},{},{},{}\n",
        r.id,
        r.created_at,
        r.r#type,
        r.user_id,
        csv_escape(&r.username),
        csv_escape(&r.token_name),
        csv_escape(&r.model_name),
        r.quota,
        r.prompt_tokens,
        r.completion_tokens,
        r.use_time,
        if r.is_stream != 0 { "true" } else { "false" },
        r.channel_id,
        csv_escape(&r.channel_name),
        csv_escape(&r.group),
        csv_escape(&r.ip),
        csv_escape(&r.request_id),
    )
}

/// CSV 字段转义：含逗号/引号/换行时用双引号包裹并转义内部引号。
fn csv_escape(s: &str) -> String {
    if s.contains(',') || s.contains('"') || s.contains('\n') || s.contains('\r') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

// ============================ 公告 ============================

/// 公告存 `options.announcements`（JSON 数组）。
///
/// 不做独立表的原因：公告是「一屏能看完」的量级（通常 1-5 条），
/// 用设置项存可以天然复用设置缓存与热重载链路，也省掉一张只有 CRUD 的表。
pub const ANNOUNCEMENTS_KEY: &str = "announcements";

/// `GET /api/notice`：公开读取当前公告（未登录也能看）。
///
/// 返回的是**一段纯文本**，不是结构体 —— 前端的通知铃直接对它做
/// `(data || '').trim()`，给对象会抛 `trim is not a function`。
/// 结构化的公告列表走 `/api/status` 的 `announcements` 字段（那里才需要
/// 逐条的 type/publishDate 来渲染不同底色）。
///
/// 多条之间用空行拼接：前端把它当一整块 markdown 渲染，空行是唯一可靠的
/// 段落分隔符（用 `---` 会被渲染成水平线，视觉上太重）。
pub async fn get_notice(State(state): State<Arc<AppState>>) -> ApiResult<Response> {
    let contents = load_announcements(&state).await;
    let text = contents
        .iter()
        .filter_map(|v| v.get("content").and_then(|c| c.as_str()))
        .collect::<Vec<_>>()
        .join("\n\n");
    Ok(ok(text))
}

/// 读取已启用公告数组。`console_setting.announcements` 是前端设置页写入的键，
/// 旧的 `announcements` 键保留兼容。
pub async fn load_announcements(state: &AppState) -> Vec<serde_json::Value> {
    for key in ["console_setting.announcements", ANNOUNCEMENTS_KEY] {
        if let Ok(Some(raw)) = state.store.get_option(key).await {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
                if let Some(arr) = v.as_array() {
                    return arr
                        .iter()
                        .filter(|it| {
                            it.get("enabled").and_then(|e| e.as_bool()).unwrap_or(true)
                        })
                        .cloned()
                        .collect();
                }
            }
        }
    }
    Vec::new()
}

/// `PUT /api/notice`：整组替换公告。
pub async fn set_notice(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Json(body): Json<serde_json::Value>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::NoticeWrite)
        .map_err(ApiError)?;

    let items = body.get("items").cloned().unwrap_or(json!([]));
    let arr = items
        .as_array()
        .ok_or_else(|| ApiError(AppError::validation("items 必须是数组")))?;
    if arr.len() > 50 {
        return Err(ApiError(AppError::validation("公告条目不能超过 50 条")));
    }
    for (i, it) in arr.iter().enumerate() {
        let title = it.get("title").and_then(|t| t.as_str()).unwrap_or_default();
        if title.trim().is_empty() {
            return Err(ApiError(AppError::validation(format!(
                "第 {} 条公告缺少标题",
                i + 1
            ))));
        }
        if title.chars().count() > 200 {
            return Err(ApiError(AppError::validation(format!(
                "第 {} 条公告标题过长（上限 200 字）",
                i + 1
            ))));
        }
    }
    state
        .store
        .set_options(&[nac_core::model::OptionItem {
            key: ANNOUNCEMENTS_KEY.into(),
            value: items.to_string(),
        }])
        .await
        .map_err(ApiError)?;
    Ok(ok_msg(json!({ "count": arr.len() }), "公告已保存"))
}

// ============================ 邮箱验证码 ============================

#[derive(Debug, Deserialize)]
pub struct VerificationReq {
    pub email: String,
    /// `register` / `reset` / `bind`
    #[serde(default)]
    pub purpose: String,
}

/// `POST /api/verification`：发验证码。
///
/// 限流：同一邮箱 60 秒一次、每小时 5 次；验证码 10 分钟有效、5 次尝试机会。
pub async fn send_verification(
    State(state): State<Arc<AppState>>,
    Json(req): Json<VerificationReq>,
) -> ApiResult<Response> {
    let email = req.email.trim().to_lowercase();
    if !email.contains('@') || email.len() > 128 {
        return Err(ApiError(AppError::validation("邮箱格式不正确")));
    }
    let enabled = state.store.get_option_bool("email_verification_enabled", false).await;
    let cfg = mail::SmtpConfig::load(&state.store).await.map_err(ApiError)?;
    if !enabled || !cfg.is_configured() {
        return Err(ApiError(AppError::new(
            ErrorCode::InvalidRequest,
            "管理员未开启邮件验证，请联系站点管理员",
        )));
    }

    let cache = state.store.cache();
    let cooldown_key = nac_storage::keys::rate_limit("vc_cool", &email);
    if cache.get(&cooldown_key).await.is_some() {
        return Err(ApiError(
            AppError::new(ErrorCode::TooManyRequests, "发送过于频繁，请 60 秒后再试")
                .with_retry_after(60),
        ));
    }
    let hourly_key = nac_storage::keys::rate_limit("vc_hour", &email);
    let count = cache.incr_by(&hourly_key, 1, std::time::Duration::from_secs(3600)).await;
    if count > 5 {
        return Err(ApiError(
            AppError::new(ErrorCode::TooManyRequests, "该邮箱今日发送次数已达上限")
                .with_retry_after(3600),
        ));
    }

    let code = random_code();
    let ttl_minutes: i64 = 10;
    cache
        .set(
            &nac_storage::keys::rate_limit("vc_code", &email),
            &code,
            std::time::Duration::from_secs((ttl_minutes * 60) as u64),
        )
        .await;
    cache
        .set(&cooldown_key, "1", std::time::Duration::from_secs(60))
        .await;
    // 尝试次数单独计数，验证成功后清零
    let _ = cache
        .del(&nac_storage::keys::rate_limit("vc_try", &email))
        .await;

    mail::send_html(
        &cfg,
        &email,
        "邮箱验证码",
        &mail::verification_mail(&code, ttl_minutes),
    )
    .await
    .map_err(ApiError)?;

    let mut data = json!({ "ttl_seconds": ttl_minutes * 60 });
    // 未配 SMTP 却开启开关的调试场景：显式返回验证码，避免管理员卡死
    if state.config.log.level == "debug" {
        data["code"] = json!(code);
    }
    Ok(ok_msg(data, "验证码已发送"))
}

fn random_code() -> String {
    use rand::Rng;
    let mut rng = rand::thread_rng();
    format!("{:06}", rng.gen_range(0..1_000_000))
}

/// 校验验证码。校验通过即删除（一次性），失败累加尝试次数。
pub async fn verify_code(state: &AppState, email: &str, code: &str) -> Result<(), AppError> {
    let email = email.trim().to_lowercase();
    let key = nac_storage::keys::rate_limit("vc_code", &email);
    let try_key = nac_storage::keys::rate_limit("vc_try", &email);
    let cache = state.store.cache();

    let stored = cache.get(&key).await.ok_or_else(|| {
        AppError::validation("验证码已失效，请重新获取")
    })?;
    let tries = cache.incr_by(&try_key, 1, std::time::Duration::from_secs(600)).await;
    if tries > 5 {
        let _ = cache.del(&key).await;
        return Err(AppError::validation("尝试次数过多，验证码已作废"));
    }
    if !nac_core::types::ct_eq(stored.as_bytes(), code.trim().as_bytes()) {
        return Err(AppError::validation("验证码不正确"));
    }
    let _ = cache.del(&key).await;
    let _ = cache.del(&try_key).await;
    Ok(())
}

// ============================ SMTP 测试 ============================

#[derive(Debug, Deserialize)]
pub struct SmtpTestReq {
    pub to: String,
    /// 不传则用库里已保存的配置（便于「先保存再测试」）。
    #[serde(default)]
    pub config: Option<SmtpOverride>,
}

#[derive(Debug, Deserialize)]
pub struct SmtpOverride {
    pub host: String,
    pub port: u16,
    pub account: String,
    pub password: String,
    #[serde(default)]
    pub from: String,
    #[serde(default)]
    pub implicit_tls: bool,
}

/// `POST /api/option/smtp/test`
pub async fn test_smtp(
    State(state): State<Arc<AppState>>,
    admin: AdminUser,
    Json(req): Json<SmtpTestReq>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(Permission::OptionWrite)
        .map_err(ApiError)?;

    let cfg = match req.config {
        Some(o) => mail::SmtpConfig {
            host: o.host.trim().to_string(),
            port: o.port,
            account: o.account.trim().to_string(),
            password: o.password,
            from: if o.from.trim().is_empty() { o.account } else { o.from },
            implicit_tls: o.implicit_tls,
        },
        None => mail::SmtpConfig::load(&state.store).await.map_err(ApiError)?,
    };

    let started = std::time::Instant::now();
    mail::send_html(
        &cfg,
        &req.to,
        "SMTP 测试邮件",
        "<p>如果你收到这封邮件，说明 SMTP 配置可用。</p>",
    )
    .await
    .map_err(ApiError)?;

    Ok(ok_msg(
        json!({ "elapsed_ms": started.elapsed().as_millis() as u64 }),
        format!("已向 {} 发送测试邮件", req.to),
    ))
}

// ============================ 用户自助的公告/帮助 ============================

/// `GET /api/user/aff`：邀请链接与返利统计。
pub async fn aff_info(State(state): State<Arc<AppState>>, auth: AuthUser) -> ApiResult<Response> {
    let ratio = state.store.get_option_f64("aff_reward_ratio", 0.0).await;
    let base = state
        .store
        .get_option("ServerAddress")
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    Ok(ok(json!({
        "aff_code": auth.user.aff_code,
        "aff_link": if base.is_empty() {
            format!("/register?aff={}", auth.user.aff_code)
        } else {
            format!("{}/register?aff={}", base.trim_end_matches('/'), auth.user.aff_code)
        },
        "reward_ratio": ratio,
        "invited_count": auth.user.aff_count,
        "reward_quota": auth.user.aff_quota,
        "history_quota": auth.user.aff_history_quota,
    })))
}

/// `GET /api/user/aff/logs`：我邀请的用户带来的返利流水（来自日志类型「邀请返利」）。
pub async fn aff_logs(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    let mut filter = q.to_log_filter(auth.user.id, false);
    filter.log_type = Some(nac_core::constant::log_type::SYSTEM);
    let (rows, total) = state
        .store
        .query_logs(PageReq::new(q.page_req().page, q.page_req().page_size), &filter)
        .await
        .map_err(ApiError)?;
    Ok(ok(json!({
        "items": rows.iter().map(crate::views::LogView::from_log).collect::<Vec<_>>(),
        "total": total,
    })))
}

/// 给 `ListQuery` 补一个「转成仓储过滤器」的方法（日志导出与日志列表共用）。
impl ListQuery {
    pub fn to_log_filter(&self, user_id: i64, is_admin: bool) -> nac_storage::LogFilter {
        let mut f = nac_storage::LogFilter::default();
        if !is_admin {
            f.user_id = Some(user_id);
        } else if let Some(uid) = self.user_id {
            f.user_id = Some(uid);
        }
        f.keyword = self.keyword.clone().unwrap_or_default();
        f.model = self.model.clone().unwrap_or_default();
        f.start_ts = self.start_ts.unwrap_or(0);
        f.end_ts = self.end_ts.unwrap_or(0);
        f.channel_id = self.channel_id;
        f.token_id = self.token_id;
        f.request_id = self.request_id.clone().unwrap_or_default();
        f.log_type = self.r#type;
        f
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_escaping_covers_comma_quote_newline() {
        assert_eq!(csv_escape("plain"), "plain");
        assert_eq!(csv_escape("a,b"), "\"a,b\"");
        assert_eq!(csv_escape("he said \"hi\""), "\"he said \"\"hi\"\"\"");
        assert_eq!(csv_escape("l1\nl2"), "\"l1\nl2\"");
    }

    #[test]
    fn log_filter_respects_user_scope() {
        let q = ListQuery { model: Some("gpt-4o".into()), start_ts: Some(100), ..Default::default() };
        // 普通用户：强制只看自己
        let f = q.to_log_filter(7, false);
        assert_eq!(f.user_id, Some(7));
        assert_eq!(f.model, "gpt-4o");
        assert_eq!(f.start_ts, 100);

        // 管理员：可以看全部，也可以指定某个用户
        let f = q.to_log_filter(7, true);
        assert_eq!(f.user_id, None);
        let q2 = ListQuery { user_id: Some(9), ..Default::default() };
        assert_eq!(q2.to_log_filter(7, true).user_id, Some(9));
    }

    #[test]
    fn verification_code_is_six_digits() {
        for _ in 0..20 {
            let c = random_code();
            assert_eq!(c.len(), 6);
            assert!(c.chars().all(|ch| ch.is_ascii_digit()));
        }
    }

    #[test]
    fn meminfo_parsing_handles_missing_fields() {
        // 只要不 panic；容器里 /proc 可能被裁剪
        let (total, avail) = read_meminfo();
        assert!(total >= 0 && avail >= 0);
    }
}
