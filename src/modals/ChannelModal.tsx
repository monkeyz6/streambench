// 添加 / 编辑渠道弹窗（FR-1.1/1.2/1.3，公共组件：新建测试页与渠道页共用）
import { useEffect, useState } from "react";
import { DecimalField, Field, fieldStyle, ModalShell, monoFieldStyle, Segmented, SolidButton } from "../components/ui";
import { getPreset, savePreset } from "../ipc";
import { useAppStore } from "../stores/app";
import type { ChannelPreset, Protocol } from "../types";

const PROTO_DEFAULTS: Record<Protocol, { url: string; model: string }> = {
  openai: { url: "https://api.openai.com/v1", model: "gpt-4o-mini" },
  // 与 OpenAI 同款约定：v1 是 baseUrl 的一部分，代码只再拼 "/messages"
  // （engine 侧固定按 {base}/messages 拼接，见 src-tauri/src/protocol/claude.rs）
  claude: { url: "https://api.anthropic.com/v1", model: "claude-sonnet-4" },
  gemini: { url: "https://generativelanguage.googleapis.com/v1beta", model: "gemini-2.0-flash" },
};

function emptyPreset(): ChannelPreset {
  return {
    id: null,
    name: "",
    protocol: "openai",
    baseUrl: PROTO_DEFAULTS.openai.url,
    apiKey: "",
    defaultModel: PROTO_DEFAULTS.openai.model,
    customHeaders: [],
    requestIdResponseHeader: "x-oneapi-request-id",
    upstreamRequestIdResponseHeader: null,
    endpointOverride: null,
    priceInput: null,
    priceOutput: null,
    note: null,
    createdAt: null,
    updatedAt: null,
  };
}

