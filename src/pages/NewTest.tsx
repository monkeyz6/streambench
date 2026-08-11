// 新建测试页（FR-1 渠道选择 / FR-2 任务配置 / FR-2.A 高级配置 / FR-3 强制标注入口）。
// 布局蓝本为原型 isNew 区块；原型缺失而 PRD 要求的配置项在同一卡片语言下补全。
import { CSSProperties, useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  DecimalField, DecimalInput, Dropdown, Field, GhostButton, GlassCard, GradientButton, IntInput, NumField,
  PageHeader, Segmented, fieldStyle, fmtK, mono, monoFieldStyle,
} from "../components/ui";
import {
  estimate as ipcEstimate, getPreset, listPresets, listTemplates, modelHistory, saveTemplate,
  testConnection,
} from "../ipc";
import ChannelModal from "../modals/ChannelModal";
import TagModal from "../modals/TagModal";
import { useAppStore } from "../stores/app";
import type {
  ChannelPreset, ConfigTemplate, Estimate, LoadMode, PromptSource, TestConfig,
} from "../types";
import { defaultTestConfig } from "../types";

const smallInput: CSSProperties = { ...monoFieldStyle, height: 32, fontSize: 12 };

function maskKey(k: string): string {
  if (!k) return "未设置";
  return k.length <= 8 ? "••••" : `${k.slice(0, 3)}••••••••${k.slice(-4)}`;
}
/** blankFields 用的 key → 中文字段名，用于拼接 blockReason 提示 */
const BLANK_FIELD_LABELS: Record<string, string> = {
  concurrency: "最大并发",
  maxTokens: "max_tokens",
  timeoutSecs: "请求超时",
  firstTokenTimeoutSecs: "首包超时",
  warmupRequests: "预热请求数",
  "retry.maxRetries": "重试次数",
  "retry.backoffMs": "重试退避",
  "breaker.consecutiveFails": "连续失败阈值",
  "breaker.minRequests": "熔断样本量",
  "breaker.failRatePct": "失败率阈值",
};

function maskUrl(u: string): string {
  try {
    const p = new URL(u);
    const parts = p.hostname.split(".");
    const host = parts.length <= 2 ? p.hostname : `${parts[0]}.••.${parts[parts.length - 1]}`;
    return `${p.protocol}//${host}${p.pathname.replace(/\/$/, "")}`;
  } catch {
    return u || "—";
  }
}

