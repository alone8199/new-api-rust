//! Hook 契约：扩展点标识、上下文与返回语义。

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 全部扩展点。
///
/// 命名规则 `{阶段}.{时机}`，例如 `request.auth_after`。字符串是**插件清单里的契约**，
/// 一旦发布不可改名（改名需同步 bump `api_version` 并写迁移说明）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hook {
    // ---- 请求阶段 ----
    /// 入站请求已解析、尚未鉴权。可看原始 path/body/headers。
    RequestIngress,
    /// 鉴权前（可用来自定义鉴权方式）。
    RequestAuthBefore,
    /// 鉴权后（用户已知）。
    RequestAuthAfter,
    /// 令牌校验通过后（分组/模型白名单已确认）。
    RequestTokenValidated,
    /// 配额检查前（可改写预计消耗）。
    RequestQuotaCheckBefore,
    /// 请求体改写（可修改 messages/参数）。
    RequestBodyRewrite,
    /// 模型名映射（可把 `gpt-4` 映射成渠道专属名）。
    RequestModelMap,
    /// 渠道选择前（可替换整个路由算法）。
    RequestChannelSelectBefore,
    /// 渠道选择后（可调整候选顺序）。
    RequestChannelSelectAfter,
    /// 转发前（最后一次改写 URL/Header/Body）。
    RequestForwardBefore,
    /// 重试决策（可决定是否换渠道、是否放弃）。
    RequestRetryDecision,
    /// 限流 / 熔断 / 风控决策。
    RequestRateLimitDecision,

    // ---- 响应阶段 ----
    /// 响应头改写。
    ResponseHeaderRewrite,
    /// 非流式响应体改写。
    ResponseBodyRewrite,
    /// SSE 分片处理（每帧调用，必须极快）。
    ResponseSseChunk,
    /// 计费计算前（可改 token 数）。
    ResponseBillingBefore,
    /// 计费计算后（可改最终额度）。
    ResponseBillingAfter,
    /// 日志落库前（可注入自定义字段）。
    ResponseLogBefore,
    /// 响应出站前（最终改写）。
    ResponseOutbound,

    // ---- 系统阶段 ----
    /// 渠道健康检查（定时）。
    SystemChannelHealth,
    /// 注册定时任务。
    SystemCron,
    /// 后台 Worker。
    SystemWorker,
    /// 审计事件。
    SystemAudit,
    /// 注册自定义管理 API 路由。
    SystemAdminRoute,
    /// 插件数据表迁移。
    SystemMigration,
    /// 服务启动。
    SystemStartup,
    /// 服务停止。
    SystemShutdown,
}

impl Hook {
    pub const ALL: &'static [Hook] = &[
        Hook::RequestIngress,
        Hook::RequestAuthBefore,
        Hook::RequestAuthAfter,
        Hook::RequestTokenValidated,
        Hook::RequestQuotaCheckBefore,
        Hook::RequestBodyRewrite,
        Hook::RequestModelMap,
        Hook::RequestChannelSelectBefore,
        Hook::RequestChannelSelectAfter,
        Hook::RequestForwardBefore,
        Hook::RequestRetryDecision,
        Hook::RequestRateLimitDecision,
        Hook::ResponseHeaderRewrite,
        Hook::ResponseBodyRewrite,
        Hook::ResponseSseChunk,
        Hook::ResponseBillingBefore,
        Hook::ResponseBillingAfter,
        Hook::ResponseLogBefore,
        Hook::ResponseOutbound,
        Hook::SystemChannelHealth,
        Hook::SystemCron,
        Hook::SystemWorker,
        Hook::SystemAudit,
        Hook::SystemAdminRoute,
        Hook::SystemMigration,
        Hook::SystemStartup,
        Hook::SystemShutdown,
    ];

    /// 稳定标识。写入插件清单，不可随意变更。
    pub const fn as_str(self) -> &'static str {
        use Hook::*;
        match self {
            RequestIngress => "request.ingress",
            RequestAuthBefore => "request.auth_before",
            RequestAuthAfter => "request.auth_after",
            RequestTokenValidated => "request.token_validated",
            RequestQuotaCheckBefore => "request.quota_check_before",
            RequestBodyRewrite => "request.body_rewrite",
            RequestModelMap => "request.model_map",
            RequestChannelSelectBefore => "request.channel_select_before",
            RequestChannelSelectAfter => "request.channel_select_after",
            RequestForwardBefore => "request.forward_before",
            RequestRetryDecision => "request.retry_decision",
            RequestRateLimitDecision => "request.rate_limit_decision",
            ResponseHeaderRewrite => "response.header_rewrite",
            ResponseBodyRewrite => "response.body_rewrite",
            ResponseSseChunk => "response.sse_chunk",
            ResponseBillingBefore => "response.billing_before",
            ResponseBillingAfter => "response.billing_after",
            ResponseLogBefore => "response.log_before",
            ResponseOutbound => "response.outbound",
            SystemChannelHealth => "system.channel_health",
            SystemCron => "system.cron",
            SystemWorker => "system.worker",
            SystemAudit => "system.audit",
            SystemAdminRoute => "system.admin_route",
            SystemMigration => "system.migration",
            SystemStartup => "system.startup",
            SystemShutdown => "system.shutdown",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Hook::ALL.iter().copied().find(|h| h.as_str() == s)
    }

    /// 是否在转发热路径上。热路径 Hook 有更严格的耗时预算（单次 < 10ms），
    /// 且禁止执行阻塞操作。
    pub fn is_hot_path(self) -> bool {
        use Hook::*;
        matches!(
            self,
            RequestBodyRewrite
                | RequestModelMap
                | RequestChannelSelectBefore
                | RequestForwardBefore
                | ResponseSseChunk
                | ResponseBillingBefore
                | ResponseBillingAfter
                | ResponseLogBefore
        )
    }

    /// 是否允许短路（直接返回自定义响应，不再走上游）。
    pub fn allows_short_circuit(self) -> bool {
        use Hook::*;
        matches!(
            self,
            RequestIngress
                | RequestAuthBefore
                | RequestTokenValidated
                | RequestQuotaCheckBefore
                | RequestRateLimitDecision
        )
    }
}

