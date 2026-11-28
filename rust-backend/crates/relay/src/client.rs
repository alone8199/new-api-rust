//! 上游 HTTP 客户端。
//!
//! ## 为什么用共享 `reqwest::Client`
//!
//! `Client` 内部是连接池 + TLS session 缓存。每次请求新建 Client 会重新握手，
//! 在 TLS 上是 2-3 个 RTT 的代价（阶段 0 瓶颈 B-05 的根因之一）。
//! 这里全局一个实例，按 host 复用连接。
//!
//! ## 流式与超时的关系
//!
//! - 非流式：整体超时（`request_timeout_secs`），超时即失败重试；
//! - 流式：**只设连接超时**，不设总超时——长回答可能持续数分钟，
//!   设总超时会把正常请求切断。改用「两帧之间的空闲超时」（见 `service.rs`）。

use std::time::Duration;

use bytes::Bytes;
use nac_config::RelaySection;
use nac_core::error::{AppError, ErrorCode, Result};
use reqwest::header::HeaderMap;

use crate::sse::SseParser;
use nac_channel::types::{Protocol, UpstreamRequest};

#[derive(Clone)]
pub struct UpstreamClient {
    /// 非流式请求：带总超时。
    inner: reqwest::Client,
    /// 流式请求：只带连接超时（总超时由「帧间空闲超时」替代）。
    stream_inner: reqwest::Client,
    connect_timeout: Duration,
    request_timeout: Duration,
}

impl std::fmt::Debug for UpstreamClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UpstreamClient")
            .field("connect_timeout", &self.connect_timeout)
            .field("request_timeout", &self.request_timeout)
            .finish_non_exhaustive()
    }
}

impl UpstreamClient {
    pub fn new(cfg: &RelaySection) -> Result<Self> {
        let connect_timeout = Duration::from_secs(cfg.connect_timeout_secs.max(1));
        let request_timeout = Duration::from_secs(cfg.request_timeout_secs.max(1));
        let base = || {
            reqwest::Client::builder()
                .connect_timeout(connect_timeout)
                .pool_max_idle_per_host(cfg.pool_max_idle_per_host.max(1))
                .pool_idle_timeout(Duration::from_secs(90))
                .tcp_nodelay(true)
                // 不自动跟随重定向：上游 302 往往是配置错误，跟随会掩盖问题
                .redirect(reqwest::redirect::Policy::none())
        };
        let inner = base()
            .timeout(request_timeout)
            .build()
            .map_err(|e| AppError::internal(format!("构造 HTTP 客户端失败: {e}")))?;
        let stream_inner = base()
            .build()
            .map_err(|e| AppError::internal(format!("构造流式 HTTP 客户端失败: {e}")))?;
        Ok(Self { inner, stream_inner, connect_timeout, request_timeout })
    }

    /// 发送请求。`stream=true` 时不施加总超时。
    pub async fn send(
        &self,
        req: &UpstreamRequest,
        stream: bool,
    ) -> Result<reqwest::Response> {
        let client = if stream { &self.stream_inner } else { &self.inner };
        let rb = client
            .request(reqwest::Method::from_bytes(req.method.as_str().as_bytes()).unwrap_or(reqwest::Method::POST), &req.url)
            .headers(to_reqwest_headers(&req.headers)?)
            .body(req.body.clone());
        rb.send().await.map_err(|e| classify_error(&e))
    }

    pub fn connect_timeout(&self) -> Duration {
        self.connect_timeout
    }

    pub fn request_timeout(&self) -> Duration {
        self.request_timeout
    }
}

fn to_reqwest_headers(h: &HeaderMap) -> Result<HeaderMap> {
    // HeaderMap 类型相同（都来自 http crate），直接克隆
    Ok(h.clone())
}

/// 把 reqwest 错误映射为可读的业务错误。
///
/// 区分「连接失败」与「超时」很关键：前者应立即换渠道，后者要计入熔断，
/// 否则一次网络抖动会把所有渠道都标记为不健康。
fn classify_error(e: &reqwest::Error) -> AppError {
    if e.is_timeout() {
        return AppError::new(ErrorCode::UpstreamTimeout, "上游响应超时");
    }
    if e.is_connect() {
        return AppError::new(ErrorCode::UpstreamError, format!("无法连接上游: {e}"));
    }
    if e.is_decode() || e.is_body() {
        return AppError::new(ErrorCode::UpstreamError, format!("上游响应解析失败: {e}"));
    }
    AppError::new(ErrorCode::UpstreamError, format!("上游请求失败: {e}"))
}