export default function NewTest() {
  const { toast, go, cloneDraft, cloneTag, clearCloneDraft } = useAppStore();

  const [cfg, setCfg] = useState<TestConfig>(() => {
    if (cloneDraft) return cloneDraft;
    return defaultTestConfig();
  });
  const [presets, setPresets] = useState<ChannelPreset[]>([]);
  const [models, setModels] = useState<string[]>([]);
  const [templates, setTemplates] = useState<ConfigTemplate[]>([]);
  const [est, setEst] = useState<Estimate | null>(null);
  const [advOpen, setAdvOpen] = useState(false);
  const [tplOpen, setTplOpen] = useState(false);
  const [chModal, setChModal] = useState(false);
  const [tagModal, setTagModal] = useState(false);
  const [extraJson, setExtraJson] = useState<string>(() =>
    cloneDraft?.extraBody ? JSON.stringify(cloneDraft.extraBody, null, 2) : "",
  );
  const [extraJsonBad, setExtraJsonBad] = useState(false);
  const [rotateText, setRotateText] = useState(() =>
    cloneDraft?.promptSource.kind === "rotate" ? cloneDraft.promptSource.items.join("\n") : "",
  );
  const [conn, setConn] = useState<{ state: 0 | 1 | 2 | 3; info: string }>({ state: 0, info: "" });
  // 数字输入框清空中间态：字段被清空但尚未重新填写合法数字时，记录在这里用于拦截提交（而非静默回填默认值）
  const [blankFields, setBlankFields] = useState<Set<string>>(new Set());
  const markBlank = useCallback((key: string, blank: boolean) => {
    setBlankFields((s) => {
      if (blank === s.has(key)) return s;
      const next = new Set(s);
      if (blank) next.add(key);
      else next.delete(key);
      return next;
    });
  }, []);

  const patch = useCallback((p: Partial<TestConfig>) => setCfg((c) => ({ ...c, ...p })), []);

  // 重试/熔断整卡关闭时，其内部输入框会被隐藏卸载：清掉可能残留的"未填写"标记，
  // 避免用户关掉开关后，被一个已经看不见的输入框永久卡住无法开始测试。
  useEffect(() => {
    if (cfg.retry.enabled) return;
    setBlankFields((s) => {
      if (!s.has("retry.maxRetries") && !s.has("retry.backoffMs")) return s;
      const next = new Set(s);
      next.delete("retry.maxRetries");
      next.delete("retry.backoffMs");
      return next;
    });
  }, [cfg.retry.enabled]);
  useEffect(() => {
    if (cfg.breaker.enabled) return;
    setBlankFields((s) => {
      if (!s.has("breaker.consecutiveFails") && !s.has("breaker.minRequests") && !s.has("breaker.failRatePct")) return s;
      const next = new Set(s);
      next.delete("breaker.consecutiveFails");
      next.delete("breaker.minRequests");
      next.delete("breaker.failRatePct");
      return next;
    });
  }, [cfg.breaker.enabled]);

  // 克隆草稿消费提示（一次性）
  useEffect(() => {
    if (cloneDraft) {
      clearCloneDraft();
      if (cloneTag) toast(`已克隆「${cloneTag}」的配置`);
    }
  }, []); // eslint-disable-line react-hooks/exhaustive-deps

  const refreshPresets = useCallback(() => {
    listPresets()
      .then(async (ps) => {
        setPresets(ps);
        if (ps.length === 0) return;
        // 无选中渠道时自动选第一个。列表接口的 key 是掩码，先取回完整值再一次性写入
        // （不能在 setCfg 更新器里做副作用判定：更新器是延迟执行的）。
        const full = ps[0].id != null ? await getPreset(ps[0].id).catch(() => null) : null;
        setCfg((c) => {
          if (c.presetId != null || c.baseUrl) return c; // 用户已有选择，不覆盖
          const applied = applyPreset(c, ps[0]);
          return full ? { ...applied, apiKey: full.apiKey } : applied;
        });
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    refreshPresets();
    modelHistory().then(setModels).catch(() => {});
    listTemplates().then(setTemplates).catch(() => {});
  }, [refreshPresets]);

  // 防抖预估
  const estTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  useEffect(() => {
    clearTimeout(estTimer.current);
    estTimer.current = setTimeout(() => {
      ipcEstimate(cfg).then(setEst).catch(() => setEst(null));
    }, 350);
    return () => clearTimeout(estTimer.current);
  }, [cfg]);

  const curPreset = presets.find((p) => p.id === cfg.presetId) ?? null;

  function applyPreset(c: TestConfig, p: ChannelPreset): TestConfig {
    return {
      ...c,
      presetId: p.id,
      protocol: p.protocol,
      baseUrl: p.baseUrl,
      apiKey: "", // 运行时后端经 preset 取 or 前端填充？——见 pickPreset
      model: p.defaultModel ?? c.model,
      customHeaders: p.customHeaders,
      requestIdResponseHeader: p.requestIdResponseHeader,
      upstreamRequestIdResponseHeader: p.upstreamRequestIdResponseHeader,
      endpointOverride: p.endpointOverride,
      priceInput: p.priceInput,
      priceOutput: p.priceOutput,
    };
  }

  const pickPreset = async (p: ChannelPreset) => {
    // 列表里的 key 是掩码：取完整值填入运行配置
    try {
      const full = p.id != null ? await getPreset(p.id) : p;
      setCfg((c) => ({ ...applyPreset(c, p), apiKey: full.apiKey }));
      setConn({ state: 0, info: "" });
    } catch (e) {
      toast(String(e));
    }
  };

  const doTestConn = async () => {
    if (conn.state === 1) return;
    setConn({ state: 1, info: "" });
    try {
      const r = await testConnection(cfg);
      if (r.ok) {
        setConn({ state: 2, info: `✓ ${r.httpCode} · ${Math.round(r.latencyMs)}ms` });
      } else {
        setConn({ state: 3, info: `✗ ${r.httpCode ?? "ERR"} · ${Math.round(r.latencyMs)}ms` });
        toast(`连接失败：${r.summary.slice(0, 120)}`);
      }
    } catch (e) {
      setConn({ state: 3, info: "✗ 失败" });
      toast(String(e));
    }
  };

  const onExtraJson = (text: string) => {
    setExtraJson(text);
    if (!text.trim()) {
      setExtraJsonBad(false);
      patch({ extraBody: null });
      return;
    }
    try {
      const v = JSON.parse(text);
      if (typeof v !== "object" || v == null || Array.isArray(v)) throw new Error("需为 JSON 对象");
      setExtraJsonBad(false);
      patch({ extraBody: v as Record<string, unknown> });
    } catch {
      setExtraJsonBad(true);
    }
  };

  // 开始禁用原因
  const blockReason = useMemo(() => {
    if (!cfg.baseUrl.trim()) return "未配置渠道 baseUrl";
    if (!cfg.model.trim()) return "模型名为空";
    if (cfg.mode === "fixedN" && !cfg.totalRequests) return "总请求数未设置";
    if (cfg.mode === "duration" && !cfg.durationSecs) return "持续时长未设置";
    if (cfg.mode === "rpmTarget" && !cfg.rpmTarget) return "RPM 达标模式需要设置期望 RPM";
    if (cfg.mode === "rpmTarget" && !cfg.totalRequests && !cfg.durationSecs)
      return "RPM 达标模式需要 N 或时长其一";
    if (extraJsonBad) return "扩展 JSON 不是合法对象";
    if (cfg.promptSource.kind === "rotate" && !rotateText.trim()) return "轮换 prompt 列表为空";
    if (blankFields.size > 0) {
      const names = [...blankFields].map((k) => BLANK_FIELD_LABELS[k] ?? k).join("、");
      return `以下输入框未填写数字：${names}`;
    }
    return null;
  }, [cfg, extraJsonBad, rotateText, blankFields]);

  const saveAsTemplate = async () => {
    const name = window.prompt("模板名称（整套测试配置将被保存，Key 不入模板）：");
    if (!name?.trim()) return;
    try {
      await saveTemplate({ id: null, name: name.trim(), config: cfg, createdAt: null });
      toast(`模板「${name.trim()}」已保存`);
      listTemplates().then(setTemplates).catch(() => {});
    } catch (e) {
      toast(String(e));
    }
  };

  const loadTemplate = (t: ConfigTemplate) => {
    // 模板不含 Key：保留当前渠道 Key
    setCfg((c) => ({ ...t.config, apiKey: c.apiKey }));
    setExtraJson(t.config.extraBody ? JSON.stringify(t.config.extraBody, null, 2) : "");
    setRotateText(t.config.promptSource.kind === "rotate" ? t.config.promptSource.items.join("\n") : "");
    setTplOpen(false);
    toast(`已载入模板「${t.name}」`);
  };

  const promptKind = cfg.promptSource.kind;
  const setPromptSource = (ps: PromptSource) => patch({ promptSource: ps });

  const advSummary = useMemo(() => {
    const parts: string[] = [];
    if (cfg.temperature != null) parts.push(`temp ${cfg.temperature}`);
    if (cfg.warmupRequests > 0) parts.push(`预热 ${cfg.warmupRequests}`);
    parts.push(cfg.retry.enabled ? `重试×${cfg.retry.maxRetries}` : "不重试");
    if (cfg.proxy) parts.push(`${cfg.proxy.split(":")[0]} 代理`);
    return parts.join(" · ");
  }, [cfg]);

  return (
    <div style={{ padding: "28px 34px 24px", display: "flex", flexDirection: "column", gap: 16, minHeight: "100%" }}>
      <PageHeader
        eyebrow="NEW BENCHMARK"
        title="新建测试"
        actions={
          <>
            <GhostButton small onClick={() => { go("history"); toast("在历史列表中点「克隆」即可带回配置"); }}>
              从历史克隆
            </GhostButton>
            <div style={{ position: "relative" }}>
              <GhostButton small onClick={() => setTplOpen(!tplOpen)}>载入模板</GhostButton>
              {tplOpen && (
                <>
                  <div onClick={() => setTplOpen(false)} style={{ position: "fixed", inset: 0, zIndex: 39 }} />
                  <div style={{ position: "absolute", top: 36, right: 0, width: 240, background: "var(--modalBg)", border: "1px solid var(--glassBorder2)", borderRadius: 12, boxShadow: "0 18px 44px -12px rgba(16,17,32,.45)", padding: 5, zIndex: 40, display: "flex", flexDirection: "column", gap: 2 }}>
                    {templates.length === 0 && <span style={{ padding: "10px 12px", fontSize: 12, color: "var(--mut)" }}>暂无模板</span>}
                    {templates.map((t) => (
                      <div key={t.id} onClick={() => loadTemplate(t)} style={{ padding: "8px 10px", borderRadius: 8, fontSize: 12.5, fontWeight: 600, color: "var(--ink)", cursor: "pointer" }}>
                        {t.name}
                        <span style={{ fontSize: 10.5, color: "var(--mut)", marginLeft: 8 }}>{t.createdAt?.slice(0, 10)}</span>
                      </div>
                    ))}
                    <div onClick={saveAsTemplate} style={{ padding: "8px 10px", borderRadius: 8, fontSize: 12, fontWeight: 700, color: "var(--acc)", cursor: "pointer", borderTop: "1px solid var(--dim)" }}>
                      ＋ 当前配置存为模板
                    </div>
                  </div>
                </>
              )}
            </div>
          </>
        }
      />

      <div style={{ display: "flex", gap: 16, flex: 1, alignItems: "flex-start" }}>
        {/* ============ 左列 ============ */}
        <div style={{ flex: 1, display: "flex", flexDirection: "column", gap: 14 }}>
          {/* --- 渠道与模型 --- */}
          <GlassCard style={{ position: "relative", zIndex: 30 }}>
            <div style={{ display: "flex", alignItems: "center", gap: 9 }}>
              <h2 style={{ margin: 0, fontSize: 13.5, fontWeight: 700, color: "var(--ink)" }}>渠道与模型</h2>
              <span style={{ marginLeft: "auto", fontFamily: mono, fontSize: 11, color: conn.state === 3 ? "var(--bad)" : "var(--acc)" }}>
                {conn.info}
              </span>
              <button
                onClick={() => setChModal(true)}
                style={{ font: "inherit", fontSize: 11.5, fontWeight: 700, padding: "5px 12px", borderRadius: 14, border: "1px solid rgba(var(--accDT),.3)", background: "rgba(var(--accT),.14)", color: "var(--acc)", display: "flex", alignItems: "center", gap: 5 }}
              >
                <span style={{ fontSize: 13, lineHeight: 1 }}>＋</span>添加渠道
              </button>
              <GhostButton small onClick={() => go("channels")}>管理</GhostButton>
            </div>
            <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr auto", gap: 12, alignItems: "end" }}>
              <div style={{ display: "flex", flexDirection: "column", gap: 5, fontSize: 11.5, fontWeight: 600, color: "var(--sub)" }}>
                渠道预设
                <Dropdown
                  display={curPreset ? `${curPreset.name} · ${curPreset.protocol}` : cfg.baseUrl ? "（临时渠道）" : "选择渠道预设…"}
                  items={presets.map((p) => ({
                    key: p.id ?? p.name,
                    label: `${p.name} · ${p.protocol}`,
                    active: p.id === cfg.presetId,
                    onPick: () => void pickPreset(p),
                  }))}
                />
              </div>
              <label style={{ display: "flex", flexDirection: "column", gap: 5, fontSize: 11.5, fontWeight: 600, color: "var(--sub)" }}>
                模型（自由输入）
                <input
                  value={cfg.model}
                  onChange={(e) => patch({ model: e.target.value })}
                  list="sb-model-history"
                  autoCapitalize="off"
                  autoCorrect="off"
                  spellCheck={false}
                  style={{ height: 37, padding: "0 12px", border: "1px solid var(--glassBorder2)", borderRadius: 11, background: "var(--inputBg)", fontFamily: mono, fontSize: 12.5, color: "var(--ink)", boxShadow: "0 1px 4px rgba(24,26,44,.06)" }}
                />
                <datalist id="sb-model-history">
                  {models.map((m) => <option key={m} value={m} />)}
                </datalist>
              </label>
              <button
                onClick={doTestConn}
                style={{ font: "inherit", fontSize: 12, fontWeight: 600, height: 37, padding: "0 14px", borderRadius: 11, border: "1px solid var(--glassBorder2)", background: "var(--inputBg)", color: "var(--acc)", boxShadow: "0 1px 4px rgba(24,26,44,.06)", whiteSpace: "nowrap" }}
              >
                {conn.state === 1 ? "测试中…" : "测试连接"}
              </button>
            </div>
            <span style={{ fontFamily: mono, fontSize: 11, color: "var(--mut)" }}>
              {maskUrl(cfg.baseUrl)} · {maskKey(cfg.apiKey)}
            </span>
          </GlassCard>

          {/* --- 负载策略 --- */}
          <GlassCard style={{ gap: 14 }}>
            <div style={{ display: "flex", alignItems: "center", gap: 14, flexWrap: "wrap" }}>
              <h2 style={{ margin: 0, fontSize: 13.5, fontWeight: 700, color: "var(--ink)" }}>负载策略</h2>
              <Segmented<LoadMode>
                options={[
                  { value: "fixedN", label: "固定请求数" },
                  { value: "duration", label: "固定时长" },
                  { value: "rpmTarget", label: "RPM 达标" },
                ]}
                value={cfg.mode}
                onChange={(mode) => patch({ mode })}
              />
            </div>
            <div style={{ display: "grid", gridTemplateColumns: "repeat(4,1fr)", gap: 10 }}>
              <NumField
                label="总请求数 N"
                value={cfg.totalRequests}
                onChange={(v) => patch({ totalRequests: v })}
                step={50}
                min={1}
                max={100000}
                disabled={cfg.mode === "duration"}
                placeholder={cfg.mode === "rpmTarget" ? "可选" : undefined}
              />
              <NumField
                label="最大并发"
                value={cfg.concurrency}
                onChange={(v) => { if (v != null) patch({ concurrency: v }); }}
                onBlankChange={(b) => markBlank("concurrency", b)}
                step={5}
                min={1}
                max={2000}
              />
              <NumField
                label="期望 RPM"
                value={cfg.rpmTarget}
                onChange={(v) => patch({ rpmTarget: v })}
                dashed={cfg.mode !== "rpmTarget"}
                step={50}
                min={1}
                max={100000}
                placeholder="未限速"
              />
              <NumField
                label="max_tokens"
                value={cfg.maxTokens}
                onChange={(v) => { if (v != null) patch({ maxTokens: v }); }}
                onBlankChange={(b) => markBlank("maxTokens", b)}
                step={128}
                min={1}
                max={65536}
              />
            </div>
            {cfg.mode !== "fixedN" && (
              <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                <div style={{ width: 220 }}>
                  <NumField label="持续时长（秒）" value={cfg.durationSecs} onChange={(v) => patch({ durationSecs: v })} step={30} min={10} max={86400} placeholder="必填" />
                </div>
                {[["60s", 60], ["5min", 300], ["30min", 1800], ["1h", 3600]].map(([label, v]) => (
                  <span
                    key={label as string}
                    onClick={() => patch({ durationSecs: v as number })}
                    style={{ padding: "4px 11px", borderRadius: 12, background: cfg.durationSecs === v ? "rgba(var(--accT),.16)" : "var(--dim)", color: cfg.durationSecs === v ? "var(--acc)" : "var(--sub2)", fontSize: 12, cursor: "pointer", fontWeight: cfg.durationSecs === v ? 700 : 400 }}
                  >
                    {label}
                  </span>
                ))}
              </div>
            )}
            <div style={{ display: "grid", gridTemplateColumns: "1.5fr 1fr", gap: 16, alignItems: "center" }}>
              <div style={{ display: "flex", flexDirection: "column", gap: 7 }}>
                <div style={{ display: "flex", justifyContent: "space-between", fontSize: 11, fontWeight: 600 }}>
                  <span style={{ color: "var(--sub)" }}>流式请求占比</span>
                  <span style={{ fontFamily: mono, color: "var(--acc)" }}>{cfg.streamPct}% stream</span>
                </div>
                <input
                  type="range"
                  min={0}
                  max={100}
                  step={5}
                  value={cfg.streamPct}
                  onChange={(e) => patch({ streamPct: Number(e.target.value) })}
                  style={{ width: "100%", accentColor: "var(--acc)", height: 20 }}
                />
              </div>
              <div style={{ display: "flex", gap: 8, alignItems: "center", fontFamily: mono, fontSize: 11.5, color: "var(--sub)" }}>
                <span>timeout</span>
                <IntInput
                  value={cfg.timeoutSecs}
                  onChange={(v) => { if (v != null) patch({ timeoutSecs: v }); }}
                  onBlankChange={(b) => markBlank("timeoutSecs", b)}
                  min={1}
                  style={{ ...smallInput, width: 58, textAlign: "center" }}
                />
                <span>s · 首包</span>
                <IntInput
                  value={cfg.firstTokenTimeoutSecs}
                  onChange={(v) => { if (v != null) patch({ firstTokenTimeoutSecs: v }); }}
                  onBlankChange={(b) => markBlank("firstTokenTimeoutSecs", b)}
                  min={1}
                  style={{ ...smallInput, width: 50, textAlign: "center" }}
                />
                <span>s</span>
              </div>
            </div>
          </GlassCard>

          {/* --- Prompt 来源（PRD FR-2，原型未画，按同卡片语言补全） --- */}
          <GlassCard>
            <div style={{ display: "flex", alignItems: "center", gap: 14, flexWrap: "wrap" }}>
              <h2 style={{ margin: 0, fontSize: 13.5, fontWeight: 700, color: "var(--ink)" }}>Prompt 来源</h2>
              <Segmented
                small
                options={[
                  { value: "builtin", label: "内置默认" },
                  { value: "single", label: "自定义单条" },
                  { value: "rotate", label: "多条轮换" },
                  { value: "randomLength", label: "随机长度" },
                ]}
                value={promptKind}
                onChange={(k) => {
                  if (k === "builtin") setPromptSource({ kind: "builtin" });
                  else if (k === "single") setPromptSource({ kind: "single", text: "" });
                  else if (k === "rotate") setPromptSource({ kind: "rotate", items: rotateText.split("\n").filter((s) => s.trim()) });
                  else setPromptSource({ kind: "randomLength", minTokens: 100, maxTokens: 300 });
                }}
              />
            </div>
            {promptKind === "builtin" && (
              <span style={{ fontSize: 11.5, color: "var(--mut)" }}>
                使用内置默认 prompt（约 300 字流式输出说明文），适合快速验收。
              </span>
            )}
            {promptKind === "single" && cfg.promptSource.kind === "single" && (
              <textarea
                value={cfg.promptSource.text}
                onChange={(e) => setPromptSource({ kind: "single", text: e.target.value })}
                placeholder="每个请求都发送这一条 prompt"
                autoCapitalize="off"
                autoCorrect="off"
                spellCheck={false}
                style={{ minHeight: 64, padding: "9px 12px", border: "1px solid var(--fieldBorder)", borderRadius: 10, background: "var(--fieldBg)", fontFamily: "inherit", fontSize: 12.5, color: "var(--ink)", resize: "vertical" }}
              />
            )}
            {promptKind === "rotate" && (
              <>
                <textarea
                  value={rotateText}
                  onChange={(e) => {
                    setRotateText(e.target.value);
                    setPromptSource({ kind: "rotate", items: e.target.value.split("\n").filter((s) => s.trim()) });
                  }}
                  placeholder={"每行一条 prompt，请求随机轮换\n例：介绍一下量子计算\n例：写一首关于秋天的诗"}
                  autoCapitalize="off"
                  autoCorrect="off"
                  spellCheck={false}
                  style={{ minHeight: 88, padding: "9px 12px", border: "1px solid var(--fieldBorder)", borderRadius: 10, background: "var(--fieldBg)", fontFamily: "inherit", fontSize: 12.5, color: "var(--ink)", resize: "vertical" }}
                />
                <span style={{ fontSize: 11, color: "var(--mut)" }}>
                  共 {rotateText.split("\n").filter((s) => s.trim()).length} 条 · 每个请求随机取一条
                </span>
              </>
            )}
            {promptKind === "randomLength" && cfg.promptSource.kind === "randomLength" && (
              <div style={{ display: "flex", gap: 10, alignItems: "center" }}>
                <div style={{ width: 170 }}>
                  <NumField label="最小 prompt tokens" value={cfg.promptSource.minTokens} onChange={(v) => setPromptSource({ kind: "randomLength", minTokens: v ?? 10, maxTokens: (cfg.promptSource as { maxTokens: number }).maxTokens })} step={50} min={10} max={100000} />
                </div>
                <div style={{ width: 170 }}>
                  <NumField label="最大 prompt tokens" value={cfg.promptSource.maxTokens} onChange={(v) => setPromptSource({ kind: "randomLength", minTokens: (cfg.promptSource as { minTokens: number }).minTokens, maxTokens: v ?? 10 })} step={50} min={10} max={100000} />
                </div>
                <span style={{ fontSize: 11, color: "var(--mut)", flex: 1 }}>
                  每请求生成不同内容的随机 prompt，防上游缓存命中
                </span>
              </div>
            )}
          </GlassCard>

          {/* --- 高级配置（可编辑，PRD FR-2.A 全集） --- */}
          <GlassCard pad="13px 20px" style={{ gap: 0 }}>
            <div onClick={() => setAdvOpen(!advOpen)} style={{ display: "flex", alignItems: "center", gap: 12, cursor: "pointer" }}>
              <h2 style={{ margin: 0, fontSize: 13.5, fontWeight: 700, color: "var(--ink)" }}>高级配置</h2>
              <span style={{ fontSize: 11.5, color: "var(--mut)" }}>{advSummary}</span>
              {cfg.breaker.enabled && (
                <span style={{ marginLeft: "auto", fontSize: 11, fontWeight: 600, color: "var(--acc)", background: "rgba(var(--accT),.14)", padding: "4px 10px", borderRadius: 12 }}>
                  熔断已开启
                </span>
              )}
              <span style={{ color: "var(--mut)", marginLeft: cfg.breaker.enabled ? 0 : "auto" }}>{advOpen ? "▴" : "▾"}</span>
            </div>
            {advOpen && (
              <div style={{ display: "flex", flexDirection: "column", gap: 12, paddingTop: 14 }}>
                <div style={{ display: "grid", gridTemplateColumns: "repeat(4,1fr)", gap: 10 }}>
                  <DecimalField
                    label="temperature"
                    value={cfg.temperature}
                    onChange={(v) => patch({ temperature: v })}
                    placeholder="默认"
                    labelStyle={{ fontWeight: 600, fontSize: 11 }}
                    inputStyle={smallInput}
                  />
                  <DecimalField
                    label="top_p"
                    value={cfg.topP}
                    onChange={(v) => patch({ topP: v })}
                    placeholder="默认"
                    labelStyle={{ fontWeight: 600, fontSize: 11 }}
                    inputStyle={smallInput}
                  />
                  <Field label="预热请求数（不计统计）" style={{ fontWeight: 600, fontSize: 11 }}>
                    <IntInput
                      value={cfg.warmupRequests}
                      onChange={(v) => { if (v != null) patch({ warmupRequests: v }); }}
                      onBlankChange={(b) => markBlank("warmupRequests", b)}
                      min={0}
                      style={smallInput}
                    />
                  </Field>
                  <Field label="请求间抖动 ±ms" style={{ fontWeight: 600, fontSize: 11 }}>
                    <input value={cfg.jitterMs ?? ""} placeholder="无" onChange={(e) => { const t = e.target.value.trim(); const n = Number(t); patch({ jitterMs: t === "" || !Number.isFinite(n) ? null : Math.max(0, Math.round(n)) }); }} style={smallInput} />
                  </Field>
                </div>

                <Field label="system prompt" style={{ fontWeight: 600, fontSize: 11 }}>
                  <input
                    value={cfg.systemPrompt ?? ""}
                    placeholder="选填，透传系统提示词"
                    onChange={(e) => patch({ systemPrompt: e.target.value || null })}
                    autoCapitalize="off"
                    autoCorrect="off"
                    spellCheck={false}
                    style={{ ...fieldStyle, height: 32, fontSize: 12 }}
                  />
                </Field>

                {/* 重试 / 熔断 / 上限 */}
                <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 10 }}>
                  <div style={{ background: "var(--inputBg)", border: "1px solid var(--glassBorder2)", borderRadius: 12, padding: "10px 12px", display: "flex", flexDirection: "column", gap: 8 }}>
                    <label style={{ display: "flex", alignItems: "center", gap: 8, fontSize: 11.5, fontWeight: 700, color: "var(--sub2)", cursor: "pointer" }}>
                      <input type="checkbox" checked={cfg.retry.enabled} onChange={(e) => patch({ retry: { ...cfg.retry, enabled: e.target.checked } })} style={{ accentColor: "var(--acc)" }} />
                      失败重试
                      <span style={{ fontWeight: 400, color: "var(--mut)", fontSize: 10.5 }}>默认关闭——压测应暴露真实失败率</span>
                    </label>
                    {cfg.retry.enabled && (
                      <div style={{ display: "flex", gap: 8, alignItems: "center", fontSize: 11, color: "var(--sub)" }}>
                        次数
                        <IntInput
                          value={cfg.retry.maxRetries}
                          onChange={(v) => { if (v != null) patch({ retry: { ...cfg.retry, maxRetries: v } }); }}
                          onBlankChange={(b) => markBlank("retry.maxRetries", b)}
                          min={0}
                          style={{ ...smallInput, width: 52, height: 28, textAlign: "center" }}
                        />
                        退避
                        <IntInput
                          value={cfg.retry.backoffMs}
                          onChange={(v) => { if (v != null) patch({ retry: { ...cfg.retry, backoffMs: v } }); }}
                          onBlankChange={(b) => markBlank("retry.backoffMs", b)}
                          min={0}
                          style={{ ...smallInput, width: 68, height: 28, textAlign: "center" }}
                        />
                        ms
                      </div>
                    )}
                  </div>
                  <div style={{ background: "var(--inputBg)", border: "1px solid var(--glassBorder2)", borderRadius: 12, padding: "10px 12px", display: "flex", flexDirection: "column", gap: 8 }}>
                    <label style={{ display: "flex", alignItems: "center", gap: 8, fontSize: 11.5, fontWeight: 700, color: "var(--sub2)", cursor: "pointer" }}>
                      <input type="checkbox" checked={cfg.breaker.enabled} onChange={(e) => patch({ breaker: { ...cfg.breaker, enabled: e.target.checked } })} style={{ accentColor: "var(--acc)" }} />
                      失败熔断
                      <span style={{ fontWeight: 400, color: "var(--mut)", fontSize: 10.5 }}>防烧钱</span>
                    </label>
                    {cfg.breaker.enabled && (
                      <div style={{ display: "flex", gap: 6, alignItems: "center", fontSize: 11, color: "var(--sub)", flexWrap: "wrap" }}>
                        连续失败≥
                        <IntInput
                          value={cfg.breaker.consecutiveFails}
                          onChange={(v) => { if (v != null) patch({ breaker: { ...cfg.breaker, consecutiveFails: v } }); }}
                          onBlankChange={(b) => markBlank("breaker.consecutiveFails", b)}
                          min={1}
                          style={{ ...smallInput, width: 48, height: 28, textAlign: "center" }}
                        />
                        或失败率≥
                        <DecimalInput
                          value={cfg.breaker.failRatePct}
                          onChange={(v) => { if (v != null) patch({ breaker: { ...cfg.breaker, failRatePct: Math.max(1, v) } }); }}
                          onBlankChange={(b) => markBlank("breaker.failRatePct", b)}
                          style={{ ...smallInput, width: 48, height: 28, textAlign: "center" }}
                        />
                        %（样本≥
                        <IntInput
                          value={cfg.breaker.minRequests}
                          onChange={(v) => { if (v != null) patch({ breaker: { ...cfg.breaker, minRequests: v } }); }}
                          onBlankChange={(b) => markBlank("breaker.minRequests", b)}
                          min={1}
                          style={{ ...smallInput, width: 48, height: 28, textAlign: "center" }}
                        />
                        ）
                      </div>
                    )}
                  </div>
                </div>

                <div style={{ display: "grid", gridTemplateColumns: "repeat(4,1fr)", gap: 10 }}>
                  <Field label="token 上限（输出累计）" style={{ fontWeight: 600, fontSize: 11 }}>
                    <input value={cfg.tokenCap ?? ""} placeholder="无上限" onChange={(e) => { const t = e.target.value.trim(); const n = Number(t); patch({ tokenCap: t === "" || !Number.isFinite(n) ? null : Math.max(1, Math.round(n)) }); }} style={smallInput} />
                  </Field>
                  <DecimalField
                    label="花费上限 ¥（需单价）"
                    value={cfg.costCap}
                    onChange={(v) => patch({ costCap: v })}
                    placeholder="无上限"
                    labelStyle={{ fontWeight: 600, fontSize: 11 }}
                    inputStyle={smallInput}
                  />
                  <Field label="HTTP 代理" style={{ fontWeight: 600, fontSize: 11 }}>
                    <input
                      value={cfg.proxy ?? ""}
                      placeholder="socks5://127.0.0.1:1080"
                      onChange={(e) => patch({ proxy: e.target.value.trim() || null })}
                      autoCapitalize="off"
                      autoCorrect="off"
                      spellCheck={false}
                      style={smallInput}
                    />
                  </Field>
                  <Field label="HTTP 版本 / 连接" style={{ fontWeight: 600, fontSize: 11 }}>
                    <div style={{ display: "flex", gap: 6, alignItems: "center" }}>
                      <Segmented
                        small
                        options={[
                          { value: "auto", label: "自动" },
                          { value: "http1Only", label: "1.1" },
                          { value: "http2Only", label: "h2" },
                        ]}
                        value={cfg.httpVersion}
                        onChange={(v) => patch({ httpVersion: v })}
                      />
                      <label style={{ display: "flex", alignItems: "center", gap: 4, fontSize: 10.5, color: "var(--sub)", cursor: "pointer", whiteSpace: "nowrap" }}>
                        <input type="checkbox" checked={cfg.connectionReuse} onChange={(e) => patch({ connectionReuse: e.target.checked })} style={{ accentColor: "var(--acc)" }} />
                        复用连接
                      </label>
                    </div>
                  </Field>
                </div>

                <Field label={<span>扩展 JSON（合并进请求体顶层：思考/推理参数等）{extraJsonBad && <b style={{ color: "var(--bad)", marginLeft: 8 }}>JSON 不合法</b>}</span>} style={{ fontWeight: 600, fontSize: 11 }}>
                  <textarea
                    value={extraJson}
                    onChange={(e) => onExtraJson(e.target.value)}
                    placeholder='{"reasoning_effort": "low"}'
                    autoCapitalize="off"
                    autoCorrect="off"
                    spellCheck={false}
                    style={{ minHeight: 56, padding: "9px 12px", border: `1px solid ${extraJsonBad ? "var(--bad)" : "var(--fieldBorder)"}`, borderRadius: 10, background: "var(--fieldBg)", fontFamily: mono, fontSize: 12, color: "var(--ink)", resize: "vertical" }}
                  />
                </Field>
              </div>
            )}
          </GlassCard>
        </div>

        {/* ============ 右列 ESTIMATE ============ */}
        <aside style={{ width: 262, flex: "none", display: "flex", flexDirection: "column", gap: 12, position: "sticky", top: 0 }}>
          <div style={{ position: "relative", overflow: "hidden", background: "var(--glass3)", backdropFilter: "blur(24px)", border: "1px solid var(--glassBorder2)", borderRadius: 20, padding: 20, display: "flex", flexDirection: "column", gap: 13, color: "var(--ink)", boxShadow: "inset 0 1px 0 var(--hl), 0 16px 36px -16px rgba(24,26,44,.25)" }}>
            <div style={{ position: "absolute", inset: 0, background: "var(--sheen)", pointerEvents: "none" }} />
            <span style={{ fontFamily: mono, fontSize: 10.5, letterSpacing: 2.5, color: "var(--acc)" }}>ESTIMATE</span>
            <div style={{ display: "flex", flexDirection: "column", gap: 2 }}>
              <span style={{ fontFamily: mono, fontSize: 32, fontWeight: 700, color: "var(--acc)", lineHeight: 1 }}>
                {est?.estCost != null ? `¥${est.estCost.toFixed(2)}` : "—"}
              </span>
              <span style={{ fontSize: 11.5, color: "var(--sub)" }}>
                参考费用{est?.estCost == null && "（渠道未填单价）"}
              </span>
            </div>
            <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 9, fontSize: 12 }}>
              {[
                [est ? fmtK(est.requests) : "—", "投放请求"],
                [est ? fmtK(est.estCompletionTokens) : "—", "out tokens"],
                [est ? `${fmtK(est.streamCount)} / ${fmtK(est.nonStreamCount)}` : "—", "流式/非流式"],
                [est ? `~${Math.max(1, Math.round(est.estMinutes))}min` : "—", "预计时长"],
              ].map(([v, k]) => (
                <span key={k as string} style={{ display: "flex", flexDirection: "column" }}>
                  <b style={{ fontFamily: mono, fontSize: 15, color: "var(--ink)" }}>{v}</b>
                  <span style={{ color: "var(--sub)", fontSize: 10.5 }}>{k}</span>
                </span>
              ))}
            </div>
            <div style={{ borderTop: "1px solid rgba(var(--accDT),.18)", paddingTop: 10, fontSize: 11, color: "var(--sub)", lineHeight: 1.6 }}>
              {cfg.breaker.enabled && <>⛨ 失败率 ≥ {cfg.breaker.failRatePct}% 熔断<br /></>}
              {cfg.tokenCap != null && <>⛨ token 上限 {fmtK(cfg.tokenCap)} 停止<br /></>}
              {cfg.costCap != null && <>⛨ 花费上限 ¥{cfg.costCap} 停止<br /></>}
              {!cfg.breaker.enabled && cfg.tokenCap == null && cfg.costCap == null && "⚠ 无熔断与上限保护"}
            </div>
          </div>
          <GradientButton big disabled={blockReason != null} title={blockReason ?? undefined} onClick={() => setTagModal(true)}>
            开始测试 →
          </GradientButton>
          <span style={{ fontSize: 11, color: blockReason ? "var(--warn2)" : "var(--sub)", textAlign: "center" }}>
            {blockReason ?? "开始前将强制标注 channel_tag"}
          </span>
        </aside>
      </div>

      {chModal && (
        <ChannelModal
          preset={null}
          onClose={() => setChModal(false)}
          onSaved={() => {
            setChModal(false);
            refreshPresets();
          }}
        />
      )}
      {tagModal && (
        <TagModal config={cfg} estimate={est} defaultTag={curPreset?.name ?? ""} onClose={() => setTagModal(false)} />
      )}
    </div>
  );
}
