// 请求记录页：查看逐请求的实际 URL / body / 响应头。
// 成功响应内容按设计不落库；失败请求另外展示错误响应文本（error_snippet）。
import { useEffect, useMemo, useState } from "react";
import { Dropdown, GhostButton, GlassCard, PageHeader, mono } from "../components/ui";
import { getRequestLogs, listRuns } from "../ipc";
import { useAppStore } from "../stores/app";
import type { RequestLogRow, RunSummary } from "../types";

const PAGE_SIZE = 50;

function fmtRunLabel(r: RunSummary): string {
  const date = (r.startedAt ?? "").slice(5, 16).replace("T", " ");
  return `${r.channelTag} · ${date}`;
}

/** body 存的是紧凑 JSON 文本；尝试格式化，失败则原样显示 */
function prettyBody(body: string | null): string {
  if (!body) return "";
  try {
    return JSON.stringify(JSON.parse(body), null, 2);
  } catch {
    return body;
  }
}

const prettyHeaders = prettyBody;

export default function Logs() {
  const { logsRunId, toast, go } = useAppStore();
  const [runs, setRuns] = useState<RunSummary[]>([]);
  const [runId, setRunId] = useState<number | null>(logsRunId);
  const [onlyFailed, setOnlyFailed] = useState(false);
  const [page, setPage] = useState(0);
  const [rows, setRows] = useState<RequestLogRow[]>([]);
  const [total, setTotal] = useState(0);
  const [loading, setLoading] = useState(false);
  const [expanded, setExpanded] = useState<Set<number>>(new Set());

  // 首次进入：拉最近的测试列表；若无外部指定 runId，默认选最近一次
  useEffect(() => {
    listRuns()
      .then((rs) => {
        setRuns(rs);
        if (runId == null && rs.length > 0) setRunId(rs[0].id);
      })
      .catch((e) => toast(String(e)));
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  // 切换 run / 筛选时回到第一页
  useEffect(() => {
    setPage(0);
    setExpanded(new Set());
  }, [runId, onlyFailed]);

  useEffect(() => {
    if (runId == null) return;
    setLoading(true);
    getRequestLogs(runId, onlyFailed, page * PAGE_SIZE, PAGE_SIZE)
      .then((p) => {
        setRows(p.rows);
        setTotal(p.total);
      })
      .catch((e) => toast(String(e)))
      .finally(() => setLoading(false));
  }, [runId, onlyFailed, page]); // eslint-disable-line react-hooks/exhaustive-deps

  const toggleExpand = (seq: number) => {
    setExpanded((s) => {
      const next = new Set(s);
      if (next.has(seq)) next.delete(seq);
      else next.add(seq);
      return next;
    });
  };

  const totalPages = Math.max(1, Math.ceil(total / PAGE_SIZE));
  const curRun = runs.find((r) => r.id === runId) ?? null;

  const runItems = useMemo(
    () =>
      runs.map((r) => ({
        key: r.id,
        label: fmtRunLabel(r),
        active: r.id === runId,
        onPick: () => setRunId(r.id),
      })),
    [runs, runId],
  );

  if (runs.length === 0 && !loading) {
    return (
      <div style={{ padding: "28px 34px", display: "flex", alignItems: "center", justifyContent: "center", minHeight: "100%" }}>
        <GlassCard style={{ alignItems: "center", padding: "48px 64px", gap: 14 }}>
          <span style={{ fontSize: 15, fontWeight: 700, color: "var(--ink)" }}>暂无历史测试</span>
          <span style={{ fontSize: 12.5, color: "var(--sub)" }}>跑一次压测后，这里能看到每个请求的实际 URL 与 body</span>
        </GlassCard>
      </div>
    );
  }

  return (
    <div style={{ padding: "28px 34px 24px", display: "flex", flexDirection: "column", gap: 16, minHeight: "100%" }}>
      <PageHeader
        eyebrow="REQUEST LOGS"
        title="请求记录"
        sub={<span style={{ fontSize: 12, color: "var(--sub)" }}>查看请求 URL、body、响应头与服务端请求 ID；成功响应内容不落库</span>}
        actions={
          <>
            <div style={{ width: 260 }}>
              <Dropdown display={curRun ? fmtRunLabel(curRun) : "选择一次测试…"} items={runItems} width={260} />
            </div>
            <label style={{ display: "flex", alignItems: "center", gap: 6, fontSize: 12, color: "var(--sub)", cursor: "pointer" }}>
              <input type="checkbox" checked={onlyFailed} onChange={(e) => setOnlyFailed(e.target.checked)} style={{ accentColor: "var(--acc)" }} />
              仅看失败
            </label>
          </>
        }
      />

      <GlassCard pad="4px 8px" style={{ borderRadius: 12 }}>
        <div style={{ display: "flex", flexDirection: "column" }}>
          <div
            style={{
              display: "grid",
              gridTemplateColumns: "56px 90px 70px 90px 1fr 70px",
              gap: 10,
              padding: "12px 16px",
              fontSize: 11,
              fontWeight: 700,
              color: "var(--mut)",
              borderBottom: "1px solid var(--dim)",
              letterSpacing: 0.4,
            }}
          >
            <span>#</span>
            <span>时刻</span>
            <span>类型</span>
            <span>状态</span>
            <span>URL</span>
            <span style={{ textAlign: "right" }}>详情</span>
          </div>

          {rows.length === 0 && (
            <div style={{ padding: "36px 20px", textAlign: "center", fontSize: 12.5, color: "var(--mut)" }}>
              {loading ? "加载中…" : onlyFailed ? "没有失败请求" : "暂无请求记录"}
            </div>
          )}

          {rows.map((r) => {
            const isOpen = expanded.has(r.seq);
            const ok = r.status === "ok";
            return (
              <div key={r.seq} style={{ borderBottom: "1px solid var(--line)" }}>
                <div
                  onClick={() => toggleExpand(r.seq)}
                  style={{
                    display: "grid",
                    gridTemplateColumns: "56px 90px 70px 90px 1fr 70px",
                    gap: 10,
                    padding: "12px 16px",
                    fontSize: 12.5,
                    color: "var(--ink)",
                    alignItems: "center",
                    cursor: "pointer",
                  }}
                >
                  <span style={{ fontFamily: mono, color: "var(--sub)" }}>{r.seq + 1}</span>
                  <span style={{ fontFamily: mono, fontSize: 11, color: "var(--sub)" }}>
                    {r.tStartMs != null ? `${(r.tStartMs / 1000).toFixed(1)}s` : "—"}
                  </span>
                  <span style={{ fontSize: 11, color: "var(--mut)" }}>
                    {r.isStream ? "流式" : "非流式"}
                    {r.isWarmup && " · 预热"}
                  </span>
                  <span>
                    <span
                      style={{
                        fontSize: 11,
                        fontWeight: 600,
                        padding: "2px 8px",
                        borderRadius: 5,
                        background: ok ? "rgba(var(--accT),.15)" : "rgba(194,72,63,.14)",
                        color: ok ? "var(--acc)" : "var(--bad)",
                      }}
                    >
                      {ok ? "成功" : r.httpCode ? `失败 ${r.httpCode}` : "失败"}
                    </span>
                  </span>
                  <span
                    style={{
                      fontFamily: mono,
                      fontSize: 11.5,
                      color: "var(--sub2)",
                      overflow: "hidden",
                      textOverflow: "ellipsis",
                      whiteSpace: "nowrap",
                    }}
                  >
                    {r.requestUrl ?? "—"}
                  </span>
                  <span style={{ textAlign: "right", color: "var(--acc)", fontSize: 11.5, fontWeight: 600 }}>
                    {isOpen ? "收起 ▴" : "展开 ▾"}
                  </span>
                </div>

                {isOpen && (
                  <div style={{ padding: "0 16px 16px", display: "flex", flexDirection: "column", gap: 10 }}>
                    <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
                      <span style={{ fontSize: 10.5, fontWeight: 700, color: "var(--mut)" }}>请求 URL</span>
                      <div
                        style={{
                          fontFamily: mono,
                          fontSize: 11.5,
                          color: "var(--ink)",
                          background: "var(--inputBg)",
                          border: "1px solid var(--glassBorder2)",
                          borderRadius: 8,
                          padding: "8px 10px",
                          wordBreak: "break-all",
                          userSelect: "text",
                        }}
                      >
                        {r.requestUrl ?? "—"}
                      </div>
                    </div>
                    <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 10 }}>
                      <InfoBlock label="服务端 request_id" value={r.requestId} />
                      <InfoBlock label="upstream_request_id" value={r.upstreamRequestId} />
                    </div>
                    <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
                      <span style={{ fontSize: 10.5, fontWeight: 700, color: "var(--mut)" }}>响应头（已脱敏）</span>
                      <pre style={{ margin: 0, fontFamily: mono, fontSize: 11.5, color: "var(--ink)", background: "var(--inputBg)", border: "1px solid var(--glassBorder2)", borderRadius: 8, padding: "8px 10px", maxHeight: 220, overflow: "auto", whiteSpace: "pre-wrap", wordBreak: "break-all", userSelect: "text" }}>
                        {prettyHeaders(r.responseHeaders) || "—"}
                      </pre>
                    </div>
                    {r.correction && (
                      <div style={{ fontSize: 11.5, color: "var(--sub)", background: "rgba(var(--accT),.10)", borderRadius: 8, padding: "8px 10px" }}>
                        已按服务端日志修正 · {r.correction.matchMethod} · 置信度 {(r.correction.confidence * 100).toFixed(0)}%<br />
                        TTFT {r.correction.originalTtftMs != null ? `${Math.round(r.correction.originalTtftMs)}ms` : "—"} → {r.correction.ttftNotApplicable ? "不适用（非流式）" : r.correction.effectiveTtftMs != null ? `${Math.round(r.correction.effectiveTtftMs)}ms` : "—"} ·
                        E2E {r.correction.originalE2eMs != null ? `${Math.round(r.correction.originalE2eMs)}ms` : "—"} → {r.correction.effectiveE2eMs != null ? `${Math.round(r.correction.effectiveE2eMs)}ms` : "—"} ·
                        tokens {r.correction.originalPromptTokens ?? "—"}/{r.correction.originalCompletionTokens ?? "—"} → {r.correction.effectivePromptTokens ?? "—"}/{r.correction.effectiveCompletionTokens ?? "—"}
                      </div>
                    )}
                    <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
                      <span style={{ fontSize: 10.5, fontWeight: 700, color: "var(--mut)" }}>请求 body</span>
                      <pre
                        style={{
                          margin: 0,
                          fontFamily: mono,
                          fontSize: 11.5,
                          color: "var(--ink)",
                          background: "var(--inputBg)",
                          border: "1px solid var(--glassBorder2)",
                          borderRadius: 8,
                          padding: "8px 10px",
                          maxHeight: 320,
                          overflow: "auto",
                          whiteSpace: "pre-wrap",
                          wordBreak: "break-all",
                          userSelect: "text",
                        }}
                      >
                        {prettyBody(r.requestBody) || "—"}
                      </pre>
                    </div>
                    {!ok && (
                      <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
                        <span style={{ fontSize: 10.5, fontWeight: 700, color: "var(--bad)" }}>
                          错误响应 {r.errorClass ? `（${r.errorClass}）` : ""}
                        </span>
                        <div
                          style={{
                            fontFamily: mono,
                            fontSize: 11.5,
                            color: "var(--bad)",
                            background: "rgba(194,72,63,.08)",
                            border: "1px solid rgba(194,72,63,.25)",
                            borderRadius: 8,
                            padding: "8px 10px",
                            whiteSpace: "pre-wrap",
                            wordBreak: "break-all",
                            userSelect: "text",
                          }}
                        >
                          {r.errorSnippet || "（无更多信息）"}
                        </div>
                      </div>
                    )}
                  </div>
                )}
              </div>
            );
          })}
        </div>
      </GlassCard>

      <div style={{ display: "flex", alignItems: "center", justifyContent: "center", gap: 14 }}>
        <GhostButton small onClick={() => setPage((p) => Math.max(0, p - 1))}>
          ← 上一页
        </GhostButton>
        <span style={{ fontSize: 12, color: "var(--sub)", fontFamily: mono }}>
          第 {page + 1} / {totalPages} 页 · 共 {total} 条
        </span>
        <GhostButton small onClick={() => setPage((p) => Math.min(totalPages - 1, p + 1))}>
          下一页 →
        </GhostButton>
      </div>

      <span style={{ fontSize: 11.5, color: "var(--mut)", textAlign: "center" }}>
        成功响应内容按设计不落库；响应头已过滤 Cookie、鉴权信息并脱敏保存，失败响应文本同样截断脱敏
      </span>

      {runs.length === 0 && (
        <div style={{ textAlign: "center" }}>
          <GhostButton onClick={() => go("history")}>去历史测试看看</GhostButton>
        </div>
      )}
    </div>
  );
}

function InfoBlock(props: { label: string; value: string | null }) {
  return <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
    <span style={{ fontSize: 10.5, fontWeight: 700, color: "var(--mut)" }}>{props.label}</span>
    <div style={{ fontFamily: mono, fontSize: 11, color: "var(--sub2)", background: "var(--inputBg)", border: "1px solid var(--glassBorder2)", borderRadius: 8, padding: "8px 10px", wordBreak: "break-all", userSelect: "text" }}>{props.value || "—"}</div>
  </div>;
}
