//! 渠道适配器：把「客户端 OpenAI 请求 + 渠道配置」编译成「上游 HTTP 请求」。
//!
//! ## 设计取舍：为什么是函数而不是 trait 对象
//!
//! 早期设计是 `trait Adapter { fn build(&self, ...) }` + 动态注册表。实际实现后发现：
//! 所有适配器的差异只体现在「路径 / 鉴权头 / body 改写」三处，且互斥于渠道类型而非
//! 运行时状态。用**单个函数 + 协议分派**，比 trait 对象少一次虚调用、少一份注册表，
//! 且编译器能做穷尽性检查（新增 `Protocol` 变体会编译报错提醒补分支）。
//!
//! ## 零拷贝边界
//!
//! OpenAI 兼容渠道（占绝大多数流量）：body **原样透传**，只改模型名时也尽量避免
//! 重新序列化——只有存在 `model_mapping` 或 `param_override` 才解析 JSON。
//! 非 OpenAI 协议必须做结构转换，此时无法避免一次解析 + 一次序列化。

use bytes::Bytes;
use http::{HeaderMap, HeaderName, HeaderValue};
use nac_core::error::{AppError, ErrorCode, Result};
use nac_core::model::Channel;
use serde_json::{json, Value};

use crate::types::{Protocol, RelayContext, UpstreamRequest};

/// 适配器行为标记（保留给插件 Hook 判定与统计）。
pub trait Adapter {
    fn protocol(&self) -> Protocol;
}

/// 各协议的默认上游地址。渠道未配置 `base_url` 时使用。
pub fn default_base_url(protocol: Protocol) -> &'static str {
    match protocol {
        Protocol::OpenAi => "https://api.openai.com",
        Protocol::Azure => "https://YOUR-RESOURCE.openai.azure.com",
        Protocol::Anthropic => "https://api.anthropic.com",
        Protocol::Gemini => "https://generativelanguage.googleapis.com",
        Protocol::Baidu => "https://aip.baidubce.com",
        Protocol::Xunfei => "https://spark-api-open.xf-yun.com",
        Protocol::Unknown => "https://api.openai.com",
    }
}

/// 构造上游请求。`key_index` 用于多 Key 渠道轮询。
pub fn build_upstream_request(
    channel: &Channel,
    ctx: &RelayContext,
    key_index: usize,
) -> Result<UpstreamRequest> {
    let protocol = Protocol::of_channel_type(channel.r#type);
    let key = channel
        .key_at(key_index)
        .ok_or_else(|| AppError::new(ErrorCode::NoAvailableChannel, "渠道未配置密钥"))?;
    let base = channel
        .base_url
        .as_deref()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| default_base_url(protocol))
        .trim_end_matches('/')
        .to_string();

    // 上游模型名：先做渠道级重定向
    let upstream_model = channel
        .model_redirect(&ctx.model)
        .unwrap_or_else(|| ctx.model.clone());

    let (url, body, headers) = match protocol {
        Protocol::Azure => build_azure(&base, channel, ctx, key, &upstream_model)?,
        Protocol::Anthropic => build_anthropic(&base, channel, ctx, key, &upstream_model)?,
        Protocol::Gemini => build_gemini(&base, channel, ctx, key, &upstream_model)?,
        _ => build_openai_compat(&base, channel, ctx, key, &upstream_model)?,
    };

    let mut headers = headers;
    apply_header_override(channel, &mut headers);

    Ok(UpstreamRequest {
        method: ctx.method.clone(),
        url,
        headers,
        body,
        protocol,
    })
}

// ---------------------------------------------------------------- OpenAI 兼容

fn build_openai_compat(
    base: &str,
    channel: &Channel,
    ctx: &RelayContext,
    key: &str,
    upstream_model: &str,
) -> Result<(String, Bytes, HeaderMap)> {
    // 客户端的 `/v1/xxx` 直接拼到 base 后；base 若已含 `/v1` 则不重复
    let path = normalize_path(base, &ctx.path);
    let url = format!("{base}{path}");

    let mut headers = forward_headers(&ctx.headers);
    headers.insert(
        http::header::AUTHORIZATION,
        HeaderValue::from_str(&format!("Bearer {key}"))
            .map_err(|_| AppError::internal("渠道密钥含非法字符"))?,
    );
    if let Some(org) = channel
        .openai_organization
        .as_deref()
        .filter(|s| !s.is_empty())
    {
        headers.insert(
            HeaderName::from_static("openai-organization"),
            HeaderValue::from_str(org).map_err(|_| AppError::internal("organization 非法"))?,
        );
    }

    let body = rewrite_body(
        &ctx.body,
        upstream_model,
        ctx.model.as_str(),
        &channel.param_override,
    )?;
    Ok((url, body, headers))
}

