//! Anthropic Claude 协议适配（FR-5，PRD §6.5 / §13）。
//!
//! - 请求：POST `{base}/messages`，头 `x-api-key` + `anthropic-version: 2023-06-01`；
//!   `max_tokens` 为 Claude 必填字段。
//! - 流式：SSE 事件流 `message_start`（input_tokens）→ `content_block_delta`
//!   （`text_delta` 且 text 非空判首 token）→ `message_delta`（output_tokens、stop_reason）
//!   → `message_stop`（正常终止）；`event: error` 为上游错误；`ping` 与未知事件容错忽略。
//! - 解析失败不 panic：置 `parse_error`，引擎负责保留脱敏片段（FR-5.3）。

use super::{
    join_url, BuiltRequest, NonStreamResult, ProtocolAdapter, StreamParser, StreamUpdate,
    UsageInfo,
};
use crate::models::TestConfig;
use serde_json::{json, Value};

/// Anthropic 要求的 API 版本头（PRD §6.5）
const ANTHROPIC_VERSION: &str = "2023-06-01";

pub struct ClaudeAdapter;

impl ProtocolAdapter for ClaudeAdapter {
    fn build_request(&self, cfg: &TestConfig, prompt: &str, stream: bool) -> BuiltRequest {
        // URL：endpoint_override 优先（仍做 {model} 占位替换），否则 {base}/messages
        let url = match cfg.endpoint_override.as_deref() {
            Some(ep) if !ep.trim().is_empty() => ep.replace("{model}", &cfg.model),
            _ => join_url(&cfg.base_url, "messages"),
        };

        // 默认头；custom_headers 最后写入且可覆盖同名默认头（大小写不敏感）
        let mut headers: Vec<(String, String)> = vec![
            ("x-api-key".into(), cfg.api_key.clone()),
            ("anthropic-version".into(), ANTHROPIC_VERSION.into()),
            ("Content-Type".into(), "application/json".into()),
        ];
        for (k, v) in &cfg.custom_headers {
            upsert_header(&mut headers, k, v);
        }

        // 请求体：max_tokens 为 Claude 必填；system 为顶层字段；采样参数仅 Some 时写入
        let mut map = serde_json::Map::new();
        map.insert("model".into(), json!(cfg.model));
        map.insert("max_tokens".into(), json!(cfg.max_tokens));
        map.insert("messages".into(), json!([{ "role": "user", "content": prompt }]));
        if let Some(sys) = &cfg.system_prompt {
            map.insert("system".into(), json!(sys));
        }
        if let Some(t) = cfg.temperature {
            map.insert("temperature".into(), json!(t));
        }
        if let Some(p) = cfg.top_p {
            map.insert("top_p".into(), json!(p));
        }
        map.insert("stream".into(), json!(stream));

        let mut body = Value::Object(map);
        if let Some(extra) = &cfg.extra_body {
            deep_merge(&mut body, extra);
        }

        BuiltRequest { url, headers, body }
    }

    fn make_parser(&self) -> Box<dyn StreamParser> {
        Box::new(ClaudeParser)
    }

    /// 非流式：拼接 content 数组中 type=="text" 的 text；usage 取 input/output_tokens。
    fn parse_non_stream(&self, body: &str) -> Result<NonStreamResult, String> {
        let v: Value = serde_json::from_str(body)
            .map_err(|e| format!("claude non-stream: invalid json ({e})"))?;

        // 中转平台可能以 2xx 返回错误体：type=="error" 视为解析失败交给引擎分类
        if v.get("type").and_then(Value::as_str) == Some("error") {
            return Err(format!("claude non-stream: upstream error body ({})", error_message(&v)));
        }

        let mut content = String::new();
        if let Some(blocks) = v.get("content").and_then(Value::as_array) {
            for block in blocks {
                if block.get("type").and_then(Value::as_str) == Some("text") {
                    if let Some(text) = block.get("text").and_then(Value::as_str) {
                        content.push_str(text);
                    }
                }
            }
        }

        let usage = v.get("usage").map(usage_from);
        Ok(NonStreamResult { content, usage })
    }
}

/// Claude SSE 事件解析器（event_name 驱动的无状态机：每个事件独立映射为 StreamUpdate，
/// usage 分片由引擎经 `UsageInfo::merge` 合并）。
pub struct ClaudeParser;

