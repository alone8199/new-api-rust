//! SSE 帧解析与用量提取。
//!
//! 只做「读」不做「改」：转发的是上游原始字节，这里旁路解析出一份 usage，
//! 因此解析失败绝不影响转发（返回 `None` 而不是错误）。

/// 一个 SSE 事件。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: String,
    pub data: String,
}

/// 增量解析器。跨 chunk 缓存未完成的行。
#[derive(Debug, Default)]
pub struct SseParser {
    buf: Vec<u8>,
}

impl SseParser {
    pub fn new() -> Self {
        Self { buf: Vec::with_capacity(1024) }
    }

    /// 喂入一块字节，返回本次能完整解析出的事件。
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.buf.extend_from_slice(chunk);
        let mut out = Vec::new();
        while let Some((frame_len, sep_len)) = find_frame_end(&self.buf) {
            let frame = self.buf[..frame_len].to_vec();
            self.buf.drain(..frame_len + sep_len);
            if let Some(ev) = parse_frame(&frame) {
                out.push(ev);
            }
        }
        // 防御：异常上游不发送分隔符时，避免缓冲区无限增长
        if self.buf.len() > 8 * 1024 * 1024 {
            tracing::warn!(len = self.buf.len(), "SSE 缓冲区过大，已丢弃");
            self.buf.clear();
        }
        out
    }

    pub fn pending_bytes(&self) -> usize {
        self.buf.len()
    }
}

/// 找到帧结束位置，返回 (帧长度, 分隔符长度)。支持 `\n\n` 与 `\r\n\r\n`。
fn find_frame_end(buf: &[u8]) -> Option<(usize, usize)> {
    let mut i = 0;
    while i + 1 < buf.len() {
        if buf[i] == b'\n' && buf[i + 1] == b'\n' {
            return Some((i, 2));
        }
        if i + 3 < buf.len() && &buf[i..i + 4] == b"\r\n\r\n" {
            return Some((i, 4));
        }
        i += 1;
    }
    None
}

fn parse_frame(frame: &[u8]) -> Option<SseEvent> {
    let text = std::str::from_utf8(frame).ok()?;
    let mut event = String::from("message");
    let mut data = String::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        if let Some(rest) = line.strip_prefix("event:") {
            event = rest.trim().to_string();
        } else if let Some(rest) = line.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(rest.trim_start());
        }
    }
    if data.is_empty() && event == "message" {
        return None;
    }
    Some(SseEvent { event, data })
}

/// 从 OpenAI 风格的 JSON 里提取 usage。
///
/// 兼容三种位置：
/// 1. 顶层 `usage`（非流式响应、或 `stream_options.include_usage` 的最后一帧）；
/// 2. `response.usage`（`/v1/responses` 接口）；
/// 3. `usage_metadata`（Gemini，字段名不同）。
pub fn extract_usage(json: &str) -> Option<nac_channel::types::Usage> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let u = v.get("usage").or_else(|| v.get("response")?.get("usage"));
    if let Some(u) = u {
        let prompt = u
            .get("prompt_tokens")
            .or_else(|| u.get("input_tokens"))
            .and_then(|x| x.as_i64())
            .unwrap_or(0);
        let completion = u
            .get("completion_tokens")
            .or_else(|| u.get("output_tokens"))
            .and_then(|x| x.as_i64())
            .unwrap_or(0);
        let cached = u
            .get("prompt_tokens_details")
            .and_then(|d| d.get("cached_tokens"))
            .or_else(|| u.get("cache_read_input_tokens"))
            .and_then(|x| x.as_i64())
            .unwrap_or(0);
        if prompt == 0 && completion == 0 {
            return None;
        }
        return Some(nac_channel::types::Usage {
            prompt_tokens: prompt,
            completion_tokens: completion,
            cached_tokens: cached,
        });
    }
    // Gemini
    let m = v.get("usageMetadata")?;
    Some(nac_channel::types::Usage {
        prompt_tokens: m.get("promptTokenCount").and_then(|x| x.as_i64()).unwrap_or(0),
        completion_tokens: m.get("candidatesTokenCount").and_then(|x| x.as_i64()).unwrap_or(0),
        cached_tokens: m.get("cachedContentTokenCount").and_then(|x| x.as_i64()).unwrap_or(0),
    })
}

