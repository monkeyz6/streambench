//! OpenAI 兼容协议适配（FR-5，PRD §6.5 表第一行 + §13 口径）。
//!
//! - 请求：POST `{base}/chat/completions`（endpoint_override 优先，支持 `{model}` 占位）；
//!   `Authorization: Bearer`；流式带 `stream_options:{include_usage:true}`。
//! - 流解析：`data:` 行 JSON；`choices[0].delta.content` 非空判首 token；
//!   `data: [DONE]` 为正常终止；usage 在末尾 chunk（choices 为空数组）。
//! - 空 delta / 纯角色帧 / reasoning 字段不算内容（PRD §13）。

use super::{
    join_url, BuiltRequest, NonStreamResult, ProtocolAdapter, StreamParser, StreamUpdate,
    UsageInfo,
};
use crate::models::TestConfig;
use serde_json::{json, Value};

pub struct OpenAiAdapter;

impl ProtocolAdapter for OpenAiAdapter {
    fn build_request(&self, cfg: &TestConfig, prompt: &str, stream: bool) -> BuiltRequest {
        // URL：endpoint_override 直接作为完整 URL（仍做 {model} 占位替换），
        // 否则按协议默认拼接（FR-1.3）。
        let url = match cfg.endpoint_override.as_deref() {
            Some(ep) if !ep.trim().is_empty() => ep.replace("{model}", &cfg.model),
            _ => join_url(&cfg.base_url, "chat/completions"),
        };

        // headers：默认头在前，custom_headers 最后追加（引擎按序写入，后者可覆盖）。
        let mut headers: Vec<(String, String)> = vec![
            ("Authorization".into(), format!("Bearer {}", cfg.api_key)),
            ("Content-Type".into(), "application/json".into()),
        ];
        for (k, v) in &cfg.custom_headers {
            headers.push((k.clone(), v.clone()));
        }

        // body
        let mut messages: Vec<Value> = Vec::with_capacity(2);
        if let Some(sys) = &cfg.system_prompt {
            messages.push(json!({ "role": "system", "content": sys }));
        }
        messages.push(json!({ "role": "user", "content": prompt }));

        let mut body = json!({
            "model": cfg.model,
            "messages": messages,
            "max_tokens": cfg.max_tokens,
        });
        if let Some(t) = cfg.temperature {
            body["temperature"] = json!(t);
        }
        if let Some(p) = cfg.top_p {
            body["top_p"] = json!(p);
        }
        if stream {
            body["stream"] = json!(true);
            body["stream_options"] = json!({ "include_usage": true });
        }
        // extra_body 深合并进顶层，覆盖同名键（FR-2.A 思考/推理参数自由扩展区）
        if let Some(extra) = &cfg.extra_body {
            deep_merge(&mut body, extra);
        }

        BuiltRequest { url, headers, body }
    }

    fn make_parser(&self) -> Box<dyn StreamParser> {
        Box::new(OpenAiParser::default())
    }

    fn parse_non_stream(&self, body: &str) -> Result<NonStreamResult, String> {
        let v: Value =
            serde_json::from_str(body).map_err(|e| format!("响应 JSON 解析失败: {e}"))?;
        if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
            return Err(format!("上游错误: {}", upstream_error_text(err)));
        }
        let content = v
            .pointer("/choices/0/message/content")
            .and_then(Value::as_str)
            .ok_or_else(|| "缺少 choices[0].message.content".to_string())?;
        let usage = v.get("usage").filter(|u| !u.is_null()).map(extract_usage);
        Ok(NonStreamResult { content: content.to_string(), usage })
    }
}

/// OpenAI SSE 流解析状态机：`[DONE]` 后进入终态，忽略后续事件
/// （部分中转平台在 [DONE] 后仍有尾包）。
#[derive(Default)]
pub struct OpenAiParser {
    terminated: bool,
}

