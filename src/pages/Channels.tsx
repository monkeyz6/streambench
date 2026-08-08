// 渠道预设页（FR-1）：卡片网格 + 添加/编辑/删除 + 用它测试。
import { useCallback, useEffect, useState } from "react";
import { ConfirmPop, GlassCard, GradientButton, PageHeader, mono } from "../components/ui";
import { deletePreset, getPreset, listPresets } from "../ipc";
import ChannelModal from "../modals/ChannelModal";
import { useAppStore } from "../stores/app";
import type { ChannelPreset } from "../types";
import { defaultTestConfig } from "../types";

export default function Channels() {
  const { toast, go, setCloneDraft } = useAppStore();
  const [presets, setPresets] = useState<ChannelPreset[]>([]);
  const [modal, setModal] = useState<{ open: boolean; preset: ChannelPreset | null }>({ open: false, preset: null });

  const refresh = useCallback(() => {
    listPresets()
      .then(setPresets)
      .catch((e) => toast(String(e)));
  }, [toast]);

  useEffect(refresh, [refresh]);

  const useForTest = async (p: ChannelPreset) => {
    try {
      const full = p.id != null ? await getPreset(p.id) : p;
      const cfg = defaultTestConfig();
      setCloneDraft(
        {
          ...cfg,
          presetId: p.id,
          protocol: p.protocol,
          baseUrl: p.baseUrl,
          apiKey: full.apiKey,
          model: p.defaultModel ?? cfg.model,
          customHeaders: p.customHeaders,
          endpointOverride: p.endpointOverride,
          priceInput: p.priceInput,
          priceOutput: p.priceOutput,
        },
        "",
      );
      go("new");
      toast(`已选用「${p.name}」`);
    } catch (e) {
      toast(String(e));
    }
  };

  const doDelete = async (p: ChannelPreset) => {
    if (p.id == null) return;
    try {
      await deletePreset(p.id);
      toast("已删除渠道");
      refresh();
    } catch (e) {
      toast(String(e));
    }
  };

  return (
    <div style={{ padding: "28px 34px 24px", display: "flex", flexDirection: "column", gap: 16, minHeight: "100%" }}>
      <PageHeader
        eyebrow="CHANNELS"
        title="渠道预设"
        actions={<GradientButton onClick={() => setModal({ open: true, preset: null })}>＋ 添加渠道</GradientButton>}
      />

      {presets.length === 0 ? (
        <GlassCard style={{ alignItems: "center", padding: "48px 64px", gap: 14 }}>
          <span style={{ fontSize: 36 }}>⌘</span>
          <span style={{ fontSize: 15, fontWeight: 700, color: "var(--ink)" }}>还没有渠道预设</span>
          <span style={{ fontSize: 12.5, color: "var(--sub)", textAlign: "center", lineHeight: 1.6 }}>
            添加你的中转渠道或原厂直连配置（baseUrl + Key + 默认模型），
            <br />
            即可开始压测与对比。
          </span>
          <GradientButton onClick={() => setModal({ open: true, preset: null })}>＋ 添加第一个渠道</GradientButton>
        </GlassCard>
      ) : (
        <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12, alignContent: "start" }}>
          {presets.map((p) => (
            <div key={p.id} style={{ background: "var(--glass)", backdropFilter: "blur(24px)", border: "1px solid var(--glassBorder)", borderRadius: 16, padding: "16px 18px", display: "flex", flexDirection: "column", gap: 9, boxShadow: "inset 0 1px 0 var(--hl), 0 12px 32px -14px rgba(24,26,44,.2)" }}>
              <div style={{ display: "flex", alignItems: "center", gap: 9 }}>
                <b style={{ fontSize: 14, color: "var(--ink)" }}>{p.name}</b>
                <span style={{ fontSize: 10.5, fontWeight: 700, padding: "2px 9px", borderRadius: 9, background: "rgba(var(--accT),.14)", color: "var(--acc)", fontFamily: mono }}>
                  {p.protocol}
                </span>
                <span style={{ marginLeft: "auto", display: "flex", gap: 6 }}>
                  <button
                    onClick={() => void useForTest(p)}
                    style={{ font: "inherit", fontSize: 11, fontWeight: 700, padding: "4px 11px", borderRadius: 9, border: "1px solid rgba(var(--accDT),.3)", background: "rgba(var(--accT),.12)", color: "var(--acc)" }}
                  >
                    用它测试
                  </button>
                  <button
                    onClick={() => setModal({ open: true, preset: p })}
                    style={{ font: "inherit", fontSize: 11, fontWeight: 600, padding: "4px 11px", borderRadius: 9, border: "1px solid var(--glassBorder2)", background: "var(--inputBg)", color: "var(--sub2)" }}
                  >
                    编辑
                  </button>
                  <ConfirmPop message={`删除渠道「${p.name}」？历史测试记录不受影响。`} confirmLabel="删除" onConfirm={() => void doDelete(p)}>
                    <button style={{ font: "inherit", fontSize: 11, fontWeight: 600, padding: "4px 9px", borderRadius: 9, border: "1px solid rgba(194,72,63,.25)", background: "rgba(194,72,63,.06)", color: "var(--bad)" }}>
                      删除
                    </button>
                  </ConfirmPop>
                </span>
              </div>
              <span style={{ fontFamily: mono, fontSize: 11.5, color: "var(--sub)", wordBreak: "break-all" }}>{p.baseUrl}</span>
              <div style={{ display: "flex", gap: 14, fontSize: 11.5, color: "var(--mut)", flexWrap: "wrap" }}>
                <span style={{ fontFamily: mono }}>{p.apiKey || "Key 未设置"}</span>
                <span style={{ fontFamily: mono }}>{p.defaultModel ?? "—"}</span>
                {p.priceInput != null && p.priceOutput != null && (
                  <span style={{ fontFamily: mono }}>¥{p.priceInput} / ¥{p.priceOutput} per 1M</span>
                )}
                <span>{p.note || "—"}</span>
              </div>
              {p.endpointOverride && (
                <span style={{ fontFamily: mono, fontSize: 10.5, color: "var(--mut)" }}>endpoint 覆盖: {p.endpointOverride}</span>
              )}
            </div>
          ))}
        </div>
      )}

      <span style={{ fontSize: 11.5, color: "var(--mut)" }}>
        API Key 本机存储（v1 明文，Keychain+AES-GCM 加密迁移计划中）· 界面掩码显示 · 报告与日志中永不出现 Key
      </span>

      {modal.open && (
        <ChannelModal
          preset={modal.preset}
          onClose={() => setModal({ open: false, preset: null })}
          onSaved={() => {
            setModal({ open: false, preset: null });
            refresh();
          }}
        />
      )}
    </div>
  );
}
