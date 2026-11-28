//! 错误码体系与统一错误类型。
//!
//! 设计目标：**与原项目双轨错误响应兼容**。
//!
//! 原 `new-api` 存在两套并存的错误格式，必须同时支持，否则前端与既有 SDK 会解析失败：
//!
//! | 面 | 格式 | 触发场景 |
//! |---|---|---|
//! | 管理面 `/api/**` | `{"success":false,"message":"..."}` | 参数错误、权限不足、资源不存在 |
//! | 中继面 `/v1/**` | `{"error":{"message","type","param","code"}}` | OpenAI 兼容错误，SDK 按此解析 |
//!
//! 因此 [`AppError`] 只承载「码 + 消息 + HTTP 状态」，序列化成哪种形态由 API 层按路由前缀决定，
//! 见 [`AppError::to_admin_body`] / [`AppError::to_relay_body`]。

use http::StatusCode;
use serde::{Deserialize, Serialize};

pub type Result<T, E = AppError> = std::result::Result<T, E>;

/// 稳定错误码。`snake_case` 序列化后即为对外的 `error.code` 字段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    // ---- OpenAI 兼容族（中继面必须严格使用这些字符串）----
    InvalidRequest,
    InvalidApiKey,
    InsufficientQuota,
    ModelNotFound,
    RateLimitExceeded,
    ContextLengthExceeded,
    ContentPolicyViolation,
    ServerError,
    UpstreamError,
    UpstreamTimeout,
    NoAvailableChannel,
    TokenExpired,
    TokenQuotaExhausted,
    ModelNotAllowed,
    GroupNotAllowed,
    IpNotAllowed,

    // ---- 管理面族 ----
    Unauthorized,
    Forbidden,
    NotFound,
    Conflict,
    ValidationFailed,
    PayloadTooLarge,
    UnsupportedMediaType,
    TooManyRequests,
    Internal,
    NotImplemented,
    ServiceUnavailable,
    DatabaseError,
    ConfigError,
    PluginError,
}

impl ErrorCode {
    /// 对外的 `code` 字符串。中继面必须与 OpenAI / 原项目一致。
    pub const fn as_str(self) -> &'static str {
        use ErrorCode::*;
        match self {
            InvalidRequest => "invalid_request_error",
            InvalidApiKey => "invalid_api_key",
            InsufficientQuota => "insufficient_quota",
            ModelNotFound => "model_not_found",
            RateLimitExceeded => "rate_limit_exceeded",
            ContextLengthExceeded => "context_length_exceeded",
            ContentPolicyViolation => "content_policy_violation",
            ServerError => "server_error",
            UpstreamError => "upstream_error",
            UpstreamTimeout => "upstream_timeout",
            NoAvailableChannel => "no_available_channel",
            TokenExpired => "token_expired",
            TokenQuotaExhausted => "token_quota_exhausted",
            ModelNotAllowed => "model_not_allowed",
            GroupNotAllowed => "group_not_allowed",
            IpNotAllowed => "ip_not_allowed",
            Unauthorized => "unauthorized",
            Forbidden => "forbidden",
            NotFound => "not_found",
            Conflict => "conflict",
            ValidationFailed => "validation_failed",
            PayloadTooLarge => "payload_too_large",
            UnsupportedMediaType => "unsupported_media_type",
            TooManyRequests => "too_many_requests",
            Internal => "internal_error",
            NotImplemented => "not_implemented",
            ServiceUnavailable => "service_unavailable",
            DatabaseError => "database_error",
            ConfigError => "config_error",
            PluginError => "plugin_error",
        }
    }

    /// 默认 HTTP 状态码。可在构造 [`AppError`] 时覆盖。
    pub const fn default_status(self) -> StatusCode {
        use ErrorCode::*;
        match self {
            InvalidRequest | ValidationFailed => StatusCode::BAD_REQUEST,
            InvalidApiKey | Unauthorized | TokenExpired => StatusCode::UNAUTHORIZED,
            InsufficientQuota | Forbidden | ModelNotAllowed | GroupNotAllowed | IpNotAllowed => {
                StatusCode::FORBIDDEN
            }
            ModelNotFound | NotFound => StatusCode::NOT_FOUND,
            Conflict => StatusCode::CONFLICT,
            PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            UnsupportedMediaType => StatusCode::UNSUPPORTED_MEDIA_TYPE,
            RateLimitExceeded | TooManyRequests => StatusCode::TOO_MANY_REQUESTS,
            ContextLengthExceeded | ContentPolicyViolation => StatusCode::BAD_REQUEST,
            NotImplemented => StatusCode::NOT_IMPLEMENTED,
            ServiceUnavailable | NoAvailableChannel => StatusCode::SERVICE_UNAVAILABLE,
            UpstreamTimeout => StatusCode::GATEWAY_TIMEOUT,
            UpstreamError | ServerError | Internal | DatabaseError | ConfigError | PluginError => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
            TokenQuotaExhausted => StatusCode::FORBIDDEN,
        }
    }

    /// 是否应当记入审计（越权、越界、破坏性操作）。
    pub const fn auditable(self) -> bool {
        use ErrorCode::*;
        matches!(
            self,
            Forbidden | Unauthorized | IpNotAllowed | GroupNotAllowed
        )
    }
}

