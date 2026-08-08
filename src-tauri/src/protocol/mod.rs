//! 协议适配层（FR-5）：请求构造 + SSE 流解析。
//! 三个实现文件各自独立（openai.rs / claude.rs / gemini.rs），共用本文件的 trait 契约。
//!
//! ## 契约要点（PRD §6.5 / §13）
//! - `StreamUpdate.content` 仅在事件携带**实际内容增量**时为 Some（空 delta、角色帧、
//!   ping、message_start 等都返回 None）——引擎以首个 Some 判定 t_first_token。
//! - `terminated=true` 表示看到协议的正常终止标记（OpenAI: `[DONE]`；Claude:
//!   `message_stop`；Gemini: 含 finishReason 的 chunk）。流在 terminated 前 EOF
//!   即为 StreamInterrupted。
//! - usage 尽力提取（OpenAI 末尾 usage chunk / Claude message_start+message_delta /
//!   Gemini 各 chunk usageMetadata 取最后一个）。
//! - 解析失败不 panic：置 `parse_error`，引擎保留脱敏片段（FR-5.3）。

pub mod claude;
pub mod estimator;
pub mod gemini;
pub mod openai;

use crate::models::{Protocol, TestConfig};

/// 构造好的一次请求（引擎负责实际发送与计时）
#[derive(Debug, Clone)]
pub struct BuiltRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: serde_json::Value,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct UsageInfo {
    pub prompt_tokens: Option<u64>,
    pub completion_tokens: Option<u64>,
}

impl UsageInfo {
    /// 合并后到达的 usage 片段（后值覆盖先值）
    pub fn merge(&mut self, other: &UsageInfo) {
        if other.prompt_tokens.is_some() {
            self.prompt_tokens = other.prompt_tokens;
        }
        if other.completion_tokens.is_some() {
            self.completion_tokens = other.completion_tokens;
        }
    }
}

/// 单个 SSE 事件解析结果
#[derive(Debug, Clone, Default)]
pub struct StreamUpdate {
    /// 含实际内容的文本增量；None = 本事件不含内容
    pub content: Option<String>,
    pub usage: Option<UsageInfo>,
    /// 收到正常终止标记
    pub terminated: bool,
    /// 流中 error 事件（上游错误）
    pub upstream_error: Option<String>,
    /// 本事件解析失败的描述（引擎保留原始片段）
    pub parse_error: Option<String>,
}

/// SSE 事件流解析器（每请求一个实例，内部可携带状态机）
pub trait StreamParser: Send {
    /// event_name: SSE `event:` 字段（OpenAI/Gemini 常为空），data: `data:` 内容
    fn on_event(&mut self, event_name: &str, data: &str) -> StreamUpdate;
}

/// 非流式响应解析结果
#[derive(Debug, Clone)]
pub struct NonStreamResult {
    pub content: String,
    pub usage: Option<UsageInfo>,
}

pub trait ProtocolAdapter: Send + Sync {
    /// 构造请求：URL 按 FR-1.3 拼接（endpoint_override 优先），headers 含鉴权与
    /// 自定义 headers（自定义优先级最高），body 合并采样参数与 extra_body。
    fn build_request(&self, cfg: &TestConfig, prompt: &str, stream: bool) -> BuiltRequest;
    fn make_parser(&self) -> Box<dyn StreamParser>;
    fn parse_non_stream(&self, body: &str) -> Result<NonStreamResult, String>;
}

pub fn adapter_for(protocol: Protocol) -> Box<dyn ProtocolAdapter> {
    match protocol {
        Protocol::OpenAI => Box::new(openai::OpenAiAdapter),
        Protocol::Claude => Box::new(claude::ClaudeAdapter),
        Protocol::Gemini => Box::new(gemini::GeminiAdapter),
    }
}

/// baseUrl 与默认路径拼接（避免双斜杠/漏斜杠）
pub fn join_url(base: &str, path: &str) -> String {
    format!("{}/{}", base.trim_end_matches('/'), path.trim_start_matches('/'))
}