export default function ChannelModal(props: {
  preset: ChannelPreset | null;
  onClose: () => void;
  onSaved: (id: number) => void;
}) {
  const toast = useAppStore((s) => s.toast);
  const [p, setP] = useState<ChannelPreset>(emptyPreset());
  const [advOpen, setAdvOpen] = useState(false);
  const [saving, setSaving] = useState(false);
  const editing = props.preset?.id != null;

  useEffect(() => {
    if (props.preset?.id != null) {
      // 编辑：取完整 Key（列表接口是掩码）
      getPreset(props.preset.id)
        .then(setP)
        .catch((e) => toast(String(e)));
    }
  }, [props.preset?.id]); // eslint-disable-line react-hooks/exhaustive-deps

  const set = (patch: Partial<ChannelPreset>) => setP((old) => ({ ...old, ...patch }));

  const pickProto = (proto: Protocol) => {
    const patch: Partial<ChannelPreset> = { protocol: proto };
    // 仅当当前值仍是某协议默认时才跟随切换（原型行为）
    const urls = Object.values(PROTO_DEFAULTS).map((d) => d.url);
    if (!p.baseUrl.trim() || urls.includes(p.baseUrl.trim())) patch.baseUrl = PROTO_DEFAULTS[proto].url;
    const models = Object.values(PROTO_DEFAULTS).map((d) => d.model);
    if (!p.defaultModel?.trim() || models.includes(p.defaultModel.trim()))
      patch.defaultModel = PROTO_DEFAULTS[proto].model;
    set(patch);
  };

  const canSave = p.name.trim().length > 0 && p.baseUrl.trim().length > 0 && !saving;

  const save = async () => {
    if (!canSave) return;
    setSaving(true);
    try {
      const id = await savePreset({
        ...p,
        name: p.name.trim(),
        baseUrl: p.baseUrl.trim(),
        customHeaders: p.customHeaders.filter(([k]) => k.trim().length > 0),
        requestIdResponseHeader: p.requestIdResponseHeader.trim() || "x-oneapi-request-id",
        upstreamRequestIdResponseHeader: p.upstreamRequestIdResponseHeader?.trim() || null,
        endpointOverride: p.endpointOverride?.trim() ? p.endpointOverride.trim() : null,
      });
      toast(`渠道「${p.name.trim()}」已${editing ? "更新" : "添加"}`);
      props.onSaved(id);
    } catch (e) {
      toast(String(e));
    } finally {
      setSaving(false);
    }
  };

  return (
    <ModalShell width={490} onClose={props.onClose}>
      <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
        <h2 style={{ margin: 0, fontSize: 16, fontWeight: 700, color: "var(--ink)" }}>
          {editing ? "编辑渠道" : "添加渠道"}
        </h2>
        <p style={{ margin: 0, fontSize: 12.5, color: "var(--sub)", lineHeight: 1.5 }}>
          baseUrl 完全自定义，支持带路径与 http 内网地址；Key 本机存储、界面掩码显示。
        </p>
      </div>

      <Field label="协议类型">
        <Segmented<Protocol>
          options={[
            { value: "openai", label: "openai" },
            { value: "claude", label: "claude" },
            { value: "gemini", label: "gemini" },
          ]}
          value={p.protocol}
          onChange={pickProto}
        />
      </Field>

      <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12 }}>
        <Field label="渠道名称" required>
          <input
            value={p.name}
            onChange={(e) => set({ name: e.target.value })}
            placeholder="如：C厂-高并发渠道"
            autoCapitalize="off"
            autoCorrect="off"
            spellCheck={false}
            style={fieldStyle}
          />
        </Field>
        <Field label="默认模型">
          <input
            value={p.defaultModel ?? ""}
            onChange={(e) => set({ defaultModel: e.target.value || null })}
            placeholder="gpt-4o-mini"
            autoCapitalize="off"
            autoCorrect="off"
            spellCheck={false}
            style={monoFieldStyle}
          />
        </Field>
      </div>

      <Field label="baseUrl" required>
        <input
          value={p.baseUrl}
          onChange={(e) => set({ baseUrl: e.target.value })}
          placeholder="https://my-relay.com/v1"
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          style={monoFieldStyle}
        />
      </Field>

      <Field label="API Key">
        <input
          type="password"
          value={p.apiKey}
          onChange={(e) => set({ apiKey: e.target.value })}
          placeholder="sk-…（本机存储，报告中永不出现）"
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          style={monoFieldStyle}
        />
      </Field>

      <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12 }}>
        <DecimalField
          label="输入单价 ¥/1M tokens"
          value={p.priceInput}
          onChange={(v) => set({ priceInput: v })}
          placeholder="选填，用于费用估算"
        />
        <DecimalField
          label="输出单价 ¥/1M tokens"
          value={p.priceOutput}
          onChange={(v) => set({ priceOutput: v })}
          placeholder="选填"
        />
      </div>

      <Field label="备注">
        <input
          value={p.note ?? ""}
          onChange={(e) => set({ note: e.target.value || null })}
          placeholder="如：主力采购渠道"
          autoCapitalize="off"
          autoCorrect="off"
          spellCheck={false}
          style={fieldStyle}
        />
      </Field>

      {/* 高级：endpoint 覆盖 + 自定义 Headers */}
      <div
        onClick={() => setAdvOpen(!advOpen)}
        style={{ display: "flex", alignItems: "center", gap: 8, cursor: "pointer", fontSize: 12, fontWeight: 700, color: "var(--sub2)" }}
      >
        <span style={{ color: "var(--acc)" }}>{advOpen ? "▾" : "▸"}</span>
        高级（endpoint 覆盖 / 自定义 Headers）
        {p.customHeaders.length > 0 && (
          <span style={{ fontSize: 11, color: "var(--mut)", fontWeight: 500 }}>
            {p.customHeaders.length} 个自定义头
          </span>
        )}
      </div>
      {advOpen && (
        <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
          <Field label="Endpoint 覆盖（默认按协议拼接；填写后使用完整 URL，支持 {model} 占位）">
            <input
              value={p.endpointOverride ?? ""}
              onChange={(e) => set({ endpointOverride: e.target.value || null })}
              placeholder="https://my-relay.com/custom/chat/completions"
              autoCapitalize="off"
              autoCorrect="off"
              spellCheck={false}
              style={monoFieldStyle}
            />
          </Field>
          <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12 }}>
            <Field label="响应 request ID Header">
              <input value={p.requestIdResponseHeader} onChange={(e) => set({ requestIdResponseHeader: e.target.value })} placeholder="x-oneapi-request-id" style={monoFieldStyle} />
            </Field>
            <Field label="上游 ID Header（选填）">
              <input value={p.upstreamRequestIdResponseHeader ?? ""} onChange={(e) => set({ upstreamRequestIdResponseHeader: e.target.value || null })} placeholder="x-upstream-request-id" style={monoFieldStyle} />
            </Field>
          </div>
          <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
            <span style={{ fontSize: 12, color: "var(--sub2)", fontWeight: 700 }}>自定义 Headers（可覆盖默认头）</span>
            {p.customHeaders.map(([k, v], i) => (
              <div key={i} style={{ display: "grid", gridTemplateColumns: "1fr 1.4fr 30px", gap: 8 }}>
                <input
                  value={k}
                  placeholder="Header 名"
                  onChange={(e) => {
                    const hs = p.customHeaders.slice();
                    hs[i] = [e.target.value, v];
                    set({ customHeaders: hs });
                  }}
                  autoCapitalize="off"
                  autoCorrect="off"
                  spellCheck={false}
                  style={{ ...monoFieldStyle, height: 32 }}
                />
                <input
                  value={v}
                  placeholder="值"
                  onChange={(e) => {
                    const hs = p.customHeaders.slice();
                    hs[i] = [k, e.target.value];
                    set({ customHeaders: hs });
                  }}
                  autoCapitalize="off"
                  autoCorrect="off"
                  spellCheck={false}
                  style={{ ...monoFieldStyle, height: 32 }}
                />
                <button
                  onClick={() => set({ customHeaders: p.customHeaders.filter((_, j) => j !== i) })}
                  style={{
                    font: "inherit",
                    fontSize: 12,
                    border: "1px solid var(--fieldBorder)",
                    borderRadius: 8,
                    background: "transparent",
                    color: "var(--mut)",
                  }}
                >
                  ✕
                </button>
              </div>
            ))}
            <button
              onClick={() => set({ customHeaders: [...p.customHeaders, ["", ""]] })}
              style={{
                font: "inherit",
                fontSize: 11.5,
                fontWeight: 600,
                padding: "6px 0",
                borderRadius: 8,
                border: "1px dashed var(--dashBorder)",
                background: "transparent",
                color: "var(--sub)",
                width: "100%",
              }}
            >
              ＋ 添加 Header
            </button>
          </div>
        </div>
      )}

      <div style={{ display: "flex", justifyContent: "flex-end", gap: 10, paddingTop: 2 }}>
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
        <SolidButton disabled={!canSave} onClick={save}>
          {saving ? "保存中…" : "保存渠道"}
        </SolidButton>
      </div>
    </ModalShell>
  );
}
