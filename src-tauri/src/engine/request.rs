//! 单请求执行：发送 → 计时打点 → 流式/非流式解析 → 错误分类（FR-4.3/4.4/4.5、FR-5.2/5.3）。

use std::time::Duration;

use reqwest::header::HeaderMap;

use eventsource_stream::Eventsource;
use futures_util::StreamExt;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::models::{redact_secret, ErrorClass, TestConfig};
use crate::protocol::{estimator, ProtocolAdapter, UsageInfo};

use super::client;

/// 逐 chunk 时间线采样（相对请求发起，ms；content_len 为本增量字符数）
#[derive(Debug, Clone, serde::Serialize)]
pub struct ChunkSample {
    pub offset_ms: f64,
    pub content_len: u32,
}

/// 一次请求的完整观测结果
#[derive(Debug, Clone, serde::Serialize)]
pub struct RequestOutcome {
    pub seq: u64,
    pub is_stream: bool,
    pub is_warmup: bool,
    pub is_retry: bool,
    /// 相对 run t0 的发起时刻
    pub t_start_ms: f64,
    /// 建连耗时（仅每请求新建连接模式测量）
    pub conn_ms: Option<f64>,
    /// HTTP 首字节（响应头到达），相对请求发起
    pub first_byte_ms: Option<f64>,
    /// 首个含内容增量（流式）；非流式=完整响应首字节（分列统计，FR-5.2）
    pub ttft_ms: Option<f64>,
    /// 末 token 时刻（流式）
    pub last_token_ms: Option<f64>,
    pub e2e_ms: f64,
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
    pub usage_from_api: bool,
    pub ok: bool,
    pub http_code: Option<u16>,
    pub error_class: Option<ErrorClass>,
    /// 失败时的响应/错误文本（截断脱敏）；成功响应按设计不落库，见日志页说明
    pub error_snippet: Option<String>,
    /// 输出内容累计字符数
    pub content_chars: u64,
    pub chunks: Vec<ChunkSample>,
    /// 实际发出的请求 URL（脱敏，供日志页排查协议/路径问题）
    pub request_url: Option<String>,
    /// 实际发出的请求 body（JSON 文本，截断），供日志页排查
    pub request_body: Option<String>,
    /// 过滤、脱敏、限长后的响应头 JSON（成功与失败响应均记录）。
    pub response_headers: Option<String>,
    /// 按渠道配置从响应头提取的服务端请求 ID。
    pub request_id: Option<String>,
    pub upstream_request_id: Option<String>,
}

/// 日志页请求体展示上限：兼顾排查可用性与大批量压测时的存储体积
const LOG_BODY_MAX_CHARS: usize = 4000;
const LOG_HEADERS_MAX_CHARS: usize = 16 * 1024;

impl RequestOutcome {
    /// TPOT =（末 token − 首 token）÷（输出 token − 1），PRD §13
    pub fn tpot_ms(&self) -> Option<f64> {
        let (first, last) = (self.ttft_ms?, self.last_token_ms?);
        let tokens = self.completion_tokens?;
        if !self.is_stream || tokens < 2 || last <= first {
            return None;
        }
        Some((last - first) / (tokens - 1) as f64)
    }

    /// 生成速率 tokens/s（生成阶段时长口径）
    pub fn tokens_per_sec(&self) -> Option<f64> {
        let tokens = self.completion_tokens?;
        if tokens == 0 {
            return None;
        }
        let gen_span_ms = if self.is_stream {
            let (first, last) = (self.ttft_ms?, self.last_token_ms?);
            (last - first).max(1.0)
        } else {
            self.e2e_ms.max(1.0)
        };
        Some(tokens as f64 / (gen_span_ms / 1000.0))
    }
}

/// 请求中断（取消）——不产生记录
pub struct Cancelled;

