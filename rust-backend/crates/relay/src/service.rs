//! 转发主流程：选路 → 构造请求 → 发送 → 重试 → 结算 → 记账。
//!
//! ## 与重试相关的语义
//!
//! 只在「尚未向客户端输出任何字节」时重试。流式响应一旦开始下发，
//! 换渠道重试会造成内容拼接错乱，此时只能终止并记账（`partial`）。

use std::sync::Arc;
use std::time::{Duration, Instant};

use bytes::Bytes;
use dashmap::DashMap;
use futures::StreamExt;
use nac_channel::adapter;
use nac_channel::types::{Protocol, RelayContext, Usage};
use nac_channel::ChannelSelector;
use nac_core::error::{AppError, ErrorCode, Result};
use nac_core::model::{Channel, Token, User};
use nac_core::types::now_ts;
use nac_plugin::{Hook, HookContext, HookOutcome, PluginHost};
use nac_storage::LogSink;
use nac_storage::{consume_log, Store};
use serde_json::json;

use crate::client::{is_retryable_status, UpstreamClient, UpstreamResponse};
use crate::client::StreamTap;

/// 渠道实体缓存。热路径必须避免每次请求查库。
///
/// 由 API 层在启动与渠道变更后调用 `reload`；`get` 未命中时回落到仓储查询并回填。
#[derive(Debug, Default)]
pub struct ChannelCache {
    map: DashMap<i64, Arc<Channel>>,
}

