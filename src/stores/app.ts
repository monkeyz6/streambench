// 应用全局状态（zustand）。
// - 页面切换无路由库：page 即原型 go()。
// - 全局事件订阅（bench://progress|log|done）与 dbStats 轮询只在本模块初始化一次，
//   页面组件一律只读 store，禁止自行 listen。
import { create } from "zustand";
import { dbStats as fetchDbStats, onDone, onLog, onProgress } from "../ipc";
import type { DbStats, DoneEvent, LogLine, ProgressSnapshot, TestConfig } from "../types";

export type Page = "new" | "monitor" | "history" | "logs" | "compare" | "report" | "channels";
export type Theme = "light" | "dark";

/** 监控页状态桶：由全局事件订阅写入，Monitor 页面只读。 */
export interface MonitorBucket {
  runId: number | null;
  tag: string;
  note: string | null;
  /** 最新一帧进度快照（引擎每 500ms 推送） */
  snapshot: ProgressSnapshot | null;
  /** 请求日志，新→旧，环形保留 ≤9 条（原型行为） */
  logs: LogLine[];
  /** 逐快照的实际 RPM 序列，供监控页轻量 SVG polyline（≤120 点） */
  rpmSeries: number[];
  finished: boolean;
  aborted: boolean;
  stopReason: string | null;
  /** 熔断/上限触发等醒目告警（来自快照 alert，粘滞保留） */
  alert: string | null;
}

const LOG_MAX = 9;
const RPM_MAX = 120;
const TOAST_MS = 2200;
const DB_STATS_POLL_MS = 30_000;

function emptyMonitor(): MonitorBucket {
  return {
    runId: null,
    tag: "",
    note: null,
    snapshot: null,
    logs: [],
    rpmSeries: [],
    finished: false,
    aborted: false,
    stopReason: null,
    alert: null,
  };
}

function loadTheme(): Theme {
  try {
    // 首次进入（无历史偏好）默认浅色；仅当用户曾显式切到深色才恢复深色。
    return localStorage.getItem("sb2-theme") === "dark" ? "dark" : "light";
  } catch {
    return "light";
  }
}

export interface AppState {
  page: Page;
  theme: Theme;
  /** 当前 toast 文案，空串表示无 toast */
  toastMsg: string;
  /** 报告页目标 run（openReport 设置） */
  reportId: number | null;
  /** 日志页目标 run（openLogs 设置）；为空时日志页自行取最近一次测试 */
  logsRunId: number | null;
  /** 历史页勾选、对比页消费的 run id 集合（1–6 个） */
  compareIds: number[];
  /** 历史"克隆配置重测"：整套配置带到新建页，NewTest 消费后调 clearCloneDraft */
  cloneDraft: TestConfig | null;
  cloneTag: string;
  monitor: MonitorBucket;
  /** nav 底部 db 体积显示，30s 轮询 */
  dbStats: DbStats | null;

  go(page: Page): void;
  toggleTheme(): void;
  /** 弹 toast，2.2s 自动消失（原型 toastMsg 行为） */
  toast(msg: string): void;
  openReport(id: number): void;
  openLogs(id: number): void;
  setCompareIds(ids: number[]): void;
  setCloneDraft(config: TestConfig, tag: string): void;
  clearCloneDraft(): void;
  /** startTest 成功后由新建页调用：重置监控桶并切到监控页 */
  beginMonitor(runId: number, tag: string, note: string | null): void;
  refreshDbStats(): void;
}

let toastTimer: ReturnType<typeof setTimeout> | undefined;

export const useAppStore = create<AppState>()((set) => ({
  page: "new",
  theme: loadTheme(),
  toastMsg: "",
  reportId: null,
  logsRunId: null,
  compareIds: [],
  cloneDraft: null,
  cloneTag: "",
  monitor: emptyMonitor(),
  dbStats: null,

  go: (page) => set({ page }),

  toggleTheme: () =>
    set((s) => {
      const theme: Theme = s.theme === "dark" ? "light" : "dark";
      try {
        localStorage.setItem("sb2-theme", theme);
      } catch {
        /* 持久化失败可忽略 */
      }
      return { theme };
    }),

  toast: (msg) => {
    if (toastTimer !== undefined) clearTimeout(toastTimer);
    set({ toastMsg: msg });
    toastTimer = setTimeout(() => set({ toastMsg: "" }), TOAST_MS);
  },

  openReport: (id) => set({ reportId: id, page: "report" }),
  openLogs: (id) => set({ logsRunId: id, page: "logs" }),

  setCompareIds: (ids) => set({ compareIds: ids.slice(0, 6) }),

  setCloneDraft: (config, tag) => set({ cloneDraft: config, cloneTag: tag }),
  clearCloneDraft: () => set({ cloneDraft: null, cloneTag: "" }),

  beginMonitor: (runId, tag, note) =>
    set((s) => {
      // 若事件先于 beginMonitor 到达（handleProgress 已建桶），保留已积累的数据
      const keep = s.monitor.runId === runId ? s.monitor : emptyMonitor();
      return {
        page: "monitor" as const,
        monitor: { ...keep, runId, tag, note, finished: false, aborted: false, stopReason: null },
      };
    }),

  refreshDbStats: () => {
    fetchDbStats()
      .then((d) => set({ dbStats: d }))
      .catch(() => {
        /* 后端未就绪 / 非 Tauri 环境时静默 */
      });
  },
}));

// --- 全局事件订阅（只挂一次） ---

function handleProgress(s: ProgressSnapshot): void {
  useAppStore.setState((st) => {
    const m = st.monitor;
    // run id 单调递增：旧 run 的迟到事件丢弃
    if (m.runId !== null && s.runId < m.runId) return {};
    if (m.runId === null || s.runId > m.runId) {
      // 新 run 的事件先于 beginMonitor 到达：新开一个桶
      return {
        monitor: {
          ...emptyMonitor(),
          runId: s.runId,
          snapshot: s,
          rpmSeries: [Math.round(s.actualRpm)],
          alert: s.alert,
        },
      };
    }
    return {
      monitor: {
        ...m,
        snapshot: s,
        rpmSeries: [...m.rpmSeries, Math.round(s.actualRpm)].slice(-RPM_MAX),
        alert: s.alert ?? m.alert,
      },
    };
  });
}

function handleLog(l: LogLine): void {
  useAppStore.setState((st) => ({
    monitor: { ...st.monitor, logs: [l, ...st.monitor.logs].slice(0, LOG_MAX) },
  }));
}

function handleDone(d: DoneEvent): void {
  useAppStore.setState((st) => {
    const m = st.monitor;
    if (m.runId !== null && d.runId < m.runId) return {};
    return {
      monitor: {
        ...m,
        runId: d.runId,
        finished: true,
        aborted: d.status === "aborted",
        stopReason: d.stopReason,
      },
    };
  });
  useAppStore.getState().refreshDbStats();
}

// 模块可能被 dev HMR 重复执行：用全局标记保证订阅与轮询只挂一次。
const g = globalThis as typeof globalThis & { __sbShellWired?: boolean };
if (!g.__sbShellWired) {
  g.__sbShellWired = true;
  onProgress(handleProgress).catch(() => {});
  onLog(handleLog).catch(() => {});
  onDone(handleDone).catch(() => {});
  useAppStore.getState().refreshDbStats();
  setInterval(() => useAppStore.getState().refreshDbStats(), DB_STATS_POLL_MS);
}