/// 执行一次请求。取消返回 Err(Cancelled)，其余情况都产出 RequestOutcome。
#[allow(clippy::too_many_arguments)]
pub async fn execute_one(
    http: &reqwest::Client,
    cfg: &TestConfig,
    adapter: &dyn ProtocolAdapter,
    prompt: &str,
    seq: u64,
    is_stream: bool,
    is_warmup: bool,
    is_retry: bool,
    run_t0: Instant,
    cancel: &CancellationToken,
) -> Result<RequestOutcome, Cancelled> {
    let built = adapter.build_request(cfg, prompt, is_stream);

    // 日志页数据：记录实际发出的 URL/body（Key 不会出现在这两者中，仍做兜底脱敏）。
    let logged_url = Some(sanitize(&built.url, cfg));
    let logged_body = serde_json::to_string(&built.body)
        .ok()
        .map(|s| truncate(&s, LOG_BODY_MAX_CHARS));

    // 建连耗时（诊断用，独立握手测量，不影响主请求）
    let conn_ms = if !cfg.connection_reuse {
        client::measure_conn(&built.url, cfg.proxy.as_deref()).await
    } else {
        None
    };

    let started = Instant::now();
    let mut out = RequestOutcome {
        seq,
        is_stream,
        is_warmup,
        is_retry,
        t_start_ms: dur_ms(run_t0, started),
        conn_ms,
        first_byte_ms: None,
        ttft_ms: None,
        last_token_ms: None,
        e2e_ms: 0.0,
        prompt_tokens: None,
        completion_tokens: None,
        usage_from_api: false,
        ok: false,
        http_code: None,
        error_class: None,
        error_snippet: None,
        content_chars: 0,
        chunks: Vec::new(),
        request_url: logged_url,
        request_body: logged_body,
        response_headers: None,
        request_id: None,
        upstream_request_id: None,
    };
    let total_deadline = started + Duration::from_secs(cfg.timeout_secs.max(1));

    let mut req = http.post(&built.url);
    for (k, v) in &built.headers {
        req = req.header(k, v);
    }
    req = req.json(&built.body);

    // --- 发送，等响应头 ---
    let resp = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(Cancelled),
        _ = tokio::time::sleep_until(total_deadline) => {
            finish_err(&mut out, started, ErrorClass::TimeoutTotal, None, "总超时（等待响应头）", cfg);
            return Ok(out);
        }
        r = req.send() => r,
    };

    let resp = match resp {
        Ok(r) => r,
        Err(e) => {
            let class = classify_reqwest(&e);
            finish_err(&mut out, started, class, None, &e.to_string(), cfg);
            return Ok(out);
        }
    };

    out.first_byte_ms = Some(dur_ms(started, Instant::now()));
    let (headers, request_id, upstream_request_id) = capture_response_headers(resp.headers(), cfg);
    out.response_headers = headers;
    out.request_id = request_id;
    out.upstream_request_id = upstream_request_id;
    let status = resp.status();
    out.http_code = Some(status.as_u16());

    // --- 非 2xx：读片段分类 ---
    if !status.is_success() {
        let body = read_snippet(resp, total_deadline).await;
        finish_err(&mut out, started, ErrorClass::HttpError, Some(status.as_u16()), &body, cfg);
        return Ok(out);
    }

    if is_stream {
        run_stream(&mut out, resp, cfg, adapter, prompt, started, total_deadline, cancel).await?;
    } else {
        run_non_stream(&mut out, resp, cfg, adapter, prompt, started, total_deadline, cancel)
            .await?;
    }
    Ok(out)
}

