// 实时监控页（FR-7）：500ms 快照消费、RPM SVG 曲线、请求日志、暂停/停止、熔断告警。
// 事件订阅在 store（全局一次），本页只读 monitor 桶。
import { CSSProperties } from "react";
import { ConfirmPop, GhostButton, GlassCard, GradientButton, PageHeader, StatCard, fmtK, mono } from "../components/ui";
import { pauseTest, resumeTest, stopTest } from "../ipc";
import { useAppStore } from "../stores/app";

function fmtDur(ms: number): string {
  const s = Math.floor(ms / 1000);
  return `${String(Math.floor(s / 60)).padStart(2, "0")}:${String(s % 60).padStart(2, "0")}`;
}

function polyPoints(series: number[], w: number, h: number): string {
  if (!series.length) return `0,${h}`;
  const mx = Math.max(...series, 1);
  return series
    .map((v, i) => `${((i / Math.max(series.length - 1, 1)) * w).toFixed(1)},${(h - (v / mx) * (h - 3)).toFixed(1)}`)
    .join(" ");
}

export default function Monitor() {
  const { monitor: m, toast, openReport, go } = useAppStore();
  const s = m.snapshot;

  const running = m.runId != null && !m.finished;
  const paused = s?.state === "paused";

  if (m.runId == null) {
    return (
      <div style={{ padding: "28px 34px", display: "flex", alignItems: "center", justifyContent: "center", minHeight: "100%" }}>
        <GlassCard style={{ alignItems: "center", padding: "48px 64px", gap: 16 }}>
          <span style={{ fontSize: 40 }}>◉</span>
          <span style={{ fontSize: 15, fontWeight: 700, color: "var(--ink)" }}>尚未开始测试</span>
          <span style={{ fontSize: 12.5, color: "var(--sub)" }}>配置并启动一次压测后，这里会实时显示进度与指标</span>
          <GradientButton onClick={() => go("new")}>去新建测试 →</GradientButton>
        </GlassCard>
      </div>
    );
  }

  const statusDot: CSSProperties = {
    width: 9,
    height: 9,
    borderRadius: "50%",
    background: running ? "var(--accA)" : "var(--mut)",
    animation: running && !paused ? "sbPulse 1.2s infinite" : "none",
  };
  const statusText = running ? (paused ? "已暂停" : "运行中") : m.finished ? "已结束" : "空闲";

  const doPause = async () => {
    try {
      if (paused) await resumeTest();
      else await pauseTest();
    } catch (e) {
      toast(String(e));
    }
  };
  const doStop = async () => {
    try {
      await stopTest();
    } catch (e) {
      toast(String(e));
    }
  };

  const progressPct = s ? Math.min(100, s.progressPct) : 0;
  const isDuration = s != null && s.progressPct > 0 && !Number.isFinite(s.dispatched) ? false : false;
  const progressText = s
    ? isDuration
      ? fmtDur(s.elapsedMs)
      : `${s.completed + s.warmupDone} / ${Math.round(((s.completed + s.warmupDone) / Math.max(progressPct, 0.01)) * 100) || "…"}`
    : "—";

  return (
    <div style={{ padding: "28px 34px 24px", display: "flex", flexDirection: "column", gap: 14, minHeight: "100%" }}>
      <PageHeader
        eyebrow="LIVE MONITOR"
        title={
          <span style={{ display: "flex", alignItems: "center", gap: 10 }}>
            {m.tag || "未标注"}
            <span style={statusDot} />
            <span style={{ fontSize: 12.5, fontWeight: 600, color: "var(--sub)" }}>{statusText}</span>
          </span>
        }
        actions={
          running ? (
            <>
              <GhostButton onClick={doPause}>{paused ? "▶ 恢复" : "⏸ 暂停"}</GhostButton>
              <ConfirmPop message="立即停止将取消在途请求，已完成部分保存并标注为中止。" confirmLabel="停止" onConfirm={doStop}>
                <button
                  style={{ font: "inherit", fontSize: 12.5, fontWeight: 700, padding: "8px 16px", borderRadius: 11, border: "1px solid rgba(194,72,63,.35)", background: "rgba(194,72,63,.1)", color: "var(--bad)" }}
                >
                  ■ 立即停止
                </button>
              </ConfirmPop>
            </>
          ) : m.finished ? (
            <GradientButton onClick={() => m.runId != null && openReport(m.runId)}>查看报告 →</GradientButton>
          ) : undefined
        }
      />

      {m.alert && (
        <div style={{ background: "rgba(194,72,63,.12)", border: "1px solid rgba(194,72,63,.4)", borderRadius: 12, padding: "10px 16px", fontSize: 12.5, fontWeight: 700, color: "var(--bad)" }}>
          ⚠ {m.alert}
        </div>
      )}
      {m.finished && (
        <div style={{ background: "rgba(var(--accT),.12)", border: "1px solid rgba(var(--accDT),.3)", borderRadius: 12, padding: "10px 16px", fontSize: 12.5, fontWeight: 600, color: "var(--acc)" }}>
          {m.aborted
            ? `测试已中止（部分数据已保存）${m.stopReason ? ` · 原因: ${m.stopReason}` : ""}`
            : "测试完成，已写入历史记录"}
        </div>
      )}

      {/* 进度 */}
      <GlassCard pad="16px 20px" style={{ gap: 9 }}>
        <div style={{ display: "flex", justifyContent: "space-between", fontSize: 11.5, fontWeight: 600 }}>
          <span style={{ color: "var(--sub)" }}>进度</span>
          <span style={{ fontFamily: mono, color: "var(--ink)" }}>
            {s ? `${s.completed + s.warmupDone} 完成 · ${progressPct.toFixed(0)}% · 已运行 ${fmtDur(s.elapsedMs)}` : progressText}
          </span>
        </div>
        <div style={{ position: "relative", height: 12, borderRadius: 6, background: "var(--dim)", overflow: "hidden" }}>
          <div
            style={{
              position: "absolute",
              inset: `0 ${100 - progressPct}% 0 0`,
              borderRadius: 6,
              background: "linear-gradient(90deg,var(--accA),var(--accB))",
              transition: "inset .2s",
            }}
          />
        </div>
      </GlassCard>

      {/* 6 统计卡 */}
      <div style={{ display: "grid", gridTemplateColumns: "repeat(6,1fr)", gap: 10 }}>
        <StatCard label="成功" value={s ? fmtK(s.success) : "—"} color="var(--acc)" />
        <StatCard label="失败" value={s ? fmtK(s.failed) : "—"} color="var(--bad)" />
        <StatCard label="成功率" value={s?.successRate != null ? `${s.successRate.toFixed(1)}%` : "—"} />
        <StatCard label="在途并发" value={s ? s.inflight : "—"} />
        <StatCard
          label="TTFT P50 / P99"
          valueSize={16}
          value={s ? `${s.ttftP50Ms != null ? Math.round(s.ttftP50Ms) : "—"} / ${s.ttftP99Ms != null ? Math.round(s.ttftP99Ms) : "—"}ms` : "—"}
        />
        <StatCard label="tokens 累计" value={s ? fmtK(s.promptTokens + s.completionTokens) : "—"} note={s ? `out ${fmtK(s.completionTokens)}` : undefined} />
      </div>

      <div style={{ display: "grid", gridTemplateColumns: "1.4fr 1fr", gap: 12, flex: 1, minHeight: 0 }}>
        {/* RPM 曲线（轻量 SVG，原型同款） */}
        <GlassCard pad="16px 20px" style={{ gap: 10 }}>
          <div style={{ display: "flex", justifyContent: "space-between", alignItems: "baseline" }}>
            <h2 style={{ margin: 0, fontSize: 13, fontWeight: 700, color: "var(--ink)" }}>实际 RPM 曲线</h2>
            <span style={{ fontFamily: mono, fontSize: 20, fontWeight: 700, color: "var(--acc)" }}>
              {s ? Math.round(s.actualRpm) : 0} <span style={{ fontSize: 11, color: "var(--mut)" }}>rpm</span>
            </span>
          </div>
          <svg viewBox="0 0 560 76" style={{ width: "100%", height: 110, display: "block" }} preserveAspectRatio="none">
            <line x1="0" y1="75" x2="560" y2="75" stroke="rgba(128,128,148,.2)" strokeWidth="1" />
            <polyline points={polyPoints(m.rpmSeries, 560, 72)} fill="none" stroke="var(--acc)" strokeWidth="2.5" strokeLinejoin="round" />
          </svg>
          <div style={{ display: "flex", gap: 16, fontFamily: mono, fontSize: 11, color: "var(--sub)" }}>
            <span>投放 {s ? Math.round(s.dispatchRpm) : 0} rpm</span>
            <span>RPS {s ? s.rps1s.toFixed(1) : 0}</span>
            <span>已投放 {s ? fmtK(s.dispatched) : 0}</span>
            {s != null && s.warmupDone > 0 && <span>预热 {s.warmupDone}（不计统计）</span>}
          </div>
        </GlassCard>

        {/* 请求日志 */}
        <GlassCard pad="16px 20px" style={{ gap: 8, minHeight: 0 }}>
          <h2 style={{ margin: 0, fontSize: 13, fontWeight: 700, color: "var(--ink)" }}>请求日志</h2>
          <div style={{ display: "flex", flexDirection: "column", overflow: "hidden" }}>
            {m.logs.length === 0 && <span style={{ fontSize: 11.5, color: "var(--mut)" }}>等待请求完成…</span>}
            {m.logs.map((l, i) => (
              <span
                key={`${l.seq}-${i}`}
                style={{
                  color: l.ok ? "var(--acc)" : "var(--bad)",
                  fontFamily: mono,
                  fontSize: 11.5,
                  lineHeight: 1.9,
                  whiteSpace: "nowrap",
                  overflow: "hidden",
                  textOverflow: "ellipsis",
                }}
              >
                {l.text}
              </span>
            ))}
          </div>
        </GlassCard>
      </div>
    </div>
  );
}
