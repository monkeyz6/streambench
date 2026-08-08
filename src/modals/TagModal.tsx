// 强制标注对话框（FR-3，业务关键）：channel_tag 必填、不预填、历史联想 chips。
import { useEffect, useState } from "react";
import { ModalShell, SolidButton, fmtK, mono } from "../components/ui";
import { startTest, tagHistory } from "../ipc";
import { useAppStore } from "../stores/app";
import type { Estimate, TestConfig } from "../types";

export default function TagModal(props: {
  config: TestConfig;
  estimate: Estimate | null;
  /** 当前所选渠道预设的名称，作为标签初始值（仍可编辑/清空，不构成默认放行） */
  defaultTag?: string;
  onClose: () => void;
}) {
  const { toast, beginMonitor } = useAppStore();
  // 不从 baseUrl 推断被测对象；带入渠道名称仅作输入便利，用户仍需确认/可改
  const [tag, setTag] = useState(props.defaultTag ?? "");
  const [note, setNote] = useState("");
  const [chips, setChips] = useState<string[]>([]);
  const [starting, setStarting] = useState(false);

  useEffect(() => {
    tagHistory().then(setChips).catch(() => {});
  }, []);

  const canStart = tag.trim().length > 0 && !starting;
  const est = props.estimate;

  const confirm = async () => {
    if (!canStart) return;
    setStarting(true);
    try {
      const runId = await startTest(props.config, tag.trim(), note.trim() ? note.trim() : null);
      beginMonitor(runId, tag.trim(), note.trim() ? note.trim() : null);
      props.onClose();
    } catch (e) {
      toast(String(e));
      setStarting(false);
    }
  };

  return (
    <ModalShell width={460} onClose={props.onClose}>
      <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
        <h2 style={{ margin: 0, fontSize: 16, fontWeight: 700, color: "var(--ink)" }}>标注本次测试对象</h2>
        <p style={{ margin: 0, fontSize: 12.5, color: "var(--sub)", lineHeight: 1.5 }}>
          baseUrl 无法说明被测的是谁。请显式声明渠道标签，它将作为历史记录与对比报告的第一维度。
        </p>
      </div>

      <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
        <span style={{ fontSize: 12, color: "var(--sub2)", fontWeight: 700 }}>
          渠道标签 channel_tag <b style={{ color: "var(--bad)" }}>*</b>
        </span>
        <input
          autoFocus
          value={tag}
          onChange={(e) => setTag(e.target.value)}
          onFocus={(e) => e.target.select()}
          placeholder="如：A厂-高速渠道"
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          style={{
            height: 36,
            padding: "0 12px",
            border: "1.5px solid rgba(var(--accDT),.5)",
            borderRadius: 10,
            background: "var(--fieldBg)",
            fontFamily: "inherit",
            fontSize: 13,
            color: "var(--ink)",
            boxShadow: "0 0 0 3px rgba(var(--accT),.12)",
          }}
        />
        {chips.length > 0 && (
          <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
            {chips.slice(0, 8).map((c) => {
              const active = c === tag;
              return (
                <span
                  key={c}
                  onClick={() => setTag(c)}
                  style={{
                    padding: "4px 11px",
                    borderRadius: 12,
                    background: active ? "rgba(var(--accT),.16)" : "var(--dim)",
                    color: active ? "var(--acc)" : "var(--sub2)",
                    fontSize: 12,
                    fontWeight: active ? 700 : 400,
                    cursor: "pointer",
                    userSelect: "none",
                  }}
                >
                  {c}
                </span>
              );
            })}
          </div>
        )}
        <span style={{ fontSize: 11, color: "var(--mut)" }}>已带入所选渠道名称，可编辑 · 不从 baseUrl 推断，须主动确认</span>
      </div>

      <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
        <span style={{ fontSize: 12, color: "var(--sub2)", fontWeight: 700 }}>
          测试备注 note <span style={{ color: "var(--mut)", fontWeight: 400 }}>选填</span>
        </span>
        <textarea
          value={note}
          onChange={(e) => setNote(e.target.value)}
          placeholder="本次测试目的，如：验收新采购的号池"
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          style={{
            minHeight: 52,
            padding: "9px 12px",
            border: "1px solid var(--fieldBorder)",
            borderRadius: 10,
            background: "var(--fieldBg)",
            fontFamily: "inherit",
            fontSize: 13,
            color: "var(--ink)",
            resize: "vertical",
          }}
        />
      </div>

      {/* 预估确认（高 RPM 误伤生产渠道 / 烧钱防线之一） */}
      <div
        style={{
          background: "rgba(255,179,64,.14)",
          border: "1px solid rgba(255,179,64,.35)",
          borderRadius: 10,
          padding: "10px 12px",
          fontSize: 12,
          color: "var(--warnText)",
          lineHeight: 1.5,
        }}
      >
        即将投放 <b style={{ fontFamily: mono }}>{est ? fmtK(est.requests) : "…"}</b> 个请求 ·{" "}
        {props.config.concurrency} 并发 · 流式 {props.config.streamPct}% · 预估{" "}
        <b style={{ fontFamily: mono }}>{est ? fmtK(est.estCompletionTokens) : "…"}</b> tokens
        {est?.estCost != null && <>（¥{est.estCost.toFixed(2)}）</>}
      </div>

      <div style={{ display: "flex", justifyContent: "flex-end", gap: 10 }}>
        <button
          onClick={props.onClose}
          style={{
            font: "inherit",
            fontSize: 13,
            fontWeight: 600,
            padding: "9px 18px",
            borderRadius: 10,
            border: "1px solid var(--fieldBorder)",
            background: "var(--inputBg)",
            color: "var(--sub2)",
          }}
        >
          取消
        </button>
        <SolidButton disabled={!canStart} onClick={confirm}>
          {starting ? "启动中…" : "确认并开始"}
        </SolidButton>
      </div>
    </ModalShell>
  );
}