impl StreamParser for OpenAiParser {
    fn on_event(&mut self, _event_name: &str, data: &str) -> StreamUpdate {
        let mut upd = StreamUpdate::default();
        if self.terminated {
            return upd;
        }
        let data = data.trim();
        if data.is_empty() {
            // keep-alive / 空行
            return upd;
        }
        if data == "[DONE]" {
            self.terminated = true;
            upd.terminated = true;
            return upd;
        }
        let v: Value = match serde_json::from_str(data) {
            Ok(v) => v,
            Err(e) => {
                upd.parse_error = Some(format!("SSE data 非合法 JSON: {e}"));
                return upd;
            }
        };
        // 顶层 error 对象 = 上游错误事件（FR-4.5 upstream_error）
        if let Some(err) = v.get("error").filter(|e| !e.is_null()) {
            upd.upstream_error = Some(upstream_error_text(err));
            return upd;
        }
        // usage：请求带 include_usage 时出现在末尾 chunk（choices 为空数组），
        // 个别中转也会在中途 chunk 附带，均尽力提取。
        if let Some(u) = v.get("usage").filter(|u| !u.is_null()) {
            upd.usage = Some(extract_usage(u));
        }
        // 首 token 判定口径（PRD §13）：choices[0].delta.content 非空字符串。
        // 空 delta / 纯 role 帧 / reasoning(_content) 字段一律不算内容。
        if let Some(text) = v.pointer("/choices/0/delta/content").and_then(Value::as_str) {
            if !text.is_empty() {
                upd.content = Some(text.to_string());
            }
        }
        upd
    }
}

/// 提取 usage 字段（prompt_tokens / completion_tokens）
fn extract_usage(u: &Value) -> UsageInfo {
    UsageInfo {
        prompt_tokens: u.get("prompt_tokens").and_then(Value::as_u64),
        completion_tokens: u.get("completion_tokens").and_then(Value::as_u64),
    }
}

/// 上游 error 对象转描述文本（优先 message 字段）。
/// 注意：内容来自上游响应，引擎侧仍会做 redact_secret 兜底脱敏。
fn upstream_error_text(err: &Value) -> String {
    err.get("message")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| err.to_string())
}