impl ChannelCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reload(&self, channels: Vec<Channel>) {
        self.map.clear();
        for c in channels {
            self.map.insert(c.id, Arc::new(c));
        }
        tracing::debug!(count = self.map.len(), "渠道缓存已刷新");
    }

    pub fn put(&self, c: Channel) {
        self.map.insert(c.id, Arc::new(c));
    }

    pub fn remove(&self, id: i64) {
        self.map.remove(&id);
    }

    pub fn get(&self, id: i64) -> Option<Arc<Channel>> {
        self.map.get(&id).map(|v| v.clone())
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// 转发结果。
pub enum RelayOutput {
    /// 非流式：完整响应体。
    Json { status: u16, body: Bytes, content_type: String },
    /// 流式：字节流 + 旁路统计器。
    Stream {
        stream: std::pin::Pin<
            Box<dyn futures::Stream<Item = std::result::Result<Bytes, std::io::Error>> + Send>,
        >,
        status: u16,
        content_type: String,
    },
}

/// 结算上下文。流式场景要活到流结束，故整体 move 进 stream。
#[derive(Clone)]
struct SettleCtx {
    store: Store,
    logs: Arc<LogSink>,
    user_id: i64,
    username: String,
    token_id: i64,
    token_name: String,
    channel_id: i64,
    channel_name: String,
    model: String,
    group: String,
    ip: String,
    request_id: String,
    stream: bool,
    started: Instant,
    pre_consumed: i64,
    prompt_estimate: i64,
    billing: Arc<nac_billing::BillingEngine>,
}

pub struct RelayService {
    pub client: Arc<UpstreamClient>,
    pub selector: Arc<ChannelSelector>,
    pub billing: Arc<nac_billing::BillingEngine>,
    pub store: Store,
    pub plugins: Arc<dyn PluginHost>,
    pub logs: Arc<LogSink>,
    pub channels: Arc<ChannelCache>,
    pub sse_idle_timeout: Duration,
    pub max_retries: u32,
    pub passthrough_error: bool,
}

impl RelayService {
    /// 执行一次转发。
    pub async fn relay(
        &self,
        ctx: RelayContext,
        token: &Token,
        user: &User,
    ) -> Result<RelayOutput> {
        // ---- Hook：请求体改写 ----
        let mut ctx = ctx;
        if self.plugins.has_hook(Hook::RequestBodyRewrite) {
            let hc = HookContext::new(&ctx.request_id).with_data(json!({
                "path": ctx.path,
                "model": ctx.model,
                "body": String::from_utf8_lossy(&ctx.body),
            }));
            if let HookOutcome::Modified(v) = nac_plugin::run_or_continue(
                self.plugins.as_ref(),
                Hook::RequestBodyRewrite,
                hc,
            )
            .await
            {
                if let Some(body) = v.get("body").and_then(|b| b.as_str()) {
                    ctx.body = Bytes::from(body.to_string());
                }
                if let Some(model) = v.get("model").and_then(|m| m.as_str()) {
                    ctx.model = model.to_string();
                }
            }
        }

        // ---- 预扣 ----
        let max_completion = nac_billing::BillingEngine::estimate_max_completion(
            ctx.estimate_prompt_tokens(),
            ctx.max_tokens,
        );
        let pre = self.billing.pre_consume(
            &ctx.model,
            &ctx.group,
            ctx.estimate_prompt_tokens(),
            max_completion,
        );
        if pre.quota > 0 {
            // 余额不足直接拒绝，不打上游
            let ok = self.store.add_user_quota(user.id, -pre.quota).await?;
            if !ok {
                return Err(AppError::new(
                    ErrorCode::InsufficientQuota,
                    "额度不足，请充值后重试",
                ));
            }
        }

        // ---- 选路 ----
        let candidates = self.selector.select(&ctx.group, &ctx.model);
        if candidates.is_empty() {
            self.refund(user.id, pre.quota).await;
            return Err(self.no_route_error(&ctx));
        }

        let mut last_err: Option<AppError> = None;
        // 最多尝试 max_retries 个候选渠道；`take` 放在循环上，避免手写计数器
        let attempt_limit = self.max_retries.max(1) as usize;
        for sel in candidates.iter().take(attempt_limit) {
            let Some(channel) = self.load_channel(sel.channel_id).await? else {
                continue;
            };
            match self
                .try_channel(&ctx, token, user, &channel, &pre)
                .await
            {
                Ok(out) => return Ok(out),
                Err(e) => {
                    tracing::warn!(
                        channel_id = channel.id,
                        channel = %channel.name,
                        error = %e,
                        "渠道转发失败，尝试下一个"
                    );
                    if e.code != ErrorCode::InvalidRequest {
                        self.selector.breaker().record_failure(channel.id);
                        self.selector.breaker().record_error(channel.id, &e.message);
                    }
                    last_err = Some(e);
                    // 请求本身有问题时换渠道也无用
                    if matches!(
                        last_err.as_ref().map(|x| x.code),
                        Some(ErrorCode::InvalidRequest) | Some(ErrorCode::ContextLengthExceeded)
                    ) {
                        break;
                    }
                }
            }
        }

        self.refund(user.id, pre.quota).await;
        Err(last_err.unwrap_or_else(|| self.no_route_error(&ctx)))
    }

    async fn load_channel(&self, id: i64) -> Result<Option<Arc<Channel>>> {
        if let Some(c) = self.channels.get(id) {
            return Ok(Some(c));
        }
        match self.store.find_channel_by_id(id).await? {
            Some(c) => {
                self.channels.put(c.clone());
                Ok(Some(Arc::new(c)))
            }
            None => Ok(None),
        }
    }

    fn no_route_error(&self, ctx: &RelayContext) -> AppError {
        if self.selector.model_exists(&ctx.model) {
            AppError::new(
                ErrorCode::NoAvailableChannel,
                format!("当前分组 {} 下没有可用的 {} 渠道", ctx.group, ctx.model),
            )
        } else {
            AppError::new(
                ErrorCode::ModelNotFound,
                format!("模型 {} 不存在或未配置", ctx.model),
            )
        }
    }

    async fn refund(&self, user_id: i64, quota: i64) {
        if quota > 0 {
            if let Err(e) = self.store.add_user_quota(user_id, quota).await {
                tracing::error!(error = %e, user_id, quota, "预扣退还失败，需人工核对");
            }
        }
    }

    /// 对单个渠道尝试转发。
    async fn try_channel(
        &self,
        ctx: &RelayContext,
        token: &Token,
        user: &User,
        channel: &Channel,
        pre: &nac_billing::PreConsume,
    ) -> Result<RelayOutput> {
        let mut up = adapter::build_upstream_request(channel, ctx, 0)?;

        // ---- Hook：转发前 ----
        if self.plugins.has_hook(Hook::RequestForwardBefore) {
            let hc = HookContext::new(&ctx.request_id)
                .with_data(json!({ "url": up.url, "channel_id": channel.id }));
            if let HookOutcome::Modified(v) = nac_plugin::run_or_continue(
                self.plugins.as_ref(),
                Hook::RequestForwardBefore,
                hc,
            )
            .await
            {
                if let Some(u) = v.get("url").and_then(|x| x.as_str()) {
                    up.url = u.to_string();
                }
            }
        }

        let started = Instant::now();
        let resp = self.client.send(&up, ctx.stream).await;
        let resp = match resp {
            Ok(r) => r,
            Err(e) => {
                self.selector.breaker().record_failure(channel.id);
                return Err(e);
            }
        };
        let resp = UpstreamResponse::new(resp, up.protocol);

        if !resp.is_success() {
            let status = resp.status;
            let body = resp.bytes().await.unwrap_or_default();
            // 4xx 里的「请求问题」直接回给客户端，不重试
            if !is_retryable_status(status) {
                let msg = extract_error_message(&body);
                return Err(AppError::new(
                    ErrorCode::InvalidRequest,
                    format!("上游返回 {status}: {msg}"),
                ));
            }
            let msg = extract_error_message(&body);
            return Err(AppError::new(
                ErrorCode::UpstreamError,
                format!("上游返回 {status}: {msg}"),
            ));
        }

        self.selector.breaker().record_success(channel.id);

        let settle = SettleCtx {
            store: self.store.clone(),
            logs: self.logs.clone(),
            user_id: user.id,
            username: user.username.clone(),
            token_id: token.id,
            token_name: token.name.clone(),
            channel_id: channel.id,
            channel_name: channel.name.clone(),
            model: ctx.model.clone(),
            group: ctx.group.clone(),
            ip: ctx.client_ip.clone(),
            request_id: ctx.request_id.clone(),
            stream: ctx.stream,
            started,
            pre_consumed: pre.quota,
            prompt_estimate: ctx.estimate_prompt_tokens(),
            billing: self.billing.clone(),
        };

        if ctx.stream {
            self.build_stream(resp, settle).await
        } else {
            self.build_json(resp, settle, &ctx.model).await
        }
    }

    /// 非流式：读完整响应 → 协议转换 → 结算 → 返回。
    async fn build_json(
        &self,
        resp: UpstreamResponse,
        settle: SettleCtx,
        client_model: &str,
    ) -> Result<RelayOutput> {
        let protocol = resp.protocol;
        let raw = resp.bytes().await?;
        let body = match protocol {
            Protocol::Anthropic => adapter::anthropic_to_openai_response(&raw, client_model)?,
            Protocol::Gemini => adapter::gemini_to_openai_response(&raw, client_model)?,
            _ => raw,
        };
        let usage = crate::sse::extract_usage(&String::from_utf8_lossy(&body))
            .unwrap_or(Usage {
                prompt_tokens: settle.prompt_estimate,
                completion_tokens: 0,
                cached_tokens: 0,
            });
        settle_async(settle, usage).await;
        Ok(RelayOutput::Json {
            status: 200,
            body,
            content_type: "application/json".into(),
        })
    }

    /// 流式：转发字节，旁路累计 usage，流结束时结算。
    ///
    /// 两条路径：
    /// - **OpenAI 协议**：零拷贝直通（`StreamConverter` 原样返回入参）；
    /// - **Anthropic / Gemini**：逐帧改写成 OpenAI `chat.completion.chunk`，
    ///   否则 OpenAI SDK 会静默解析出空内容（见 [`crate::convert`]）。
    async fn build_stream(&self, resp: UpstreamResponse, settle: SettleCtx) -> Result<RelayOutput> {
        let protocol = resp.protocol;
        let status = resp.status;
        let idle = self.sse_idle_timeout;
        let model = settle.model.clone();
        let upstream = resp.into_stream();
        let tap = StreamTap::new();
        let conv = crate::convert::StreamConverter::new(protocol, &model);
        let content_type = "text/event-stream".to_string();

        let s = futures::stream::unfold(
            (
                Box::pin(upstream),
                tap,
                conv,
                std::collections::VecDeque::<Bytes>::new(),
                Some(settle),
                idle,
                false,
            ),
            |(mut inner, mut tap, mut conv, mut pending, mut settle, idle, mut done)| async move {
                loop {
                    // 先把上一轮转换产出的分片发完，再继续拉上游
                    if let Some(b) = pending.pop_front() {
                        return Some((Ok(b), (inner, tap, conv, pending, settle, idle, done)));
                    }
                    if done {
                        return None;
                    }
                    match tokio::time::timeout(idle, inner.next()).await {
                        Ok(Some(Ok(chunk))) => {
                            tap.feed(&chunk);
                            pending.extend(conv.push(&chunk));
                        }
                        Ok(Some(Err(e))) => {
                            tracing::warn!(error = %e, "上游流中断");
                            pending.clear();
                            return Some((Err(e), (inner, tap, conv, pending, settle, idle, true)));
                        }
                        Ok(None) => {
                            tap.finalize_usage();
                            let u = tap.usage;
                            pending.extend(conv.finish());
                            done = true;
                            if let Some(s) = settle.take() {
                                settle_async(s, u).await;
                            }
                        }
                        Err(_) => {
                            tracing::warn!(idle_secs = idle.as_secs(), "上游流空闲超时");
                            tap.finalize_usage();
                            let u = tap.usage;
                            pending.clear();
                            done = true;
                            if let Some(s) = settle.take() {
                                settle_async(s, u).await;
                            }
                        }
                    }
                }
            },
        );

        Ok(RelayOutput::Stream {
            stream: Box::pin(s),
            status,
            content_type,
        })
    }

    /// 校验令牌可用性（中继入口调用）。
    pub async fn authenticate(&self, token_key: &str) -> Result<(Token, User)> {
        let token = self
            .store
            .find_token_by_key(token_key)
            .await?
            .ok_or_else(|| {
                AppError::new(ErrorCode::InvalidApiKey, "无效的令牌")
                    .with_status(http::StatusCode::UNAUTHORIZED)
            })?;
        let now = now_ts();
        if token.status == nac_core::constant::token_status::DISABLED {
            return Err(AppError::new(ErrorCode::InvalidApiKey, "令牌已被禁用"));
        }
        if token.is_expired(now) {
            return Err(AppError::new(ErrorCode::TokenExpired, "令牌已过期"));
        }
        if token.is_exhausted() {
            return Err(AppError::new(
                ErrorCode::TokenQuotaExhausted,
                "令牌额度已用尽",
            ));
        }
        let user = self
            .store
            .find_user_by_id(token.user_id)
            .await?
            .ok_or_else(|| AppError::new(ErrorCode::InvalidApiKey, "令牌所属用户不存在"))?;
        if !user.is_enabled() {
            return Err(AppError::forbidden("账号已被封禁"));
        }
        // 令牌未指定分组时用用户默认分组
        let mut token = token;
        if token.group.trim().is_empty() {
            token.group = user.group.clone();
        }
        if token.group == "auto" {
            token.group = first_auto_group(&token.auto_groups).unwrap_or_else(|| "default".into());
        }
        Ok((token, user))
    }

    /// 记录一次失败请求的错误日志。
    pub fn log_error(&self, ctx: &RelayContext, user_id: i64, err: &AppError) {
        self.logs.try_send(nac_core::model::Log {
            user_id,
            created_at: now_ts(),
            r#type: nac_core::constant::log_type::ERROR,
            content: err.message.clone(),
            model_name: ctx.model.clone(),
            group: ctx.group.clone(),
            ip: ctx.client_ip.clone(),
            request_id: ctx.request_id.clone(),
            ..Default::default()
        });
    }
}

fn first_auto_group(json: &str) -> Option<String> {
    let v: Vec<String> = serde_json::from_str(json).ok()?;
    v.into_iter().find(|s| !s.trim().is_empty())
}

/// 从上游错误体里提取可读信息（尽量保留原始 message）。
fn extract_error_message(body: &[u8]) -> String {
    if let Ok(v) = serde_json::from_slice::<serde_json::Value>(body) {
        if let Some(m) = v
            .get("error")
            .and_then(|e| e.get("message"))
            .and_then(|m| m.as_str())
        {
            return m.chars().take(500).collect();
        }
        if let Some(m) = v.get("message").and_then(|m| m.as_str()) {
            return m.chars().take(500).collect();
        }
    }
    String::from_utf8_lossy(body).chars().take(500).collect()
}

/// 结算 + 记账 + 写日志。
async fn settle_async(s: SettleCtx, usage: Usage) {
    let bill = s
        .billing
        .calculate(
            &s.model,
            &s.group,
            usage.prompt_tokens,
            usage.completion_tokens,
            usage.cached_tokens,
        )
        .quota;
    let delta = bill - s.pre_consumed;

    // 补扣：可能因余额不足而部分失败（此时记录差额供对账）
    if delta > 0 {
        if let Err(e) = s.store.consume_user_quota(s.user_id, delta).await {
            tracing::error!(error = %e, user_id = s.user_id, delta, "结算补扣失败");
        }
    } else if delta < 0 {
        if let Err(e) = s.store.add_user_quota(s.user_id, -delta).await {
            tracing::error!(error = %e, user_id = s.user_id, "结算退还失败");
        }
    } else {
        // 无需调整，但仍要计一次请求数
        let _ = s.store.consume_user_quota(s.user_id, 0).await;
    }

    if let Err(e) = s.store.settle_token_quota(s.token_id, bill).await {
        tracing::warn!(error = %e, token_id = s.token_id, "令牌结算失败");
    }
    if let Err(e) = s.store.add_channel_used_quota(s.channel_id, bill).await {
        tracing::warn!(error = %e, "渠道用量累加失败");
    }

    let elapsed = s.started.elapsed().as_secs_f64();
    s.logs.try_send(consume_log(
        s.user_id,
        &s.username,
        s.token_id,
        &s.token_name,
        &s.model,
        bill,
        i32::try_from(usage.prompt_tokens).unwrap_or(i32::MAX),
        i32::try_from(usage.completion_tokens).unwrap_or(i32::MAX),
        elapsed,
        s.stream,
        s.channel_id,
        &s.channel_name,
        &s.group,
        &s.ip,
        &s.request_id,
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_cache_basic() {
        let c = ChannelCache::new();
        assert!(c.get(1).is_none());
        c.put(Channel { id: 1, name: "a".into(), ..Default::default() });
        assert_eq!(c.get(1).unwrap().name, "a");
        c.remove(1);
        assert!(c.get(1).is_none());
    }

    #[test]
    fn error_message_extraction() {
        assert_eq!(
            extract_error_message(br#"{"error":{"message":"bad key"}}"#),
            "bad key"
        );
        assert_eq!(extract_error_message(b"plain text"), "plain text");
        assert!(extract_error_message(b"").is_empty());
    }

    #[test]
    fn auto_group_pick() {
        assert_eq!(first_auto_group(r#"["vip","default"]"#), Some("vip".into()));
        assert_eq!(first_auto_group("[]"), None);
        assert_eq!(first_auto_group("bad"), None);
    }
}