// ---------------------------------------------------------------- Azure

fn build_azure(
    base: &str,
    channel: &Channel,
    ctx: &RelayContext,
    key: &str,
    upstream_model: &str,
) -> Result<(String, Bytes, HeaderMap)> {
    // Azure 路径：/openai/deployments/{deployment}/{op}?api-version=xxx
    let op = ctx
        .path
        .trim_start_matches('/')
        .trim_start_matches("v1/")
        .to_string();
    let api_version = azure_api_version(channel);
    let url = if base.contains("/openai/deployments/") {
        // 渠道已给出完整 deployment 路径
        format!("{base}/{op}?api-version={api_version}")
    } else {
        let deployment = upstream_model.replace('.', "");
        format!("{base}/openai/deployments/{deployment}/{op}?api-version={api_version}")
    };

    let mut headers = forward_headers(&ctx.headers);
    headers.insert(
        HeaderName::from_static("api-key"),
        HeaderValue::from_str(key).map_err(|_| AppError::internal("渠道密钥含非法字符"))?,
    );
    let body = rewrite_body(
        &ctx.body,
        upstream_model,
        ctx.model.as_str(),
        &channel.param_override,
    )?;
    Ok((url, body, headers))
}

/// 从渠道 `other` 配置读取 `api_version`，缺省用稳定版。
fn azure_api_version(channel: &Channel) -> String {
    let v: Value = serde_json::from_str(&channel.other).unwrap_or(Value::Null);
    v.get("api_version")
        .and_then(|x| x.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("2024-10-21")
        .to_string()
}

// ---------------------------------------------------------------- Anthropic

fn build_anthropic(
    base: &str,
    _channel: &Channel,
    ctx: &RelayContext,
    key: &str,
    upstream_model: &str,
) -> Result<(String, Bytes, HeaderMap)> {
    // `/v1/chat/completions` → `/v1/messages`
    let url = format!("{base}/v1/messages");

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("x-api-key"),
        HeaderValue::from_str(key).map_err(|_| AppError::internal("渠道密钥含非法字符"))?,
    );
    headers.insert(
        HeaderName::from_static("anthropic-version"),
        HeaderValue::from_static("2023-06-01"),
    );
    headers.insert(
        http::header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    if ctx.stream {
        headers.insert(
            http::header::ACCEPT,
            HeaderValue::from_static("text/event-stream"),
        );
    }

    let body = openai_to_anthropic(&ctx.body, upstream_model)?;
    Ok((url, body, headers))
}

/// OpenAI Chat Completions → Anthropic Messages。
///
/// 差异点（必须处理，否则上游 400）：
/// 1. `system` 消息要提到顶层 `system` 字段，不能留在 messages 里；
/// 2. `max_tokens` 是**必填**；
/// 3. `temperature` 上限 1.0（OpenAI 允许到 2.0）；
/// 4. 内容可以是字符串或 content block 数组，需统一成 block 数组。
pub fn openai_to_anthropic(body: &[u8], model: &str) -> Result<Bytes> {
    let v: Value = serde_json::from_slice(body)
        .map_err(|e| AppError::bad_request(format!("请求体不是合法 JSON: {e}")))?;

    let mut system_parts: Vec<String> = Vec::new();
    let mut msgs: Vec<Value> = Vec::new();

    if let Some(arr) = v.get("messages").and_then(|m| m.as_array()) {
        for m in arr {
            let role = m.get("role").and_then(|r| r.as_str()).unwrap_or("user");
            let content = m.get("content").cloned().unwrap_or(Value::Null);
            if role == "system" || role == "developer" {
                if let Some(s) = content.as_str() {
                    system_parts.push(s.to_string());
                } else if let Some(blocks) = content.as_array() {
                    for b in blocks {
                        if let Some(t) = b.get("text").and_then(|t| t.as_str()) {
                            system_parts.push(t.to_string());
                        }
                    }
                }
                continue;
            }
            let role = if role == "assistant" {
                "assistant"
            } else {
                "user"
            };
            msgs.push(json!({ "role": role, "content": normalize_blocks(&content) }));
        }
    }

    let max_tokens = v
        .get("max_tokens")
        .or_else(|| v.get("max_completion_tokens"))
        .and_then(|x| x.as_i64())
        .unwrap_or(4096);

    let mut out = json!({
        "model": model,
        "messages": msgs,
        "max_tokens": max_tokens,
    });
    if !system_parts.is_empty() {
        out["system"] = json!(system_parts.join("\n\n"));
    }
    if let Some(t) = v.get("temperature").and_then(|x| x.as_f64()) {
        out["temperature"] = json!(t.min(1.0));
    }
    if let Some(p) = v.get("top_p").and_then(|x| x.as_f64()) {
        out["top_p"] = json!(p);
    }
    if let Some(s) = v.get("stream").and_then(|x| x.as_bool()) {
        out["stream"] = json!(s);
    }
    if let Some(stop) = v.get("stop") {
        let stops: Vec<String> = match stop {
            Value::String(s) => vec![s.clone()],
            Value::Array(a) => a
                .iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect(),
            _ => vec![],
        };
        if !stops.is_empty() {
            out["stop_sequences"] = json!(stops);
        }
    }

    serde_json::to_vec(&out)
        .map(Bytes::from)
        .map_err(|e| AppError::internal(format!("序列化失败: {e}")))
}

/// 把 OpenAI 的 `content`（字符串或 block 数组）统一成 Anthropic block 数组。
fn normalize_blocks(content: &Value) -> Value {
    match content {
        Value::String(s) => json!([{ "type": "text", "text": s }]),
        Value::Array(a) => {
            let blocks: Vec<Value> = a
                .iter()
                .filter_map(|b| {
                    let ty = b.get("type").and_then(|t| t.as_str())?;
                    match ty {
                        "text" => Some(json!({
                            "type": "text",
                            "text": b.get("text").cloned().unwrap_or(Value::String(String::new())),
                        })),
                        "image_url" => {
                            let url = b
                                .get("image_url")
                                .and_then(|i| i.get("url"))
                                .and_then(|u| u.as_str())
                                .unwrap_or_default();
                            parse_data_url(url).map(|(media, data)| {
                                json!({
                                    "type": "image",
                                    "source": { "type": "base64", "media_type": media, "data": data }
                                })
                            })
                        }
                        _ => None,
                    }
                })
                .collect();
            json!(blocks)
        }
        _ => json!([]),
    }
}

/// `data:image/png;base64,xxxx` → (mime, base64)
fn parse_data_url(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("data:")?;
    let (meta, data) = rest.split_once(',')?;
    let mime = meta.strip_suffix(";base64").unwrap_or(meta);
    Some((mime.to_string(), data.to_string()))
}

// ---------------------------------------------------------------- Gemini

fn build_gemini(
    base: &str,
    channel: &Channel,
    ctx: &RelayContext,
    key: &str,
    upstream_model: &str,
) -> Result<(String, Bytes, HeaderMap)> {
    let action = if ctx.stream {
        "streamGenerateContent"
    } else {
        "generateContent"
    };
    // key 走 query 而非 header：Gemini 同时支持两种，query 更通用（代理网关也能透传）
    let url = format!("{base}/v1beta/models/{upstream_model}:{action}?key={key}");

    let mut headers = HeaderMap::new();
    headers.insert(
        http::header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    let body = openai_to_gemini(&ctx.body, &channel.param_override)?;
    Ok((url, body, headers))
}

/// OpenAI Chat → Gemini `generateContent`。
///
/// 关键差异：`contents[].parts[].text`、系统提示走 `systemInstruction`、
/// 生成参数放在 `generationConfig`。
pub fn openai_to_gemini(body: &[u8], param_override: &str) -> Result<Bytes> {
    let v: Value = serde_json::from_slice(body)
        .map_err(|e| AppError::bad_request(format!("请求体不是合法 JSON: {e}")))?;

    let mut system_parts: Vec<Value> = Vec::new();
    let mut contents: Vec<Value> = Vec::new();

    if let Some(arr) = v.get("messages").and_then(|m| m.as_array()) {
        for m in arr {
            let role = m.get("role").and_then(|r| r.as_str()).unwrap_or("user");
            let content = m.get("content").cloned().unwrap_or(Value::Null);
            let texts = collect_texts(&content);
            if role == "system" || role == "developer" {
                for t in texts {
                    system_parts.push(json!({ "text": t }));
                }
                continue;
            }
            let gemini_role = if role == "assistant" { "model" } else { "user" };
            let parts: Vec<Value> = texts.into_iter().map(|t| json!({ "text": t })).collect();
            if !parts.is_empty() {
                contents.push(json!({ "role": gemini_role, "parts": parts }));
            }
        }
    }

    let mut generation_config = json!({});
    if let Some(t) = v.get("temperature").and_then(|x| x.as_f64()) {
        generation_config["temperature"] = json!(t);
    }
    if let Some(p) = v.get("top_p").and_then(|x| x.as_f64()) {
        generation_config["topP"] = json!(p);
    }
    if let Some(m) = v
        .get("max_tokens")
        .or_else(|| v.get("max_completion_tokens"))
        .and_then(|x| x.as_i64())
    {
        generation_config["maxOutputTokens"] = json!(m);
    }

    let mut out = json!({
        "contents": contents,
        "generationConfig": generation_config,
    });
    if !system_parts.is_empty() {
        out["systemInstruction"] = json!({ "parts": system_parts });
    }
    merge_override(&mut out, param_override);

    serde_json::to_vec(&out)
        .map(Bytes::from)
        .map_err(|e| AppError::internal(format!("序列化失败: {e}")))
}

fn collect_texts(content: &Value) -> Vec<String> {
    match content {
        Value::String(s) => vec![s.clone()],
        Value::Array(a) => a
            .iter()
            .filter_map(|b| {
                if b.get("type").and_then(|t| t.as_str()) == Some("text") {
                    b.get("text").and_then(|t| t.as_str()).map(String::from)
                } else {
                    b.as_str().map(String::from)
                }
            })
            .collect(),
        _ => vec![],
    }
}

// ---------------------------------------------------------------- 公共工具

/// 拼接路径，避免 `/v1` 重复。
fn normalize_path(base: &str, client_path: &str) -> String {
    let p = client_path.trim_start_matches('/');
    if base.ends_with("/v1") && (p.starts_with("v1/") || p == "v1") {
        format!("/{}", p.trim_start_matches("v1/").trim_start_matches("v1"))
    } else if p.is_empty() {
        String::new()
    } else {
        format!("/{p}")
    }
}

/// 需要透传给上游的请求头白名单。
///
/// 不能全量转发：`host`/`content-length` 等由 reqwest 重算，`authorization` 必须
/// 换成渠道密钥，`accept-encoding` 要放开以便上游压缩（reqwest 自动解压）。
fn forward_headers(src: &HeaderMap) -> HeaderMap {
    const ALLOW: &[&str] = &[
        "content-type",
        "accept",
        "user-agent",
        "openai-beta",
        "x-stainless-lang",
        "x-stainless-package-version",
    ];
    let mut out = HeaderMap::new();
    for (k, v) in src.iter() {
        if ALLOW.contains(&k.as_str()) {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

/// 改写请求体：替换模型名 + 应用参数覆盖。无改写时**原样返回**（零拷贝）。
fn rewrite_body(
    body: &Bytes,
    upstream_model: &str,
    client_model: &str,
    param_override: &str,
) -> Result<Bytes> {
    let need_model_rewrite = upstream_model != client_model;
    let need_override = !param_override.trim().is_empty() && param_override.trim() != "{}";
    if !need_model_rewrite && !need_override {
        return Ok(body.clone());
    }
    let mut v: Value = serde_json::from_slice(body)
        .map_err(|e| AppError::bad_request(format!("请求体不是合法 JSON: {e}")))?;
    if need_model_rewrite {
        v["model"] = json!(upstream_model);
    }
    merge_override(&mut v, param_override);
    serde_json::to_vec(&v)
        .map(Bytes::from)
        .map_err(|e| AppError::internal(format!("序列化失败: {e}")))
}

/// 深度合并参数覆盖。数组按下标覆盖，对象递归合并。
///
/// 覆盖语义：**渠道配置优先**。管理员在渠道上写的值必须能压过客户端传的值
/// （典型用途：强制 `temperature=0`、注入 `safety_settings`）。
fn merge_override(target: &mut Value, override_json: &str) {
    if override_json.trim().is_empty() || override_json.trim() == "{}" {
        return;
    }
    let Ok(ov) = serde_json::from_str::<Value>(override_json) else {
        tracing::warn!("param_override 不是合法 JSON，已忽略");
        return;
    };
    merge_value(target, &ov);
}

fn merge_value(target: &mut Value, ov: &Value) {
    match (target, ov) {
        (Value::Object(t), Value::Object(o)) => {
            for (k, v) in o {
                match t.get_mut(k) {
                    Some(tv) if tv.is_object() && v.is_object() => merge_value(tv, v),
                    _ => {
                        t.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (t, o) => *t = o.clone(),
    }
}

/// 应用 `header_override`（JSON 对象，字符串值）。
fn apply_header_override(channel: &Channel, headers: &mut HeaderMap) {
    let raw = &channel.header_override;
    if raw.trim().is_empty() || raw.trim() == "{}" {
        return;
    }
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(raw) else {
        tracing::warn!(
            channel_id = channel.id,
            "header_override 不是合法 JSON 对象，已忽略"
        );
        return;
    };
    for (k, v) in map {
        let Some(s) = v.as_str() else { continue };
        let (Ok(name), Ok(val)) = (
            HeaderName::from_bytes(k.as_bytes()),
            HeaderValue::from_str(s),
        ) else {
            tracing::warn!(header = %k, "非法的 header_override 项，已跳过");
            continue;
        };
        headers.insert(name, val);
    }
}

/// 把上游 Anthropic 响应转成 OpenAI 格式（非流式）。
pub fn anthropic_to_openai_response(body: &[u8], model: &str) -> Result<Bytes> {
    let v: Value = serde_json::from_slice(body)
        .map_err(|e| AppError::new(ErrorCode::UpstreamError, format!("上游响应解析失败: {e}")))?;
    let text = v
        .get("content")
        .and_then(|c| c.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|b| b.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();
    let usage = v.get("usage").cloned().unwrap_or(json!({}));
    let out = json!({
        "id": v.get("id").cloned().unwrap_or(json!(format!("chatcmpl-{}", uuid::Uuid::new_v4()))),
        "object": "chat.completion",
        "created": nac_core::types::now_ts(),
        "model": model,
        "choices": [{
            "index": 0,
            "message": { "role": "assistant", "content": text },
            "finish_reason": map_anthropic_finish(v.get("stop_reason").and_then(|s| s.as_str())),
        }],
        "usage": {
            "prompt_tokens": usage.get("input_tokens").and_then(|x| x.as_i64()).unwrap_or(0),
            "completion_tokens": usage.get("output_tokens").and_then(|x| x.as_i64()).unwrap_or(0),
            "total_tokens": usage.get("input_tokens").and_then(|x| x.as_i64()).unwrap_or(0)
                + usage.get("output_tokens").and_then(|x| x.as_i64()).unwrap_or(0),
        }
    });
    serde_json::to_vec(&out)
        .map(Bytes::from)
        .map_err(|e| AppError::internal(format!("序列化失败: {e}")))
}

fn map_anthropic_finish(reason: Option<&str>) -> &'static str {
    match reason {
        Some("end_turn") | Some("stop_sequence") => "stop",
        Some("max_tokens") => "length",
        Some("tool_use") => "tool_calls",
        _ => "stop",
    }
}

/// 把上游 Gemini 响应转成 OpenAI 格式。
pub fn gemini_to_openai_response(body: &[u8], model: &str) -> Result<Bytes> {
    let v: Value = serde_json::from_slice(body)
        .map_err(|e| AppError::new(ErrorCode::UpstreamError, format!("上游响应解析失败: {e}")))?;
    let candidate = v
        .get("candidates")
        .and_then(|c| c.as_array())
        .and_then(|a| a.first())
        .cloned()
        .unwrap_or(Value::Null);
    let text = candidate
        .get("content")
        .and_then(|c| c.get("parts"))
        .and_then(|p| p.as_array())
        .map(|parts| {
            parts
                .iter()
                .filter_map(|p| p.get("text").and_then(|t| t.as_str()))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();
    let usage = v.get("usageMetadata").cloned().unwrap_or(json!({}));
    let out = json!({
        "id": format!("chatcmpl-{}", uuid::Uuid::new_v4()),
        "object": "chat.completion",
        "created": nac_core::types::now_ts(),
        "model": model,
        "choices": [{
            "index": 0,
            "message": { "role": "assistant", "content": text },
            "finish_reason": match candidate.get("finishReason").and_then(|s| s.as_str()) {
                Some("MAX_TOKENS") => "length",
                _ => "stop",
            },
        }],
        "usage": {
            "prompt_tokens": usage.get("promptTokenCount").and_then(|x| x.as_i64()).unwrap_or(0),
            "completion_tokens": usage.get("candidatesTokenCount").and_then(|x| x.as_i64()).unwrap_or(0),
            "total_tokens": usage.get("totalTokenCount").and_then(|x| x.as_i64()).unwrap_or(0),
        }
    });
    serde_json::to_vec(&out)
        .map(Bytes::from)
        .map_err(|e| AppError::internal(format!("序列化失败: {e}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::Method;

    fn channel(t: i32, base: Option<&str>) -> Channel {
        Channel {
            id: 1,
            r#type: t,
            key: "sk-test\nsk-second".into(),
            status: 1,
            name: "c".into(),
            models: "gpt-4o".into(),
            group: "default".into(),
            base_url: base.map(String::from),
            ..Default::default()
        }
    }

    fn ctx() -> RelayContext {
        RelayContext {
            path: "/v1/chat/completions".into(),
            method: Method::POST,
            body: Bytes::from(r#"{"model":"gpt-4o","messages":[{"role":"user","content":"hi"}]}"#),
            headers: HeaderMap::new(),
            model: "gpt-4o".into(),
            group: "default".into(),
            stream: false,
            request_id: "r".into(),
            client_ip: "1.1.1.1".into(),
            max_tokens: None,
        }
    }

    #[test]
    fn openai_request_shape() {
        let c = channel(nac_core::constant::channel_type::OPENAI, None);
        let r = build_upstream_request(&c, &ctx(), 0).unwrap();
        assert_eq!(r.url, "https://api.openai.com/v1/chat/completions");
        assert_eq!(r.headers["authorization"], "Bearer sk-test");
        assert_eq!(r.protocol, Protocol::OpenAi);
        // 无改写时 body 必须原样（零拷贝）
        assert_eq!(&r.body[..], &ctx().body[..]);
    }

    #[test]
    fn multi_key_rotation() {
        let c = channel(nac_core::constant::channel_type::OPENAI, None);
        let r0 = build_upstream_request(&c, &ctx(), 0).unwrap();
        let r1 = build_upstream_request(&c, &ctx(), 1).unwrap();
        assert_eq!(r0.headers["authorization"], "Bearer sk-test");
        assert_eq!(r1.headers["authorization"], "Bearer sk-second");
        let r2 = build_upstream_request(&c, &ctx(), 2).unwrap();
        assert_eq!(r2.headers["authorization"], "Bearer sk-test", "应回绕");
    }

    #[test]
    fn base_with_v1_does_not_duplicate() {
        let c = channel(
            nac_core::constant::channel_type::DEEPSEEK,
            Some("https://api.deepseek.com/v1"),
        );
        let r = build_upstream_request(&c, &ctx(), 0).unwrap();
        assert_eq!(r.url, "https://api.deepseek.com/v1/chat/completions");
    }

    #[test]
    fn model_mapping_rewrites_body() {
        let mut c = channel(nac_core::constant::channel_type::OPENAI, None);
        c.model_mapping = r#"{"gpt-4o":"gpt-4o-2024-11-20"}"#.into();
        let r = build_upstream_request(&c, &ctx(), 0).unwrap();
        let v: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(v["model"], "gpt-4o-2024-11-20");
    }

    #[test]
    fn param_override_wins() {
        let mut c = channel(nac_core::constant::channel_type::OPENAI, None);
        c.param_override = r#"{"temperature":0,"top_p":0.1}"#.into();
        let r = build_upstream_request(&c, &ctx(), 0).unwrap();
        let v: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(v["temperature"], 0.0);
        assert_eq!(v["top_p"], 0.1);
    }

    #[test]
    fn header_override_applied() {
        let mut c = channel(nac_core::constant::channel_type::OPENAI, None);
        c.header_override = r#"{"x-custom":"v1"}"#.into();
        let r = build_upstream_request(&c, &ctx(), 0).unwrap();
        assert_eq!(r.headers["x-custom"], "v1");
    }

    #[test]
    fn azure_path_and_auth() {
        let c = channel(
            nac_core::constant::channel_type::AZURE,
            Some("https://res.openai.azure.com"),
        );
        let r = build_upstream_request(&c, &ctx(), 0).unwrap();
        assert!(
            r.url
                .contains("/openai/deployments/gpt-4o/chat/completions"),
            "{}",
            r.url
        );
        assert!(r.url.contains("api-version="));
        assert_eq!(r.headers["api-key"], "sk-test");
    }

    #[test]
    fn anthropic_body_transform() {
        let c = channel(nac_core::constant::channel_type::ANTHROPIC, None);
        let r = build_upstream_request(&c, &ctx(), 0).unwrap();
        assert_eq!(r.url, "https://api.anthropic.com/v1/messages");
        assert_eq!(r.headers["x-api-key"], "sk-test");
        assert_eq!(r.headers["anthropic-version"], "2023-06-01");
        let v: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(v["model"], "gpt-4o");
        assert!(v["max_tokens"].as_i64().unwrap() > 0, "max_tokens 必填");
        assert_eq!(v["messages"][0]["content"][0]["type"], "text");
    }

    #[test]
    fn anthropic_extracts_system_and_clamps_temperature() {
        let body = br#"{"model":"claude-3-5-sonnet","temperature":1.8,
            "messages":[{"role":"system","content":"be nice"},{"role":"user","content":"hi"}]}"#;
        let out = openai_to_anthropic(body, "claude-3-5-sonnet").unwrap();
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v["system"], "be nice");
        assert_eq!(
            v["messages"].as_array().unwrap().len(),
            1,
            "system 不应留在 messages"
        );
        assert_eq!(v["temperature"].as_f64().unwrap(), 1.0);
    }

    #[test]
    fn gemini_request_shape() {
        let c = channel(nac_core::constant::channel_type::GEMINI, None);
        let r = build_upstream_request(&c, &ctx(), 0).unwrap();
        assert!(r.url.contains(":generateContent?key=sk-test"), "{}", r.url);
        let v: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(v["contents"][0]["parts"][0]["text"], "hi");
    }

    #[test]
    fn gemini_stream_uses_stream_endpoint() {
        let c = channel(nac_core::constant::channel_type::GEMINI, None);
        let mut cx = ctx();
        cx.stream = true;
        let r = build_upstream_request(&c, &cx, 0).unwrap();
        assert!(r.url.contains(":streamGenerateContent"));
    }

    #[test]
    fn anthropic_response_converted() {
        let raw = br#"{"id":"msg_1","content":[{"type":"text","text":"hello"}],
            "stop_reason":"end_turn","usage":{"input_tokens":10,"output_tokens":5}}"#;
        let out = anthropic_to_openai_response(raw, "claude-3-5-sonnet").unwrap();
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v["object"], "chat.completion");
        assert_eq!(v["choices"][0]["message"]["content"], "hello");
        assert_eq!(v["usage"]["prompt_tokens"], 10);
        assert_eq!(v["usage"]["total_tokens"], 15);
    }

    #[test]
    fn gemini_response_converted() {
        let raw = br#"{"candidates":[{"content":{"parts":[{"text":"yo"}]},"finishReason":"STOP"}],
            "usageMetadata":{"promptTokenCount":3,"candidatesTokenCount":2,"totalTokenCount":5}}"#;
        let out = gemini_to_openai_response(raw, "gemini-2.0-flash").unwrap();
        let v: Value = serde_json::from_slice(&out).unwrap();
        assert_eq!(v["choices"][0]["message"]["content"], "yo");
        assert_eq!(v["usage"]["total_tokens"], 5);
    }

    #[test]
    fn data_url_parsing() {
        assert_eq!(
            parse_data_url("data:image/png;base64,AAAA"),
            Some(("image/png".into(), "AAAA".into()))
        );
        assert_eq!(parse_data_url("https://x/y.png"), None);
    }

    #[test]
    fn missing_key_rejected() {
        let mut c = channel(nac_core::constant::channel_type::OPENAI, None);
        c.key = String::new();
        let e = build_upstream_request(&c, &ctx(), 0).unwrap_err();
        assert_eq!(e.code, ErrorCode::NoAvailableChannel);
    }

    #[test]
    fn invalid_override_ignored_not_fatal() {
        let mut c = channel(nac_core::constant::channel_type::OPENAI, None);
        c.param_override = "not json".into();
        let r = build_upstream_request(&c, &ctx(), 0).unwrap();
        // 不应 panic 或报错，body 保持原样
        assert!(serde_json::from_slice::<Value>(&r.body).is_ok());
    }
}
