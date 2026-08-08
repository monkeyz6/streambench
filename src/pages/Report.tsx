// 测试报告页（FR-8）：PRD 全部 8 项图表 + 分位数表 + 失败明细 + 导出自包含 HTML/CSV/JSONL。
import { useEffect, useMemo, useState } from "react";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import { SBCharts } from "../charts";
import EChart from "../components/EChart";
import { GhostButton, GlassCard, GradientButton, PageHeader, StatCard, fmtK, fmtMs, fmtPct, mono } from "../components/ui";
import { exportRawJsonl, exportReport, exportCsv, getReportData } from "../ipc";
import { useAppStore } from "../stores/app";
import type { ReportData } from "../types";

const PCT_NAMES: Record<string, string> = {
  ttft: "TTFT（流式）",
  ttftNonStream: "TTFT（非流式首字节）",
  e2e: "E2E 延迟",
  tpot: "TPOT",
  conn: "建连耗时",
};

export default function Report() {
  const { reportId, theme, toast, go } = useAppStore();
  const [data, setData] = useState<ReportData | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [fullUrl, setFullUrl] = useState(false);
  const [failOpen, setFailOpen] = useState(false);

  useEffect(() => {
    if (reportId == null) return;
    setData(null);
    setErr(null);
    getReportData(reportId)
      .then(setData)
      .catch((e) => setErr(String(e)));
  }, [reportId]);

  const th = useMemo(() => ({ dark: theme === "dark" }), [theme]);

  if (reportId == null || err) {
    return (
      <div style={{ padding: "28px 34px", display: "flex", alignItems: "center", justifyContent: "center", minHeight: "100%" }}>
        <GlassCard style={{ alignItems: "center", padding: "48px 64px", gap: 14 }}>
          <span style={{ fontSize: 15, fontWeight: 700, color: "var(--ink)" }}>{err ?? "未选择报告"}</span>
          <GradientButton onClick={() => go("history")}>← 返回历史</GradientButton>
        </GlassCard>
      </div>
    );
  }
  if (!data) {
    return <div style={{ padding: 40, color: "var(--mut)", fontSize: 13 }}>报告生成中…</div>;
  }

  const r = data.run;
  const dateLabel = (r.startedAt ?? "").slice(0, 16).replace("T", " ");
  const achieveNote =
    r.actualRpm != null && r.expectedRpm
      ? `目标 ${r.expectedRpm} · 达成 ${Math.round((r.actualRpm / r.expectedRpm) * 100)}%`
      : "未限速";

  const doExport = async () => {
    try {
      const path = await saveDialog({
        defaultPath: `streambench-${r.channelTag}-${(r.startedAt ?? "").slice(0, 10)}.html`,
        filters: [{ name: "HTML", extensions: ["html"] }],
      });
      if (!path) return;
      await exportReport(r.id, path, fullUrl);
      toast(`已导出自包含报告：${path}`);
    } catch (e) {
      toast(String(e));
    }
  };
  const doCsv = async () => {
    try {
      const path = await saveDialog({ defaultPath: `streambench-${r.id}.csv`, filters: [{ name: "CSV", extensions: ["csv"] }] });
      if (!path) return;
      await exportCsv(r.id, path);
      toast(`已导出 CSV：${path}`);
    } catch (e) {
      toast(String(e));
    }
  };
  const doJsonl = async () => {
    try {
      const path = await saveDialog({ defaultPath: `streambench-${r.id}.jsonl`, filters: [{ name: "JSONL", extensions: ["jsonl"] }] });
      if (!path) return;
      await exportRawJsonl(r.id, path);
      toast(`已导出原始明细：${path}`);
    } catch (e) {
      toast(String(e));
    }
  };

  const srcPct = r.usageSourceRatio == null ? null : Math.round(r.usageSourceRatio * 100);
  const streamVsOpt = SBCharts.buildStreamVsOption(data, th);

  return (
    <div style={{ padding: "28px 34px 24px", display: "flex", flexDirection: "column", gap: 14, minHeight: "100%" }}>
      <PageHeader
        eyebrow={`REPORT · ${dateLabel}`}
        title={
          <span style={{ display: "flex", alignItems: "center", gap: 10 }}>
            {r.channelTag}
            <span style={{ fontSize: 11, fontWeight: 600, padding: "3px 10px", borderRadius: 10, background: r.status === "completed" ? "rgba(var(--accT),.15)" : "rgba(255,179,64,.18)", color: r.status === "completed" ? "var(--acc)" : "var(--warn2)" }}>
              {r.status === "completed" ? "完成" : "中止"}
            </span>
          </span>
        }
        sub={
          <span style={{ fontSize: 12, color: "var(--sub)" }}>
            {r.note || "—"} ·{" "}
            <span style={{ fontFamily: mono }}>
              {r.model} · {r.protocol} · 并发 {data.config.concurrency} · 流式 {data.config.streamPct}% · {data.baseUrlDisplay}
            </span>
            {r.stopReason && <span style={{ color: "var(--warn2)" }}> · 停止原因: {r.stopReason}</span>}
          </span>
        }
        actions={
          <>
            <GhostButton onClick={() => go("history")}>← 历史</GhostButton>
            <GhostButton small onClick={doCsv}>CSV</GhostButton>
            <GhostButton small onClick={doJsonl}>JSONL</GhostButton>
            <label style={{ display: "flex", alignItems: "center", gap: 4, fontSize: 11, color: "var(--sub)", cursor: "pointer" }}>
              <input type="checkbox" checked={fullUrl} onChange={(e) => setFullUrl(e.target.checked)} style={{ accentColor: "var(--acc)" }} />
              完整 baseUrl
            </label>
            <GradientButton onClick={doExport}>导出自包含 HTML</GradientButton>
          </>
        }
      />

      {/* 汇总卡 */}
      <div style={{ display: "grid", gridTemplateColumns: "repeat(6,1fr)", gap: 10 }}>
        <StatCard label="成功率" value={fmtPct(r.successRate)} color="var(--acc)" note={`${r.successCount} / ${r.totalRequests}`} />
        <StatCard label="TTFT P50" value={fmtMs(r.ttftP50)} />
        <StatCard label="TTFT P99" value={fmtMs(r.ttftP99)} />
        <StatCard label="实际 RPM" value={r.actualRpm != null ? Math.round(r.actualRpm) : "—"} note={achieveNote} />
        <StatCard label="总请求数" value={r.totalRequests} note={data.warmupExcluded > 0 ? `另有预热 ${data.warmupExcluded} 不计` : undefined} />
        <StatCard label="总 tokens" value={fmtK(r.totalTokens)} note={`in ${fmtK(r.promptTokens)} / out ${fmtK(r.completionTokens)}`} />
      </div>

      {/* 图表区（PRD FR-8.4 全 8 项） */}
      <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12 }}>
        <ChartCard title="① TTFT 分布直方图">
          <EChart option={SBCharts.buildTtftHistOption(data, th)} themeKey={theme} />
        </ChartCard>
        <ChartCard title="② TTFT / E2E 随时间散点（长尾观察）">
          <EChart option={SBCharts.buildScatterOption(data, th)} themeKey={theme} />
        </ChartCard>
        <ChartCard title="③ 实际 RPM & RPS 曲线">
          <EChart option={SBCharts.buildRateOption(data, th)} themeKey={theme} />
        </ChartCard>
        <ChartCard title="④ 在途并发数">
          <EChart option={SBCharts.buildInflightOption(data, th)} themeKey={theme} />
        </ChartCard>
        <ChartCard title="⑤ 成功 / 失败堆叠">
          <EChart option={SBCharts.buildOutcomeOption(data, th)} themeKey={theme} />
        </ChartCard>
        <ChartCard title="⑤b 错误类别构成">
          <EChart option={SBCharts.buildErrorPieOption(data, th)} themeKey={theme} />
        </ChartCard>
        <ChartCard title="⑥ token 吞吐（tokens/s）">
          <EChart option={SBCharts.buildTokensOption(data, th)} themeKey={theme} />
        </ChartCard>
        {streamVsOpt && (
          <ChartCard title="⑦ 流式 vs 非流式（log 轴）">
            <EChart option={streamVsOpt} themeKey={theme} />
          </ChartCard>
        )}
      </div>

      {/* ⑧ 分位数表 */}
      <GlassCard>
        <h2 style={{ margin: 0, fontSize: 13, fontWeight: 700, color: "var(--ink)" }}>⑧ 延迟分位数表</h2>
        <div style={{ overflowX: "auto" }}>
          <table style={{ width: "100%", borderCollapse: "collapse", fontSize: 12 }}>
            <thead>
              <tr>
                {["指标", "min", "avg", "P50", "P90", "P95", "P99", "max"].map((h, i) => (
                  <th key={h} style={{ textAlign: i === 0 ? "left" : "right", fontSize: 11, color: "var(--mut)", fontWeight: 700, padding: "8px 10px", borderBottom: "1px solid var(--dim)" }}>
                    {h}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {data.percentiles.map((row) => (
                <tr key={row.metric}>
                  <td style={{ padding: "8px 10px", borderBottom: "1px solid var(--line)", color: "var(--sub2)" }}>
                    {PCT_NAMES[row.metric] ?? row.metric}
                  </td>
                  {[row.min, row.avg, row.p50, row.p90, row.p95, row.p99, row.max].map((v, i) => (
                    <td key={i} style={{ padding: "8px 10px", borderBottom: "1px solid var(--line)", textAlign: "right", fontFamily: mono, color: "var(--ink)" }}>
                      {v == null ? "—" : Math.round(v)}
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </GlassCard>

      {/* 失败明细 */}
      {data.failures.length > 0 && (
        <GlassCard pad="13px 20px" style={{ gap: 0 }}>
          <div onClick={() => setFailOpen(!failOpen)} style={{ display: "flex", alignItems: "center", gap: 10, cursor: "pointer" }}>
            <h2 style={{ margin: 0, fontSize: 13, fontWeight: 700, color: "var(--ink)" }}>失败请求明细</h2>
            <span style={{ fontSize: 11.5, color: "var(--mut)" }}>前 {data.failures.length} 条 · 摘要已脱敏</span>
            <span style={{ marginLeft: "auto", color: "var(--mut)" }}>{failOpen ? "▴" : "▾"}</span>
          </div>
          {failOpen && (
            <div style={{ overflowX: "auto", paddingTop: 10 }}>
              <table style={{ width: "100%", borderCollapse: "collapse", fontSize: 11.5 }}>
                <thead>
                  <tr>
                    {["#", "时刻", "类别", "状态码", "摘要"].map((h) => (
                      <th key={h} style={{ textAlign: "left", fontSize: 11, color: "var(--mut)", fontWeight: 700, padding: "6px 10px", borderBottom: "1px solid var(--dim)" }}>{h}</th>
                    ))}
                  </tr>
                </thead>
                <tbody>
                  {data.failures.map((f) => (
                    <tr key={f.seq}>
                      <td style={{ padding: "6px 10px", fontFamily: mono, color: "var(--sub)" }}>{f.seq + 1}</td>
                      <td style={{ padding: "6px 10px", fontFamily: mono, color: "var(--sub)" }}>{f.atMs != null ? (f.atMs / 1000).toFixed(1) + "s" : "—"}</td>
                      <td style={{ padding: "6px 10px", color: "var(--bad)", fontWeight: 600 }}>{f.errorClass}</td>
                      <td style={{ padding: "6px 10px", fontFamily: mono, color: "var(--sub2)" }}>{f.httpCode ?? "—"}</td>
                      <td style={{ padding: "6px 10px", color: "var(--sub)", maxWidth: 560, wordBreak: "break-all" }}>{f.snippet ?? ""}</td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </GlassCard>
      )}

      <span style={{ fontSize: 11.5, color: "var(--mut)" }}>
        token 来源：API 返回 {srcPct ?? "—"}% · 本地估算 {srcPct == null ? "—" : 100 - srcPct}%（tiktoken 近似） ·
        baseUrl 默认脱敏 · Key 永不出现在报告中 · StreamBench v{data.toolVersion}
      </span>
    </div>
  );
}

function ChartCard(props: { title: string; children: React.ReactNode }) {
  return (
    <GlassCard pad="16px 18px 10px" style={{ gap: 4 }}>
      <h2 style={{ margin: 0, fontSize: 13, fontWeight: 700, color: "var(--ink)" }}>{props.title}</h2>
      {props.children}
    </GlassCard>
  );
}
