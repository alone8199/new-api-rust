//! 中继上下文与上游请求类型。

use bytes::Bytes;
use http::{HeaderMap, Method};
use serde::{Deserialize, Serialize};

/// 上游协议族。决定请求构造方式与响应解析方式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Protocol {
    /// OpenAI 兼容（绝大多数渠道）。
    OpenAi,
    /// Azure OpenAI（路径含 deployment，鉴权用 api-key）。
    Azure,
    /// Anthropic Messages API。
    Anthropic,
    /// Google Gemini（`generateContent`）。
    Gemini,
    /// 百度文心（需要 access_token 交换）。
    Baidu,
    /// 讯飞星火（WebSocket 为主，此处仅同步 fallback）。
    Xunfei,
    /// 无法归类：按 OpenAI 直通而不做任何改写。
    Unknown,
}

impl Protocol {
    /// 由渠道类型推断协议族。
    pub fn of_channel_type(t: i32) -> Self {
        use nac_core::constant::channel_type as ct;
        match t {
            ct::AZURE => Protocol::Azure,
            ct::ANTHROPIC => Protocol::Anthropic,
            ct::GEMINI | ct::VERTEX_AI => Protocol::Gemini,
            ct::BAIDU | ct::BAIDU_V2 => Protocol::Baidu,
            ct::XUNFEI => Protocol::Xunfei,
            _ => {
                if ct::is_openai_compatible(t) {
                    Protocol::OpenAi
                } else {
                    Protocol::Unknown
                }
            }
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Protocol::OpenAi => "openai",
            Protocol::Azure => "azure",
            Protocol::Anthropic => "anthropic",
            Protocol::Gemini => "gemini",
            Protocol::Baidu => "baidu",
            Protocol::Xunfei => "xunfei",
            Protocol::Unknown => "unknown",
        }
    }
}

/// 一次转发所需的上下文。只读，可跨重试共享。
#[derive(Debug, Clone)]
pub struct RelayContext {
    /// 入站路径（如 `/v1/chat/completions`）。
    pub path: String,
    /// 请求方法。
    pub method: Method,
    /// 原始请求体（未解析，零拷贝转发时直接透传）。
    pub body: Bytes,
    /// 客户端原始请求头（已过滤 hop-by-hop）。
    pub headers: HeaderMap,
    /// 客户端请求的模型名。
    pub model: String,
    /// 生效分组。
    pub group: String,
    /// 是否流式。
    pub stream: bool,
    /// 请求 ID（贯穿日志与追踪）。
    pub request_id: String,
    /// 客户端 IP。
    pub client_ip: String,
    /// 上游需要的最大 token（用于预扣估算）。
    pub max_tokens: Option<i64>,
}

impl RelayContext {
    /// 估算提示 token 数。
    ///
    /// 没有引入 tiktoken：精确分词需要每个模型的 BPE 表（几 MB），而预扣只需要量级。
    /// 经验值：英文 ≈ 4 字符/token，中文 ≈ 1.5 字符/token，取保守的 3 字符/token。
    pub fn estimate_prompt_tokens(&self) -> i64 {
        let len = self.body.len() as i64;
        (len / 3).max(1)
    }
}

/// 构造好的上游请求。
#[derive(Debug, Clone)]
pub struct UpstreamRequest {
    pub method: Method,
    pub url: String,
    pub headers: HeaderMap,
    pub body: Bytes,
    /// 该请求使用的协议族，决定后续响应解析。
    pub protocol: Protocol,
}

/// 上游返回的用量。
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct Usage {
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    /// 命中缓存的提示 token（OpenAI `prompt_tokens_details.cached_tokens`）。
    pub cached_tokens: i64,
}

impl Usage {
    pub fn total(&self) -> i64 {
        self.prompt_tokens + self.completion_tokens
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nac_core::constant::channel_type as ct;

    #[test]
    fn protocol_mapping() {
        assert_eq!(Protocol::of_channel_type(ct::OPENAI), Protocol::OpenAi);
        assert_eq!(Protocol::of_channel_type(ct::DEEPSEEK), Protocol::OpenAi);
        assert_eq!(Protocol::of_channel_type(ct::AZURE), Protocol::Azure);
        assert_eq!(
            Protocol::of_channel_type(ct::ANTHROPIC),
            Protocol::Anthropic
        );
        assert_eq!(Protocol::of_channel_type(ct::GEMINI), Protocol::Gemini);
        assert_eq!(Protocol::of_channel_type(ct::OLLAMA), Protocol::Unknown);
    }

    #[test]
    fn prompt_estimate_is_positive() {
        let ctx = RelayContext {
            path: "/v1/chat/completions".into(),
            method: Method::POST,
            body: Bytes::from(vec![b'a'; 300]),
            headers: HeaderMap::new(),
            model: "gpt-4o".into(),
            group: "default".into(),
            stream: false,
            request_id: "r1".into(),
            client_ip: "127.0.0.1".into(),
            max_tokens: None,
        };
        assert_eq!(ctx.estimate_prompt_tokens(), 100);
    }
}
