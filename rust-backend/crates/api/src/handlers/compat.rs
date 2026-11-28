//! 兼容层：原版前端调用、但属于「聚合展示」而非「业务写入」的端点。
//!
//! 为什么单独一个模块而不是散进 admin/resource：
//!
//! 这些端点的共同点是**形状由前端图表决定**，逻辑很薄（多数是一次聚合查询
//! 或一次选项读取），放进 admin.rs 会把那个文件里「真正的管理动作」淹没。
//! 放在一起也能一眼看出「前端还需要哪些我们还没做的能力」——返回空数组的
//! 那几处就是待办清单，注释里写清了缺的是什么子系统。
//!
//! 返回空数据不等于偷懒：前端图表在数组为空时渲染的是「暂无数据」占位，
//! 页面结构、布局、交互全部正常。等对应子系统落地，只需替换函数体。

use std::sync::Arc;

use axum::extract::{Path, Query, State};
use axum::Json;
use axum::response::Response;
use serde::Deserialize;
use serde_json::json;

use nac_core::types::now_ts;

use crate::handlers::resource::ListQuery;
use crate::respond::{ok, ApiError, ApiResult};
use crate::state::{AppState, AuthUser};

// ---------------------------------------------------------------- 消费数据

#[derive(Debug, Deserialize)]
pub struct DataQuery {
    #[serde(default)]
    pub start_timestamp: Option<i64>,
    #[serde(default)]
    pub end_timestamp: Option<i64>,
    /// `hour` / `day`，前端按视角切换粒度。
    #[serde(default)]
    pub default_time: Option<String>,
    #[serde(default)]
    pub username: Option<String>,
}

impl DataQuery {
    fn range(&self) -> (i64, i64) {
        let end = self.end_timestamp.unwrap_or_else(now_ts);
        // 缺省的 start 取 7 天：概览页默认视图就是周。
        let start = self.start_timestamp.unwrap_or(end - 7 * 86_400);
        (start.min(end), end)
    }

    fn bucket_secs(&self) -> i64 {
        // `hour` 粒度看一天以内的曲线，`day` 看更长的。桶太细会让点数爆炸
        // （7 天按小时是 168 个点 × 模型数），所以按时间跨度自适应上限。
        let (s, e) = self.range();
        let span = (e - s).max(1);
        match self.default_time.as_deref() {
            Some("hour") if span <= 2 * 86_400 => 3_600,
            Some("hour") => 86_400,
            _ => 86_400,
        }
    }
}

/// `GET /api/data/self`：当前用户的消费曲线。
pub async fn data_self(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(q): Query<DataQuery>,
) -> ApiResult<Response> {
    let (start, end) = q.range();
    let filter = nac_storage::LogFilter {
        start_ts: start,
        end_ts: end,
        user_id: Some(auth.user.id),
        ..Default::default()
    };
    let rows = state
        .store
        .log_bucket_by_model(&filter, q.bucket_secs())
        .await
        .map_err(ApiError)?;
    Ok(ok(quota_points(&rows, Some(&auth.user.username))))
}

/// `GET /api/data`：全站消费曲线（管理员视角）。
pub async fn data_all(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(q): Query<DataQuery>,
) -> ApiResult<Response> {
    // 非管理员只能看自己的 —— 否则任何登录用户都能推断出全站营收。
    if !auth.is_admin() {
        return data_self(State(state), auth, Query(q)).await;
    }
    let (start, end) = q.range();
    let filter = nac_storage::LogFilter {
        start_ts: start,
        end_ts: end,
        ..Default::default()
    };
    let rows = state
        .store
        .log_bucket_by_model(&filter, q.bucket_secs())
        .await
        .map_err(ApiError)?;
    Ok(ok(quota_points(&rows, None)))
}

type BucketRow = (i64, String, i64, i64, i64, i64);

/// 把聚合行转成前端的 `QuotaDataItem[]`。
///
/// `token_used` 用 prompt+completion 之和：前端只展示「总 token 趋势」，
/// 拆开是模型分析页的事，那里有单独的接口。
fn quota_points(rows: &[BucketRow], username: Option<&str>) -> Vec<serde_json::Value> {
    rows.iter()
        .map(|(ts, model, count, quota, pt, ct)| {
            json!({
                "created_at": ts,
                "model_name": model,
                "username": username.unwrap_or(""),
                "count": count,
                "quota": quota,
                "token_used": pt + ct,
            })
        })
        .collect()
}

/// `GET /api/data/perf-metrics/summary`：概览页的性能卡片。
///
/// 原版这里读的是「请求耗时/成功率」的滚动统计表。我们的中继在落日志时
/// 已经记了 `use_time`，但还没有按模型做 P95 聚合的物化视图——那是观测面
/// 的活（阶段 8）。在它落地前返回空集合，前端会显示「暂无数据」而不是崩。
pub async fn perf_metrics_summary(State(_state): State<Arc<AppState>>) -> ApiResult<Response> {
    // 注意：`data` 不能是 null。前端解构 `data.models` 时不做空值保护，
    // 返回 null 会让整页进错误边界（实测崩溃点在 `PerformanceHealthPanel` 的 useMemo）。
    Ok(ok(json!({
        "models": Vec::<serde_json::Value>::new(),
        "summary": null,
        "window_start": 0,
        "window_end": 0,
        "recent_success_series": json!({}),
    })))
}

/// `GET /api/uptime/status`：外部探针（Uptime Kuma 之类）的站点可用性。
///
/// 这依赖一个**外部服务**的 API Key，不是本项目能自产的。未配置时返回空数组，
/// 前端整块面板自动隐藏（它按 `groups.length === 0` 判断是否渲染）。
pub async fn uptime_status(State(_state): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(ok(Vec::<serde_json::Value>::new()))
}

// ---------------------------------------------------------------- 用户可用资源

