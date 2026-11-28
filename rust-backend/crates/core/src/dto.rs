//! 统一响应包装。
//!
//! 原项目管理面固定返回 `{"success":bool,"message":string,"data":any}`，
//! `message` 字段**始终存在**（成功时为空串），前端据此走统一 toast 逻辑。

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiResponse<T> {
    pub success: bool,
    #[serde(default)]
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<T>,
}

impl<T> ApiResponse<T> {
    pub fn ok(data: T) -> Self {
        Self {
            success: true,
            message: String::new(),
            data: Some(data),
        }
    }

    pub fn ok_msg(data: T, message: impl Into<String>) -> Self {
        Self {
            success: true,
            message: message.into(),
            data: Some(data),
        }
    }
}

/// 无数据体的成功响应（删除、启停等）。
pub fn done(message: impl Into<String>) -> ApiResponse<()> {
    ApiResponse {
        success: true,
        message: message.into(),
        data: None,
    }
}

/// 仅带数据、消息为空的成功响应。
pub fn ok<T>(data: T) -> ApiResponse<T> {
    ApiResponse::ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn success_shape_always_has_message() {
        let v = serde_json::to_value(done("")).unwrap();
        assert_eq!(v["success"], true);
        assert_eq!(v["message"], "");
        assert!(v.get("data").is_none(), "无数据体时不应序列化 data 字段");
    }

    #[test]
    fn ok_carries_data() {
        let v = serde_json::to_value(ok(vec![1, 2, 3])).unwrap();
        assert_eq!(v["data"][1], 2);
        assert_eq!(v["success"], true);
    }
}