impl StreamParser for ClaudeParser {
    fn on_event(&mut self, event_name: &str, data: &str) -> StreamUpdate {
        let mut update = StreamUpdate::default();
        let parsed: Result<Value, _> = serde_json::from_str(data.trim());

        // 事件名优先取 SSE `event:` 字段；部分中转会丢失该行，兜底用 data 的 type 字段
        let name: String = if event_name.is_empty() {
            match &parsed {
                Ok(v) => v
                    .get("type")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                Err(e) => {
                    update.parse_error = Some(format!("claude sse: invalid json ({e})"));
                    return update;
                }
            }
        } else {
            event_name.to_string()
        };

        match name.as_str() {
            // 终止仅由事件名决定，不依赖 data 是否可解析
            "message_stop" => update.terminated = true,

            // 心跳与块边界事件不含内容
            "ping" | "content_block_start" | "content_block_stop" => {}

            "message_start" => match parsed {
                Ok(v) => {
                    // 仅提取 input_tokens；message_start 中的 output_tokens 是占位值
                    let input = v
                        .get("message")
                        .and_then(|m| m.get("usage"))
                        .and_then(|u| u.get("input_tokens"))
                        .and_then(Value::as_u64);
                    if input.is_some() {
                        update.usage =
                            Some(UsageInfo { prompt_tokens: input, completion_tokens: None });
                    }
                }
                Err(e) => {
                    update.parse_error = Some(format!("claude message_start: invalid json ({e})"));
                }
            },

            "content_block_delta" => match parsed {
                Ok(v) => {
                    // 仅 text_delta 且 text 非空才算内容增量（thinking_delta 等不算，PRD §13）
                    if let Some(delta) = v.get("delta") {
                        if delta.get("type").and_then(Value::as_str) == Some("text_delta") {
                            if let Some(text) = delta.get("text").and_then(Value::as_str) {
                                if !text.is_empty() {
                                    update.content = Some(text.to_string());
                                }
                            }
                        }
                    }
                }
                Err(e) => {
                    update.parse_error =
                        Some(format!("claude content_block_delta: invalid json ({e})"));
                }
            },

            "message_delta" => match parsed {
                Ok(v) => {
                    // usage.output_tokens（stop_reason 在 delta 内，值可忽略）
                    if let Some(u) = v.get("usage") {
                        let usage = usage_from(u);
                        if usage != UsageInfo::default() {
                            update.usage = Some(usage);
                        }
                    }
                }
                Err(e) => {
                    update.parse_error = Some(format!("claude message_delta: invalid json ({e})"));
                }
            },

            "error" => {
                let msg = match &parsed {
                    Ok(v) => error_message(v),
                    Err(_) => "unknown upstream error".to_string(),
                };
                update.upstream_error = Some(msg);
            }

            // 未知事件容错忽略（协议演进/中转扩展）
            _ => {}
        }

        update
    }
}

/// 从 Claude usage 对象提取 token 数（input/output 均按存在提取）
fn usage_from(u: &Value) -> UsageInfo {
    UsageInfo {
        prompt_tokens: u.get("input_tokens").and_then(Value::as_u64),
        completion_tokens: u.get("output_tokens").and_then(Value::as_u64),
    }
}

/// 提取错误事件的可读消息：优先 error.message，其次 error.type
fn error_message(v: &Value) -> String {
    let err = v.get("error").unwrap_or(v);
    let msg = err.get("message").and_then(Value::as_str);
    let kind = err.get("type").and_then(Value::as_str);
    match (kind, msg) {
        (Some(k), Some(m)) => format!("{k}: {m}"),
        (None, Some(m)) => m.to_string(),
        (Some(k), None) => k.to_string(),
        (None, None) => "unknown upstream error".to_string(),
    }
}

/// 追加或覆盖同名 header（大小写不敏感）——保证 custom_headers 可覆盖默认头
fn upsert_header(headers: &mut Vec<(String, String)>, key: &str, value: &str) {
    if let Some(slot) = headers.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
        slot.1 = value.to_string();
    } else {
        headers.push((key.to_string(), value.to_string()));
    }
}

