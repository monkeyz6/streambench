// 历史测试页（FR-9）：筛选、勾选对比（≤6）、报告/克隆/删除/CSV、修正标签（FR-3.4）。
import { CSSProperties, useCallback, useEffect, useState } from "react";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import {
  ConfirmPop, Dropdown, Field, GlassCard, ModalShell, PageHeader, SolidButton, fieldStyle, mono,
} from "../components/ui";
import { deleteRun, deleteRuns, exportCsv, getRun, listRuns, tagHistory, updateRunTag } from "../ipc";
import { useAppStore } from "../stores/app";
import type { RunFilter, RunSummary } from "../types";

const GRID = "36px 1.3fr 1.2fr 1fr .6fr .7fr .8fr .6fr .7fr 230px";

function fmtDate(iso: string | null): string {
  if (!iso) return "—";
  return iso.slice(5, 16).replace("T", " ");
}
export default function History() {
  const {
    toast, openReport, openLogs, setCompareIds, compareIds, setCloneDraft, go, monitor, refreshDbStats,
  } = useAppStore();
  const [runs, setRuns] = useState<RunSummary[]>([]);
  const [filter, setFilter] = useState<RunFilter>({});
  const [tags, setTags] = useState<string[]>([]);
  const [selected, setSelected] = useState<number[]>(compareIds);
  const [editRun, setEditRun] = useState<RunSummary | null>(null);

  const refresh = useCallback((f: RunFilter) => {
    listRuns(f)
      .then(setRuns)
      .catch((e) => toast(String(e)));
  }, [toast]);

  useEffect(() => {
    refresh(filter);
    tagHistory().then(setTags).catch(() => {});
  }, [filter, refresh]);

  // 测试结束后自动刷新
  useEffect(() => {
    if (monitor.finished) refresh(filter);
  }, [monitor.finished]); // eslint-disable-line react-hooks/exhaustive-deps

  const setF = (p: Partial<RunFilter>) => setFilter((f) => ({ ...f, ...p }));

  // 勾选框同时服务于"生成对比报告"（2–6 条）与"批量删除"（不限数量）两个操作，
  // 所以这里不再设选中数量上限——对比的 2–6 条限制放到 goCompare 里单独校验。
  const toggle = (id: number) => {
    setSelected((sel) => (sel.includes(id) ? sel.filter((x) => x !== id) : [...sel, id]));
  };

  const canCompare = selected.length >= 2 && selected.length <= 6;
  const goCompare = () => {
    if (selected.length < 2 || selected.length > 6) {
      toast("请勾选 2–6 次测试用于对比");
      return;
    }
    setCompareIds(selected);
    go("compare");
  };

  const doBatchDelete = async () => {
    const ids = selected;
    try {
      const result = await deleteRuns(ids);
      setSelected((sel) => sel.filter((x) => !result.deleted.includes(x)));
      if (result.failed.length === 0) {
        toast(`已删除 ${result.deleted.length} 条记录`);
      } else {
        const reasons = result.failed.slice(0, 3).map((f) => `#${f.id} ${f.reason}`).join("；");
        const more = result.failed.length > 3 ? ` 等 ${result.failed.length} 条` : "";
        toast(`已删除 ${result.deleted.length} 条，${result.failed.length} 条失败：${reasons}${more}`);
      }
      refresh(filter);
      refreshDbStats(); // 后端删除后已自动 VACUUM，这里立刻同步一次侧边栏的 db 体积，不用等轮询
    } catch (e) {
      toast(String(e));
    }
  };

  const doClone = async (r: RunSummary) => {
    try {
      const detail = await getRun(r.id);
      // 克隆配置重测（US4）：Key 不在快照中，若渠道预设仍在则从预设回填
      let apiKey = "";
      if (detail.config.presetId != null) {
        try {
          const preset = await (await import("../ipc")).getPreset(detail.config.presetId);
          apiKey = preset.apiKey;
        } catch {
          /* 预设已删除：需用户重新选择渠道 */
        }
      }
      setCloneDraft({ ...detail.config, apiKey }, r.channelTag);
      go("new");
    } catch (e) {
      toast(String(e));
    }
  };

  const doDelete = async (id: number) => {
    try {
      await deleteRun(id);
      setSelected((sel) => sel.filter((x) => x !== id));
      toast("已删除记录");
      refresh(filter);
      refreshDbStats();
    } catch (e) {
      toast(String(e));
    }
  };

  const doCsv = async (r: RunSummary) => {
    try {
      const path = await saveDialog({
        defaultPath: `streambench-${r.channelTag}-${r.id}.csv`,
        filters: [{ name: "CSV", extensions: ["csv"] }],
      });
      if (!path) return;
      await exportCsv(r.id, path);
      toast(`已导出 CSV：${path}`);
    } catch (e) {
      toast(String(e));
    }
  };

  const filterInput: CSSProperties = { ...fieldStyle, height: 32, fontSize: 12, width: 130 };

  const succColor = (rate: number | null) => {
    if (rate == null) return "var(--mut)";
    const pct = rate * 100;
    return pct >= 97 ? "var(--acc)" : pct >= 94 ? "var(--warn2)" : "var(--bad)";
  };

  return (
    <div style={{ padding: "28px 34px 24px", display: "flex", flexDirection: "column", gap: 16, minHeight: "100%" }}>
      <PageHeader
        eyebrow="HISTORY"
        title="历史测试"
        actions={
          <>
            <span style={{ fontSize: 12, color: "var(--sub)" }}>
              已选 <b style={{ fontFamily: mono, color: "var(--acc)" }}>{selected.length}</b>
              {selected.length > 6 && <span style={{ color: "var(--mut)" }}>（对比最多支持 6 条）</span>}
            </span>
            {selected.length > 0 && (
              <ConfirmPop
                message={`删除选中的 ${selected.length} 条测试？明细与原始数据将一并删除。`}
                confirmLabel="批量删除"
                onConfirm={() => void doBatchDelete()}
              >
                <button
                  style={{
                    font: "inherit", fontSize: 12.5, fontWeight: 700, padding: "8px 16px", borderRadius: 9,
                    border: "1px solid rgba(194,72,63,.35)", background: "rgba(194,72,63,.1)", color: "var(--bad)",
                  }}
                >
                  ✕ 批量删除
                </button>
              </ConfirmPop>
            )}
            <button
              onClick={goCompare}
              title={selected.length > 6 ? "对比最多支持 6 条，超出部分请先取消勾选" : undefined}
              style={{
                font: "inherit", fontSize: 12.5, fontWeight: 700, padding: "8px 16px", borderRadius: 9,
                border: "2px solid transparent",
                background: canCompare
                  ? "linear-gradient(160deg,var(--btnA),var(--btnB)) padding-box, linear-gradient(135deg,var(--accA),var(--accC)) border-box"
                  : "var(--dim)",
                color: canCompare ? "var(--acc)" : "var(--mut)",
                cursor: canCompare ? "pointer" : "not-allowed",
              }}
            >
              ⇄ 生成对比报告
            </button>
          </>
        }
      />

      {/* 筛选栏（FR-9.2） */}
      <GlassCard pad="10px 14px" style={{ flexDirection: "row", display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
        <span style={{ fontSize: 11, fontWeight: 700, color: "var(--mut)" }}>筛选</span>
        <div style={{ width: 160 }}>
          <Dropdown
            display={filter.channelTag || "全部 channel_tag"}
            items={[
              { key: "__all", label: "全部 channel_tag", active: !filter.channelTag, onPick: () => setF({ channelTag: null }) },
              ...tags.map((t) => ({ key: t, label: t, active: filter.channelTag === t, onPick: () => setF({ channelTag: t }) })),
            ]}
          />
        </div>
        <div style={{ width: 120 }}>
          <Dropdown
            display={filter.protocol || "全部协议"}
            items={[
              { key: "__all", label: "全部协议", active: !filter.protocol, onPick: () => setF({ protocol: null }) },
              ...["openai", "claude", "gemini"].map((p) => ({ key: p, label: p, active: filter.protocol === p, onPick: () => setF({ protocol: p }) })),
            ]}
          />
        </div>
        <input placeholder="模型" value={filter.model ?? ""} onChange={(e) => setF({ model: e.target.value || null })} autoCapitalize="off" autoCorrect="off" spellCheck={false} style={filterInput} />
        <input type="date" value={filter.dateFrom ?? ""} onChange={(e) => setF({ dateFrom: e.target.value || null })} style={filterInput} />
        <span style={{ color: "var(--mut)", fontSize: 11 }}>→</span>
        <input type="date" value={filter.dateTo ?? ""} onChange={(e) => setF({ dateTo: e.target.value || null })} style={filterInput} />
        <input placeholder="备注关键词" value={filter.keyword ?? ""} onChange={(e) => setF({ keyword: e.target.value || null })} autoCapitalize="off" autoCorrect="off" spellCheck={false} style={{ ...filterInput, width: 150 }} />
        {(filter.channelTag || filter.protocol || filter.model || filter.dateFrom || filter.dateTo || filter.keyword) && (
          <button onClick={() => setFilter({})} style={{ font: "inherit", fontSize: 11.5, fontWeight: 600, padding: "6px 12px", borderRadius: 9, border: "1px solid var(--fieldBorder)", background: "transparent", color: "var(--sub)" }}>
            清空
          </button>
        )}
      </GlassCard>

      {/* 列表 */}
      <GlassCard pad="4px 8px" style={{ borderRadius: 12 }}>
        <div style={{ display: "flex", flexDirection: "column" }}>
          <div style={{ display: "grid", gridTemplateColumns: GRID, gap: 10, padding: "14px 20px", fontSize: 11, fontWeight: 700, color: "var(--mut)", borderBottom: "1px solid var(--dim)", letterSpacing: 0.4 }}>
            <span />
            <span>channel_tag</span>
            <span>备注</span>
            <span>模型 · 时间</span>
            <span>请求数</span>
            <span>成功率</span>
            <span>TTFT P99</span>
            <span>RPM</span>
            <span>状态</span>
            <span style={{ textAlign: "right" }}>操作</span>
          </div>
          {runs.length === 0 && (
            <div style={{ padding: "40px 20px", textAlign: "center", fontSize: 12.5, color: "var(--mut)" }}>
              暂无历史记录——完成一次压测后会出现在这里
            </div>
          )}
          {runs.map((r) => {
            const sel = selected.includes(r.id);
            return (
              <div key={r.id} style={{ display: "grid", gridTemplateColumns: GRID, gap: 10, padding: "17px 20px", fontSize: 12.5, color: "var(--ink)", borderBottom: "1px solid var(--line)", alignItems: "center" }}>
                <span
                  onClick={() => toggle(r.id)}
                  style={{
                    width: 16, height: 16, borderRadius: 4,
                    border: sel ? "none" : "1.5px solid var(--ckBorder)",
                    background: sel ? "linear-gradient(135deg,var(--accA),var(--accC))" : "var(--inputBg)",
                    display: "flex", alignItems: "center", justifyContent: "center",
                    color: "var(--onAcc)", fontSize: 11, fontWeight: 700, cursor: "pointer",
                  }}
                >
                  {sel ? "✓" : ""}
                </span>
                <span style={{ fontWeight: 700, display: "flex", alignItems: "center", gap: 6, minWidth: 0 }}>
                  <span style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>{r.channelTag}</span>
                  {r.activeCorrection && <span title={`服务端修正：${r.activeCorrection.sourceName}`} style={{ fontSize: 9.5, fontWeight: 700, color: "var(--acc)", background: "rgba(var(--accT),.12)", padding: "2px 5px", borderRadius: 5, flex: "none" }}>已修正</span>}
                  <span
                    onClick={() => setEditRun(r)}
                    title="修正标签 / 备注"
                    style={{ fontSize: 11, color: "var(--mut)", cursor: "pointer", flex: "none" }}
                  >
                    ✎
                  </span>
                </span>
                <span style={{ color: "var(--sub)", fontSize: 12, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                  {r.note || "—"}
                  {r.tagEditedAt && <span title={`标签修正于 ${r.tagEditedAt}`} style={{ marginLeft: 4, color: "var(--mut)" }}>*</span>}
                </span>
                <span style={{ fontFamily: mono, fontSize: 11, color: "var(--sub)" }}>
                  {r.model}
                  <br />
                  {fmtDate(r.startedAt)}
                </span>
                <span style={{ fontFamily: mono }}>{r.totalRequests}</span>
                <span style={{ color: succColor(r.successRate), fontWeight: 700, fontFamily: mono }}>
                  {r.successRate != null ? (r.successRate * 100).toFixed(1) + "%" : "—"}
                </span>
                <span style={{ fontFamily: mono }}>{r.ttftP99 != null ? Math.round(r.ttftP99) + "ms" : "—"}</span>
                <span style={{ fontFamily: mono }}>{r.actualRpm != null ? Math.round(r.actualRpm) : "—"}</span>
                <span>
                  <span
                    title={r.stopReason ? `原因: ${r.stopReason}` : undefined}
                    style={{
                      fontSize: 11, fontWeight: 600, padding: "2px 8px", borderRadius: 5,
                      background: r.status === "completed" ? "rgba(var(--accT),.15)" : "rgba(255,179,64,.18)",
                      color: r.status === "completed" ? "var(--acc)" : "var(--warn2)",
                    }}
                  >
                    {r.status === "completed" ? "完成" : r.status === "running" ? "进行中" : "中止"}
                  </span>
                </span>
                <span style={{ display: "flex", justifyContent: "flex-end" }}>
                  <span style={{ display: "inline-flex", alignItems: "stretch", height: 28, border: "1px solid var(--fieldBorder)", borderRadius: 9, overflow: "hidden", background: "var(--inputBg)", boxShadow: "0 1px 4px rgba(24,26,44,.08)" }}>
                    <button onClick={() => openReport(r.id)} style={{ font: "inherit", fontSize: 11.5, fontWeight: 700, padding: "0 11px", border: "none", background: "transparent", color: "var(--acc)", whiteSpace: "nowrap" }}>
                      报告 ↗
                    </button>
                    <button onClick={() => void doClone(r)} style={{ font: "inherit", fontSize: 11.5, fontWeight: 600, padding: "0 10px", border: "none", borderLeft: "1px solid var(--fieldBorder)", background: "transparent", color: "var(--sub2)", whiteSpace: "nowrap" }}>
                      克隆
                    </button>
                    <button onClick={() => openLogs(r.id)} style={{ font: "inherit", fontSize: 11.5, fontWeight: 600, padding: "0 10px", border: "none", borderLeft: "1px solid var(--fieldBorder)", background: "transparent", color: "var(--sub2)", whiteSpace: "nowrap" }}>
                      请求记录
                    </button>
                    <button onClick={() => void doCsv(r)} style={{ font: "inherit", fontSize: 11.5, fontWeight: 600, padding: "0 10px", border: "none", borderLeft: "1px solid var(--fieldBorder)", background: "transparent", color: "var(--sub2)", whiteSpace: "nowrap" }}>
                      CSV
                    </button>
                    <ConfirmPop message={`删除「${r.channelTag}」这次测试？明细与原始数据将一并删除。`} confirmLabel="删除" onConfirm={() => void doDelete(r.id)}>
                      <button style={{ font: "inherit", fontSize: 12, fontWeight: 600, width: 28, height: "100%", padding: 0, border: "none", borderLeft: "1px solid var(--fieldBorder)", background: "transparent", color: "var(--mut)" }}>
                        ✕
                      </button>
                    </ConfirmPop>
                  </span>
                </span>
              </div>
            );
          })}
        </div>
      </GlassCard>
      <span style={{ fontSize: 11.5, color: "var(--mut)" }}>
        勾选 2–6 次生成横向对比报告 · 同一 channel_tag 多次测试可用于回归监控（对比页自动出趋势图）
      </span>

      {editRun && <EditTagModal run={editRun} onClose={() => setEditRun(null)} onSaved={() => { setEditRun(null); refresh(filter); }} />}
    </div>
  );
}

/** 修正标签弹窗（FR-3.4，留 tag_edited_at 审计） */
function EditTagModal(props: { run: RunSummary; onClose: () => void; onSaved: () => void }) {
  const toast = useAppStore((s) => s.toast);
  const [tag, setTag] = useState(props.run.channelTag);
  const [note, setNote] = useState(props.run.note ?? "");

  const save = async () => {
    try {
      await updateRunTag(props.run.id, tag.trim(), note.trim() || null);
      toast("已修正标签（留有审计时间）");
      props.onSaved();
    } catch (e) {
      toast(String(e));
    }
  };

  return (
    <ModalShell width={420} onClose={props.onClose}>
      <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
        <h2 style={{ margin: 0, fontSize: 16, fontWeight: 700, color: "var(--ink)" }}>修正标签 / 备注</h2>
        <p style={{ margin: 0, fontSize: 12.5, color: "var(--sub)" }}>
          防手滑写错；修正会记录审计时间 tag_edited_at。
        </p>
      </div>
      <Field label="渠道标签 channel_tag" required>
        <input value={tag} onChange={(e) => setTag(e.target.value)} autoCapitalize="off" autoCorrect="off" spellCheck={false} style={fieldStyle} />
      </Field>
      <Field label="备注 note">
        <input value={note} onChange={(e) => setNote(e.target.value)} autoCapitalize="off" autoCorrect="off" spellCheck={false} style={fieldStyle} />
      </Field>
      <div style={{ display: "flex", justifyContent: "flex-end", gap: 10 }}>
        <button onClick={props.onClose} style={{ font: "inherit", fontSize: 13, fontWeight: 600, padding: "9px 18px", borderRadius: 10, border: "1px solid var(--fieldBorder)", background: "var(--inputBg)", color: "var(--sub2)" }}>
          取消
        </button>
        <SolidButton disabled={!tag.trim()} onClick={save}>保存修正</SolidButton>
      </div>
    </ModalShell>
  );
}