// ---------------------------------------------------------------------------
// 流式
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
async fn run_stream(
    out: &mut RequestOutcome,
    resp: reqwest::Response,
    cfg: &TestConfig,
    adapter: &dyn ProtocolAdapter,
    prompt: &str,
    started: Instant,
    total_deadline: Instant,
    cancel: &CancellationToken,
) -> Result<(), Cancelled> {
    let ft_deadline = started + Duration::from_secs(cfg.first_token_timeout_secs.max(1));
    let mut parser = adapter.make_parser();
    let mut stream = resp.bytes_stream().eventsource();

    let mut usage = UsageInfo::default();
    let mut got_usage = false;
    let mut terminated = false;
    let mut content_buf = String::new();
    let mut parse_issue: Option<String> = None;

    loop {
        let waiting_first = out.ttft_ms.is_none();
        let deadline = if waiting_first {
            ft_deadline.min(total_deadline)
        } else {
            total_deadline
        };

        let ev = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(Cancelled),
            _ = tokio::time::sleep_until(deadline) => {
                let class = if waiting_first && ft_deadline <= total_deadline {
                    ErrorClass::TimeoutFirstToken
                } else {
                    ErrorClass::TimeoutTotal
                };
                let msg = if class == ErrorClass::TimeoutFirstToken {
                    format!("首包超时 > {}s", cfg.first_token_timeout_secs)
                } else {
                    format!("总超时 > {}s", cfg.timeout_secs)
                };
                finish_err(out, started, class, out.http_code, &msg, cfg);
                return Ok(());
            }
            ev = stream.next() => ev,
        };

        match ev {
            Some(Ok(event)) => {
                let update = parser.on_event(&event.event, &event.data);
                if let Some(text) = update.content {
                    let now_ms = dur_ms(started, Instant::now());
                    if out.ttft_ms.is_none() {
                        out.ttft_ms = Some(now_ms);
                    }
                    out.last_token_ms = Some(now_ms);
                    out.content_chars += text.chars().count() as u64;
                    out.chunks.push(ChunkSample {
                        offset_ms: now_ms,
                        content_len: text.chars().count() as u32,
                    });
                    content_buf.push_str(&text);
                }
                if let Some(u) = update.usage {
                    usage.merge(&u);
                    got_usage = true;
                }
                if let Some(pe) = update.parse_error {
                    // 容错继续读，保留最后一个解析失败片段（FR-5.3）
                    parse_issue =
                        Some(format!("{pe} | data: {}", truncate(&event.data, 300)));
                }
                if let Some(err) = update.upstream_error {
                    finish_err(out, started, ErrorClass::UpstreamError, out.http_code, &err, cfg);
                    return Ok(());
                }
                if update.terminated {
                    terminated = true;
                    break;
                }
            }
            Some(Err(e)) => {
                // 传输层中断（未见正常终止标记）
                finish_err(
                    out,
                    started,
                    ErrorClass::StreamInterrupted,
                    out.http_code,
                    &format!("流读取错误: {e}"),
                    cfg,
                );
                return Ok(());
            }
            None => break, // EOF
        }
    }

    out.e2e_ms = dur_ms(started, Instant::now());
    fill_usage(out, &usage, got_usage, prompt, &content_buf, cfg);

    if !terminated {
        let class = if parse_issue.is_some() {
            ErrorClass::ParseError
        } else {
            ErrorClass::StreamInterrupted
        };
        let msg = parse_issue
            .unwrap_or_else(|| "SSE 未收到正常终止标记即断开".to_string());
        set_err(out, class, out.http_code, &msg, cfg);
        return Ok(());
    }
    if out.completion_tokens.unwrap_or(0) == 0 {
        set_err(out, ErrorClass::EmptyOutput, out.http_code, "0 输出 token", cfg);
        return Ok(());
    }
    // 成功也保留解析瑕疵片段供排查（不判失败）
    if let Some(pi) = parse_issue {
        out.error_snippet = Some(sanitize(&pi, cfg));
    }
    out.ok = true;
    Ok(())
}