/// 判断上游响应是否应触发重试（换渠道）。
///
/// 语义：
/// - 429 / 5xx / 401 / 403：渠道侧问题，换渠道大概率能成功 → 重试；
/// - 400 / 404 / 422：请求本身问题，换渠道也一样 → 不重试，直接回给客户端。
pub fn is_retryable_status(status: u16) -> bool {
    matches!(status, 401 | 403 | 408 | 409 | 425 | 429 | 500 | 502 | 503 | 504 | 529)
}

/// 上游响应的统一封装，屏蔽协议差异。
pub struct UpstreamResponse {
    pub status: u16,
    pub headers: HeaderMap,
    pub body: reqwest::Response,
    pub protocol: Protocol,
}

impl UpstreamResponse {
    pub fn new(resp: reqwest::Response, protocol: Protocol) -> Self {
        let status = resp.status().as_u16();
        let headers = resp.headers().clone();
        Self { status, headers, body: resp, protocol }
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// 读取完整响应体（非流式）。
    pub async fn bytes(self) -> Result<Bytes> {
        self.body
            .bytes()
            .await
            .map_err(|e| AppError::new(ErrorCode::UpstreamError, format!("读取上游响应失败: {e}")))
    }

    /// 流式读取，逐块回调。
    ///
    /// 这里**不做缓冲**：每收到一块立即交给调用方（axum body stream），
    /// 实现零拷贝转发。usage 统计由调用方通过 `SseParser` 旁路解析。
    pub fn into_stream(self) -> impl futures::Stream<Item = std::result::Result<Bytes, std::io::Error>> {
        use futures::StreamExt;
        self.body.bytes_stream().map(|r| {
            r.map_err(|e| std::io::Error::other(e.to_string()))
        })
    }
}

/// 流式响应的旁路解析器：不阻塞转发，只顺带提取 usage。
pub struct StreamTap {
    parser: SseParser,
    pub usage: nac_channel::types::Usage,
    pub first_token_at: Option<std::time::Instant>,
    pub chunks: u64,
    pub bytes: u64,
}

impl Default for StreamTap {
    fn default() -> Self {
        Self::new()
    }
}

impl StreamTap {
    pub fn new() -> Self {
        Self {
            parser: SseParser::new(),
            usage: nac_channel::types::Usage::default(),
            first_token_at: None,
            chunks: 0,
            bytes: 0,
        }
    }

    /// 喂入一块数据。返回该块中提取到的 token 增量（用于实时展示）。
    pub fn feed(&mut self, chunk: &[u8]) -> i64 {
        self.chunks += 1;
        self.bytes += chunk.len() as u64;
        let mut delta = 0i64;
        for ev in self.parser.push(chunk) {
            if ev.data == "[DONE]" {
                continue;
            }
            if let Some(u) = crate::sse::extract_usage(&ev.data) {
                // 上游可能在每帧都带 usage，取最后一次非零值
                if u.prompt_tokens > 0 {
                    self.usage.prompt_tokens = u.prompt_tokens;
                }
                if u.completion_tokens > 0 {
                    self.usage.completion_tokens = u.completion_tokens;
                }
                if u.cached_tokens > 0 {
                    self.usage.cached_tokens = u.cached_tokens;
                }
            }
            if let Some(n) = crate::sse::delta_tokens(&ev.data) {
                delta += n;
            }
        }
        if delta > 0 && self.first_token_at.is_none() {
            self.first_token_at = Some(std::time::Instant::now());
        }
        delta
    }

    /// 上游未返回 usage 时，用增量累计值兜底。
    pub fn finalize_usage(&mut self) {
        if self.usage.completion_tokens == 0 {
            // 无法精确统计时，按字节估算（4 字节/token 偏保守）
            self.usage.completion_tokens = (self.bytes / 4) as i64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retryable_classification() {
        for s in [401, 403, 429, 500, 502, 503, 504] {
            assert!(is_retryable_status(s), "{s} 应可重试");
        }
        for s in [200, 400, 404, 422] {
            assert!(!is_retryable_status(s), "{s} 不应重试");
        }
    }

    #[test]
    fn client_constructs() {
        let c = UpstreamClient::new(&RelaySection::default()).unwrap();
        assert!(c.connect_timeout() >= Duration::from_secs(1));
    }

    #[test]
    fn tap_accumulates_usage() {
        let mut t = StreamTap::new();
        t.feed(b"data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n");
        t.feed(b"data: {\"usage\":{\"prompt_tokens\":10,\"completion_tokens\":2}}\n\n");
        t.feed(b"data: [DONE]\n\n");
        assert_eq!(t.usage.prompt_tokens, 10);
        assert_eq!(t.usage.completion_tokens, 2);
        assert_eq!(t.chunks, 3);
    }

    #[test]
    fn tap_finalize_falls_back_to_estimate() {
        let mut t = StreamTap::new();
        t.feed(&vec![b'x'; 400]);
        t.finalize_usage();
        assert_eq!(t.usage.completion_tokens, 100);
    }
}
