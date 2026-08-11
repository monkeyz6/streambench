// 与 src-tauri/src/models.rs 一一对应的 TS 类型（camelCase 序列化）。
// 修改必须两侧同步。

export type Protocol = "openai" | "claude" | "gemini";

export interface ChannelPreset {
  id: number | null;
  name: string;
  protocol: Protocol;
  baseUrl: string;
  /** 列表接口返回掩码；编辑时经 getPreset 取完整值 */
  apiKey: string;
  defaultModel: string | null;
  customHeaders: [string, string][];
  requestIdResponseHeader: string;
  upstreamRequestIdResponseHeader: string | null;
  endpointOverride: string | null;
  priceInput: number | null;
  priceOutput: number | null;
  note: string | null;
  createdAt: string | null;
  updatedAt: string | null;
}

export type LoadMode = "fixedN" | "duration" | "rpmTarget";

export type PromptSource =
  | { kind: "builtin" }
  | { kind: "single"; text: string }
  | { kind: "rotate"; items: string[] }
  | { kind: "randomLength"; minTokens: number; maxTokens: number };

export interface RetryPolicy {
  enabled: boolean;
  maxRetries: number;
  backoffMs: number;
}

export interface BreakerPolicy {
  enabled: boolean;
  consecutiveFails: number;
  failRatePct: number;
  minRequests: number;
}

export type HttpVersion = "auto" | "http1Only" | "http2Only";

export interface TestConfig {
  presetId: number | null;
  protocol: Protocol;
  baseUrl: string;
  apiKey: string;
  model: string;
  customHeaders: [string, string][];
  requestIdResponseHeader: string;
  upstreamRequestIdResponseHeader: string | null;
  endpointOverride: string | null;
  priceInput: number | null;
  priceOutput: number | null;

  mode: LoadMode;
  totalRequests: number | null;
  durationSecs: number | null;
  concurrency: number;
  rpmTarget: number | null;
  jitterMs: number | null;
  warmupRequests: number;
  streamPct: number;

  promptSource: PromptSource;
  maxTokens: number;
  temperature: number | null;
  topP: number | null;
  systemPrompt: string | null;
  extraBody: Record<string, unknown> | null;
  timeoutSecs: number;
  firstTokenTimeoutSecs: number;

  retry: RetryPolicy;
  breaker: BreakerPolicy;
  tokenCap: number | null;
  costCap: number | null;

  proxy: string | null;
  httpVersion: HttpVersion;
  connectionReuse: boolean;
}

export type RunState = "running" | "paused" | "stopping" | "finished";

export interface ProgressSnapshot {
  runId: number;
  state: RunState;
  elapsedMs: number;
  dispatched: number;
  completed: number;
  success: number;
  failed: number;
  warmupDone: number;
  inflight: number;
  successRate: number | null;
  ttftP50Ms: number | null;
  ttftP99Ms: number | null;
  actualRpm: number;
  dispatchRpm: number;
  rps1s: number;
  promptTokens: number;
  completionTokens: number;
  progressPct: number;
  alert: string | null;
}

export interface LogLine {
  seq: number;
  ok: boolean;
  text: string;
}

export interface DoneEvent {
  runId: number;
  status: "completed" | "aborted" | "failed";
  stopReason: string | null;
}

export interface RunSummary {
  id: number;
  channelTag: string;
  note: string | null;
  tagEditedAt: string | null;
  presetId: number | null;
  protocol: string;
  model: string;
  baseUrl: string;
  status: string;
  stopReason: string | null;
  startedAt: string | null;
  finishedAt: string | null;
  durationMs: number | null;
  totalRequests: number;
  successCount: number;
  failCount: number;
  successRate: number | null;
  expectedRpm: number | null;
  actualRpm: number | null;
  dispatchRpm: number | null;
  rps: number | null;
  peakRps: number | null;
  ttftMin: number | null;
  ttftAvg: number | null;
  ttftP50: number | null;
  ttftP90: number | null;
  ttftP95: number | null;
  ttftP99: number | null;
  ttftMax: number | null;
  e2eP50: number | null;
  e2eP90: number | null;
  e2eP95: number | null;
  e2eP99: number | null;
  e2eAvg: number | null;
  tpotAvg: number | null;
  tpotP50: number | null;
  tpotP99: number | null;
  tokensPerSecAvg: number | null;
  connAvg: number | null;
  promptTokens: number;
  completionTokens: number;
  totalTokens: number;
  usageSourceRatio: number | null;
  /** JSON 字符串 {"http_429":12,...} */
  errorBreakdown: string;
  costEstimate: number | null;
  activeCorrection: CorrectionBadge | null;
}