// ---------------------------------------------------------------------------
// 非流式
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
async fn run_non_stream(
    out: &mut RequestOutcome,
    resp: reqwest::Response,
    cfg: &TestConfig,
    adapter: &dyn ProtocolAdapter,
    prompt: &str,
    started: Instant,
    total_deadline: Instant,
    cancel: &CancellationToken,
) -> Result<(), Cancelled> {
    let body = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(Cancelled),
        _ = tokio::time::sleep_until(total_deadline) => {
            finish_err(out, started, ErrorClass::TimeoutTotal, out.http_code,
                &format!("总超时 > {}s（读取响应体）", cfg.timeout_secs), cfg);
            return Ok(());
        }
        b = resp.text() => b,
    };
    out.e2e_ms = dur_ms(started, Instant::now());
    // 非流式 TTFT 口径 = 完整响应首字节时间（FR-5.2，单列不与流式混合）
    out.ttft_ms = out.first_byte_ms;

    let body = match body {
        Ok(b) => b,
        Err(e) => {
            set_err(out, ErrorClass::StreamInterrupted, out.http_code,
                &format!("响应体读取失败: {e}"), cfg);
            return Ok(());
        }
    };

    match adapter.parse_non_stream(&body) {
        Ok(res) => {
            out.content_chars = res.content.chars().count() as u64;
            let usage = res.usage.clone().unwrap_or_default();
            fill_usage(out, &usage, res.usage.is_some(), prompt, &res.content, cfg);
            if out.completion_tokens.unwrap_or(0) == 0 {
                set_err(out, ErrorClass::EmptyOutput, out.http_code, "0 输出 token", cfg);
                return Ok(());
            }
            out.ok = true;
        }
        Err(e) => {
            set_err(out, ErrorClass::ParseError, out.http_code,
                &format!("{e} | body: {}", truncate(&body, 300)), cfg);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 工具
// ---------------------------------------------------------------------------

fn dur_ms(from: Instant, to: Instant) -> f64 {
    to.duration_since(from).as_secs_f64() * 1000.0
}

/// usage 填充：API 返回优先；缺失用 tiktoken 本地估算并标注来源（FR-5.1）
fn fill_usage(
    out: &mut RequestOutcome,
    usage: &UsageInfo,
    got_usage: bool,
    prompt: &str,
    content: &str,
    _cfg: &TestConfig,
) {
    let api_complete = got_usage && usage.completion_tokens.is_some();
    if api_complete {
        out.usage_from_api = true;
        out.prompt_tokens = usage.prompt_tokens.or_else(|| Some(estimator::estimate_tokens(prompt)));
        out.completion_tokens = usage.completion_tokens;
    } else {
        out.usage_from_api = false;
        out.prompt_tokens = usage
            .prompt_tokens
            .or_else(|| Some(estimator::estimate_tokens(prompt)));
        out.completion_tokens = Some(estimator::estimate_tokens(content));
    }
}

fn classify_reqwest(e: &reqwest::Error) -> ErrorClass {
    if e.is_timeout() {
        return ErrorClass::TimeoutTotal;
    }
    let msg = e.to_string().to_lowercase();
    if msg.contains("tls") || msg.contains("certificate") || msg.contains("handshake") {
        return ErrorClass::TlsFailed;
    }
    ErrorClass::ConnectFailed
}

/// 读取失败响应体片段（限时 5s，≤500 字符）
async fn read_snippet(resp: reqwest::Response, total_deadline: Instant) -> String {
    let deadline = Instant::now() + Duration::from_secs(5);
    let d = deadline.min(total_deadline);
    match tokio::time::timeout_at(d, resp.text()).await {
        Ok(Ok(t)) => truncate(&t, 500),
        Ok(Err(e)) => format!("(body 读取失败: {e})"),
        Err(_) => "(body 读取超时)".into(),
    }
}

fn truncate(s: &str, max_chars: usize) -> String {
    let cleaned: String = s.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    if cleaned.chars().count() <= max_chars {
        cleaned
    } else {
        let cut: String = cleaned.chars().take(max_chars).collect();
        format!("{cut}…")
    }
}

/// 片段脱敏：去掉 Key（硬约束）
fn sanitize(text: &str, cfg: &TestConfig) -> String {
    redact_secret(text, &cfg.api_key)
}

/// 响应头对大小写不敏感；不保存 Cookie/鉴权类字段，防止调试信息变成凭据泄漏面。
fn capture_response_headers(
    headers: &HeaderMap,
    cfg: &TestConfig,
) -> (Option<String>, Option<String>, Option<String>) {
    let request_key = cfg.request_id_response_header.trim().to_ascii_lowercase();
    let upstream_key = cfg
        .upstream_request_id_response_header
        .as_deref()
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty());
    let mut request_id = None;
    let mut upstream_request_id = None;
    let mut entries = Vec::new();
    for name in headers.keys() {
        let key = name.as_str().to_ascii_lowercase();
        if sensitive_response_header(&key) {
            continue;
        }
        let values: Vec<String> = headers
            .get_all(name)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .map(|v| sanitize(v, cfg))
            .collect();
        if values.is_empty() {
            continue;
        }
        let value = values.join(", ");
        if key == request_key {
            request_id = Some(value.clone());
        }
        if upstream_key.as_deref() == Some(key.as_str()) {
            upstream_request_id = Some(value.clone());
        }
        entries.push((key, value));
    }
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut saved = serde_json::Map::new();
    for (key, value) in entries {
        saved.insert(key.clone(), serde_json::Value::String(value));
        // 只保存完整 JSON；不能把字符串在 16 KiB 边界截断成无效 JSON。
        if serde_json::Value::Object(saved.clone()).to_string().len() > LOG_HEADERS_MAX_CHARS {
            saved.remove(&key);
            continue;
        }
    }
    let json = (!saved.is_empty()).then(|| serde_json::Value::Object(saved).to_string());
    (json, request_id, upstream_request_id)
}

fn sensitive_response_header(key: &str) -> bool {
    matches!(key, "set-cookie" | "cookie" | "authorization" | "proxy-authorization" | "x-api-key" | "api-key" | "apikey")
        || key.contains("cookie")
        || key.contains("authorization")
        || key.contains("api-key")
        || key.contains("api_key")
        || key.contains("secret")
        || key.contains("credential")
        || key.ends_with("-token")
        || key.starts_with("token-")
}

fn set_err(
    out: &mut RequestOutcome,
    class: ErrorClass,
    code: Option<u16>,
    msg: &str,
    cfg: &TestConfig,
) {
    out.ok = false;
    out.error_class = Some(class);
    out.http_code = code;
    out.error_snippet = Some(sanitize(&truncate(msg, 500), cfg));
}

fn finish_err(
    out: &mut RequestOutcome,
    started: Instant,
    class: ErrorClass,
    code: Option<u16>,
    msg: &str,
    cfg: &TestConfig,
) {
    out.e2e_ms = dur_ms(started, Instant::now());
    set_err(out, class, code, msg, cfg);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome() -> RequestOutcome {
        RequestOutcome {
            seq: 0,
            is_stream: true,
            is_warmup: false,
            is_retry: false,
            t_start_ms: 0.0,
            conn_ms: None,
            first_byte_ms: Some(80.0),
            ttft_ms: Some(100.0),
            last_token_ms: Some(1100.0),
            e2e_ms: 1200.0,
            prompt_tokens: Some(10),
            completion_tokens: Some(101),
            usage_from_api: true,
            ok: true,
            http_code: Some(200),
            error_class: None,
            error_snippet: None,
            content_chars: 400,
            chunks: vec![],
            request_url: Some("https://api.openai.com/v1/chat/completions".into()),
            request_body: Some(r#"{"model":"gpt-4o-mini"}"#.into()),
            response_headers: None,
            request_id: None,
            upstream_request_id: None,
        }
    }

    #[test]
    fn tpot_and_tokens_per_sec() {
        let o = outcome();
        // (1100-100)/(101-1) = 10ms
        assert!((o.tpot_ms().unwrap() - 10.0).abs() < 1e-9);
        // 101 tokens / 1s
        assert!((o.tokens_per_sec().unwrap() - 101.0).abs() < 1e-6);
    }

    #[test]
    fn tpot_requires_two_tokens_and_stream() {
        let mut o = outcome();
        o.completion_tokens = Some(1);
        assert!(o.tpot_ms().is_none());
        let mut o = outcome();
        o.is_stream = false;
        assert!(o.tpot_ms().is_none());
    }

    #[test]
    fn response_headers_are_safe_and_request_ids_are_extracted() {
        use reqwest::header::{HeaderMap, HeaderValue};

        let mut headers = HeaderMap::new();
        headers.insert("x-oneapi-request-id", HeaderValue::from_static("req-123"));
        headers.insert("x-upstream-id", HeaderValue::from_static("up-456"));
        headers.insert("set-cookie", HeaderValue::from_static("session=private"));
        headers.insert("authorization", HeaderValue::from_static("Bearer private"));
        headers.insert("x-api-key", HeaderValue::from_static("private"));
        let mut cfg = crate::engine::client::tests_cfg();
        cfg.upstream_request_id_response_header = Some("x-upstream-id".into());

        let (saved, request_id, upstream_id) = capture_response_headers(&headers, &cfg);
        assert_eq!(request_id.as_deref(), Some("req-123"));
        assert_eq!(upstream_id.as_deref(), Some("up-456"));
        let saved = saved.expect("安全响应头应被保存");
        assert!(serde_json::from_str::<serde_json::Value>(&saved).is_ok());
        assert!(saved.contains("req-123"));
        assert!(!saved.contains("private"));
    }

    #[test]
    fn response_header_limit_keeps_json_valid() {
        use reqwest::header::{HeaderMap, HeaderValue};

        let mut headers = HeaderMap::new();
        let large = "x".repeat(LOG_HEADERS_MAX_CHARS + 100);
        headers.insert("x-debug", HeaderValue::from_str(&large).unwrap());
        headers.insert("x-oneapi-request-id", HeaderValue::from_static("req-123"));
        let (saved, request_id, _) = capture_response_headers(&headers, &crate::engine::client::tests_cfg());
        assert_eq!(request_id.as_deref(), Some("req-123"));
        let saved = saved.expect("至少应保存一个完整响应头");
        assert!(saved.len() <= LOG_HEADERS_MAX_CHARS);
        assert!(serde_json::from_str::<serde_json::Value>(&saved).is_ok());
    }

    #[test]
    fn truncate_and_sanitize() {
        assert_eq!(truncate("a\nb", 10), "a b");
        assert_eq!(truncate(&"x".repeat(20), 5), "xxxxx…");
        let mut cfg_key = String::from("sk-secret-123456");
        let text = format!("error with key {cfg_key} inside");
        let mut cfg = crate::engine::client::tests_cfg();
        cfg.api_key = std::mem::take(&mut cfg_key);
        assert!(!sanitize(&text, &cfg).contains("sk-secret-123456"));
    }
}