/// extra_body 深合并进请求体：对象递归合并，其余类型/同名键直接覆盖
fn deep_merge(dst: &mut Value, src: &Value) {
    match (dst, src) {
        (Value::Object(d), Value::Object(s)) => {
            for (k, v) in s {
                match d.get_mut(k) {
                    Some(existing) if existing.is_object() && v.is_object() => {
                        deep_merge(existing, v);
                    }
                    _ => {
                        d.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (d, s) => *d = s.clone(),
    }
}

// ---------------------------------------------------------------------------
// 单元测试：固定 SSE 报文（验证策略：不建 mock 服务器）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        BreakerPolicy, HttpVersion, LoadMode, PromptSource, Protocol, RetryPolicy, TestConfig,
    };

    fn test_cfg() -> TestConfig {
        TestConfig {
            preset_id: None,
            protocol: Protocol::Claude,
            base_url: "https://api.anthropic.com/v1".into(),
            api_key: "sk-ant-test-key-123456".into(),
            model: "claude-opus-4-8".into(),
            custom_headers: vec![],
            request_id_response_header: "x-oneapi-request-id".into(),
            upstream_request_id_response_header: None,
            endpoint_override: None,
            price_input: None,
            price_output: None,
            mode: LoadMode::FixedN,
            total_requests: Some(10),
            duration_secs: None,
            concurrency: 2,
            rpm_target: None,
            jitter_ms: None,
            warmup_requests: 0,
            stream_pct: 100,
            prompt_source: PromptSource::Builtin,
            max_tokens: 256,
            temperature: None,
            top_p: None,
            system_prompt: None,
            extra_body: None,
            timeout_secs: 120,
            first_token_timeout_secs: 30,
            retry: RetryPolicy::default(),
            breaker: BreakerPolicy::default(),
            token_cap: None,
            cost_cap: None,
            proxy: None,
            http_version: HttpVersion::Auto,
            connection_reuse: true,
        }
    }

    /// 完整正常事件流固定报文：(event_name, data)
    fn happy_events() -> Vec<(&'static str, &'static str)> {
        vec![
            (
                "message_start",
                r#"{"type":"message_start","message":{"id":"msg_01X","type":"message","role":"assistant","model":"claude-opus-4-8","content":[],"stop_reason":null,"stop_sequence":null,"usage":{"input_tokens":472,"output_tokens":2}}}"#,
            ),
            (
                "content_block_start",
                r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
            ),
            ("ping", r#"{"type": "ping"}"#),
            (
                "content_block_delta",
                r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Hello"}}"#,
            ),
            (
                "content_block_delta",
                r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":" world"}}"#,
            ),
            (
                "content_block_stop",
                r#"{"type":"content_block_stop","index":0}"#,
            ),
            (
                "message_delta",
                r#"{"type":"message_delta","delta":{"stop_reason":"end_turn","stop_sequence":null},"usage":{"output_tokens":15}}"#,
            ),
            ("message_stop", r#"{"type":"message_stop"}"#),
        ]
    }

    // ① 完整正常事件流：首 token、usage 合并、terminated
    #[test]
    fn full_stream_happy_path() {
        let mut parser = ClaudeAdapter.make_parser();
        let mut merged = UsageInfo::default();
        let mut first_content_idx: Option<usize> = None;
        let mut contents: Vec<String> = vec![];
        let mut terminated = false;

        for (i, (name, data)) in happy_events().iter().enumerate() {
            let u = parser.on_event(name, data);
            assert!(u.parse_error.is_none(), "event {name} parse_error: {:?}", u.parse_error);
            assert!(u.upstream_error.is_none());
            if let Some(c) = &u.content {
                first_content_idx.get_or_insert(i);
                contents.push(c.clone());
            }
            if let Some(usage) = &u.usage {
                merged.merge(usage);
            }
            if u.terminated {
                terminated = true;
            }
        }

        // 首 token = 首个 text_delta（index 3），message_start/content_block_start/ping 不算
        assert_eq!(first_content_idx, Some(3));
        assert_eq!(contents.join(""), "Hello world");
        // usage 合并：message_start 的 input + message_delta 的 output
        assert_eq!(merged.prompt_tokens, Some(472));
        assert_eq!(merged.completion_tokens, Some(15));
        assert!(terminated);
    }

    // ② error 事件 → upstream_error（message 字段）
    #[test]
    fn error_event_maps_to_upstream_error() {
        let mut parser = ClaudeParser;
        let u = parser.on_event(
            "error",
            r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#,
        );
        let msg = u.upstream_error.expect("upstream_error should be set");
        assert!(msg.contains("Overloaded"));
        assert!(msg.contains("overloaded_error"));
        assert!(u.content.is_none());
        assert!(!u.terminated);
    }

    // ③ ping / 未知事件容错忽略
    #[test]
    fn ping_and_unknown_events_ignored() {
        let mut parser = ClaudeParser;
        for (name, data) in [
            ("ping", r#"{"type": "ping"}"#),
            ("content_block_start", r#"{"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#),
            ("some_future_event", r#"{"type":"some_future_event","foo":1}"#),
        ] {
            let u = parser.on_event(name, data);
            assert!(u.content.is_none(), "{name} should not carry content");
            assert!(u.usage.is_none());
            assert!(!u.terminated);
            assert!(u.upstream_error.is_none());
            assert!(u.parse_error.is_none());
        }
    }

    // thinking_delta / 空 text 不算内容（PRD §13：纯角色帧/空 delta 不算首 token）
    #[test]
    fn thinking_delta_and_empty_text_not_content() {
        let mut parser = ClaudeParser;
        let u = parser.on_event(
            "content_block_delta",
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":"hmm"}}"#,
        );
        assert!(u.content.is_none());
        let u = parser.on_event(
            "content_block_delta",
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":""}}"#,
        );
        assert!(u.content.is_none());
    }

    // ④ 缺 message_stop 即 EOF：解析器绝不置 terminated（引擎据此判 StreamInterrupted）
    #[test]
    fn eof_without_message_stop_never_terminates() {
        let mut parser = ClaudeParser;
        let events = happy_events();
        // 去掉最后的 message_stop
        for (name, data) in &events[..events.len() - 1] {
            let u = parser.on_event(name, data);
            assert!(!u.terminated, "no event before message_stop may terminate");
        }
    }

    // JSON 坏 → parse_error（不 panic，不误报内容/终止）
    #[test]
    fn bad_json_yields_parse_error() {
        let mut parser = ClaudeParser;
        let u = parser.on_event("message_start", "{not json");
        assert!(u.parse_error.is_some());
        assert!(u.content.is_none());
        assert!(!u.terminated);
        // 事件名缺失且 JSON 坏同样是 parse_error
        let u = parser.on_event("", "garbage");
        assert!(u.parse_error.is_some());
    }

    // 事件名缺失时兜底用 data.type（部分中转丢 event: 行）
    #[test]
    fn missing_event_name_falls_back_to_data_type() {
        let mut parser = ClaudeParser;
        let u = parser.on_event("", r#"{"type":"message_stop"}"#);
        assert!(u.terminated);
        let u = parser.on_event(
            "",
            r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"hi"}}"#,
        );
        assert_eq!(u.content.as_deref(), Some("hi"));
    }

    // ⑤ 非流式解析：拼接 text 块 + usage
    #[test]
    fn non_stream_parse() {
        let body = r#"{
            "id":"msg_01Y","type":"message","role":"assistant","model":"claude-opus-4-8",
            "content":[
                {"type":"thinking","thinking":"...","signature":"sig"},
                {"type":"text","text":"Hi! "},
                {"type":"text","text":"My name is Claude."}
            ],
            "stop_reason":"end_turn","stop_sequence":null,
            "usage":{"input_tokens":2095,"output_tokens":503}
        }"#;
        let r = ClaudeAdapter.parse_non_stream(body).expect("should parse");
        assert_eq!(r.content, "Hi! My name is Claude.");
        let usage = r.usage.expect("usage present");
        assert_eq!(usage.prompt_tokens, Some(2095));
        assert_eq!(usage.completion_tokens, Some(503));
    }

    #[test]
    fn non_stream_invalid_or_error_body() {
        assert!(ClaudeAdapter.parse_non_stream("not json").is_err());
        let err = ClaudeAdapter
            .parse_non_stream(r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#)
            .unwrap_err();
        assert!(err.contains("authentication_error"));
    }

    // 非流式 usage 缺失 → None（引擎走本地估算兜底，FR-5.1）
    #[test]
    fn non_stream_missing_usage_is_none() {
        let body = r#"{"type":"message","content":[{"type":"text","text":"ok"}]}"#;
        let r = ClaudeAdapter.parse_non_stream(body).expect("should parse");
        assert_eq!(r.content, "ok");
        assert!(r.usage.is_none());
    }

    // ⑥ headers：x-api-key 与 anthropic-version 存在；custom_headers 覆盖生效
    #[test]
    fn headers_defaults_and_custom_override() {
        let mut cfg = test_cfg();
        cfg.custom_headers = vec![
            ("Anthropic-Version".into(), "2024-10-22".into()),
            ("x-relay-token".into(), "abc".into()),
        ];
        let req = ClaudeAdapter.build_request(&cfg, "hello", true);

        let get = |k: &str| {
            req.headers
                .iter()
                .find(|(hk, _)| hk.eq_ignore_ascii_case(k))
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(get("x-api-key"), Some("sk-ant-test-key-123456"));
        // 自定义头覆盖默认 anthropic-version（且不产生重复项）
        assert_eq!(get("anthropic-version"), Some("2024-10-22"));
        assert_eq!(
            req.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("anthropic-version")).count(),
            1
        );
        assert_eq!(get("content-type"), Some("application/json"));
        assert_eq!(get("x-relay-token"), Some("abc"));
    }

    #[test]
    fn headers_default_version_when_no_custom() {
        let req = ClaudeAdapter.build_request(&test_cfg(), "hello", true);
        let version = req
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("anthropic-version"))
            .map(|(_, v)| v.clone());
        assert_eq!(version.as_deref(), Some(ANTHROPIC_VERSION));
        assert!(req.headers.iter().any(|(k, _)| k == "x-api-key"));
    }

    // URL：默认拼接 {base}/messages；endpoint_override 直接使用并替换 {model}
    #[test]
    fn url_join_and_endpoint_override() {
        let req = ClaudeAdapter.build_request(&test_cfg(), "hi", true);
        assert_eq!(req.url, "https://api.anthropic.com/v1/messages");

        let mut cfg = test_cfg();
        cfg.base_url = "https://api.anthropic.com/v1/".into();
        let req = ClaudeAdapter.build_request(&cfg, "hi", true);
        assert_eq!(req.url, "https://api.anthropic.com/v1/messages");

        let mut cfg = test_cfg();
        cfg.endpoint_override = Some("https://relay.example.com/anthropic/{model}/messages".into());
        let req = ClaudeAdapter.build_request(&cfg, "hi", true);
        assert_eq!(req.url, "https://relay.example.com/anthropic/claude-opus-4-8/messages");
    }

    // body：必填字段、Some 才写入的采样参数、stream 标志、extra_body 深合并
    #[test]
    fn body_shape_and_extra_body_deep_merge() {
        let mut cfg = test_cfg();
        cfg.system_prompt = Some("You are terse.".into());
        cfg.temperature = Some(0.7);
        cfg.extra_body = Some(serde_json::json!({
            "max_tokens": 999,
            "metadata": {"user_id": "u1"}
        }));
        let req = ClaudeAdapter.build_request(&cfg, "hello", true);
        let b = &req.body;

        assert_eq!(b["model"], "claude-opus-4-8");
        // extra_body 覆盖同名键
        assert_eq!(b["max_tokens"], 999);
        assert_eq!(b["messages"][0]["role"], "user");
        assert_eq!(b["messages"][0]["content"], "hello");
        assert_eq!(b["system"], "You are terse.");
        assert_eq!(b["temperature"], 0.7);
        assert_eq!(b["stream"], true);
        assert_eq!(b["metadata"]["user_id"], "u1");
        // top_p 未设置则不写入
        assert!(b.get("top_p").is_none());

        // 非流式：stream=false
        let req = ClaudeAdapter.build_request(&test_cfg(), "hello", false);
        assert_eq!(req.body["stream"], false);
        assert_eq!(req.body["max_tokens"], 256);
        assert!(req.body.get("system").is_none());
        assert!(req.body.get("temperature").is_none());
    }

    #[test]
    fn deep_merge_recurses_objects() {
        let mut dst = serde_json::json!({"a": {"x": 1, "y": 2}, "b": 1});
        let src = serde_json::json!({"a": {"y": 9, "z": 3}, "c": true});
        deep_merge(&mut dst, &src);
        assert_eq!(dst, serde_json::json!({"a": {"x": 1, "y": 9, "z": 3}, "b": 1, "c": true}));
    }
}