/// 估算某帧增量文本的 token 数。
///
/// 没有引入 BPE 分词表（每个模型几 MB），用「字符数 / 4」近似。
/// 用途仅限首 token 时间与实时进度展示，最终账单以 `usage` 为准。
pub fn delta_tokens(json: &str) -> Option<i64> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let text = v
        .get("choices")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .and_then(|c| c.get("delta"))
        .and_then(|d| d.get("content"))
        .and_then(|t| t.as_str())?;
    Some((text.chars().count() as i64 / 4).max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_single_event() {
        let mut p = SseParser::new();
        let evs = p.push(b"data: {\"a\":1}\n\n");
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].data, "{\"a\":1}");
        assert_eq!(evs[0].event, "message");
    }

    #[test]
    fn parses_named_event() {
        let mut p = SseParser::new();
        let evs = p.push(b"event: ping\ndata: {}\n\n");
        assert_eq!(evs[0].event, "ping");
    }

    #[test]
    fn handles_split_chunks() {
        let mut p = SseParser::new();
        assert!(p.push(b"data: {\"half").is_empty());
        assert!(p.push(b"\":true}").is_empty());
        let evs = p.push(b"\n\n");
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].data, "{\"half\":true}");
    }

    #[test]
    fn handles_crlf() {
        let mut p = SseParser::new();
        let evs = p.push(b"data: x\r\n\r\n");
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].data, "x");
    }

    #[test]
    fn multiple_events_in_one_chunk() {
        let mut p = SseParser::new();
        let evs = p.push(b"data: a\n\ndata: b\n\ndata: c\n\n");
        assert_eq!(evs.len(), 3);
        assert_eq!(evs[2].data, "c");
    }

    #[test]
    fn multiline_data_joined() {
        let mut p = SseParser::new();
        let evs = p.push(b"data: line1\ndata: line2\n\n");
        assert_eq!(evs[0].data, "line1\nline2");
    }

    #[test]
    fn comment_only_frame_ignored() {
        let mut p = SseParser::new();
        assert!(p.push(b": heartbeat\n\n").is_empty());
    }

    #[test]
    fn extracts_openai_usage() {
        let u = extract_usage(r#"{"usage":{"prompt_tokens":12,"completion_tokens":34}}"#).unwrap();
        assert_eq!(u.prompt_tokens, 12);
        assert_eq!(u.completion_tokens, 34);
    }

    #[test]
    fn extracts_cached_tokens() {
        let u = extract_usage(
            r#"{"usage":{"prompt_tokens":100,"completion_tokens":1,
                "prompt_tokens_details":{"cached_tokens":80}}}"#,
        )
        .unwrap();
        assert_eq!(u.cached_tokens, 80);
    }

    #[test]
    fn extracts_anthropic_usage() {
        let u = extract_usage(r#"{"usage":{"input_tokens":7,"output_tokens":9}}"#).unwrap();
        assert_eq!(u.prompt_tokens, 7);
        assert_eq!(u.completion_tokens, 9);
    }

    #[test]
    fn extracts_gemini_usage() {
        let u = extract_usage(
            r#"{"usageMetadata":{"promptTokenCount":5,"candidatesTokenCount":6}}"#,
        )
        .unwrap();
        assert_eq!(u.prompt_tokens, 5);
    }

    #[test]
    fn missing_usage_returns_none() {
        assert!(extract_usage(r#"{"choices":[]}"#).is_none());
        assert!(extract_usage("not json").is_none());
    }

    #[test]
    fn delta_tokens_estimate() {
        assert_eq!(delta_tokens(r#"{"choices":[{"delta":{"content":"abcdefgh"}}]}"#), Some(2));
        assert_eq!(delta_tokens(r#"{"choices":[{"delta":{"content":"a"}}]}"#), Some(1));
        assert!(delta_tokens(r#"{"choices":[{"delta":{}}]}"#).is_none());
    }
}