export interface CorrectionBadge {
  batchId: number;
  sourceName: string;
  importedAt: string;
  matchedRecords: number;
  totalRecords: number;
}

export interface RunFilter {
  channelTag?: string | null;
  protocol?: string | null;
  model?: string | null;
  dateFrom?: string | null;
  dateTo?: string | null;
  keyword?: string | null;
}

export interface RunDetail {
  summary: RunSummary;
  config: TestConfig;
}

// --- 请求记录：成功响应内容按设计不落库，仅失败请求有 errorSnippet ---

export interface RequestLogRow {
  seq: number;
  isStream: boolean;
  isWarmup: boolean;
  tStartMs: number | null;
  status: string;
  httpCode: number | null;
  errorClass: string | null;
  requestUrl: string | null;
  requestBody: string | null;
  errorSnippet: string | null;
  responseHeaders: string | null;
  requestId: string | null;
  upstreamRequestId: string | null;
  correction: RequestCorrectionInfo | null;
}

export interface RequestCorrectionInfo {
  batchId: number;
  matchMethod: string;
  confidence: number;
  originalTtftMs: number | null;
  effectiveStatus: string;
  effectiveTtftMs: number | null;
  ttftNotApplicable: boolean;
  originalE2eMs: number | null;
  effectiveE2eMs: number | null;
  originalPromptTokens: number | null;
  effectivePromptTokens: number | null;
  originalCompletionTokens: number | null;
  effectiveCompletionTokens: number | null;
}

export interface CorrectionOptions {
  requestIdHeader: string | null;
  upstreamRequestIdHeader: string | null;
  timeWindowMs: number | null;
  clockOffsetMs: number | null;
  selectedSheet: string | null;
  allowModelMismatch: boolean;
}

export interface CorrectionMetricDelta {
  name: string;
  unit: string;
  original: number | null;
  corrected: number | null;
}

export interface CorrectionPreviewRow {
  sourceRow: number;
  requestSeq: number | null;
  state: string;
  matchMethod: string | null;
  confidence: number | null;
  reason: string | null;
}

export interface CorrectionPreview {
  sourceName: string;
  sourceFormat: string;
  sourceSha256: string;
  selectedSheet: string | null;
  candidateSheets: string[];
  validRows: number;
  invalidRows: number;
  matchedRecords: number;
  requestIdMatches: number;
  upstreamRequestIdMatches: number;
  timeMatches: number;
  ambiguousRows: number;
  unmatchedExternalRows: number;
  unmatchedLocalRecords: number;
  clockOffsetMs: number;
  metrics: CorrectionMetricDelta[];
  rows: CorrectionPreviewRow[];
}

export interface CorrectionBatchSummary extends Omit<CorrectionPreview, "selectedSheet" | "candidateSheets" | "rows"> {
  batchId: number;
  runId: number;
  importedAt: string;
  active: boolean;
}

export interface RequestLogPage {
  rows: RequestLogRow[];
  total: number;
}

export interface BatchDeleteFailure {
  id: number;
  reason: string;
}

export interface BatchDeleteResult {
  deleted: number[];
  failed: BatchDeleteFailure[];
}

// --- 报告数据（charts.js 依赖这些字段名） ---

export interface HistData {
  bins: number[];
  counts: number[];
  p50: number;
  p90: number;
  p95: number;
  p99: number;
}

export interface ScatterPoint {
  tMs: number;
  ttftMs: number | null;
  e2eMs: number;
  ok: boolean;
}

export interface RateSample {
  tS: number;
  rpm: number;
  rps: number;
  dispatchRpm: number;
}

export interface TimeCount {
  tS: number;
  v: number;
}

export interface OutcomeSample {
  tS: number;
  ok: number;
  fail: number;
}