/// 统一错误。**不使用 `Box<dyn Error>`**，避免在热路径上额外分配与虚调用。
#[derive(Debug, Clone)]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
    pub status: StatusCode,
    /// 可选：写入 `error.param`，用于指出非法字段名。
    pub param: Option<String>,
    /// 可选：`Retry-After` 秒数（限流场景）。
    pub retry_after: Option<u64>,
    /// 可选：覆盖下发给客户端的 `code` 字符串。
    ///
    /// 默认下发 `ErrorCode::as_str()`（`unauthorized`、`conflict`…），这套字符串是
    /// 给「按语义分支」的通用客户端用的。但有些协议（如会话刷新）要求前端按
    /// **精确字符串**分支（`AUTH_SESSION_MISMATCH`），而它们的 HTTP 状态码相同。
    /// 这时用 `with_code` 覆盖，不必为每个细分场景新增 `ErrorCode` 变体。
    pub client_code: Option<String>,
}

impl AppError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            status: code.default_status(),
            param: None,
            retry_after: None,
            client_code: None,
        }
    }

    pub fn with_status(mut self, status: StatusCode) -> Self {
        self.status = status;
        self
    }

    pub fn with_param(mut self, param: impl Into<String>) -> Self {
        self.param = Some(param.into());
        self
    }

    pub fn with_retry_after(mut self, secs: u64) -> Self {
        self.retry_after = Some(secs);
        self
    }

    /// 覆盖下发的 `code` 字符串（见 [`Self::client_code`]）。
    pub fn with_code(mut self, code: impl Into<String>) -> Self {
        self.client_code = Some(code.into());
        self
    }

    /// 实际下发的 `code`：优先用覆盖值，否则用语义错误码。
    pub fn effective_code(&self) -> &str {
        self.client_code.as_deref().unwrap_or_else(|| self.code.as_str())
    }

    // ---- 高频构造快捷方式 ----

    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidRequest, msg)
    }

    pub fn validation(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::ValidationFailed, msg)
    }

    pub fn unauthorized(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::Unauthorized, msg)
    }

    pub fn forbidden(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::Forbidden, msg)
    }

    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, msg)
    }

    pub fn conflict(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::Conflict, msg)
    }

    pub fn internal(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, msg)
    }

    pub fn not_implemented(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotImplemented, msg)
    }

    /// 把任意 `Display` 错误折叠成 500。
    ///
    /// 之所以用泛型函数而不是 `impl From<sqlx::Error>`：`AppError` 定义在本 crate，
    /// `sqlx::Error` 定义在外部，在 `storage` crate 里写 `From` 会违反孤儿规则。
    pub fn internal_from<E: std::fmt::Display>(e: E) -> Self {
        Self::new(ErrorCode::Internal, e.to_string())
    }

    /// 中继面错误（会以 OpenAI 错误结构下发）。
    pub fn relay(code: ErrorCode, msg: impl Into<String>) -> Self {
        Self::new(code, msg)
    }

    /// 管理面错误体。
    pub fn to_admin_body(&self) -> AdminErrorBody {
        AdminErrorBody {
            success: false,
            message: self.message.clone(),
            code: Some(self.effective_code().to_string()),
        }
    }

    /// 中继面错误体（OpenAI 兼容）。
    pub fn to_relay_body(&self) -> RelayErrorBody {
        RelayErrorBody {
            error: RelayErrorInner {
                message: self.message.clone(),
                r#type: relay_type_for(self.code).to_string(),
                param: self.param.clone(),
                code: Some(self.effective_code().to_string()),
            },
        }
    }
}

