//! 共享数据模型（Tauri IPC DTO，与 src/types.ts 一一对应）。
//! 序列化统一 camelCase；枚举统一小写/蛇形标签，前后端字面量保持一致。

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// 协议与渠道
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    OpenAI,
    Claude,
    Gemini,
}

impl Protocol {
    pub fn as_str(&self) -> &'static str {
        match self {
            Protocol::OpenAI => "openai",
            Protocol::Claude => "claude",
            Protocol::Gemini => "gemini",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChannelPreset {
    pub id: Option<i64>,
    pub name: String,
    pub protocol: Protocol,
    pub base_url: String,
    /// 明文（v1 决策）；返回前端列表时由命令层置为掩码，编辑时另取
    pub api_key: String,
    pub default_model: Option<String>,
    /// [["k","v"],...]
    pub custom_headers: Vec<(String, String)>,
    /// 从响应头提取服务端 request_id；按渠道配置，大小写不敏感。
    #[serde(default = "default_request_id_response_header")]
    pub request_id_response_header: String,
    /// 可选的上游 request_id 响应头。
    #[serde(default)]
    pub upstream_request_id_response_header: Option<String>,
    pub endpoint_override: Option<String>,
    pub price_input: Option<f64>,
    pub price_output: Option<f64>,
    pub note: Option<String>,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

// ---------------------------------------------------------------------------
// 测试配置（config_json 完整快照的形状）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LoadMode {
    /// 固定请求数：发满 N 即止
    FixedN,
    /// 固定时长：持续 T 秒
    Duration,
    /// RPM 达标：按期望 RPM 匀速投放直至满 N 或 T
    RpmTarget,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PromptSource {
    /// 内置默认 prompt
    Builtin,
    /// 自定义单条
    Single { text: String },
    /// 多条随机轮换（每行一条 / 导入）
    Rotate { items: Vec<String> },
    /// 随机长度填充（指定 prompt token 数范围，防上游缓存命中）
    RandomLength { min_tokens: u32, max_tokens: u32 },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RetryPolicy {
    pub enabled: bool,
    pub max_retries: u32,
    pub backoff_ms: u64,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        // 默认不重试——压测应暴露真实失败率（FR-2.A）
        Self { enabled: false, max_retries: 0, backoff_ms: 500 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BreakerPolicy {
    pub enabled: bool,
    /// 连续失败 ≥ X 触发
    pub consecutive_fails: u32,
    /// 失败率 ≥ Y%（0-100）触发
    pub fail_rate_pct: f64,
    /// 失败率判定的最小样本数，防止前几个请求误伤
    pub min_requests: u32,
}

impl Default for BreakerPolicy {
    fn default() -> Self {
        Self { enabled: true, consecutive_fails: 20, fail_rate_pct: 30.0, min_requests: 20 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HttpVersion {
    Auto,
    Http1Only,
    /// 强制 HTTP/2（prior knowledge；用于排查中转层协议问题）
    Http2Only,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TestConfig {
    // --- 渠道快照（来自预设，可临时覆盖）---
    pub preset_id: Option<i64>,
    pub protocol: Protocol,
    pub base_url: String,
    /// 运行时使用；写入 config_json 前必须置空（脱敏硬约束）
    #[serde(default)]
    pub api_key: String,
    pub model: String,
    #[serde(default)]
    pub custom_headers: Vec<(String, String)>,
    #[serde(default = "default_request_id_response_header")]
    pub request_id_response_header: String,
    #[serde(default)]
    pub upstream_request_id_response_header: Option<String>,
    pub endpoint_override: Option<String>,
    pub price_input: Option<f64>,
    pub price_output: Option<f64>,

    // --- 负载 ---
    pub mode: LoadMode,
    /// 模式①与③的 N；模式②可空
    pub total_requests: Option<u32>,
    /// 模式②③的 T 秒
    pub duration_secs: Option<u64>,
    pub concurrency: u32,
    /// 期望 RPM；空 = 尽力打满并发
    pub rpm_target: Option<f64>,
    /// 请求间隔上的 ±ms 随机抖动
    pub jitter_ms: Option<u64>,
    /// 前 W 个请求不计入统计
    #[serde(default)]
    pub warmup_requests: u32,
    /// 0-100
    pub stream_pct: u8,

    // --- 请求内容 ---
    pub prompt_source: PromptSource,
    pub max_tokens: u32,
    pub temperature: Option<f64>,
    pub top_p: Option<f64>,
    pub system_prompt: Option<String>,
    /// JSON 自由扩展区：合并进请求体顶层（思考/推理参数等）
    pub extra_body: Option<serde_json::Value>,
    /// 整体超时（秒）
    pub timeout_secs: u64,
    /// 首包（TTFT）超时（秒），仅流式
    pub first_token_timeout_secs: u64,

    // --- 韧性 ---
    #[serde(default)]
    pub retry: RetryPolicy,
    #[serde(default)]
    pub breaker: BreakerPolicy,
    /// 累计输出 token 上限
    pub token_cap: Option<u64>,
    /// 累计费用上限（¥，需配单价）
    pub cost_cap: Option<f64>,

    // --- 传输 ---
    /// http/https/socks5 代理 URL
    pub proxy: Option<String>,
    #[serde(default = "default_http_version")]
    pub http_version: HttpVersion,
    /// true=复用连接池（默认）；false=每请求新建连接（测建连开销）
    #[serde(default = "default_true")]
    pub connection_reuse: bool,
}

fn default_http_version() -> HttpVersion {
    HttpVersion::Auto
}
fn default_request_id_response_header() -> String {
    "x-oneapi-request-id".into()
}
fn default_true() -> bool {
    true
}

impl TestConfig {
    /// 落库/导出前的脱敏副本：清空 Key
    pub fn sanitized(&self) -> TestConfig {
        let mut c = self.clone();
        c.api_key = String::new();
        c
    }
}

// ---------------------------------------------------------------------------
// 运行状态与事件（Tauri Event payload）
// ---------------------------------------------------------------------------

pub const EVT_PROGRESS: &str = "bench://progress";
pub const EVT_LOG: &str = "bench://log";
pub const EVT_DONE: &str = "bench://done";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunState {
    Running,
    Paused,
    Stopping,
    Finished,
}

/// 每 500ms 推送的实时快照（FR-7）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgressSnapshot {
    pub run_id: i64,
    pub state: RunState,
    pub elapsed_ms: f64,
    /// 已发出（含在途）
    pub dispatched: u64,
    /// 已完成（成功+失败，不含预热）
    pub completed: u64,
    pub success: u64,
    pub failed: u64,
    pub warmup_done: u64,
    pub inflight: u32,
    pub success_rate: Option<f64>,
    pub ttft_p50_ms: Option<f64>,
    pub ttft_p99_ms: Option<f64>,
    /// 以完成时间统计的滚动实际 RPM
    pub actual_rpm: f64,
    /// 投放 RPM
    pub dispatch_rpm: f64,
    /// 最近 1s 完成数
    pub rps_1s: f64,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    /// 0-100；固定时长模式按时间算
    pub progress_pct: f64,
    /// 熔断/上限触发时的告警文案（FR-7 醒目告警）
    pub alert: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LogLine {
    pub seq: u64,
    pub ok: bool,
    /// 形如 "#12 ✓ 200 · TTFT 512ms · 44 tok/s" / "#13 ✗ 429 rate_limited"
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoneEvent {
    pub run_id: i64,
    /// completed | aborted | failed
    pub status: String,
    pub stop_reason: Option<String>,
}

// ---------------------------------------------------------------------------
// 错误分类（FR-4.5）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorClass {
    ConnectFailed,
    TlsFailed,
    TimeoutFirstToken,
    TimeoutTotal,
    /// HTTP 非 2xx（具体码在 http_code）
    HttpError,
    /// SSE 未收到正常终止标记即断开
    StreamInterrupted,
    /// 2xx 但 0 输出 token
    EmptyOutput,
    /// 流中 error 事件
    UpstreamError,
    /// 响应无法解析（保留脱敏片段）
    ParseError,
}

impl ErrorClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            ErrorClass::ConnectFailed => "connect_failed",
            ErrorClass::TlsFailed => "tls_failed",
            ErrorClass::TimeoutFirstToken => "timeout_first_token",
            ErrorClass::TimeoutTotal => "timeout_total",
            ErrorClass::HttpError => "http_error",
            ErrorClass::StreamInterrupted => "stream_interrupted",
            ErrorClass::EmptyOutput => "empty_output",
            ErrorClass::UpstreamError => "upstream_error",
            ErrorClass::ParseError => "parse_error",
        }
    }

    /// 报告分桶键：429/401/403 单列，其余 5xx/4xx 归并
    pub fn breakdown_key(&self, http_code: Option<u16>) -> String {
        match (self, http_code) {
            (ErrorClass::HttpError, Some(c)) if c == 429 || c == 401 || c == 403 => format!("http_{c}"),
            (ErrorClass::HttpError, Some(c)) if (500..600).contains(&c) => "http_5xx".into(),
            (ErrorClass::HttpError, Some(c)) => format!("http_{c}"),
            _ => self.as_str().into(),
        }
    }
}

// ---------------------------------------------------------------------------
// 历史与详情
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunSummary {
    pub id: i64,
    pub channel_tag: String,
    pub note: Option<String>,
    pub tag_edited_at: Option<String>,
    pub preset_id: Option<i64>,
    pub protocol: String,
    pub model: String,
    pub base_url: String,
    pub status: String,
    pub stop_reason: Option<String>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub duration_ms: Option<f64>,
    pub total_requests: i64,
    pub success_count: i64,
    pub fail_count: i64,
    pub success_rate: Option<f64>,
    pub expected_rpm: Option<f64>,
    pub actual_rpm: Option<f64>,
    pub dispatch_rpm: Option<f64>,
    pub rps: Option<f64>,
    pub peak_rps: Option<f64>,
    pub ttft_min: Option<f64>,
    pub ttft_avg: Option<f64>,
    pub ttft_p50: Option<f64>,
    pub ttft_p90: Option<f64>,
    pub ttft_p95: Option<f64>,
    pub ttft_p99: Option<f64>,
    pub ttft_max: Option<f64>,
    pub e2e_p50: Option<f64>,
    pub e2e_p90: Option<f64>,
    pub e2e_p95: Option<f64>,
    pub e2e_p99: Option<f64>,
    pub e2e_avg: Option<f64>,
    pub tpot_avg: Option<f64>,
    pub tpot_p50: Option<f64>,
    pub tpot_p99: Option<f64>,
    pub tokens_per_sec_avg: Option<f64>,
    pub conn_avg: Option<f64>,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub total_tokens: i64,
    pub usage_source_ratio: Option<f64>,
    /// JSON {"http_429":12,...}
    pub error_breakdown: String,
    pub cost_estimate: Option<f64>,
    /// 当前生效的服务端数据修正批次；无批次时保持 None。
    pub active_correction: Option<CorrectionBadge>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionBadge {
    pub batch_id: i64,
    pub source_name: String,
    pub imported_at: String,
    pub matched_records: i64,
    pub total_records: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunFilter {
    pub channel_tag: Option<String>,
    pub protocol: Option<String>,
    pub model: Option<String>,
    /// ISO 日期（含）
    pub date_from: Option<String>,
    pub date_to: Option<String>,
    /// 备注/标签关键词
    pub keyword: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDetail {
    pub summary: RunSummary,
    /// 脱敏后的完整配置
    pub config: TestConfig,
}

// ---------------------------------------------------------------------------
// 请求日志（新增菜单「日志」）：查看逐请求的实际 URL/body。
// 成功响应内容按设计不落库；失败响应文本复用既有 error_snippet 字段。
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestLogRow {
    pub seq: i64,
    pub is_stream: bool,
    pub is_warmup: bool,
    pub t_start_ms: Option<f64>,
    /// "ok" | "fail"
    pub status: String,
    pub http_code: Option<i64>,
    pub error_class: Option<String>,
    /// 实际发出的请求 URL（脱敏）
    pub request_url: Option<String>,
    /// 实际发出的请求 body（JSON 文本，截断）
    pub request_body: Option<String>,
    /// 仅失败请求有值：响应/错误文本（截断脱敏）
    pub error_snippet: Option<String>,
    /// 过滤、脱敏、限长后的响应头 JSON。
    pub response_headers: Option<String>,
    pub request_id: Option<String>,
    pub upstream_request_id: Option<String>,
    pub correction: Option<RequestCorrectionInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestCorrectionInfo {
    pub batch_id: i64,
    pub match_method: String,
    pub confidence: f64,
    pub original_ttft_ms: Option<f64>,
    pub effective_status: String,
    pub effective_ttft_ms: Option<f64>,
    pub ttft_not_applicable: bool,
    pub original_e2e_ms: Option<f64>,
    pub effective_e2e_ms: Option<f64>,
    pub original_prompt_tokens: Option<i64>,
    pub effective_prompt_tokens: Option<i64>,
    pub original_completion_tokens: Option<i64>,
    pub effective_completion_tokens: Option<i64>,
}

// ---------------------------------------------------------------------------
// 服务端日志导入与修正（独立批次；不覆盖原始 request_records）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionOptions {
    /// 导入时临时覆盖本次匹配使用的响应头名；None 使用测试快照。
    pub request_id_header: Option<String>,
    pub upstream_request_id_header: Option<String>,
    pub time_window_ms: Option<i64>,
    /// None 表示自动估计时钟偏移。
    pub clock_offset_ms: Option<i64>,
    /// XLSX 若有多张候选数据表，可在预览后指定本次读取的工作表名。
    #[serde(default)]
    pub selected_sheet: Option<String>,
    #[serde(default)]
    pub allow_model_mismatch: bool,
}

impl Default for CorrectionOptions {
    fn default() -> Self {
        Self {
            request_id_header: None,
            upstream_request_id_header: None,
            time_window_ms: Some(5_000),
            clock_offset_ms: None,
            selected_sheet: None,
            allow_model_mismatch: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionMetricDelta {
    pub name: String,
    pub unit: String,
    pub original: Option<f64>,
    pub corrected: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionPreviewRow {
    pub source_row: i64,
    pub request_seq: Option<i64>,
    pub state: String,
    pub match_method: Option<String>,
    pub confidence: Option<f64>,
    pub reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionPreview {
    pub source_name: String,
    pub source_format: String,
    pub source_sha256: String,
    pub selected_sheet: Option<String>,
    /// XLSX 中同样包含必需字段的工作表；只有多张时才需要用户选择。
    #[serde(default)]
    pub candidate_sheets: Vec<String>,
    pub valid_rows: i64,
    pub invalid_rows: i64,
    pub matched_records: i64,
    pub request_id_matches: i64,
    pub upstream_request_id_matches: i64,
    pub time_matches: i64,
    pub ambiguous_rows: i64,
    pub unmatched_external_rows: i64,
    pub unmatched_local_records: i64,
    pub clock_offset_ms: i64,
    pub metrics: Vec<CorrectionMetricDelta>,
    /// 最多 200 条代表性记录，完整结果在应用时由后端重新计算。
    pub rows: Vec<CorrectionPreviewRow>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionBatchSummary {
    pub batch_id: i64,
    pub run_id: i64,
    pub source_name: String,
    pub source_format: String,
    pub source_sha256: String,
    pub imported_at: String,
    pub active: bool,
    pub valid_rows: i64,
    pub invalid_rows: i64,
    pub matched_records: i64,
    pub request_id_matches: i64,
    pub upstream_request_id_matches: i64,
    pub time_matches: i64,
    pub ambiguous_rows: i64,
    pub unmatched_external_rows: i64,
    pub unmatched_local_records: i64,
    pub clock_offset_ms: i64,
    pub metrics: Vec<CorrectionMetricDelta>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestLogPage {
    pub rows: Vec<RequestLogRow>,
    /// 筛选条件下的总行数（用于分页）
    pub total: i64,
}

/// 批量删除结果（尽量删，单条失败不影响其余；见 commands::delete_runs）
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchDeleteResult {
    pub deleted: Vec<i64>,
    pub failed: Vec<BatchDeleteFailure>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchDeleteFailure {
    pub id: i64,
    pub reason: String,
}

// ---------------------------------------------------------------------------
// 报告数据（应用内图表 + Tera 模板共用同一形状；charts.js 依赖这些字段名）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistData {
    /// 各桶左边界（ms）
    pub bins: Vec<f64>,
    pub counts: Vec<i64>,
    pub p50: f64,
    pub p90: f64,
    pub p95: f64,
    pub p99: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScatterPoint {
    /// 请求发起相对时刻（ms）
    pub t_ms: f64,
    pub ttft_ms: Option<f64>,
    pub e2e_ms: f64,
    pub ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RateSample {
    pub t_s: f64,
    pub rpm: f64,
    pub rps: f64,
    pub dispatch_rpm: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimeCount {
    pub t_s: f64,
    pub v: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutcomeSample {
    pub t_s: f64,
    pub ok: i64,
    pub fail: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NamedCount {
    pub name: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PercentileRow {
    /// ttft | ttftNonStream | e2e | tpot | conn
    pub metric: String,
    pub min: Option<f64>,
    pub avg: Option<f64>,
    pub p50: Option<f64>,
    pub p90: Option<f64>,
    pub p95: Option<f64>,
    pub p99: Option<f64>,
    pub max: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamVsRow {
    pub metric: String,
    pub stream: Option<f64>,
    pub non_stream: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FailureRow {
    pub seq: i64,
    pub at_ms: Option<f64>,
    pub error_class: String,
    pub http_code: Option<i64>,
    pub snippet: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportData {
    pub run: RunSummary,
    pub config: TestConfig,
    /// 默认脱敏（域名首末段）；export 时可选完整
    pub base_url_display: String,
    pub ttft_hist: Option<HistData>,
    /// 采样 ≤2000 点
    pub scatter: Vec<ScatterPoint>,
    pub rate_series: Vec<RateSample>,
    pub inflight_series: Vec<TimeCount>,
    pub outcome_series: Vec<OutcomeSample>,
    pub error_breakdown: Vec<NamedCount>,
    pub tokens_series: Vec<TimeCount>,
    /// 占比非 0/100% 时才有
    pub stream_vs: Option<Vec<StreamVsRow>>,
    pub percentiles: Vec<PercentileRow>,
    pub failures: Vec<FailureRow>,
    pub correction: Option<CorrectionBatchSummary>,
    pub warmup_excluded: i64,
    pub tool_version: String,
    pub generated_at: String,
}

// ---------------------------------------------------------------------------
// 对比报告数据（FR-10）
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParamDiffRow {
    pub name: String,
    pub values: Vec<String>,
    pub differs: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetricCmpRow {
    pub name: String,
    pub unit: String,
    /// "min" | "max" | null（null 不评优劣）
    pub better: Option<String>,
    pub values: Vec<Option<f64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TagSeries {
    pub tag: String,
    pub values: Vec<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TtftOverlay {
    pub bins: Vec<f64>,
    pub series: Vec<TagSeries>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TrendData {
    pub dates: Vec<String>,
    pub success_rate: Vec<Option<f64>>,
    pub ttft_p99: Vec<Option<f64>>,
    pub actual_rpm: Vec<Option<f64>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CompareData {
    pub runs: Vec<RunSummary>,
    /// 展示用标签（同名 tag 追加日期后缀去重）
    pub display_tags: Vec<String>,
    pub param_diff: Vec<ParamDiffRow>,
    pub has_param_diff: bool,
    pub metrics_table: Vec<MetricCmpRow>,
    pub ttft_overlay: Option<TtftOverlay>,
    /// P50/P90/P95/P99 分组柱状
    pub percentile_groups: Vec<TagSeries>,
    pub success_rates: Vec<Option<f64>>,
    pub actual_rpms: Vec<Option<f64>>,
    pub tokens_per_sec: Vec<Option<f64>>,
    /// 错误类别 → 各 run 数量
    pub error_categories: Vec<String>,
    pub error_matrix: Vec<Vec<i64>>,
    pub auto_summary: String,
    /// 所选 run 全部同 tag 时的纵向趋势（FR-10.4）
    pub trend: Option<TrendData>,
    pub tool_version: String,
    pub generated_at: String,
}

// ---------------------------------------------------------------------------
// 其他命令返回
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnTestResult {
    pub ok: bool,
    pub http_code: Option<u16>,
    pub latency_ms: f64,
    /// 截断脱敏后的响应摘要
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Estimate {
    pub requests: u64,
    pub est_completion_tokens: u64,
    pub est_cost: Option<f64>,
    pub est_minutes: f64,
    pub stream_count: u64,
    pub non_stream_count: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DbStats {
    pub db_size_bytes: u64,
    pub run_count: i64,
    pub record_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigTemplate {
    pub id: Option<i64>,
    pub name: String,
    pub config: TestConfig,
    pub created_at: Option<String>,
}

// ---------------------------------------------------------------------------
// 工具函数：脱敏
// ---------------------------------------------------------------------------

/// baseUrl 默认脱敏：保留 scheme + 域名首末段 + 路径尾段。
/// 例：https://relay-a.example.com/v1 → https://relay-a.••.com/v1
pub fn mask_base_url(url: &str) -> String {
    let Ok(parsed) = url::Url::parse(url) else {
        return "••••".into();
    };
    let host = parsed.host_str().unwrap_or("••");
    let parts: Vec<&str> = host.split('.').collect();
    let masked_host = if parts.len() <= 2 {
        host.to_string()
    } else {
        format!("{}.••.{}", parts[0], parts[parts.len() - 1])
    };
    let path = parsed.path().trim_end_matches('/');
    format!("{}://{}{}", parsed.scheme(), masked_host, path)
}

/// Key 掩码：sk-••••••••3f2a（保留后 4 位）
pub fn mask_api_key(key: &str) -> String {
    if key.is_empty() {
        return "未设置".into();
    }
    let tail: String = key.chars().rev().take(4).collect::<Vec<_>>().into_iter().rev().collect();
    let head: String = key.chars().take(3).collect();
    format!("{head}••••••••{tail}")
}

/// 从任意文本中脱敏 Key（错误片段/日志用）：把配置里的 key 替换为 ***
pub fn redact_secret(text: &str, secret: &str) -> String {
    if secret.len() >= 8 {
        text.replace(secret, "[REDACTED]")
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mask_base_url() {
        assert_eq!(mask_base_url("https://relay-a.example.com/v1"), "https://relay-a.••.com/v1");
        assert_eq!(mask_base_url("http://localhost:8080/v1"), "http://localhost/v1");
        assert_eq!(mask_base_url("https://api.openai.com/v1"), "https://api.••.com/v1");
    }

    #[test]
    fn test_mask_api_key() {
        assert_eq!(mask_api_key("sk-abcdefgh12343f2a"), "sk-••••••••3f2a");
        assert_eq!(mask_api_key(""), "未设置");
    }

    #[test]
    fn test_config_roundtrip_camel_case() {
        let cfg = TestConfig {
            preset_id: Some(1),
            protocol: Protocol::OpenAI,
            base_url: "https://api.openai.com/v1".into(),
            api_key: "sk-test".into(),
            model: "gpt-4o-mini".into(),
            custom_headers: vec![("x-a".into(), "b".into())],
            request_id_response_header: "x-oneapi-request-id".into(),
            upstream_request_id_response_header: None,
            endpoint_override: None,
            price_input: None,
            price_output: None,
            mode: LoadMode::FixedN,
            total_requests: Some(100),
            duration_secs: None,
            concurrency: 20,
            rpm_target: None,
            jitter_ms: None,
            warmup_requests: 0,
            stream_pct: 90,
            prompt_source: PromptSource::Builtin,
            max_tokens: 512,
            temperature: Some(0.7),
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
        };
        let s = serde_json::to_string(&cfg).unwrap();
        assert!(s.contains("\"baseUrl\""));
        assert!(s.contains("\"fixedN\""));
        let back: TestConfig = serde_json::from_str(&s).unwrap();
        assert_eq!(back.concurrency, 20);
        assert!(cfg.sanitized().api_key.is_empty());
    }
}
