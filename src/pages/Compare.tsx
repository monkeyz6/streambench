// 对比报告页（FR-10）：参数差异高亮、指标卡最优/最差着色、5 类图表 + 同 tag 趋势、自动结论。
import { CSSProperties, useEffect, useMemo, useState } from "react";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import { SBCharts } from "../charts";
import EChart from "../components/EChart";
import { GhostButton, GlassCard, GradientButton, PageHeader, TipDot, mono } from "../components/ui";
import { exportCompareReport, getCompareData } from "../ipc";
import { useAppStore } from "../stores/app";
import type { CompareData, MetricCmpRow } from "../types";

const METRIC_TIPS: Record<string, string> = {
  成功率: "成功数 ÷ 总请求数。成功 = HTTP 2xx 且流正常终止且输出 token > 0；预热请求单列不计入。",
  "TTFT P50": "首 token 延迟中位数：请求发出 → 首个含实际内容的增量事件（空 delta/角色帧不算）。仅流式请求计入。",
  "TTFT P99": "99% 请求的首 token 延迟不超过该值，反映长尾体验与劣化风险。",
  "E2E P99": "完整请求耗时（t_end − t_start）的 P99 分位数，含生成全过程。",
  "TPOT 均值": "每输出 token 平均耗时 =（末 token 时刻 − 首 token 时刻）÷（输出 token 数 − 1）。",
  生成速率: "输出 token 数 ÷ 生成阶段时长（tokens/s），全局聚合均值。",
  "实际 RPM": "完成请求数 ÷ 有效时长 × 60（剔除预热段），以请求完成时间统计；区别于投放 RPM（发出速率）。",
  RPS: "实际 RPM ÷ 60，每秒完成请求数。",
  "RPM 达成率": "实际 RPM ÷ 期望 RPM × 100%。仅在设置了期望 RPM（令牌桶限速）时统计，未限速显示 —。",
  "token/请求": "总 completion tokens ÷ 成功请求数，单请求平均输出量。",
  "总 tokens": "全部成功请求 input + output token 之和；上游不回 usage 时本地估算（tiktoken 近似）并标注来源占比。",
};

function fmtVal(row: MetricCmpRow, v: number | null): string {
  if (v == null) return "—";
  let n: string;
  if (row.name === "总 tokens") {
    n = v >= 1e6 ? (v / 1e6).toFixed(1) + "M" : v >= 1e3 ? (v / 1e3).toFixed(1) + "K" : String(Math.round(v));
  } else {
    n = Math.abs(v) >= 100 ? String(Math.round(v)) : String(Math.round(v * 10) / 10);
  }
  return row.unit ? `${n} ${row.unit}` : n;
}

/** 每行最优/最差下标（原型 cmpCards 逻辑：全相等不标） */
function bestWorst(row: MetricCmpRow): { bi: number; wi: number } {
  let bi = -1, wi = -1;
  if (!row.better) return { bi, wi };
  const idxs = row.values.map((v, i) => (v == null ? -1 : i)).filter((i) => i >= 0);
  if (idxs.length < 2) return { bi, wi };
  bi = idxs[0];
  wi = idxs[0];
  for (const i of idxs) {
    const v = row.values[i]!;
    if (row.better === "max") {
      if (v > row.values[bi]!) bi = i;
      if (v < row.values[wi]!) wi = i;
    } else {
      if (v < row.values[bi]!) bi = i;
      if (v > row.values[wi]!) wi = i;
    }
  }
  if (row.values[bi] === row.values[wi]) return { bi: -1, wi: -1 };
  return { bi, wi };
}