/// `GET /api/user/models`：当前用户可用的模型名列表。
///
/// 与 `/api/models` 的区别：那个是**价目表**（含价格、描述、端点），
/// 这个是**下拉框选项**，只要名字。
pub async fn user_models(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> ApiResult<Response> {
    let models = state.store.list_models("").await.map_err(ApiError)?;
    let groups = state.store.list_groups().await.map_err(ApiError)?;
    // 用户所属分组若限制了模型白名单，只返回白名单内的
    let allowed: Option<Vec<String>> = groups
        .iter()
        .find(|g| g.group_name == auth.user.group)
        .map(|g| {
            g.models
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .filter(|v: &Vec<String>| !v.is_empty());

    let names: Vec<String> = models
        .iter()
        .map(|m| m.model_name.clone())
        .filter(|n| match &allowed {
            Some(list) => list.contains(n),
            None => true,
        })
        .collect();
    Ok(ok(names))
}

/// `GET /api/user/self/groups`：当前用户可用的分组（含倍率与描述）。
pub async fn user_self_groups(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> ApiResult<Response> {
    let groups = state.store.list_groups().await.map_err(ApiError)?;
    let mut out = serde_json::Map::new();
    for g in groups {
        let usable = auth.is_admin() || g.group_name == auth.user.group;
        if !usable {
            continue;
        }
        out.insert(
            g.group_name.clone(),
            json!({ "desc": g.description, "ratio": g.ratio }),
        );
    }
    // 用户自己的分组必须在里面，否则前端下拉框会显示空值
    if !out.contains_key(&auth.user.group) {
        out.insert(
            auth.user.group.clone(),
            json!({ "desc": "", "ratio": 1.0 }),
        );
    }
    Ok(ok(out))
}

/// `GET /api/models/`：模型价目表（管理端编辑器用）。
/// 与 `/api/models` 同源，只是前端用了尾斜杠；规范化层已抹平差异，这里做别名。
pub async fn models_alias(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    crate::handlers::resource::list_models(State(state), Query(q)).await
}

/// `GET /api/vendors/`：模型厂商列表（分页）。
pub async fn vendors(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    let (items, total) = state
        .store
        .list_vendors(q.page_req())
        .await
        .map_err(ApiError)?;
    Ok(ok(json!({
        "items": items.iter().map(|v| json!({
            "id": v.id,
            "name": v.name,
            "description": v.description,
            "icon": v.icon,
        })).collect::<Vec<_>>(),
        "total": total,
        "page": q.page_req().page,
        "page_size": q.page_req().page_size,
    })))
}

// ---------------------------------------------------------------- 定价与排行

/// `GET /api/pricing`：公开价目页。未登录也能看（这是获客页）。
pub async fn pricing(State(state): State<Arc<AppState>>) -> ApiResult<Response> {
    let models = state.store.list_models("").await.map_err(ApiError)?;
    let groups = state.store.list_groups().await.map_err(ApiError)?;
    let prices = state.billing.prices();

    let list: Vec<serde_json::Value> = models
        .iter()
        .map(|m| {
            let (input, output) = prices.usd_per_million(&m.model_name).unwrap_or((0.0, 0.0));
            json!({
                "model_name": m.model_name,
                // `quota_type`：0 = 按 token 计费，1 = 按次计费。
                // 前端用这个值决定价目表显示「$/M tokens」还是「$/次」。
                "quota_type": if m.by_times > 0 { 1 } else { 0 },
                "model_ratio": m.ratio,
                "completion_ratio": m.completion_ratio,
                "enable_groups": m.groups,
                "supported_endpoint_types": Vec::<String>::new(),
                "input_price": input,
                "output_price": output,
            })
        })
        .collect();

    let mut group_ratio = serde_json::Map::new();
    let mut usable_group = serde_json::Map::new();
    for g in &groups {
        group_ratio.insert(g.group_name.clone(), json!(g.ratio));
        usable_group.insert(
            g.group_name.clone(),
            json!({ "desc": g.description, "ratio": g.ratio }),
        );
    }

    Ok(ok(json!({
        "data": list,
        "vendors": Vec::<serde_json::Value>::new(),
        "group_ratio": group_ratio,
        "usable_group": usable_group,
        "supported_endpoint": json!({}),
        "auto_groups": Vec::<String>::new(),
    })))
}

/// `GET /api/rankings`：模型/厂商用量排行。
///
/// 数据源就是 `logs` 表 —— 按窗口内的 token 数排序。原版还算了「排名变化」，
/// 那需要持久化上一周期的快照，等有了统计任务再补 `top_movers`/`top_droppers`。
pub async fn rankings(
    State(state): State<Arc<AppState>>,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    let days = q.page_size.unwrap_or(30).clamp(1, 365) as i64;
    let start = now_ts() - days * 86_400;
    let filter = nac_storage::LogFilter::with_range(start, 0);
    let by_model = state.store.log_by_model(&filter).await.map_err(ApiError)?;

    let models: Vec<serde_json::Value> = by_model
        .iter()
        .enumerate()
        .map(|(i, (name, count, quota))| {
            json!({
                "rank": i + 1,
                "model_name": name,
                "requests": count,
                "quota": quota,
                "tokens": 0,
            })
        })
        .collect();

    // `*_history` 是**对象**不是数组：`ModelHistorySeries` 有三个字段，
    // 前端的图表组件直接读 `history.points` / `history.models`，给 `[]`
    // 会抛「Cannot read properties of undefined (reading 'map')」。
    Ok(ok(json!({
        "models": models,
        "vendors": Vec::<serde_json::Value>::new(),
        "top_movers": Vec::<serde_json::Value>::new(),
        "top_droppers": Vec::<serde_json::Value>::new(),
        "models_history": {
            "points": Vec::<serde_json::Value>::new(),
            "models": Vec::<serde_json::Value>::new(),
            "buckets": 0,
        },
        "vendor_share_history": {
            "points": Vec::<serde_json::Value>::new(),
            "vendors": Vec::<serde_json::Value>::new(),
            "buckets": 0,
        },
    })))
}

// ---------------------------------------------------------------- 渠道辅助

/// `GET /api/channel/ops`：渠道列表页顶部的运行参数徽标。
///
/// 前端只用它显示「最大重试次数」以及「自动禁用策略来自配置还是手动」，
/// 所以这里返回的是**运行时生效值**而不是选项全集 —— 用户看到的应当是
/// 当前真正在用的数字，不是可填范围。
pub async fn channel_ops(State(state): State<Arc<AppState>>) -> ApiResult<Response> {
    let retry_times = state
        .store
        .get_option("retry_times")
        .await
        .ok()
        .flatten()
        .and_then(|s| s.parse::<i64>().ok())
        .unwrap_or(state.config.relay.max_retries as i64);
    let automatic_disable = state
        .store
        .get_option("channel_auto_disable")
        .await
        .ok()
        .flatten()
        .map(|v| v == "true" || v == "1")
        .unwrap_or(true);
    Ok(ok(json!({
        "retry_times": retry_times,
        "request_policy": {
            "automatic_disable": automatic_disable,
            "source": "config",
        },
    })))
}

/// `GET /api/channel/models_enabled`：已启用渠道覆盖到的模型名。
pub async fn channel_models_enabled(State(state): State<Arc<AppState>>) -> ApiResult<Response> {
    let models = state
        .store
        .list_enabled_channel_models()
        .await
        .map_err(ApiError)?;
    Ok(ok(models))
}

// ---------------------------------------------------------------- 系统信息

/// `GET /api/system-info/sync`：多节点部署的同步视图。
///
/// 单实例部署下这就是「自己」—— 返回本进程的状态，前端的节点卡片会显示一台，
/// 而不是空白。多节点需要共享的注册表（阶段 9 的集群能力）。
pub async fn system_info_sync(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> ApiResult<Response> {
    auth.permissions(&state)
        .require(nac_auth::Permission::SystemRead)
        .map_err(ApiError)?;
    let stats = state.store.system_stats().await.map_err(ApiError)?;
    Ok(ok(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "engine": "rust",
        "uptime_secs": now_ts() - state.started_at,
        "nodes": [{
            "name": "local",
            "role": "root",
            "address": "local",
            "version": env!("CARGO_PKG_VERSION"),
            "uptime_secs": now_ts() - state.started_at,
            "stats": stats,
        }],
        "stats": stats,
    })))
}

/// `GET /api/system-info/instances`：节点实例列表。
pub async fn system_info_instances(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> ApiResult<Response> {
    auth.permissions(&state)
        .require(nac_auth::Permission::SystemRead)
        .map_err(ApiError)?;
    Ok(ok(json!([{
        "name": "local",
        "role": "root",
        "address": "local",
        "status": "online",
        "version": env!("CARGO_PKG_VERSION"),
        "uptime_secs": now_ts() - state.started_at,
    }])))
}

/// `GET /api/system-task/list`：后台任务（清理、统计、检查）的运行记录。
///
/// 调度器在阶段 8 落地。现在返回空列表，前端显示「暂无任务」而不是报错。
pub async fn system_task_list(State(_state): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(ok(Vec::<serde_json::Value>::new()))
}

// ---------------------------------------------------------------- 插件

/// `GET /api/plugin/task`：任务插件（厂商协议适配器）清单。
///
/// 原版把插件清单编进二进制（`plugins/embed.go`）。我们的插件从目录加载；
/// 页面（`/task-plugins`）读的字段是原版建模的形状（`meta.key`、
/// `runtime_status`…），所以交给管理器映射，而不是把内部摘要直接塞回去 ——
/// 字段名对不上时前端会在 `meta.key` 处整页崩掉。
pub async fn plugin_task(State(state): State<Arc<AppState>>) -> ApiResult<Response> {
    if let Some(m) = &state.plugin_manager {
        return Ok(ok(json!(m.task_descriptors())));
    }
    Ok(ok(json!(state.plugins.descriptors())))
}

/// `GET /api/plugin/task/{key}/versions`：插件版本记录。
pub async fn plugin_task_versions(
    State(state): State<Arc<AppState>>,
    Path(key): Path<String>,
) -> ApiResult<Response> {
    if let Some(m) = &state.plugin_manager {
        if let Some(v) = m.task_version(&key) {
            return Ok(ok(json!([v])));
        }
        return Err(ApiError(nac_core::error::AppError::not_found(format!(
            "插件不存在: {key}"
        ))));
    }
    Ok(ok(json!(Vec::<serde_json::Value>::new())))
}

/// 停用列表的持久化键。存 JSON 数组，与 `options` 表的其它键同表。
pub const PLUGIN_DISABLED_KEY: &str = "plugin_disabled";

/// `POST /api/plugin/task/{key}/status`：启用 / 停用插件。
///
/// 语义：
/// - **停用**：从运行时摘掉（Hook、UI 扩展、RPC 全部下线），目录保留，
///   管理页仍能看到它并把开关重新打开 —— 停用不是删除；
/// - **启用**：重建运行时实例；
/// - 状态写入 `options.plugin_disabled`，重启后保持。
pub async fn plugin_task_status(
    State(state): State<Arc<AppState>>,
    Path(key): Path<String>,
    body: Option<axum::Json<serde_json::Value>>,
) -> ApiResult<Response> {
    let Some(m) = &state.plugin_manager else {
        return Err(ApiError(nac_core::error::AppError::validation(
            "插件系统已关闭",
        )));
    };
    let enabled = body
        .and_then(|Json(v)| v.get("enabled").and_then(|e| e.as_bool()))
        .unwrap_or(true);
    if !m.set_enabled(&key, enabled) {
        return Err(ApiError(nac_core::error::AppError::not_found(format!(
            "插件不存在: {key}"
        ))));
    }
    // 持久化停用列表：不落库的话重启后「停用」会被 rescan 悄悄恢复
    let ids = m.disabled_ids();
    let item = nac_core::model::OptionItem {
        key: PLUGIN_DISABLED_KEY.to_string(),
        value: serde_json::to_string(&ids).unwrap_or_else(|_| "[]".into()),
    };
    state
        .store
        .set_options(&[item])
        .await
        .map_err(ApiError)?;
    tracing::info!(plugin = %key, enabled, "插件启停状态已更新");
    Ok(ok(json!({ "pricing_issues": null })))
}

/// `POST /api/plugin/task/{key}/activate`：切换激活版本。
///
/// 我们的插件每个目录只有一个版本，「激活」永远成功且无需改动。
pub async fn plugin_task_activate(
    State(_state): State<Arc<AppState>>,
    Path(_key): Path<String>,
) -> ApiResult<Response> {
    Ok(ok(json!({ "pricing_issues": null })))
}

/// `POST /api/plugin/task`：上传/安装插件（原版从 marketplace 拉取）。
///
/// 本版本插件按目录安装，不做 HTTP 上传 —— 明确告诉管理员正确的路径，
/// 而不是返回一个假成功让页面显示「已安装」。
pub async fn plugin_task_upload(State(_state): State<Arc<AppState>>) -> ApiResult<Response> {
    Err(ApiError(nac_core::error::AppError::validation(
        "本版本通过插件目录安装：把插件目录放入 plugins/ 后调用 POST /api/plugin/rescan",
    )))
}

/// `DELETE /api/plugin/task/{key}/versions/{version}`：删除某个版本。
///
/// 兼容旧前端：等价于**停用**（不是删除）。彻底删除请用
/// `DELETE /api/plugin/task/{key}`。
pub async fn plugin_task_delete_version(
    State(state): State<Arc<AppState>>,
    Path((key, _version)): Path<(String, String)>,
) -> ApiResult<Response> {
    if let Some(m) = &state.plugin_manager {
        let _ = m.set_enabled(&key, false);
    }
    Ok(ok(json!({ "pricing_issues": null })))
}

/// `DELETE /api/plugin/task/{key}`：**全量删除**插件 —— 从运行时摘除、
/// 清掉私有 KV、删除插件目录（含全部版本存档）。不可逆。
pub async fn plugin_task_delete(
    State(state): State<Arc<AppState>>,
    Path(key): Path<String>,
) -> ApiResult<Response> {
    let Some(m) = &state.plugin_manager else {
        return Err(ApiError(nac_core::error::AppError::not_found("插件系统已关闭")));
    };
    if !m.uninstall(&key).await {
        return Err(ApiError(nac_core::error::AppError::not_found(format!(
            "插件 {key} 不存在"
        ))));
    }
    Ok(ok(json!({ "deleted": true, "pricing_issues": null })))
}

/// 市场源的自定义部分存放在 options 表的这个键下（JSON 数组）。
const MARKETPLACE_SOURCES_OPTION: &str = "plugin_marketplace_sources";

/// 内置市场索引。主源走 jsDelivr CDN（企业级代理，国内直连可达），
/// 备用源为 GitHub 原始地址（海外环境使用）。
/// 内置源始终存在，用户删不掉（保存时会被过滤出来还原）。
const BUILTIN_MARKETPLACE_SOURCES: [(&str, &str); 2] = [
    (
        "ALONE 市场主源（jsDelivr）",
        "https://cdn.jsdelivr.net/gh/alone8199/new-api-plugins-market@main/index.json",
    ),
    (
        "ALONE 市场备用（GitHub）",
        "https://raw.githubusercontent.com/alone8199/new-api-plugins-market/main/index.json",
    ),
];

fn builtin_source_urls() -> Vec<String> {
    BUILTIN_MARKETPLACE_SOURCES
        .iter()
        .map(|(_, url)| url.to_string())
        .collect()
}

/// 读取管理员自定义的市场源；坏 JSON / 类型不符一律视为空列表，
/// 一个手滑写坏的配置不该让整个市场页打不开。
async fn custom_marketplace_sources(state: &AppState) -> Vec<serde_json::Value> {
    let raw = state
        .store
        .get_option(MARKETPLACE_SOURCES_OPTION)
        .await
        .unwrap_or(None);
    let Some(raw) = raw else {
        return Vec::new();
    };
    let Ok(items) = serde_json::from_str::<Vec<serde_json::Value>>(&raw) else {
        return Vec::new();
    };
    let builtin = builtin_source_urls();
    items
        .into_iter()
        .filter(|v| {
            let url = v.get("index_url").and_then(|u| u.as_str()).unwrap_or("");
            !url.trim().is_empty() && !builtin.iter().any(|b| b == url.trim())
        })
        .collect()
}

/// 完整市场源列表 = 内置（官方 + 社区）+ 自定义。
async fn all_marketplace_sources(state: &AppState) -> Vec<serde_json::Value> {
    let mut out: Vec<serde_json::Value> = BUILTIN_MARKETPLACE_SOURCES
        .iter()
        .map(|(name, url)| {
            json!({ "name": name, "index_url": url })
        })
        .collect();
    out.extend(custom_marketplace_sources(state).await);
    out
}

/// `GET /api/plugin/task/marketplace/sources`：市场源列表。
///
/// 前端按 `index_url` 分组渲染：内置官方两个 + 社区一个常驻，
/// 管理员添加的第三方源（存 options 表）追加在社区组。
pub async fn marketplace_sources(State(state): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(ok(json!(all_marketplace_sources(&state).await)))
}

/// `PUT /api/plugin/task/marketplace/sources`：整体保存市场源。
///
/// 前端对话框提交的是**完整列表**（内置 + 自定义）。内置源不可删，
/// 这里把与内置 URL 相同的行过滤掉后只持久化自定义部分——
/// GET 拼回去的列表与前端看到的严格一致。
pub async fn update_marketplace_sources(
    State(state): State<Arc<AppState>>,
    admin: crate::AdminUser,
    Json(body): Json<Vec<serde_json::Value>>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(nac_auth::Permission::OptionWrite)
        .map_err(ApiError)?;

    let builtin = builtin_source_urls();
    let mut custom: Vec<serde_json::Value> = Vec::new();
    for item in body {
        let url = item
            .get("index_url")
            .and_then(|u| u.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        let name = item
            .get("name")
            .and_then(|n| n.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if url.is_empty() || name.is_empty() {
            continue;
        }
        if builtin.iter().any(|b| b == &url) {
            continue;
        }
        custom.push(json!({ "name": name, "index_url": url }));
    }

    state
        .store
        .set_options(&[nac_core::model::OptionItem {
            key: MARKETPLACE_SOURCES_OPTION.to_string(),
            value: serde_json::to_string(&custom).unwrap_or_else(|_| "[]".into()),
        }])
        .await
        .map_err(ApiError)?;

    Ok(ok(json!(all_marketplace_sources(&state).await)))
}

/// `GET /api/plugin/task/{key}`：单个插件详情（概览 / 源码 / 版本对比）。
pub async fn plugin_task_detail(
    State(state): State<Arc<AppState>>,
    Path(key): Path<String>,
) -> ApiResult<Response> {
    if let Some(m) = &state.plugin_manager {
        if let Some(detail) = m.task_detail(&key) {
            return Ok(ok(detail));
        }
        return Err(ApiError(nac_core::error::AppError::not_found(format!(
            "插件不存在: {key}"
        ))));
    }
    Err(ApiError(nac_core::error::AppError::not_found(
        "插件系统已关闭",
    )))
}

/// `POST /api/plugin/task/{key}/dryrun`：请求处理插件的试运行。
///
/// QuickJS 插件没有注册 dry-run 协议，直接拒绝并说明原因。
pub async fn plugin_task_dryrun(State(_state): State<Arc<AppState>>) -> ApiResult<Response> {
    Err(ApiError(nac_core::error::AppError::validation(
        "该插件类型不支持试运行",
    )))
}

/// `GET /api/task_plugin_options`：任务插件暴露的配置项。
pub async fn task_plugin_options(State(state): State<Arc<AppState>>) -> ApiResult<Response> {
    // 形状必须与原版一致：`data` 是一个**扁平数组**，前端直接 `.filter(...)`。
    // 之前返回 `{ plugins, options }` 对象，前端对对象调 filter 直接抛类型错误，
    // 于是在渠道弹窗里表现为「加载插件失败」——明明接口是 200。
    let mut out = Vec::new();
    for d in state.plugins.descriptors() {
        // 停用的插件不能被渠道绑定：它此刻没有运行时，绑定只会让请求失败。
        if d.get("enabled").and_then(|v| v.as_bool()) == Some(false) {
            continue;
        }
        let meta = d.get("meta").cloned().unwrap_or_default();
        let flag = |k: &str| d.get(k).and_then(serde_json::Value::as_bool).unwrap_or(false);
        // 一个插件至少要能承担一件与渠道有关的事（提交任务、转发、登录取凭证、
        // 刷新凭证、处理请求），否则它只是纯 UI 插件，不该出现在绑定下拉里。
        let bindable = flag("task") || flag("provider") || flag("login") || flag("refresh")
            || flag("transform");
        if !bindable {
            continue;
        }
        out.push(json!({
            "key": meta.get("key").cloned().unwrap_or_default(),
            "name": meta.get("name").cloned().unwrap_or_default(),
            "name_i18n": meta.get("name").cloned().unwrap_or_default(),
            "description": meta.get("description").cloned().unwrap_or_default(),
            "icon": meta.get("icon").cloned().unwrap_or_default(),
            "hasIcon": d.get("has_icon").and_then(serde_json::Value::as_bool).unwrap_or(false),
            "website": meta.get("website").cloned().unwrap_or_default(),
            "baseUrl": serde_json::Value::Null,
            // QuickJS 插件不写死模型清单：模型由渠道配置决定，这里给空数组
            // 而不是 null，前端 `option.models.map` 才不会炸。
            "models": Vec::<String>::new(),
            "channelTypes": meta.get("channelTypes").cloned().unwrap_or(serde_json::Value::Null),
            "upstreams": serde_json::Value::Null,
            "task": flag("task"),
            "provider": flag("provider"),
            "login": flag("login"),
            "refresh": flag("refresh"),
            "transform": flag("transform"),
            "stages": json!(["request"]).as_array().cloned().unwrap_or_default(),
            "optional": false,
            "configSchema": serde_json::Value::Null,
            "sortPriority": 100,
        }));
    }
    Ok(ok(out))
}

/// `GET /api/request_plugin/instances`：请求钩子插件的运行实例。
pub async fn request_plugin_instances(State(state): State<Arc<AppState>>) -> ApiResult<Response> {
    // 前端读的是 `data.instances`，直接给数组会让页面读到 undefined 而永远空着。
    Ok(ok(json!({ "instances": state.plugins.instances() })))
}

// ---------------------------------------------------------------- 订阅

/// `GET /api/subscription/plans`：订阅套餐（用户可见）。
///
/// 订阅计费是独立子系统。未接入时返回空数组 —— 钱包页的「订阅」卡片会自动
/// 隐藏而不是显示一个点了没反应的按钮。
pub async fn subscription_plans(State(_state): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(ok(Vec::<serde_json::Value>::new()))
}

/// `GET /api/subscription/self`：当前用户的订阅状态。
pub async fn subscription_self(State(_state): State<Arc<AppState>>) -> ApiResult<Response> {
    // 形状必须完整：前端 `SelfSubscriptionData` 直接读 `subscriptions.map(...)`，
    // null 会让订阅卡进错误边界。空数组表示「没有任何订阅」，语义正确。
    Ok(ok(json!({
        "billing_preference": "balance",
        "subscriptions": Vec::<serde_json::Value>::new(),
        "all_subscriptions": Vec::<serde_json::Value>::new(),
    })))
}

/// `GET /api/subscription/admin/plans`：套餐管理（管理员）。
pub async fn subscription_admin_plans(State(_state): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(ok(Vec::<serde_json::Value>::new()))
}

// ---------------------------------------------------------------- 钱包

/// `GET /api/user/topup/info`：充值面额与支付方式配置。
pub async fn topup_info(State(state): State<Arc<AppState>>) -> ApiResult<Response> {
    let amount_options: Vec<i64> = state
        .store
        .get_option("topup_amount_options")
        .await
        .ok()
        .flatten()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| vec![10, 50, 100, 200, 500]);

    Ok(ok(json!({
        // 在线支付依赖支付渠道配置（Stripe/易支付）。都没配时前端只显示兑换码。
        "enable_online_topup": false,
        "enable_stripe_topup": false,
        "enable_creem_topup": false,
        "pay_methods": Vec::<serde_json::Value>::new(),
        "min_topup": 1,
        "stripe_min_topup": 1,
        "amount_options": amount_options,
        "discount": json!({}),
        "topup_link": "",
    })))
}

// ---------------------------------------------------------------- 鉴权目录

/// `GET /api/authz/catalog`：权限点目录 + 角色基线。
///
/// 前端用户编辑抽屉的「权限」多选组用它渲染。数据源是 `nac-auth` 的
/// `Permission` 枚举 —— 单一真相，新增权限点不用改这里。
pub async fn authz_catalog(State(_state): State<Arc<AppState>>) -> ApiResult<Response> {
    let resources: Vec<serde_json::Value> = nac_auth::Permission::catalog()
        .into_iter()
        .map(|(resource, actions)| json!({ "resource": resource, "actions": actions }))
        .collect();
    Ok(ok(json!({
        "resources": resources,
        "roles": [
            { "id": 1, "name": "普通用户", "permissions": [] },
            { "id": 10, "name": "管理员", "permissions": ["*"] },
            { "id": 100, "name": "超级管理员", "permissions": ["*"] },
        ],
    })))
}

// ---------------------------------------------------------------- 模型定价

/// `GET /api/option/model_pricing/issues`：价目表的校验问题清单。
///
/// 前端在模型设置页顶部用红色横幅列出「哪些模型缺价格」。缺价模型会导致
/// 计费按 0 走，是个真问题，所以这里做真实校验而不是返回空。
pub async fn model_pricing_issues(State(state): State<Arc<AppState>>) -> ApiResult<Response> {
    let models = state.store.list_models("").await.map_err(ApiError)?;
    let prices = state.billing.prices();
    let issues: Vec<serde_json::Value> = models
        .iter()
        .filter(|m| prices.usd_per_million(&m.model_name).is_none())
        .map(|m| {
            json!({
                "model_name": m.model_name,
                "level": "warning",
                "message": "未配置价格，调用将按 0 计费",
            })
        })
        .collect();
    Ok(ok(issues))
}

/// `GET /api/log` 与 `GET /api/log/`：日志列表。
///
/// 原版一个端点按角色分流（普通用户只能拿到自己的）。拆成两个 handler
/// 会让前端要判断角色，所以这里统一入口内部分流。
pub async fn logs(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    if auth.is_admin() {
        crate::handlers::resource::list_all_logs(State(state), auth, Query(q)).await
    } else {
        crate::handlers::resource::list_own_logs(State(state), auth, Query(q)).await
    }
}

/// `GET /api/log/stat` 与 `GET /api/log/self/stat`：日志汇总。
pub async fn log_stat(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    crate::handlers::resource::own_log_stat(State(state), auth, Query(q)).await
}

/// `GET /api/audit`：审计日志（尾斜杠别名）。
pub async fn audit(
    State(state): State<Arc<AppState>>,
    admin: crate::AdminUser,
    Query(q): Query<ListQuery>,
) -> ApiResult<Response> {
    crate::handlers::admin::list_audit(State(state), admin, Query(q)).await
}

/// `GET /api/token/{id}` 之外的单条查询；前端编辑令牌时会取一次。
pub async fn token_detail(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    Path(id): Path<i64>,
) -> ApiResult<Response> {
    let t = state
        .store
        .find_token_by_id(id)
        .await
        .map_err(ApiError)?
        .ok_or_else(|| ApiError(nac_core::error::AppError::not_found("令牌不存在")))?;
    if t.user_id != auth.user.id && !auth.is_admin() {
        return Err(ApiError(nac_core::error::AppError::forbidden(
            "无权查看该令牌",
        )));
    }
    Ok(ok(crate::views::TokenView::from_token(&t, false)))
}

/// `GET /api/channel/default_base_urls`：各渠道类型的默认上游地址。
///
/// 前端「新建渠道」时切类型会自动填入，省掉用户查文档。返回
/// `{ "<type_id>": "<url>" }`，缺省的类型由前端留空让用户自己填。
pub async fn channel_default_base_urls(State(_state): State<Arc<AppState>>) -> ApiResult<Response> {
    use nac_core::constant::channel_type as ct;
    let mut m = serde_json::Map::new();
    for (id, url) in [
        (ct::OPENAI, "https://api.openai.com"),
        (ct::AZURE, "https://{resource}.openai.azure.com"),
        (ct::ANTHROPIC, "https://api.anthropic.com"),
        (ct::GEMINI, "https://generativelanguage.googleapis.com"),
        (ct::DEEPSEEK, "https://api.deepseek.com"),
        (ct::MOONSHOT, "https://api.moonshot.cn"),
        (ct::ZHIPU, "https://open.bigmodel.cn"),
        (ct::ALI, "https://dashscope.aliyuncs.com"),
        (ct::BAIDU, "https://aip.baidubce.com"),
        (ct::TENCENT, "https://hunyuan.tencentcloudapi.com"),
        (ct::XUNFEI, "https://spark-api-open.xf-yun.com"),
        (ct::SILICON_FLOW, "https://api.siliconflow.cn"),
        (ct::OPENROUTER, "https://openrouter.ai/api"),
        (ct::MISTRAL, "https://api.mistral.ai"),
        (ct::COHERE, "https://api.cohere.ai"),
        (ct::MINIMAX, "https://api.minimax.chat"),
        (ct::OLLAMA, "http://localhost:11434"),
        (ct::VERTEX_AI, "https://{location}-aiplatform.googleapis.com"),
        (ct::AWS, "https://bedrock-runtime.{region}.amazonaws.com"),
    ] {
        m.insert(id.to_string(), json!(url));
    }
    Ok(ok(m))
}

// ---------------------------------------------------------------- 账号安全

/// 请求体：金额换算只需要一个数字。
#[derive(Debug, Deserialize)]
pub struct AmountReq {
    pub amount: f64,
}

/// `POST /api/user/amount`：按充值金额反算到账额度。
///
/// 前端在「在线充值」页输入金额后实时显示「可得 $X 额度」，所以这个接口
/// 必须跟着 `quota_per_unit` 与当前分组倍率走，不能写死 500000。
pub async fn calc_amount(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    axum::Json(req): axum::Json<AmountReq>,
) -> ApiResult<Response> {
    if req.amount <= 0.0 {
        return Err(ApiError(nac_core::error::AppError::validation(
            "充值金额必须大于 0",
        )));
    }
    let per_unit = state.billing.quota_per_unit();
    let ratio = state
        .store
        .list_groups()
        .await
        .map_err(ApiError)?
        .into_iter()
        .find(|g| g.group_name == auth.user.group)
        .map(|g| g.ratio)
        .unwrap_or(1.0);
    let quota = req.amount * per_unit * ratio;
    // 返回字符串：`AmountResponse` 的定义就是 `ApiResponse<string>`，
    // 前端直接用 `data` 渲染，给数字也没问题但保持契约一致。
    Ok(ok(quota.round().to_string()))
}

/// `GET /api/user/access_tokens`：长期访问令牌列表。
///
/// 与 `tokens` 表（`sk-` 中继令牌）是两回事：这里是**调管理 API 的凭证**，
/// 带 scope 限制。当前实现还没有 scope 授权体系，返回空列表 + 保留
/// `legacy` 字段让前端走旧令牌入口。
pub async fn access_tokens(State(_state): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(ok(json!({
        "items": Vec::<serde_json::Value>::new(),
        "legacy": null,
    })))
}

/// `GET /api/user/access_tokens/catalog`：可授权的资源分组。
///
/// 从 `Permission` 派生，与 `/api/authz/catalog` 同源 —— 两处若各写一份，
/// 迟早出现「这里能勾、那里不认」。
pub async fn access_token_catalog(State(_state): State<Arc<AppState>>) -> ApiResult<Response> {
    let groups: Vec<serde_json::Value> = nac_auth::Permission::catalog()
        .into_iter()
        .map(|(resource, actions)| {
            json!({
                "group": if resource == "system" || resource == "plugin" { "system" } else { "personal" },
                "resources": [{
                    "resource": resource,
                    "actions": actions,
                }],
            })
        })
        .collect();
    Ok(ok(json!({
        "groups": groups,
        "max_tokens": 20,
        "default_expiry_days": 30,
    })))
}

/// `GET /api/user/access_tokens/scopes`：scope 资源标签。
pub async fn access_token_scopes(State(_state): State<Arc<AppState>>) -> ApiResult<Response> {
    let resources: Vec<serde_json::Value> = nac_auth::Permission::catalog()
        .into_iter()
        .map(|(resource, actions)| json!({ "resource": resource, "actions": actions }))
        .collect();
    Ok(ok(json!({ "resources": resources })))
}

/// `GET /api/user/2fa/status`：二次验证状态。
pub async fn two_fa_status(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> ApiResult<Response> {
    let (enabled, remaining) = state
        .store
        .two_fa_status(auth.user.id)
        .await
        .map_err(ApiError)?;
    Ok(ok(json!({
        "enabled": enabled,
        "locked": false,
        "backup_codes_remaining": remaining,
    })))
}

/// `GET /api/user/passkey`：通行密钥状态。
pub async fn passkey_status(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
) -> ApiResult<Response> {
    let count = state
        .store
        .passkey_count(auth.user.id)
        .await
        .map_err(ApiError)?;
    Ok(ok(json!({
        "enabled": count > 0,
        "count": count,
        "last_used_at": null,
        "backup_eligible": false,
        "backup_state": false,
    })))
}

// ---------------------------------------------------------------- 登录设备

/// 从请求头里的 access token 解出当前会话的 `sid`。
///
/// 不把 `sid` 塞进 `AuthUser`：它只被「设备列表」这类端点用到，
/// 为了两三个 handler 给整个鉴权链路多加一个字段不划算。
fn current_sid(state: &AppState, headers: &axum::http::HeaderMap) -> Option<String> {
    let raw = headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")?;
    state.jwt.verify(raw).ok().map(|c| c.sid)
}

/// `GET /api/user/sessions`：当前账号的登录设备列表。
pub async fn login_sessions(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    auth: AuthUser,
) -> ApiResult<Response> {
    let cur = current_sid(&state, &headers).unwrap_or_default();
    let rows = state
        .store
        .list_user_sessions(auth.user.id)
        .await
        .map_err(ApiError)?;
    Ok(ok(rows
        .into_iter()
        .map(|s| {
            json!({
                "sid": s.sid,
                "current": s.sid == cur,
                "login_method": s.login_method,
                "ip": s.ip,
                "user_agent": s.user_agent,
                "created_at": s.created_at,
                "last_active_at": s.last_active_at,
                "expires_at": s.expires_at,
            })
        })
        .collect::<Vec<_>>()))
}

/// `DELETE /api/user/sessions/{sid}`：踢掉指定设备。
pub async fn revoke_login_session(
    State(state): State<Arc<AppState>>,
    auth: AuthUser,
    axum::extract::Path(sid): axum::extract::Path<String>,
) -> ApiResult<Response> {
    let s = state
        .store
        .find_session_by_sid(&sid)
        .await
        .map_err(ApiError)?
        .ok_or_else(|| ApiError(nac_core::error::AppError::not_found("会话不存在")))?;
    // 只能踢自己的会话：否则任意登录用户都能按 sid 猜别人的登录态
    if s.user_id != auth.user.id {
        return Err(ApiError(nac_core::error::AppError::forbidden(
            "无权操作该会话",
        )));
    }
    state
        .store
        .revoke_session(&sid)
        .await
        .map_err(ApiError)?;
    Ok(ok(json!({})))
}

/// `POST /api/user/sessions/revoke-others`：退出其他所有设备。
pub async fn revoke_other_sessions(
    State(state): State<Arc<AppState>>,
    headers: axum::http::HeaderMap,
    auth: AuthUser,
) -> ApiResult<Response> {
    let cur = current_sid(&state, &headers).unwrap_or_default();
    let rows = state
        .store
        .list_user_sessions(auth.user.id)
        .await
        .map_err(ApiError)?;
    let mut revoked = 0;
    for s in rows {
        if s.sid != cur && state.store.revoke_session(&s.sid).await.is_ok() {
            revoked += 1;
        }
    }
    Ok(ok(json!({ "revoked": revoked })))
}

// ---------------------------------------------------------------- 请求策略

/// 请求策略设置的键前缀。用前缀而不是独立表：这些都是**配置项**，
/// 与 `/api/option` 同一套读写与热重载链路，单独建表反而要再写一遍缓存失效。
const POLICY_PREFIX: &str = "request_policy.";

/// `GET /api/option/request_policy`：限流/熔断/重试的策略配置。
///
/// 返回 `{options: {key: value}}`，前端把它整块喂进表单。
/// 没有配置过时返回空对象 —— 表单会用默认值渲染，而不是空白。
pub async fn get_request_policy(
    State(state): State<Arc<AppState>>,
    admin: crate::AdminUser,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(nac_auth::Permission::OptionRead)
        .map_err(ApiError)?;
    let items = state
        .store
        .options_with_prefix(POLICY_PREFIX)
        .await
        .map_err(ApiError)?;
    let mut options = serde_json::Map::new();
    for o in items {
        // 去掉前缀：前端表单的字段名不带命名空间
        let key = o.key.trim_start_matches(POLICY_PREFIX).to_string();
        options.insert(key, json!(o.value));
    }
    Ok(ok(json!({ "options": options })))
}

/// `PATCH /api/option/request_policy`：保存策略配置。
pub async fn save_request_policy(
    State(state): State<Arc<AppState>>,
    admin: crate::AdminUser,
    axum::Json(body): axum::Json<serde_json::Value>,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(nac_auth::Permission::OptionWrite)
        .map_err(ApiError)?;
    let obj = body
        .get("options")
        .and_then(|v| v.as_object())
        .ok_or_else(|| ApiError(nac_core::error::AppError::validation("options 必须是对象")))?;

    let items: Vec<nac_core::model::OptionItem> = obj
        .iter()
        .map(|(k, v)| nac_core::model::OptionItem {
            key: format!("{POLICY_PREFIX}{k}"),
            value: match v {
                serde_json::Value::String(s) => s.clone(),
                other => other.to_string(),
            },
        })
        .collect();
    if !items.is_empty() {
        state.store.set_options(&items).await.map_err(ApiError)?;
        crate::handlers::settings::reload_runtime_settings(&state).await;
    }
    Ok(ok(json!({ "options": obj })))
}

// ---------------------------------------------------------------- 渠道亲和缓存

/// `GET /api/option/channel_affinity_cache`：亲和缓存的占用统计。
///
/// 「渠道亲和」把同一会话的请求钉在同一渠道上（利用上游的 KV cache）。
/// 我们还没有这个特性，所以 `enabled: false` —— 前端会把整块卡片置灰并
/// 显示「未启用」，而不是显示一堆 0 让人以为缓存坏了。
pub async fn channel_affinity_cache(
    State(state): State<Arc<AppState>>,
    admin: crate::AdminUser,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(nac_auth::Permission::OptionRead)
        .map_err(ApiError)?;
    Ok(ok(json!({
        "enabled": false,
        "total": 0,
        "unknown": 0,
        "by_rule_name": json!({}),
        "cache_capacity": 0,
        "cache_algo": "",
    })))
}

/// `DELETE /api/option/channel_affinity_cache`：清空亲和缓存。
pub async fn clear_channel_affinity_cache(
    State(state): State<Arc<AppState>>,
    admin: crate::AdminUser,
) -> ApiResult<Response> {
    admin
        .0
        .permissions(&state)
        .require(nac_auth::Permission::OptionWrite)
        .map_err(ApiError)?;
    // 特性未启用时「清空」是幂等成功：界面上的按钮不该因为「没东西可清」而报错。
    Ok(ok(json!({})))
}

/// `GET /api/log/channel_affinity_usage_cache`：某条亲和规则的命中记录。
pub async fn channel_affinity_usage(State(_state): State<Arc<AppState>>) -> ApiResult<Response> {
    Ok(ok(json!({ "items": Vec::<serde_json::Value>::new() })))
}
