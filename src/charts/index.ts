// chartOptions.js 的类型化入口。
// chartOptions.js 是"无 export 的经典脚本"：把 API 挂到 globalThis.SBCharts，
// 这样同一份文件既能被前端 import（副作用加载），也能被 Rust 报告模板
// include_str! 内联为 <script>。字段依赖 ReportData/CompareData 的形状（types.ts）。
import "./chartOptions.js";
import type { CompareData, ReportData } from "../types";

export interface ChartTheme {
  dark: boolean;
}

export type EOption = Record<string, unknown>;

export interface SBChartsApi {
  // 单报告（FR-8.4 前 7 项图；第 8 项分位数表由页面/模板直接渲染 percentiles）
  buildTtftHistOption(report: ReportData, theme: ChartTheme): EOption;
  buildScatterOption(report: ReportData, theme: ChartTheme): EOption;
  buildRateOption(report: ReportData, theme: ChartTheme): EOption;
  buildInflightOption(report: ReportData, theme: ChartTheme): EOption;
  buildOutcomeOption(report: ReportData, theme: ChartTheme): EOption;
  buildErrorPieOption(report: ReportData, theme: ChartTheme): EOption;
  buildTokensOption(report: ReportData, theme: ChartTheme): EOption;
  buildStreamVsOption(report: ReportData, theme: ChartTheme): EOption | null;
  // 对比报告 5 图 + 同 tag 趋势（FR-10.3.3 / FR-10.4）
  buildCmpTtftOverlayOption(cmp: CompareData, theme: ChartTheme): EOption | null;
  buildCmpPercentileOption(cmp: CompareData, theme: ChartTheme): EOption;
  buildCmpRateOption(cmp: CompareData, theme: ChartTheme): EOption;
  buildCmpTokenRateOption(cmp: CompareData, theme: ChartTheme): EOption;
  buildCmpErrorOption(cmp: CompareData, theme: ChartTheme): EOption;
  buildCmpTrendOption(cmp: CompareData, theme: ChartTheme): EOption | null;
  /** 对比多渠道调色板（与原型 cmpPalette 一致） */
  cmpPalette(theme: ChartTheme): string[];
}

export const SBCharts = (globalThis as unknown as { SBCharts: SBChartsApi }).SBCharts;
