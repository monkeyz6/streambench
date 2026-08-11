import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { useEffect, useState } from "react";
import { applyDataCorrection, applyPastedDataCorrection, listDataCorrections, previewDataCorrection, previewPastedDataCorrection, setActiveDataCorrection } from "../ipc";
import { Field, ModalShell, SolidButton, fieldStyle, mono, monoFieldStyle } from "../components/ui";
import type { CorrectionBatchSummary, CorrectionOptions, CorrectionPreview } from "../types";
import { useAppStore } from "../stores/app";

const initialOptions = (requestIdHeader: string, upstreamRequestIdHeader: string | null): CorrectionOptions => ({
  requestIdHeader: requestIdHeader || "x-oneapi-request-id",
  upstreamRequestIdHeader,
  timeWindowMs: 5000,
  clockOffsetMs: null,
  selectedSheet: null,
  allowModelMismatch: false,
});

export default function CorrectionModal(props: {
  runId: number;
  requestIdHeader: string;
  upstreamRequestIdHeader: string | null;
  onClose: () => void;
  onApplied: () => void;
}) {
  const toast = useAppStore((s) => s.toast);
  const [sourceMode, setSourceMode] = useState<"file" | "paste">("file");
  const [path, setPath] = useState("");
  const [jsonText, setJsonText] = useState("");
  const [options, setOptions] = useState<CorrectionOptions>(() => initialOptions(props.requestIdHeader, props.upstreamRequestIdHeader));
  const [preview, setPreview] = useState<CorrectionPreview | null>(null);
  const [batches, setBatches] = useState<CorrectionBatchSummary[]>([]);
  const [busy, setBusy] = useState(false);

  const refreshBatches = () => listDataCorrections(props.runId).then(setBatches).catch((e) => toast(String(e)));
  useEffect(() => { void refreshBatches(); }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const choose = async () => {
    const selected = await openDialog({
      multiple: false,
      directory: false,
      filters: [{ name: "服务端日志", extensions: ["json", "csv", "xlsx"] }],
    });
    if (typeof selected === "string") {
      setPath(selected);
      setPreview(null);
    }
  };
  const previewFile = async () => {
    if (sourceMode === "file" && !path) return;
    if (sourceMode === "paste" && !jsonText.trim()) return;
    setBusy(true);
    try {
      setPreview(sourceMode === "file"
        ? await previewDataCorrection(props.runId, path, options)
        : await previewPastedDataCorrection(props.runId, jsonText, options));
    } catch (e) {
      setPreview(null);
      toast(String(e));
    } finally { setBusy(false); }
  };
  const apply = async () => {
    if (!preview) return;
    setBusy(true);
    try {
      if (sourceMode === "file") {
        await applyDataCorrection(props.runId, path, preview.sourceSha256, options);
      } else {
        await applyPastedDataCorrection(props.runId, jsonText, preview.sourceSha256, options);
      }
      toast("服务端数据修正已生效，原始压测记录未改动");
      await refreshBatches();
      props.onApplied();
      props.onClose();
    } catch (e) { toast(String(e)); } finally { setBusy(false); }
  };
  const switchBatch = async (batchId: number | null) => {
    setBusy(true);
    try {
      await setActiveDataCorrection(props.runId, batchId);
      toast(batchId == null ? "已回退至本地原始数据" : "已切换修正批次");
      await refreshBatches();
      props.onApplied();
    } catch (e) { toast(String(e)); } finally { setBusy(false); }
  };

  return (
    <ModalShell width={760} onClose={props.onClose}>
      <div>
        <h2 style={{ margin: 0, fontSize: 17, color: "var(--ink)" }}>导入修正数据</h2>
        <p style={{ margin: "5px 0 0", fontSize: 12, color: "var(--sub)", lineHeight: 1.5 }}>
          导入服务端日志后先预览匹配结果；仅唯一高置信记录会被应用，原始压测明细保持不变。
        </p>
      </div>

      <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
        <button onClick={() => { setSourceMode("file"); setPreview(null); }} style={{ ...fieldStyle, color: sourceMode === "file" ? "var(--acc)" : "var(--sub)", fontWeight: 700, cursor: "pointer" }}>选择文件</button>
        <button onClick={() => { setSourceMode("paste"); setPreview(null); }} style={{ ...fieldStyle, color: sourceMode === "paste" ? "var(--acc)" : "var(--sub)", fontWeight: 700, cursor: "pointer" }}>粘贴 JSON</button>
      </div>

      {sourceMode === "file" ? (
        <div style={{ display: "flex", gap: 8 }}>
          <input readOnly value={path} placeholder="选择 JSON / CSV / XLSX 服务端日志…" style={{ ...monoFieldStyle, flex: 1 }} />
          <button onClick={() => void choose()} style={{ ...fieldStyle, width: 88, fontWeight: 700, cursor: "pointer" }}>选择文件</button>
          <SolidButton disabled={!path || busy} onClick={() => void previewFile()}>{busy ? "处理中…" : "预览匹配"}</SolidButton>
        </div>
      ) : (
        <div style={{ display: "flex", flexDirection: "column", gap: 8 }}>
          <textarea value={jsonText} onChange={(e) => { setJsonText(e.target.value); setPreview(null); }} placeholder={'粘贴服务端日志 JSON 数组，例如：[\n  { "created_at": ..., "other": "..." }\n]'} spellCheck={false} style={{ ...monoFieldStyle, minHeight: 180, resize: "vertical", lineHeight: 1.5 }} />
          <div style={{ display: "flex", justifyContent: "flex-end" }}>
            <SolidButton disabled={!jsonText.trim() || busy} onClick={() => void previewFile()}>{busy ? "处理中…" : "预览匹配"}</SolidButton>
          </div>
        </div>
      )}

      <details>
        <summary style={{ cursor: "pointer", fontSize: 12, color: "var(--sub2)", fontWeight: 700 }}>高级匹配设置</summary>
        <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 10, marginTop: 10 }}>
          <Field label="request ID 响应头">
            <input value={options.requestIdHeader ?? ""} onChange={(e) => { setOptions({ ...options, requestIdHeader: e.target.value || null }); setPreview(null); }} style={monoFieldStyle} />
          </Field>
          <Field label="上游 ID 响应头">
            <input value={options.upstreamRequestIdHeader ?? ""} onChange={(e) => { setOptions({ ...options, upstreamRequestIdHeader: e.target.value || null }); setPreview(null); }} style={monoFieldStyle} />
          </Field>
          <Field label="时间窗口（ms）">
            <input type="number" min={500} max={60000} value={options.timeWindowMs ?? 5000} onChange={(e) => { setOptions({ ...options, timeWindowMs: Number(e.target.value) || 5000 }); setPreview(null); }} style={monoFieldStyle} />
          </Field>
          <Field label="时钟偏移（ms，留空自动估计）">
            <input type="number" value={options.clockOffsetMs ?? ""} onChange={(e) => { const v = e.target.value.trim(); setOptions({ ...options, clockOffsetMs: v ? Number(v) : null }); setPreview(null); }} placeholder="自动" style={monoFieldStyle} />
          </Field>
        </div>
        <label style={{ display: "flex", gap: 6, marginTop: 8, fontSize: 12, color: "var(--sub)", alignItems: "center" }}>
          <input type="checkbox" checked={options.allowModelMismatch} onChange={(e) => { setOptions({ ...options, allowModelMismatch: e.target.checked }); setPreview(null); }} />
          允许 model_name 与当前测试模型不一致
        </label>
        {preview && preview.candidateSheets.length > 1 && (
          <Field label="XLSX 数据工作表（已识别多张）">
            <select value={options.selectedSheet ?? preview.selectedSheet ?? ""} onChange={(e) => { setOptions({ ...options, selectedSheet: e.target.value || null }); setPreview(null); }} style={fieldStyle}>
              {preview.candidateSheets.map((sheet) => <option key={sheet} value={sheet}>{sheet}</option>)}
            </select>
          </Field>
        )}
      </details>

      {preview && <Preview preview={preview} />}

      {preview && (
        <div style={{ display: "flex", justifyContent: "flex-end", gap: 9 }}>
          <button onClick={props.onClose} style={{ ...fieldStyle, width: 80, cursor: "pointer" }}>取消</button>
          <SolidButton disabled={busy || preview.matchedRecords === 0} onClick={() => void apply()}>
            应用 {preview.matchedRecords} 条修正
          </SolidButton>
        </div>
      )}

      {batches.length > 0 && (
        <div style={{ borderTop: "1px solid var(--dim)", paddingTop: 12 }}>
          <div style={{ fontSize: 12, fontWeight: 700, color: "var(--sub2)", marginBottom: 7 }}>修正批次（可切换或回退）</div>
          <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
            {batches.map((batch) => (
              <div key={batch.batchId} style={{ display: "flex", alignItems: "center", gap: 8, fontSize: 11.5, color: "var(--sub)", background: batch.active ? "rgba(var(--accT),.10)" : "var(--inputBg)", borderRadius: 8, padding: "8px 10px" }}>
                <span style={{ fontFamily: mono, color: "var(--sub2)", overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap", flex: 1 }}>{batch.sourceName}</span>
                <span>{batch.matchedRecords} 条匹配</span>
                <button disabled={busy || batch.active} onClick={() => void switchBatch(batch.batchId)} style={{ border: "none", background: "transparent", color: batch.active ? "var(--acc)" : "var(--sub2)", font: "inherit", cursor: batch.active ? "default" : "pointer" }}>{batch.active ? "当前生效" : "启用"}</button>
              </div>
            ))}
            <button disabled={busy} onClick={() => void switchBatch(null)} style={{ alignSelf: "flex-end", border: "none", background: "transparent", color: "var(--mut)", fontSize: 11.5, cursor: "pointer" }}>回退到原始本地数据</button>
          </div>
        </div>
      )}
    </ModalShell>
  );
}

function Preview({ preview }: { preview: CorrectionPreview }) {
  const fmt = (v: number | null) => v == null ? "—" : Math.round(v * 100) / 100;
  return <div style={{ border: "1px solid var(--glassBorder2)", borderRadius: 12, padding: 12, display: "flex", flexDirection: "column", gap: 10 }}>
    <div style={{ display: "flex", gap: 12, flexWrap: "wrap", fontSize: 11.5, color: "var(--sub)" }}>
      <span>格式 <b style={{ color: "var(--sub2)" }}>{preview.sourceFormat.toUpperCase()}</b>{preview.selectedSheet ? ` · ${preview.selectedSheet}` : ""}{preview.candidateSheets.length > 1 ? "（可在高级设置切换）" : ""}</span>
      <span>有效 {preview.validRows}</span><span>匹配 {preview.matchedRecords}</span><span>ID {preview.requestIdMatches + preview.upstreamRequestIdMatches}</span><span>时间 {preview.timeMatches}</span><span>歧义 {preview.ambiguousRows}</span><span>偏移 {preview.clockOffsetMs}ms</span>
    </div>
    <div style={{ overflowX: "auto" }}>
      <table style={{ width: "100%", borderCollapse: "collapse", fontSize: 11.5 }}>
        <thead><tr>{["指标", "原始", "修正后"].map((h) => <th key={h} style={{ textAlign: h === "指标" ? "left" : "right", padding: "5px 7px", color: "var(--mut)", borderBottom: "1px solid var(--dim)" }}>{h}</th>)}</tr></thead>
        <tbody>{preview.metrics.map((m) => <tr key={m.name}><td style={{ padding: "5px 7px", color: "var(--sub2)" }}>{m.name}</td><td style={{ textAlign: "right", padding: "5px 7px", fontFamily: mono }}>{fmt(m.original)} {m.unit}</td><td style={{ textAlign: "right", padding: "5px 7px", fontFamily: mono, color: "var(--acc)" }}>{fmt(m.corrected)} {m.unit}</td></tr>)}</tbody>
      </table>
    </div>
  </div>;
}
