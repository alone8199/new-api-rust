//! 流式协议转换：把 Anthropic / Gemini 的 SSE 分片改写成 OpenAI `chat.completion.chunk`。
//!
//! ## 为什么必须有这一层
//!
//! 非流式响应有 [`nac_channel::adapter`] 做协议转换，但流式是「字节直通」，转换层
//! 不介入。若不处理，用 OpenAI SDK 请求 Anthropic 渠道的 `stream=true` 会收到
//! `content_block_delta` 这种它完全不认识的事件——不是报错，而是**静默解析出空内容**，
//! 比直接失败更难排查。
//!
//! ## 转换原则
//!
//! 1. 只做「增量文本 → delta 文本」的映射，保留原有顺序；
//! 2. `usage`（Anthropic 的 `message_delta.usage`、Gemini 的 `usageMetadata`）
//!    统一塞进最后一个分片，符合 OpenAI 的 `stream_options.include_usage` 语义；
//! 3. 不认识的事件一律**丢弃**而不是猜想，避免把上游私有格式漏给客户端；
//! 4. 结束时补一个 `data: [DONE]`，OpenAI 客户端靠它收尾。

use bytes::Bytes;
use serde_json::{json, Value};

use nac_channel::Protocol;

use crate::sse::SseParser;

/// 单个上游流的状态机。
pub struct StreamConverter {
    parser: SseParser,
    proto: Protocol,
    model: String,
    id: String,
    created: i64,
    /// 是否已经向客户端发过 `[DONE]`。
    finished: bool,
    prompt_tokens: Option<i64>,
    completion_tokens: Option<i64>,
}

impl StreamConverter {
    pub fn new(proto: Protocol, model: &str) -> Self {
        Self {
            parser: SseParser::new(),
            proto,
            model: model.to_string(),
            id: format!("chatcmpl-{}", uuid::Uuid::new_v4().simple()),
            created: nac_core::types::now_ts(),
            finished: false,
            prompt_tokens: None,
            completion_tokens: None,
        }
    }

    /// 是否需要在每条分片前加 `event:` 行。OpenAI 客户端不看，但加着更接近原生。
    fn needs_conversion(&self) -> bool {
        matches!(self.proto, Protocol::Anthropic | Protocol::Gemini)
    }

    /// 喂入一块上游字节，返回要下发给客户端的若干块。
    ///
    /// OpenAI 协议直接透传（零拷贝路径），其余走转换。
    pub fn push(&mut self, chunk: &[u8]) -> Vec<Bytes> {
        if !self.needs_conversion() {
            return vec![Bytes::copy_from_slice(chunk)];
        }
        let mut out = Vec::new();
        for ev in self.parser.push(chunk) {
            if ev.data.trim() == "[DONE]" {
                continue;
            }
            let Ok(v) = serde_json::from_str::<Value>(&ev.data) else {
                continue;
            };
            match self.proto {
                Protocol::Anthropic => self.on_anthropic(&v, &mut out),
                Protocol::Gemini => self.on_gemini(&v, &mut out),
                _ => {}
            }
        }
        out
    }

    /// 上游流正常结束：补 usage 分片 + `[DONE]`。
    pub fn finish(&mut self) -> Vec<Bytes> {
        if !self.needs_conversion() || self.finished {
            return Vec::new();
        }
        self.finished = true;
        let mut out = Vec::new();
        if let Some(usage) = self.usage_json() {
            let mut chunk = self.chunk(json!({}), None);
            chunk["usage"] = usage;
            out.push(frame(&chunk));
        }
        out.push(Bytes::from_static(b"data: [DONE]\n\n"));
        out
    }

    fn usage_json(&self) -> Option<Value> {
        let p = self.prompt_tokens?;
        let c = self.completion_tokens.unwrap_or(0);
        Some(json!({
            "prompt_tokens": p,
            "completion_tokens": c,
            "total_tokens": p + c,
        }))
    }

    /// 构造一条 OpenAI 分片。
    fn chunk(&self, delta: Value, finish_reason: Option<&str>) -> Value {
        json!({
            "id": self.id,
            "object": "chat.completion.chunk",
            "created": self.created,
            "model": self.model,
            "choices": [{
                "index": 0,
                "delta": delta,
                "finish_reason": finish_reason,
            }],
        })
    }

    fn on_anthropic(&mut self, v: &Value, out: &mut Vec<Bytes>) {
        match v.get("type").and_then(|t| t.as_str()).unwrap_or("") {
            "message_start" => {
                if let Some(u) = v.pointer("/message/usage/input_tokens").and_then(|x| x.as_i64()) {
                    self.prompt_tokens = Some(u);
                }
                // 首个分片带上 role，OpenAI 客户端据此初始化消息
                out.push(frame(&self.chunk(json!({"role": "assistant", "content": ""}), None)));
            }
            "content_block_delta" => {
                let text = v
                    .pointer("/delta/text")
                    .and_then(|t| t.as_str())
                    .unwrap_or_default();
                if !text.is_empty() {
                    out.push(frame(&self.chunk(json!({"content": text}), None)));
                }
            }
            "message_delta" => {
                if let Some(u) = v.pointer("/usage/output_tokens").and_then(|x| x.as_i64()) {
                    self.completion_tokens = Some(u);
                }
                let reason = v
                    .pointer("/delta/stop_reason")
                    .and_then(|r| r.as_str())
                    .map(map_anthropic_finish);
                if reason.is_some() {
                    out.push(frame(&self.chunk(json!({}), reason)));
                }
            }
            // ping / content_block_start / content_block_stop / message_stop 无需下发
            _ => {}
        }
    }