/// 中继错误的 `type` 字段。OpenAI SDK 会按 `type` 分支处理，不可随意填写。
fn relay_type_for(code: ErrorCode) -> &'static str {
    use ErrorCode::*;
    match code {
        InvalidRequest
        | ModelNotFound
        | ContextLengthExceeded
        | ContentPolicyViolation
        | ModelNotAllowed
        | GroupNotAllowed => "invalid_request_error",
        InvalidApiKey | TokenExpired | Unauthorized | IpNotAllowed => "authentication_error",
        InsufficientQuota | TokenQuotaExhausted => "insufficient_quota",
        RateLimitExceeded | TooManyRequests => "rate_limit_error",
        _ => "new_api_error",
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for AppError {}

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        Self::internal(format!("io: {e}"))
    }
}

impl From<serde_json::Error> for AppError {
    fn from(e: serde_json::Error) -> Self {
        Self::new(ErrorCode::InvalidRequest, format!("json: {e}"))
    }
}

impl From<http::Error> for AppError {
    fn from(e: http::Error) -> Self {
        Self::internal(format!("http: {e}"))
    }
}

// ---- 序列化载体 ----

/// `{"success":false,"message":"...","code":"..."}`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AdminErrorBody {
    pub success: bool,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// `{"error":{"message","type","param","code"}}`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayErrorBody {
    pub error: RelayErrorInner,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RelayErrorInner {
    pub message: String,
    pub r#type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub param: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

/// 兼容别名，供上层统一导入。
pub type ApiError = AppError;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_strings_are_stable() {
        // 这些字符串是与 OpenAI SDK / 原项目兼容的契约，改变即为破坏性变更。
        assert_eq!(ErrorCode::InvalidApiKey.as_str(), "invalid_api_key");
        assert_eq!(ErrorCode::InsufficientQuota.as_str(), "insufficient_quota");
        assert_eq!(ErrorCode::ModelNotFound.as_str(), "model_not_found");
        assert_eq!(ErrorCode::RateLimitExceeded.as_str(), "rate_limit_exceeded");
    }

    #[test]
    fn relay_type_mapping_matches_openai() {
        assert_eq!(
            relay_type_for(ErrorCode::ModelNotFound),
            "invalid_request_error"
        );
        assert_eq!(
            relay_type_for(ErrorCode::InvalidApiKey),
            "authentication_error"
        );
        assert_eq!(
            relay_type_for(ErrorCode::InsufficientQuota),
            "insufficient_quota"
        );
        assert_eq!(
            relay_type_for(ErrorCode::RateLimitExceeded),
            "rate_limit_error"
        );
    }

    #[test]
    fn admin_body_shape() {
        let e = AppError::bad_request("missing model");
        let v = serde_json::to_value(e.to_admin_body()).unwrap();
        assert_eq!(v["success"], false);
        assert_eq!(v["message"], "missing model");
        assert_eq!(v["code"], "invalid_request_error");
    }

    #[test]
    fn relay_body_shape() {
        let e = AppError::new(ErrorCode::ModelNotFound, "no such model").with_param("model");
        let v = serde_json::to_value(e.to_relay_body()).unwrap();
        assert_eq!(v["error"]["type"], "invalid_request_error");
        assert_eq!(v["error"]["param"], "model");
        assert_eq!(v["error"]["code"], "model_not_found");
    }

    #[test]
    fn status_defaults() {
        assert_eq!(AppError::unauthorized("x").status, StatusCode::UNAUTHORIZED);
        assert_eq!(
            AppError::new(ErrorCode::RateLimitExceeded, "slow down").status,
            StatusCode::TOO_MANY_REQUESTS
        );
    }
}
