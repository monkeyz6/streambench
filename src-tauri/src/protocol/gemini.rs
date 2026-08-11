//! Google Gemini 协议适配（FR-5，PRD §6.5 表第三行）。
//!
//! - 流式：POST `{base}/models/{model}:streamGenerateContent?alt=sse`，头 `x-goog-api-key`；
//!   每个 SSE data 是一个 GenerateContentResponse 片段，`candidates[0].content.parts[].text`
//!   判定首 token；usageMetadata 每 chunk 覆盖（以最后一个为准）；终止 = 收到含
//!   finishReason 的 chunk（Gemini 无 `[DONE]`，EOF 前未见 finishReason 即 StreamInterrupted，
//!   由引擎依据 terminated 标记判定）。
//! - 非流式：POST `{base}/models/{model}:generateContent`，同结构一次性解析。
//! - endpoint_override 存在时直接作为完整 URL（仍做 `{model}` 占位替换）。

use serde_json::{json, Map, Value};

use super::{
    join_url, BuiltRequest, NonStreamResult, ProtocolAdapter, StreamParser, StreamUpdate,
    UsageInfo,
};
use crate::models::TestConfig;

pub struct GeminiAdapter;

impl ProtocolAdapter for GeminiAdapter {
    fn build_request(&self, cfg: &TestConfig, prompt: &str, stream: bool) -> BuiltRequest {
        BuiltRequest {
            url: build_url(cfg, stream),
            headers: build_headers(cfg),
            body: build_body(cfg, prompt),
        }
    }

    fn make_parser(&self) -> Box<dyn StreamParser> {
        Box::new(GeminiParser)
    }

    fn parse_non_stream(&self, body: &str) -> Result<NonStreamResult, String> {
        let v: Value = serde_json::from_str(body.trim())
            .map_err(|e| format!("gemini 非流式响应不是合法 JSON: {e}"))?;

        // 容错：个别网关对 :generateContent 也返回数组（流式片段聚合形态）
        let chunks: Vec<&Value> = match &v {
            Value::Array(arr) => arr.iter().collect(),
            other => vec![other],
        };

        let mut content = String::new();
        let mut usage = UsageInfo::default();
        let mut has_usage = false;
        for chunk in chunks {
            if let Some(err) = chunk.get("error") {
                return Err(error_message(err));
            }
            let upd = parse_chunk(chunk);
            if let Some(msg) = upd.upstream_error {
                return Err(msg);
            }
            if let Some(text) = upd.content {
                content.push_str(&text);
            }
            if let Some(u) = upd.usage {
                usage.merge(&u);
                has_usage = true;
            }
        }
        Ok(NonStreamResult { content, usage: has_usage.then_some(usage) })
    }
}

// ---------------------------------------------------------------------------
// 请求构造
// ---------------------------------------------------------------------------

fn build_url(cfg: &TestConfig, stream: bool) -> String {
    if let Some(ep) = cfg.endpoint_override.as_deref() {
        let ep = ep.trim();
        if !ep.is_empty() {
            return ep.replace("{model}", &cfg.model);
        }
    }
    if stream {
        format!(
            "{}?alt=sse",
            join_url(&cfg.base_url, &format!("models/{}:streamGenerateContent", cfg.model))
        )
    } else {
        join_url(&cfg.base_url, &format!("models/{}:generateContent", cfg.model))
    }
}

fn build_headers(cfg: &TestConfig) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> = vec![
        ("x-goog-api-key".into(), cfg.api_key.clone()),
        ("Content-Type".into(), "application/json".into()),
    ];
    // 自定义 headers 最后写入，可覆盖默认头（大小写不敏感去重）
    for (k, v) in &cfg.custom_headers {
        headers.retain(|(name, _)| !name.eq_ignore_ascii_case(k));
        headers.push((k.clone(), v.clone()));
    }
    headers
}

