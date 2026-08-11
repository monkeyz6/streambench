// Tauri IPC 封装：命令名与参数名以 src-tauri/src/commands.rs 为准。
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  BatchDeleteResult,
  ChannelPreset,
  CompareData,
  CorrectionBatchSummary,
  CorrectionOptions,
  CorrectionPreview,
  ConfigTemplate,
  ConnTestResult,
  DbStats,
  DoneEvent,
  Estimate,
  LogLine,
  ProgressSnapshot,
  ReportData,
  RequestLogPage,
  RunDetail,
  RunFilter,
  RunSummary,
  TestConfig,
} from "./types";

// --- 渠道预设 ---
export const listPresets = () => invoke<ChannelPreset[]>("list_presets");
export const getPreset = (id: number) => invoke<ChannelPreset>("get_preset", { id });
export const savePreset = (preset: ChannelPreset) => invoke<number>("save_preset", { preset });
export const deletePreset = (id: number) => invoke<void>("delete_preset", { id });
export const testConnection = (config: TestConfig) =>
  invoke<ConnTestResult>("test_connection", { config });

// --- 测试控制 ---
export const startTest = (config: TestConfig, channelTag: string, note: string | null) =>
  invoke<number>("start_test", { config, channelTag, note });
export const pauseTest = () => invoke<void>("pause_test");
export const resumeTest = () => invoke<void>("resume_test");
export const stopTest = () => invoke<void>("stop_test");

// --- 历史 ---
export const listRuns = (filter: RunFilter = {}) => invoke<RunSummary[]>("list_runs", { filter });
export const getRun = (id: number) => invoke<RunDetail>("get_run", { id });
export const deleteRun = (id: number) => invoke<void>("delete_run", { id });
export const deleteRuns = (ids: number[]) => invoke<BatchDeleteResult>("delete_runs", { ids });
export const updateRunTag = (id: number, channelTag: string, note: string | null) =>
  invoke<void>("update_run_tag", { id, channelTag, note });

// --- 请求日志（成功响应不落库，仅失败请求含 errorSnippet） ---
export const getRequestLogs = (runId: number, onlyFailed: boolean, offset: number, limit: number) =>
  invoke<RequestLogPage>("get_request_logs", { runId, onlyFailed, offset, limit });

// --- 服务端日志修正 ---
export const previewDataCorrection = (runId: number, path: string, options: CorrectionOptions) =>
  invoke<CorrectionPreview>("preview_data_correction", { runId, path, options });
export const previewPastedDataCorrection = (runId: number, jsonText: string, options: CorrectionOptions) =>
  invoke<CorrectionPreview>("preview_pasted_data_correction", { runId, jsonText, options });
export const applyDataCorrection = (runId: number, path: string, expectedSha256: string, options: CorrectionOptions) =>
  invoke<CorrectionBatchSummary>("apply_data_correction", { runId, path, expectedSha256, options });
export const applyPastedDataCorrection = (runId: number, jsonText: string, expectedSha256: string, options: CorrectionOptions) =>
  invoke<CorrectionBatchSummary>("apply_pasted_data_correction", { runId, jsonText, expectedSha256, options });
export const listDataCorrections = (runId: number) =>
  invoke<CorrectionBatchSummary[]>("list_data_corrections", { runId });
export const setActiveDataCorrection = (runId: number, batchId: number | null) =>
  invoke<void>("set_active_data_correction", { runId, batchId });

// --- 报告 ---
export const getReportData = (id: number) => invoke<ReportData>("get_report_data", { id });
export const getCompareData = (ids: number[]) => invoke<CompareData>("get_compare_data", { ids });
export const exportReport = (id: number, path: string) =>
  invoke<string>("export_report", { id, path });
export const exportCompareReport = (ids: number[], path: string) =>
  invoke<string>("export_compare_report", { ids, path });
export const exportCsv = (id: number, path: string) => invoke<string>("export_csv", { id, path });
export const exportRawJsonl = (id: number, path: string) =>
  invoke<string>("export_raw_jsonl", { id, path });

// --- 辅助 ---
export const estimate = (config: TestConfig) => invoke<Estimate>("estimate", { config });
export const modelHistory = () => invoke<string[]>("model_history");
export const tagHistory = () => invoke<string[]>("tag_history");
export const dbStats = () => invoke<DbStats>("db_stats");
/** 手动整理数据库（VACUUM + WAL checkpoint），返回整理后的最新体积统计 */
export const vacuumDb = () => invoke<DbStats>("vacuum_db");

// --- 模板 ---
export const listTemplates = () => invoke<ConfigTemplate[]>("list_templates");
export const saveTemplate = (template: ConfigTemplate) =>
  invoke<number>("save_template", { template });
export const deleteTemplate = (id: number) => invoke<void>("delete_template", { id });

// --- 事件 ---
export const onProgress = (cb: (s: ProgressSnapshot) => void): Promise<UnlistenFn> =>
  listen<ProgressSnapshot>("bench://progress", (e) => cb(e.payload));
export const onLog = (cb: (l: LogLine) => void): Promise<UnlistenFn> =>
  listen<LogLine>("bench://log", (e) => cb(e.payload));
export const onDone = (cb: (d: DoneEvent) => void): Promise<UnlistenFn> =>
  listen<DoneEvent>("bench://done", (e) => cb(e.payload));