export default function Compare() {
  const { compareIds, theme, toast, go } = useAppStore();
  const [data, setData] = useState<CompareData | null>(null);
  const [err, setErr] = useState<string | null>(null);

  useEffect(() => {
    if (compareIds.length < 2) return;
    setData(null);
    setErr(null);
    getCompareData(compareIds)
      .then(setData)
      .catch((e) => setErr(String(e)));
  }, [compareIds]);

  const th = useMemo(() => ({ dark: theme === "dark" }), [theme]);
  const pal = useMemo(() => SBCharts.cmpPalette(th), [th]);

  if (compareIds.length < 2 || err) {
    return (
      <div style={{ padding: "28px 34px", display: "flex", alignItems: "center", justifyContent: "center", minHeight: "100%" }}>
        <GlassCard style={{ alignItems: "center", padding: "48px 64px", gap: 14 }}>
          <span style={{ fontSize: 15, fontWeight: 700, color: "var(--ink)" }}>{err ?? "请先在历史列表勾选 2–6 次测试"}</span>
          <GradientButton onClick={() => go("history")}>← 去历史勾选</GradientButton>
        </GlassCard>
      </div>
    );
  }
  if (!data) return <div style={{ padding: 40, color: "var(--mut)", fontSize: 13 }}>对比数据生成中…</div>;

  const doExport = async () => {
    try {
      const path = await saveDialog({
        defaultPath: `streambench-compare-${data.displayTags.join("-vs-").slice(0, 60)}.html`,
        filters: [{ name: "HTML", extensions: ["html"] }],
      });
      if (!path) return;
      await exportCompareReport(compareIds, path);
      toast(`已导出对比报告：${path}`);
    } catch (e) {
      toast(String(e));
    }
  };

  const gridCols: CSSProperties = {
    display: "grid",
    gridTemplateColumns: `130px repeat(${data.runs.length}, minmax(0,1fr))`,
    gap: 8,
    alignItems: "center",
  };
  const trendOpt = SBCharts.buildCmpTrendOption(data, th);

  return (
    <div style={{ padding: "28px 34px 24px", display: "flex", flexDirection: "column", gap: 16, minHeight: "100%" }}>
      <PageHeader
        eyebrow="COMPARE"
        title="对比报告"
        actions={
          <>
            <GhostButton onClick={() => go("history")}>← 返回历史</GhostButton>
            <GradientButton onClick={doExport}>导出 HTML</GradientButton>
          </>
        }
      />

      {data.hasParamDiff && (
        <div style={{ background: "rgba(255,179,64,.14)", border: "1px solid rgba(255,179,64,.35)", borderRadius: 12, padding: "10px 16px", fontSize: 12.5, fontWeight: 600, color: "var(--warnText)" }}>
          ⚠ 非同参对比：以下高亮参数在各次测试间不一致，结论仅供参考
        </div>
      )}

      {/* 参数差异表 */}
      <GlassCard style={{ gap: 6 }}>
        <div style={{ ...gridCols, paddingBottom: 8, borderBottom: "1px solid var(--dim)" }}>
          <span style={{ fontSize: 11, fontWeight: 700, color: "var(--mut)", padding: "9px 0" }}>参数 / 渠道</span>
          {data.displayTags.map((t, i) => (
            <span key={i} style={{ display: "flex", alignItems: "center", gap: 6, padding: "4px 0", minWidth: 0 }}>
              <span style={{ width: 8, height: 8, borderRadius: "50%", background: pal[i], flex: "none" }} />
              <b style={{ fontSize: 13.5, color: "var(--ink)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>{t}</b>
              {data.runs[i].activeCorrection && <span style={{ flex: "none", fontSize: 9.5, fontWeight: 700, color: "var(--acc)", background: "rgba(var(--accT),.12)", padding: "2px 5px", borderRadius: 5 }}>已修正</span>}
            </span>
          ))}
        </div>
        {data.paramDiff.map((row) => (
          <div key={row.name} style={gridCols}>
            <span style={{ fontSize: 12, fontWeight: 600, color: "var(--sub)" }}>{row.name}</span>
            {row.values.map((v, i) => (
              <span key={i} style={{ minWidth: 0 }}>
                <span
                  style={{
                    display: "inline-block", maxWidth: "100%", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap",
                    padding: "8px 12px", fontFamily: mono, fontSize: 12.5, borderRadius: 8,
                    color: row.differs ? "var(--warn2)" : "var(--sub)",
                    fontWeight: row.differs ? 700 : 500,
                    background: row.differs ? "rgba(255,179,64,.12)" : "transparent",
                  }}
                >
                  {v}
                </span>
              </span>
            ))}
          </div>
        ))}
      </GlassCard>

      {/* 核心指标卡（原型 cmpCards 样式） */}
      <div style={{ display: "grid", gridTemplateColumns: "repeat(auto-fit,minmax(max(228px,23%),1fr))", gap: 12 }}>
        {data.metricsTable.map((row) => {
          const { bi, wi } = bestWorst(row);
          return (
            <div key={row.name} style={{ background: "var(--glass)", backdropFilter: "blur(24px)", border: "1px solid var(--glassBorder)", borderRadius: 16, padding: "16px 18px 14px", display: "flex", flexDirection: "column", gap: 12, boxShadow: "inset 0 1px 0 var(--hl), 0 12px 32px -14px rgba(24,26,44,.14)" }}>
              <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                <span style={{ fontSize: 11.5, fontWeight: 700, color: "var(--sub)", letterSpacing: 0.3 }}>{row.name}</span>
                <span style={{ marginLeft: "auto" }}>
                  <TipDot right tip={METRIC_TIPS[row.name] ?? row.name} />
                </span>
              </div>
              <div style={{ display: "flex", flexDirection: "column", gap: 9 }}>
                {data.runs.map((_, i) => {
                  const v = row.values[i];
                  let diff = "";
                  if (i === wi && bi >= 0 && row.values[bi]) {
                    const rel = Math.round((Math.abs(v! - row.values[bi]!) / Math.abs(row.values[bi]!)) * 100);
                    if (rel > 0) diff = (row.better === "min" ? "+" : "−") + rel + "%";
                  }
                  return (
                    <div key={i} style={{ display: "flex", alignItems: "center", gap: 8, minWidth: 0 }}>
                      <span style={{ width: 8, height: 8, borderRadius: "50%", background: pal[i], flex: "none" }} />
                      <span style={{ flex: 1, fontSize: 11, color: "var(--sub)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                        {data.displayTags[i]}
                      </span>
                      <span style={{ fontFamily: mono, fontSize: 13, fontWeight: i === bi ? 700 : 600, color: v == null ? "var(--mut)" : i === bi ? "var(--acc)" : i === wi ? "var(--bad)" : "var(--ink)", whiteSpace: "nowrap" }}>
                        {fmtVal(row, v)}
                      </span>
                      <span style={{ fontFamily: mono, fontSize: 9.5, fontWeight: 600, color: "var(--bad)", opacity: diff ? 0.85 : 0, whiteSpace: "nowrap" }}>
                        {diff || "—"}
                      </span>
                    </div>
                  );
                })}
              </div>
            </div>
          );
        })}
      </div>

      {/* 图表（FR-10.3.3 五类 + FR-10.4 趋势） */}
      <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12 }}>
        <CmpChart title="TTFT 分布叠加曲线" option={SBCharts.buildCmpTtftOverlayOption(data, th)} theme={theme} />
        <CmpChart title="延迟分位数分组对比（TTFT）" option={SBCharts.buildCmpPercentileOption(data, th)} theme={theme} />
        <CmpChart title="成功率 × 实际 RPM" option={SBCharts.buildCmpRateOption(data, th)} theme={theme} />
        <CmpChart title="错误类别构成对比" option={SBCharts.buildCmpErrorOption(data, th)} theme={theme} />
        <CmpChart title="token 生成速率对比" option={SBCharts.buildCmpTokenRateOption(data, th)} theme={theme} />
        {trendOpt && <CmpChart title="同渠道纵向趋势（回归监控）" option={trendOpt} theme={theme} />}
      </div>

      {/* 自动结论 */}
      {data.autoSummary && (
        <div style={{ background: "rgba(var(--accT),.1)", border: "1px solid rgba(var(--accDT),.25)", borderRadius: 14, padding: "14px 18px", display: "flex", flexDirection: "column", gap: 5 }}>
          <span style={{ fontSize: 11, fontWeight: 700, letterSpacing: 2, color: "var(--acc)", fontFamily: mono }}>AUTO SUMMARY</span>
          <span style={{ fontSize: 13, color: "var(--ink)", lineHeight: 1.6, fontWeight: 500 }}>{data.autoSummary}</span>
        </div>
      )}

      <span style={{ fontSize: 11.5, color: "var(--mut)" }}>绿色 = 该行最优 · 红色 = 该行最差 · 黄色 = 参数不一致{data.runs.some((r) => r.activeCorrection) ? " · 标有“已修正”的服务端指标已使用生效批次，本地 RPM/RPS 保持本地口径" : ""}</span>
    </div>
  );
}

function CmpChart(props: { title: string; option: Record<string, unknown> | null; theme: string }) {
  if (!props.option) return null;
  return (
    <GlassCard pad="16px 18px 10px" style={{ gap: 4 }}>
      <h2 style={{ margin: 0, fontSize: 13, fontWeight: 700, color: "var(--ink)" }}>{props.title}</h2>
      <EChart option={props.option} themeKey={props.theme} />
    </GlassCard>
  );
}
