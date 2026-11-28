//! 响应与错误渲染：把 [`AppError`] 转成与原项目兼容的 JSON。

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use nac_core::dto::ApiResponse;
use nac_core::error::AppError;
use serde::Serialize;

/// 管理面成功响应。
pub fn ok<T: Serialize>(data: T) -> Response {
    (StatusCode::OK, Json(ApiResponse::ok(data))).into_response()
}

pub fn ok_msg<T: Serialize>(data: T, msg: impl Into<String>) -> Response {
    (StatusCode::OK, Json(ApiResponse::ok_msg(data, msg))).into_response()
}

/// 无数据体成功响应。
pub fn done(msg: impl Into<String>) -> Response {
    (StatusCode::OK, Json(nac_core::dto::done(msg))).into_response()
}

/// 错误渲染器。`relay_style=true` 时输出 OpenAI 错误结构。
pub struct ApiError(pub AppError);

impl From<AppError> for ApiError {
    fn from(e: AppError) -> Self {
        Self(e)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.0.status;
        let body = Json(self.0.to_admin_body());
        (status, body).into_response()
    }
}

/// 中继面错误渲染器（OpenAI 兼容）。
pub struct RelayError(pub AppError);

impl IntoResponse for RelayError {
    fn into_response(self) -> Response {
        let status = self.0.status;
        let mut resp = (status, Json(self.0.to_relay_body())).into_response();
        if let Some(secs) = self.0.retry_after {
            if let Ok(v) = http::HeaderValue::from_str(&secs.to_string()) {
                resp.headers_mut().insert(http::header::RETRY_AFTER, v);
            }
        }
        resp
    }
}

/// 统一结果别名，handler 直接返回。
pub type ApiResult<T> = Result<T, ApiError>;
pub type RelayResult<T> = Result<T, RelayError>;

#[cfg(test)]
mod tests {
    use super::*;
    use nac_core::error::ErrorCode;

    #[test]
    fn admin_error_body_shape() {
        let e = AppError::new(ErrorCode::NotFound, "渠道不存在");
        let body = e.to_admin_body();
        assert!(!body.success);
        assert_eq!(body.message, "渠道不存在");
    }

    #[test]
    fn relay_error_body_shape() {
        let e = AppError::new(ErrorCode::InvalidApiKey, "bad key");
        let b = e.to_relay_body();
        assert_eq!(b.error.r#type, "authentication_error");
        assert_eq!(b.error.code.as_deref(), Some("invalid_api_key"));
    }
}