export interface NamedCount {
  name: string;
  count: number;
}

export interface PercentileRow {
  metric: "ttft" | "ttftNonStream" | "e2e" | "tpot" | "conn";
  min: number | null;
  avg: number | null;
  p50: number | null;
  p90: number | null;
  p95: number | null;
  p99: number | null;
  max: number | null;
}

export interface StreamVsRow {
  metric: string;
  stream: number | null;
  nonStream: number | null;
}

export interface FailureRow {
  seq: number;
  atMs: number | null;
  errorClass: string;
  httpCode: number | null;
  snippet: string | null;
}

export interface ReportData {
  run: RunSummary;
  config: TestConfig;
  baseUrlDisplay: string;
  ttftHist: HistData | null;
  scatter: ScatterPoint[];
  rateSeries: RateSample[];
  inflightSeries: TimeCount[];
  outcomeSeries: OutcomeSample[];
  errorBreakdown: NamedCount[];
  tokensSeries: TimeCount[];
  streamVs: StreamVsRow[] | null;
  percentiles: PercentileRow[];
  failures: FailureRow[];
  correction: CorrectionBatchSummary | null;
  warmupExcluded: number;
  toolVersion: string;
  generatedAt: string;
}

// --- 对比数据 ---

export interface ParamDiffRow {
  name: string;
  values: string[];
  differs: boolean;
}

export interface MetricCmpRow {
  name: string;
  unit: string;
  better: "min" | "max" | null;
  values: (number | null)[];
}

export interface TagSeries {
  tag: string;
  values: number[];
}

export interface TtftOverlay {
  bins: number[];
  series: TagSeries[];
}

export interface TrendData {
  dates: string[];
  successRate: (number | null)[];
  ttftP99: (number | null)[];
  actualRpm: (number | null)[];
}

export interface CompareData {
  runs: RunSummary[];
  displayTags: string[];
  paramDiff: ParamDiffRow[];
  hasParamDiff: boolean;
  metricsTable: MetricCmpRow[];
  ttftOverlay: TtftOverlay | null;
  percentileGroups: TagSeries[];
  successRates: (number | null)[];
  actualRpms: (number | null)[];
  tokensPerSec: (number | null)[];
  errorCategories: string[];
  errorMatrix: number[][];
  autoSummary: string;
  trend: TrendData | null;
  toolVersion: string;
  generatedAt: string;
}

// --- 其他 ---

export interface ConnTestResult {
  ok: boolean;
  httpCode: number | null;
  latencyMs: number;
  summary: string;
}

export interface Estimate {
  requests: number;
  estCompletionTokens: number;
  estCost: number | null;
  estMinutes: number;
  streamCount: number;
  nonStreamCount: number;
}

export interface DbStats {
  dbSizeBytes: number;
  runCount: number;
  recordCount: number;
}

export interface ConfigTemplate {
  id: number | null;
  name: string;
  config: TestConfig;
  createdAt: string | null;
}

// --- 默认值工厂 ---

export function defaultTestConfig(): TestConfig {
  return {
    presetId: null,
    protocol: "openai",
    baseUrl: "",
    apiKey: "",
    model: "",
    customHeaders: [],
    requestIdResponseHeader: "x-oneapi-request-id",
    upstreamRequestIdResponseHeader: null,
    endpointOverride: null,
    priceInput: null,
    priceOutput: null,
    mode: "fixedN",
    totalRequests: 100,
    durationSecs: null,
    concurrency: 20,
    rpmTarget: null,
    jitterMs: null,
    warmupRequests: 0,
    streamPct: 90,
    promptSource: { kind: "builtin" },
    maxTokens: 512,
    temperature: 0.7,
    topP: null,
    systemPrompt: null,
    extraBody: null,
    timeoutSecs: 120,
    firstTokenTimeoutSecs: 30,
    retry: { enabled: false, maxRetries: 0, backoffMs: 500 },
    breaker: { enabled: true, consecutiveFails: 20, failRatePct: 30, minRequests: 20 },
    tokenCap: null,
    costCap: null,
    proxy: null,
    httpVersion: "auto",
    connectionReuse: true,
  };
}