fn build_body(cfg: &TestConfig, prompt: &str) -> Value {
    let mut body = json!({
        "contents": [{ "role": "user", "parts": [{ "text": prompt }] }],
    });

    if let Some(sys) = cfg.system_prompt.as_deref() {
        body["systemInstruction"] = json!({ "parts": [{ "text": sys }] });
    }

    // max_tokens 必写；temperature / top_p 仅在 Some 时写入
    let mut gen_cfg = Map::new();
    gen_cfg.insert("maxOutputTokens".into(), json!(cfg.max_tokens));
    if let Some(t) = cfg.temperature {
        gen_cfg.insert("temperature".into(), json!(t));
    }
    if let Some(p) = cfg.top_p {
        gen_cfg.insert("topP".into(), json!(p));
    }
    body["generationConfig"] = Value::Object(gen_cfg);

    // extra_body 深合并进请求体顶层（覆盖同名键）
    if let Some(extra) = &cfg.extra_body {
        deep_merge(&mut body, extra);
    }
    body
}

/// JSON 深合并：两侧均为对象时逐键递归，否则以 `extra` 覆盖
fn deep_merge(base: &mut Value, extra: &Value) {
    match (base, extra) {
        (Value::Object(b), Value::Object(e)) => {
            for (k, v) in e {
                match b.get_mut(k) {
                    Some(slot) => deep_merge(slot, v),
                    None => {
                        b.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (slot, v) => *slot = v.clone(),
    }
}

// ---------------------------------------------------------------------------
// 流解析
// ---------------------------------------------------------------------------

/// Gemini 流解析器：无内部状态，每个 data 都是独立的 GenerateContentResponse 片段
pub struct GeminiParser;

impl StreamParser for GeminiParser {
    fn on_event(&mut self, _event_name: &str, data: &str) -> StreamUpdate {
        let trimmed = data.trim();
        if trimmed.is_empty() {
            return StreamUpdate::default();
        }
        // Gemini 官方无 [DONE]；容错个别中转平台附加的 OpenAI 风格终止帧
        if trimmed == "[DONE]" {
            return StreamUpdate { terminated: true, ..Default::default() };
        }
        match serde_json::from_str::<Value>(trimmed) {
            Ok(v) => parse_chunk(&v),
            Err(e) => StreamUpdate {
                parse_error: Some(format!("gemini chunk 不是合法 JSON: {e}")),
                ..Default::default()
            },
        }
    }
}

/// 解析单个 GenerateContentResponse 片段（流式 chunk 与非流式整体同构）
fn parse_chunk(v: &Value) -> StreamUpdate {
    let mut upd = StreamUpdate::default();

    // 顶层 error → 上游错误
    if let Some(err) = v.get("error") {
        upd.upstream_error = Some(error_message(err));
        return upd;
    }

    if let Some(cand) = v.get("candidates").and_then(|c| c.get(0)) {
        // candidates[0].content.parts[].text 拼接，非空才算内容增量（判首 token）
        let mut text = String::new();
        if let Some(parts) = cand.pointer("/content/parts").and_then(Value::as_array) {
            for part in parts {
                if let Some(t) = part.get("text").and_then(Value::as_str) {
                    text.push_str(t);
                }
            }
        }
        if !text.is_empty() {
            upd.content = Some(text);
        }
        // 含 finishReason 的 chunk 即正常终止标记
        if cand.get("finishReason").is_some_and(|f| !f.is_null()) {
            upd.terminated = true;
        }
    }

    // usageMetadata：每 chunk 都可能出现，引擎按 merge 语义取最后一个
    if let Some(um) = v.get("usageMetadata") {
        let usage = UsageInfo {
            prompt_tokens: um.get("promptTokenCount").and_then(Value::as_u64),
            completion_tokens: um.get("candidatesTokenCount").and_then(Value::as_u64),
        };
        if usage.prompt_tokens.is_some() || usage.completion_tokens.is_some() {
            upd.usage = Some(usage);
        }
    }
    upd
}

/// 提取上游错误文案（截断，防超长；不含本地敏感信息）
fn error_message(err: &Value) -> String {
    let msg = match err.get("message").and_then(Value::as_str) {
        Some(m) => m.to_string(),
        None => err.to_string(),
    };
    let code = err.get("code").and_then(Value::as_u64);
    let status = err.get("status").and_then(Value::as_str);
    let mut out = String::from("gemini upstream error");
    if let Some(c) = code {
        out.push_str(&format!(" {c}"));
    }
    if let Some(s) = status {
        out.push_str(&format!(" ({s})"));
    }
    out.push_str(": ");
    out.push_str(&msg);
    out.chars().take(500).collect()
}

// ---------------------------------------------------------------------------
// 单元测试（固定报文，PRD 决策 5：不建 mock 服务器）
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{
        BreakerPolicy, HttpVersion, LoadMode, PromptSource, Protocol, RetryPolicy,
    };

    fn cfg() -> TestConfig {
        TestConfig {
            preset_id: None,
            protocol: Protocol::Gemini,
            base_url: "https://generativelanguage.googleapis.com/v1beta".into(),
            api_key: "AIzaTestKey1234567890".into(),
            model: "gemini-2.0-flash".into(),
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

    fn parser() -> Box<dyn StreamParser> {
        GeminiAdapter.make_parser()
    }

    // ① 正常流：多 chunk，最后一个带 finishReason=STOP 与 usageMetadata
    #[test]
    fn normal_stream_multi_chunk() {
        let mut p = parser();

        let u1 = p.on_event("", r#"{"candidates":[{"content":{"parts":[{"text":"你好"}],"role":"model"},"index":0}]}"#);
        assert_eq!(u1.content.as_deref(), Some("你好"));
        assert!(!u1.terminated);
        assert!(u1.upstream_error.is_none() && u1.parse_error.is_none());

        let u2 = p.on_event("", r#"{"candidates":[{"content":{"parts":[{"text"::null}],"role":"model"}}]}"#);
        // 故意的坏 JSON（见 parse_error 测试）——这里换成合法但无文本的 chunk
        let _ = u2;
        let u2 = p.on_event("", r#"{"candidates":[{"content":{"parts":[],"role":"model"},"index":0}]}"#);
        assert!(u2.content.is_none(), "空 parts 不算内容增量");
        assert!(!u2.terminated);

        // 多个 part 的 text 拼接
        let u3 = p.on_event("", r#"{"candidates":[{"content":{"parts":[{"text":"，世"},{"text":"界"}],"role":"model"}}]}"#);
        assert_eq!(u3.content.as_deref(), Some("，世界"));

        let u4 = p.on_event(
            "",
            r#"{"candidates":[{"content":{"parts":[{"text":"！"}],"role":"model"},"finishReason":"STOP","index":0}],"usageMetadata":{"promptTokenCount":12,"candidatesTokenCount":34,"totalTokenCount":46}}"#,
        );
        assert_eq!(u4.content.as_deref(), Some("！"));
        assert!(u4.terminated, "含 finishReason 的 chunk 即正常终止");
        let usage = u4.usage.expect("末尾 chunk 应携带 usage");
        assert_eq!(usage.prompt_tokens, Some(12));
        assert_eq!(usage.completion_tokens, Some(34));
    }

    // ② 无 finishReason 即 EOF：解析器始终不置 terminated（引擎判 StreamInterrupted）
    #[test]
    fn eof_without_finish_reason_never_terminates() {
        let mut p = parser();
        let chunks = [
            r#"{"candidates":[{"content":{"parts":[{"text":"a"}],"role":"model"}}]}"#,
            r#"{"candidates":[{"content":{"parts":[{"text":"b"}],"role":"model"}}]}"#,
        ];
        for c in chunks {
            let u = p.on_event("", c);
            assert!(!u.terminated);
            assert!(u.parse_error.is_none() && u.upstream_error.is_none());
        }
        // 流到此 EOF，未见 finishReason —— 没有任何事件返回过 terminated=true
    }

    // ③ URL 拼接：流式 ?alt=sse / 非流式 / endpoint_override {model} 替换
    #[test]
    fn url_building() {
        let c = cfg();
        let stream_req = GeminiAdapter.build_request(&c, "hi", true);
        assert_eq!(
            stream_req.url,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.0-flash:streamGenerateContent?alt=sse"
        );

        let nonstream_req = GeminiAdapter.build_request(&c, "hi", false);
        assert_eq!(
            nonstream_req.url,
            "https://generativelanguage.googleapis.com/v1beta/models/gemini-2.0-flash:generateContent"
        );

        // base 尾部斜杠不产生双斜杠
        let mut c2 = cfg();
        c2.base_url = "https://relay.example.com/gemini/".into();
        let r2 = GeminiAdapter.build_request(&c2, "hi", false);
        assert_eq!(r2.url, "https://relay.example.com/gemini/models/gemini-2.0-flash:generateContent");

        // endpoint_override 直接作为完整 URL，仍做 {model} 占位替换
        let mut c3 = cfg();
        c3.endpoint_override =
            Some("https://relay.example.com/x/{model}:streamGenerateContent?alt=sse&key=1".into());
        let r3 = GeminiAdapter.build_request(&c3, "hi", true);
        assert_eq!(
            r3.url,
            "https://relay.example.com/x/gemini-2.0-flash:streamGenerateContent?alt=sse&key=1"
        );
        // 空白 override 视为未设置
        let mut c4 = cfg();
        c4.endpoint_override = Some("   ".into());
        let r4 = GeminiAdapter.build_request(&c4, "hi", true);
        assert_eq!(r4.url, stream_req.url);
    }

    // ④ usageMetadata 以最后一个为准（merge 语义）
    #[test]
    fn usage_metadata_last_wins() {
        let mut p = parser();
        let mut acc = UsageInfo::default();

        let u1 = p.on_event(
            "",
            r#"{"candidates":[{"content":{"parts":[{"text":"x"}]}}],"usageMetadata":{"promptTokenCount":10,"candidatesTokenCount":1}}"#,
        );
        if let Some(u) = &u1.usage {
            acc.merge(u);
        }
        let u2 = p.on_event(
            "",
            r#"{"candidates":[{"content":{"parts":[{"text":"y"}]}}],"usageMetadata":{"promptTokenCount":10,"candidatesTokenCount":25}}"#,
        );
        if let Some(u) = &u2.usage {
            acc.merge(u);
        }
        assert_eq!(acc.prompt_tokens, Some(10));
        assert_eq!(acc.completion_tokens, Some(25), "取最后一个 usageMetadata");

        // 仅含 usage、无文本的 chunk：不算内容增量
        assert_eq!(u1.content.as_deref(), Some("x"));
        let u3 = p.on_event("", r#"{"usageMetadata":{"promptTokenCount":10,"candidatesTokenCount":30}}"#);
        assert!(u3.content.is_none());
        if let Some(u) = &u3.usage {
            acc.merge(u);
        }
        assert_eq!(acc.completion_tokens, Some(30));
    }

    // ⑤ error 响应：顶层 error → upstream_error
    #[test]
    fn upstream_error_chunk() {
        let mut p = parser();
        let u = p.on_event(
            "",
            r#"{"error":{"code":429,"message":"Resource has been exhausted","status":"RESOURCE_EXHAUSTED"}}"#,
        );
        let msg = u.upstream_error.expect("应识别为上游错误");
        assert!(msg.contains("429") && msg.contains("exhausted"), "错误文案: {msg}");
        assert!(u.content.is_none() && !u.terminated);
    }

    #[test]
    fn bad_json_sets_parse_error() {
        let mut p = parser();
        let u = p.on_event("", "{not json");
        assert!(u.parse_error.is_some());
        assert!(u.content.is_none() && !u.terminated && u.upstream_error.is_none());
        // 空 data 与 [DONE] 容错
        assert!(p.on_event("", "  ").content.is_none());
        assert!(p.on_event("", "[DONE]").terminated);
    }

    // headers：鉴权头 + custom_headers 覆盖
    #[test]
    fn headers_with_custom_override() {
        let mut c = cfg();
        c.custom_headers = vec![
            ("X-Goog-Api-Key".into(), "override-key".into()),
            ("x-relay-group".into(), "vip".into()),
        ];
        let req = GeminiAdapter.build_request(&c, "hi", true);
        let api_keys: Vec<&(String, String)> = req
            .headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("x-goog-api-key"))
            .collect();
        assert_eq!(api_keys.len(), 1, "同名头应被覆盖而非重复");
        assert_eq!(api_keys[0].1, "override-key");
        assert!(req.headers.iter().any(|(k, v)| k == "x-relay-group" && v == "vip"));
        assert!(req
            .headers
            .iter()
            .any(|(k, v)| k == "Content-Type" && v == "application/json"));
    }

    // body：contents / systemInstruction / generationConfig / extra_body 深合并
    #[test]
    fn body_shape_and_extra_merge() {
        let mut c = cfg();
        c.temperature = Some(0.7);
        c.top_p = Some(0.9);
        c.system_prompt = Some("你是测试助手".into());
        c.extra_body = Some(serde_json::json!({
            "generationConfig": { "thinkingConfig": { "thinkingBudget": 0 } },
            "safetySettings": [{ "category": "HARM_CATEGORY_HARASSMENT", "threshold": "BLOCK_NONE" }]
        }));
        let req = GeminiAdapter.build_request(&c, "测试 prompt", true);
        let b = &req.body;

        assert_eq!(b["contents"][0]["role"], "user");
        assert_eq!(b["contents"][0]["parts"][0]["text"], "测试 prompt");
        assert_eq!(b["systemInstruction"]["parts"][0]["text"], "你是测试助手");
        assert_eq!(b["generationConfig"]["maxOutputTokens"], 256);
        assert_eq!(b["generationConfig"]["temperature"], 0.7);
        assert_eq!(b["generationConfig"]["topP"], 0.9);
        // 深合并：extra 键并入，同级已有键保留
        assert_eq!(b["generationConfig"]["thinkingConfig"]["thinkingBudget"], 0);
        assert_eq!(b["safetySettings"][0]["threshold"], "BLOCK_NONE");

        // temperature/top_p/system 为 None 时不写入
        let plain = GeminiAdapter.build_request(&cfg(), "hi", true);
        assert!(plain.body.get("systemInstruction").is_none());
        assert!(plain.body["generationConfig"].get("temperature").is_none());
        assert!(plain.body["generationConfig"].get("topP").is_none());
    }

    // 非流式解析：同结构一次性解析
    #[test]
    fn non_stream_parse() {
        let body = r#"{
            "candidates":[{"content":{"parts":[{"text":"流式输出是指"},{"text":"逐步返回。"}],"role":"model"},"finishReason":"STOP","index":0}],
            "usageMetadata":{"promptTokenCount":21,"candidatesTokenCount":42,"totalTokenCount":63}
        }"#;
        let r = GeminiAdapter.parse_non_stream(body).expect("应解析成功");
        assert_eq!(r.content, "流式输出是指逐步返回。");
        let usage = r.usage.expect("应有 usage");
        assert_eq!(usage.prompt_tokens, Some(21));
        assert_eq!(usage.completion_tokens, Some(42));

        // 顶层 error → Err
        let err = GeminiAdapter
            .parse_non_stream(r#"{"error":{"code":403,"message":"PERMISSION_DENIED","status":"PERMISSION_DENIED"}}"#)
            .unwrap_err();
        assert!(err.contains("403") && err.contains("PERMISSION_DENIED"));

        // 非法 JSON → Err
        assert!(GeminiAdapter.parse_non_stream("<html>bad gateway</html>").is_err());
    }
}