/// Hook 上下文。用 JSON 值承载，保证插件侧无需理解 Rust 类型。
///
/// 为什么不用强类型：Hook 有 27 个、每个的字段集不同，强类型会导致
/// 27 个结构体 + 27 个转换函数，且插件（JS）本来就要走 JSON 序列化。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HookContext {
    /// 插件 ID（由宿主填充，插件侧只读）。
    #[serde(skip_serializing_if = "String::is_empty", default)]
    pub plugin_id: String,
    /// 请求 ID，用于串联日志。
    pub request_id: String,
    /// 用户 ID（未鉴权时为 0）。
    pub user_id: i64,
    /// 令牌 ID。
    pub token_id: i64,
    /// 渠道 ID（选择后才有值）。
    pub channel_id: i64,
    /// 模型名。
    pub model: String,
    /// 分组。
    pub group: String,
    /// 请求路径。
    pub path: String,
    /// 载荷。不同 Hook 的字段不同，见各 Hook 文档。
    #[serde(default)]
    pub data: Value,
}

impl HookContext {
    pub fn new(request_id: impl Into<String>) -> Self {
        Self {
            plugin_id: String::new(),
            request_id: request_id.into(),
            user_id: 0,
            token_id: 0,
            channel_id: 0,
            model: String::new(),
            group: String::new(),
            path: String::new(),
            data: Value::Null,
        }
    }

    pub fn with_data(mut self, data: Value) -> Self {
        self.data = data;
        self
    }
}

/// Hook 返回。
#[derive(Debug, Clone)]
pub enum HookOutcome {
    /// 继续，不修改任何东西。
    Continue,
    /// 继续，但用返回的 JSON 替换上下文 payload（body 改写等）。
    Modified(Value),
    /// 短路：直接返回该响应，不再转发上游。
    ShortCircuit(ShortCircuitResponse),
    /// 跳过：等价于 Continue，但会记录「插件拒绝处理」（用于统计）。
    Skip,
}

#[derive(Debug, Clone)]
pub struct ShortCircuitResponse {
    pub status: u16,
    pub body: Vec<u8>,
    pub content_type: String,
}

impl ShortCircuitResponse {
    pub fn json(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            body: body.into(),
            content_type: "application/json".into(),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum PluginError {
    #[error("插件 {plugin} 执行超时（{timeout_ms}ms）")]
    Timeout { plugin: String, timeout_ms: u64 },
    #[error("插件 {plugin} 超出内存上限（{limit_mb}MB）")]
    OutOfMemory { plugin: String, limit_mb: usize },
    #[error("插件 {plugin} 越权调用 {capability}")]
    CapabilityDenied { plugin: String, capability: String },
    #[error("插件 {plugin} 执行异常: {message}")]
    Runtime { plugin: String, message: String },
    #[error("未找到插件 {plugin}")]
    NotFound { plugin: String },
    #[error("插件清单非法: {0}")]
    InvalidManifest(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hook_strings_unique_and_stable() {
        let mut seen = std::collections::HashSet::new();
        for h in Hook::ALL {
            assert!(seen.insert(h.as_str()), "重复的 Hook 标识: {}", h.as_str());
        }
        assert_eq!(Hook::ALL.len(), 27);
        assert_eq!(Hook::RequestIngress.as_str(), "request.ingress");
        assert_eq!(Hook::ResponseSseChunk.as_str(), "response.sse_chunk");
    }

    #[test]
    fn parse_roundtrip() {
        for h in Hook::ALL {
            assert_eq!(Hook::parse(h.as_str()), Some(*h));
        }
        assert_eq!(Hook::parse("nope.nope"), None);
    }

    #[test]
    fn hot_path_classification() {
        assert!(Hook::ResponseSseChunk.is_hot_path());
        assert!(Hook::RequestBodyRewrite.is_hot_path());
        assert!(!Hook::SystemStartup.is_hot_path());
        assert!(!Hook::RequestAuthBefore.is_hot_path());
    }

    #[test]
    fn short_circuit_only_where_allowed() {
        assert!(Hook::RequestIngress.allows_short_circuit());
        assert!(!Hook::ResponseBodyRewrite.allows_short_circuit());
    }

    #[test]
    fn context_serializes_to_json() {
        let c = HookContext::new("req-1").with_data(serde_json::json!({"temperature": 0}));
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v["request_id"], "req-1");
        assert_eq!(v["data"]["temperature"], 0);
        assert!(
            v.get("plugin_id").is_none(),
            "空 plugin_id 不应出现在插件可见的 JSON 里"
        );
    }
}