/// JSON 深合并：对象递归合并，其余类型 src 覆盖 dst
fn deep_merge(dst: &mut Value, src: &Value) {
    match (dst, src) {
        (Value::Object(d), Value::Object(s)) => {
            for (k, v) in s {
                match d.get_mut(k) {
                    Some(slot) if slot.is_object() && v.is_object() => deep_merge(slot, v),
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
// 单元测试（固定报文字符串，不建 mock 服务器）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        BreakerPolicy, HttpVersion, LoadMode, PromptSource, Protocol, RetryPolicy, TestConfig,
    };

    fn base_cfg() -> TestConfig {
        TestConfig {
            preset_id: None,
            protocol: Protocol::OpenAI,
            base_url: "https://api.openai.com/v1".into(),
            api_key: "sk-test-key-123456".into(),
            model: "gpt-4o-mini".into(),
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
            max_tokens: 512,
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

    // --- 固定 SSE 报文 ---

    const ROLE_FRAME: &str = r#"{"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"gpt-4o-mini","choices":[{"index":0,"delta":{"role":"assistant","content":""},"finish_reason":null}]}"#;
    const CONTENT_1: &str = r#"{"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"gpt-4o-mini","choices":[{"index":0,"delta":{"content":"你好"},"finish_reason":null}]}"#;
    const CONTENT_2: &str = r#"{"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"gpt-4o-mini","choices":[{"index":0,"delta":{"content":", world"},"finish_reason":null}]}"#;
    const FINISH_FRAME: &str = r#"{"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"gpt-4o-mini","choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#;
    // include_usage 末尾 usage chunk：choices 为空数组
    const USAGE_CHUNK: &str = r#"{"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"gpt-4o-mini","choices":[],"usage":{"prompt_tokens":12,"completion_tokens":34,"total_tokens":46}}"#;
    const EMPTY_DELTA: &str = r#"{"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"gpt-4o-mini","choices":[{"index":0,"delta":{},"finish_reason":null}]}"#;
    const REASONING_FRAME: &str = r#"{"id":"chatcmpl-1","object":"chat.completion.chunk","created":1,"model":"gpt-4o-mini","choices":[{"index":0,"delta":{"reasoning_content":"thinking..."},"finish_reason":null}]}"#;
    const ERROR_EVENT: &str = r#"{"error":{"message":"The server is overloaded","type":"server_error","code":null}}"#;

    fn feed(parser: &mut OpenAiParser, frames: &[&str]) -> Vec<StreamUpdate> {
        frames.iter().map(|f| parser.on_event("", f)).collect()
    }

    // ① 正常流：role帧 → 若干content → usage chunk → [DONE]
    #[test]
    fn normal_stream_first_token_usage_and_done() {
        let mut p = OpenAiParser::default();
        let updates = feed(
            &mut p,
            &[ROLE_FRAME, CONTENT_1, CONTENT_2, FINISH_FRAME, USAGE_CHUNK, "[DONE]"],
        );

        // 首个 content=Some 出现在 CONTENT_1（index 1）；role 帧不算首 token
        let first_content = updates.iter().position(|u| u.content.is_some());
        assert_eq!(first_content, Some(1));
        assert_eq!(updates[1].content.as_deref(), Some("你好"));
        assert_eq!(updates[2].content.as_deref(), Some(", world"));

        // usage 来自 choices 为空的末尾 chunk
        assert_eq!(
            updates[4].usage,
            Some(UsageInfo { prompt_tokens: Some(12), completion_tokens: Some(34) })
        );
        assert!(updates[4].content.is_none());

        // 仅 [DONE] 置 terminated；其余帧无异常
        assert!(updates[5].terminated);
        assert!(updates[..5].iter().all(|u| !u.terminated));
        assert!(updates.iter().all(|u| u.parse_error.is_none() && u.upstream_error.is_none()));

        // [DONE] 之后的尾包被忽略（终态）
        let after = p.on_event("", CONTENT_1);
        assert!(after.content.is_none() && !after.terminated);
    }

    // ② 缺 [DONE]：parser 只报未 terminated，流中断由引擎判定
    #[test]
    fn missing_done_never_terminates() {
        let mut p = OpenAiParser::default();
        let updates = feed(&mut p, &[ROLE_FRAME, CONTENT_1, FINISH_FRAME]);
        assert!(updates.iter().all(|u| !u.terminated));
        assert!(updates.iter().all(|u| u.parse_error.is_none() && u.upstream_error.is_none()));
    }

    // ③ 空 delta / 纯 role 帧 / reasoning 字段都不算内容
    #[test]
    fn empty_delta_and_role_and_reasoning_are_not_content() {
        let mut p = OpenAiParser::default();
        let updates = feed(&mut p, &[ROLE_FRAME, EMPTY_DELTA, REASONING_FRAME, FINISH_FRAME]);
        assert!(updates.iter().all(|u| u.content.is_none()));
        assert!(updates.iter().all(|u| u.parse_error.is_none()));
    }

    // ④ 顶层 error 对象 → upstream_error
    #[test]
    fn upstream_error_event() {
        let mut p = OpenAiParser::default();
        let upd = p.on_event("", ERROR_EVENT);
        assert_eq!(upd.upstream_error.as_deref(), Some("The server is overloaded"));
        assert!(upd.content.is_none() && !upd.terminated);
    }

    // JSON 解析失败 → parse_error（不 panic）
    #[test]
    fn invalid_json_reports_parse_error() {
        let mut p = OpenAiParser::default();
        let upd = p.on_event("", "{not-json");
        assert!(upd.parse_error.is_some());
        assert!(upd.content.is_none() && !upd.terminated);

        // 空 data（keep-alive）不报错
        let upd = p.on_event("", "   ");
        assert!(upd.parse_error.is_none() && upd.content.is_none());
    }

    // ⑤ 非流式解析：content + usage；缺 content 报 Err
    #[test]
    fn non_stream_parse() {
        let adapter = OpenAiAdapter;
        let body = r#"{"id":"chatcmpl-2","object":"chat.completion","choices":[{"index":0,"message":{"role":"assistant","content":"Hi there"},"finish_reason":"stop"}],"usage":{"prompt_tokens":9,"completion_tokens":3,"total_tokens":12}}"#;
        let r = adapter.parse_non_stream(body).unwrap();
        assert_eq!(r.content, "Hi there");
        assert_eq!(
            r.usage,
            Some(UsageInfo { prompt_tokens: Some(9), completion_tokens: Some(3) })
        );

        // 缺 content → Err
        let no_content = r#"{"choices":[{"index":0,"message":{"role":"assistant"},"finish_reason":"stop"}]}"#;
        assert!(adapter.parse_non_stream(no_content).is_err());

        // 顶层 error → Err
        let err_body = r#"{"error":{"message":"invalid api key","type":"auth_error"}}"#;
        let e = adapter.parse_non_stream(err_body).unwrap_err();
        assert!(e.contains("invalid api key"));

        // 非法 JSON → Err
        assert!(adapter.parse_non_stream("<html>bad gateway</html>").is_err());
    }

    // ⑥ extra_body 深合并覆盖 + stream_options 注入
    #[test]
    fn build_request_body_extra_merge_and_stream_options() {
        let adapter = OpenAiAdapter;
        let mut cfg = base_cfg();
        cfg.temperature = Some(0.7);
        cfg.system_prompt = Some("You are a tester.".into());
        cfg.extra_body = Some(serde_json::json!({
            "temperature": 0.2,
            "reasoning_effort": "low",
            "stream_options": { "custom_flag": true }
        }));

        let req = adapter.build_request(&cfg, "hello", true);
        assert_eq!(req.url, "https://api.openai.com/v1/chat/completions");
        assert_eq!(req.body["model"], "gpt-4o-mini");
        assert_eq!(req.body["max_tokens"], 512);
        // system_prompt 生效：messages[0]=system, messages[1]=user
        assert_eq!(req.body["messages"][0]["role"], "system");
        assert_eq!(req.body["messages"][0]["content"], "You are a tester.");
        assert_eq!(req.body["messages"][1]["role"], "user");
        assert_eq!(req.body["messages"][1]["content"], "hello");
        // stream=true 注入 stream_options
        assert_eq!(req.body["stream"], true);
        assert_eq!(req.body["stream_options"]["include_usage"], true);
        // extra_body 覆盖顶层同名键（temperature 0.7 → 0.2），新增键写入
        assert_eq!(req.body["temperature"], 0.2);
        assert_eq!(req.body["reasoning_effort"], "low");
        // 深合并：stream_options 保留 include_usage 且并入 custom_flag
        assert_eq!(req.body["stream_options"]["custom_flag"], true);
        // top_p 为 None 不写入
        assert!(req.body.get("top_p").is_none());

        // 非流式：无 stream / stream_options（无 extra 干扰的对照）
        let mut cfg2 = base_cfg();
        cfg2.top_p = Some(0.9);
        let req2 = adapter.build_request(&cfg2, "hi", false);
        assert!(req2.body.get("stream").is_none());
        assert!(req2.body.get("stream_options").is_none());
        assert_eq!(req2.body["top_p"], 0.9);
        assert!(req2.body.get("temperature").is_none());
        // 无 system_prompt 时只有 user 消息
        assert_eq!(req2.body["messages"].as_array().unwrap().len(), 1);
    }

    // ⑦ endpoint_override（{model} 占位）与 custom_headers 覆盖
    #[test]
    fn build_request_endpoint_override_and_custom_headers() {
        let adapter = OpenAiAdapter;
        let mut cfg = base_cfg();
        cfg.endpoint_override = Some("https://relay.example.com/proxy/{model}/chat".into());
        cfg.custom_headers = vec![
            ("Authorization".into(), "Bearer override-token".into()),
            ("X-Trace-Id".into(), "abc123".into()),
        ];

        let req = adapter.build_request(&cfg, "hi", true);
        assert_eq!(req.url, "https://relay.example.com/proxy/gpt-4o-mini/chat");

        // 默认头在前：Bearer {key} + Content-Type
        assert_eq!(req.headers[0], ("Authorization".into(), "Bearer sk-test-key-123456".into()));
        assert_eq!(req.headers[1], ("Content-Type".into(), "application/json".into()));
        // custom_headers 最后追加 → 同名头以最后写入者为准（可覆盖默认头）
        let last_auth = req
            .headers
            .iter()
            .rev()
            .find(|(k, _)| k.eq_ignore_ascii_case("authorization"))
            .unwrap();
        assert_eq!(last_auth.1, "Bearer override-token");
        assert!(req.headers.contains(&("X-Trace-Id".into(), "abc123".into())));

        // 默认拼接对尾斜杠鲁棒
        let mut cfg2 = base_cfg();
        cfg2.endpoint_override = None;
        cfg2.base_url = "https://api.openai.com/v1/".into();
        let req2 = adapter.build_request(&cfg2, "hi", false);
        assert_eq!(req2.url, "https://api.openai.com/v1/chat/completions");

        // 空白 endpoint_override 视同未设置
        let mut cfg3 = base_cfg();
        cfg3.endpoint_override = Some("   ".into());
        let req3 = adapter.build_request(&cfg3, "hi", false);
        assert_eq!(req3.url, "https://api.openai.com/v1/chat/completions");
    }
}