    fn on_gemini(&mut self, v: &Value, out: &mut Vec<Bytes>) {
        if let Some(u) = v.get("usageMetadata") {
            if let Some(p) = u.get("promptTokenCount").and_then(|x| x.as_i64()) {
                self.prompt_tokens = Some(p);
            }
            if let Some(c) = u.get("candidatesTokenCount").and_then(|x| x.as_i64()) {
                self.completion_tokens = Some(c);
            }
        }
        let Some(cand) = v.pointer("/candidates/0") else {
            return;
        };
        let text = cand
            .pointer("/content/parts/0/text")
            .and_then(|t| t.as_str())
            .unwrap_or_default();
        let reason = cand
            .get("finishReason")
            .and_then(|r| r.as_str())
            .filter(|r| *r != "FINISH_REASON_UNSPECIFIED")
            .map(map_gemini_finish);
        if !text.is_empty() {
            out.push(frame(&self.chunk(json!({"content": text}), None)));
        }
        if reason.is_some() {
            out.push(frame(&self.chunk(json!({}), reason)));
        }
    }
}

fn frame(v: &Value) -> Bytes {
    Bytes::from(format!("data: {v}\n\n"))
}

fn map_anthropic_finish(r: &str) -> &'static str {
    match r {
        "max_tokens" => "length",
        "tool_use" => "tool_calls",
        "stop_sequence" | "end_turn" => "stop",
        // content_filter 等其余归到 stop，避免客户端拿到未知枚举值
        _ => "stop",
    }
}

fn map_gemini_finish(r: &str) -> &'static str {
    match r {
        "MAX_TOKENS" => "length",
        "SAFETY" | "RECITATION" => "content_filter",
        _ => "stop",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_of(b: &[u8]) -> Value {
        let s = std::str::from_utf8(b).unwrap();
        let s = s.strip_prefix("data: ").unwrap().trim();
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn openai_passthrough_is_byte_identical() {
        let mut c = StreamConverter::new(Protocol::OpenAi, "gpt-4o");
        let raw = b"data: {\"choices\":[]}\n\n";
        let out = c.push(raw);
        assert_eq!(out.len(), 1);
        assert_eq!(&out[0][..], raw);
        assert!(c.finish().is_empty(), "OpenAI 流不该补 [DONE]");
    }

    #[test]
    fn anthropic_deltas_become_openai_chunks() {
        let mut c = StreamConverter::new(Protocol::Anthropic, "claude-3-5-sonnet");
        let mut out = c.push(
            b"event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"usage\":{\"input_tokens\":12}}}\n\n",
        );
        assert_eq!(text_of(&out[0])["choices"][0]["delta"]["role"], "assistant");

        out = c.push(
            b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"Hel\"}}\n\n",
        );
        assert_eq!(text_of(&out[0])["choices"][0]["delta"]["content"], "Hel");

        out = c.push(
            b"event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"end_turn\"},\"usage\":{\"output_tokens\":7}}\n\n",
        );
        assert_eq!(text_of(&out[0])["choices"][0]["finish_reason"], "stop");

        let tail = c.finish();
        assert_eq!(tail.len(), 2, "应有 usage 分片 + [DONE]");
        let usage = text_of(&tail[0])["usage"].clone();
        assert_eq!(usage["prompt_tokens"], 12);
        assert_eq!(usage["completion_tokens"], 7);
        assert_eq!(&tail[1][..], b"data: [DONE]\n\n");
    }

    #[test]
    fn gemini_candidates_become_openai_chunks() {
        let mut c = StreamConverter::new(Protocol::Gemini, "gemini-2.0-flash");
        let out = c.push(
            b"data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"hi\"}]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":3,\"candidatesTokenCount\":1}}\n\n",
        );
        assert_eq!(text_of(&out[0])["choices"][0]["delta"]["content"], "hi");
        assert_eq!(text_of(&out[1])["choices"][0]["finish_reason"], "stop");
        assert_eq!(text_of(&c.finish()[0])["usage"]["total_tokens"], 4);
    }

    #[test]
    fn unknown_events_are_dropped_not_forwarded() {
        let mut c = StreamConverter::new(Protocol::Anthropic, "claude");
        let out = c.push(b"event: ping\ndata: {\"type\":\"ping\"}\n\n");
        assert!(out.is_empty());
    }

    #[test]
    fn malformed_json_does_not_panic() {
        let mut c = StreamConverter::new(Protocol::Anthropic, "claude");
        let out = c.push(b"data: {not json}\n\n");
        assert!(out.is_empty());
    }

    #[test]
    fn finish_is_idempotent() {
        let mut c = StreamConverter::new(Protocol::Gemini, "g");
        let _ = c.finish();
        assert!(c.finish().is_empty());
    }
}
