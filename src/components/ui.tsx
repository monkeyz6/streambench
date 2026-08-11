// 公共组件库 —— 视觉细节对齐原型（玻璃拟态卡片 / mono 数字 / 橙色点缀）。
// 全部内联 style + theme.css 变量。
import { ChangeEvent, CSSProperties, ReactNode, useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";

export const mono = "'JetBrains Mono', ui-monospace, monospace";

// ---------------------------------------------------------------------------
// 玻璃卡片容器（原型 section 样式）
// ---------------------------------------------------------------------------
export function GlassCard(props: {
  children: ReactNode;
  style?: CSSProperties;
  pad?: string;
}) {
  return (
    <section
      style={{
        background: "var(--glass)",
        backdropFilter: "blur(24px)",
        border: "1px solid var(--glassBorder)",
        borderRadius: 18,
        padding: props.pad ?? "18px 20px",
        display: "flex",
        flexDirection: "column",
        gap: 12,
        boxShadow: "inset 0 1px 0 var(--hl), 0 12px 32px -14px rgba(24,26,44,.2)",
        ...props.style,
      }}
    >
      {props.children}
    </section>
  );
}

// ---------------------------------------------------------------------------
// 页头（mono 眉题 + 28px 标题 + 右侧 actions）
// ---------------------------------------------------------------------------
export function PageHeader(props: { eyebrow: string; title: ReactNode; actions?: ReactNode; sub?: ReactNode }) {
  return (
    <div style={{ display: "flex", alignItems: "flex-end", justifyContent: "space-between" }}>
      <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
        <span style={{ fontFamily: mono, fontSize: 10.5, letterSpacing: 3, color: "var(--acc)" }}>
          {props.eyebrow}
        </span>
        <h1 style={{ margin: 0, fontSize: 28, fontWeight: 700, color: "var(--ink)", letterSpacing: -0.4 }}>
          {props.title}
        </h1>
        {props.sub}
      </div>
      {props.actions && <div style={{ display: "flex", gap: 8, alignItems: "center" }}>{props.actions}</div>}
    </div>
  );
}

// ---------------------------------------------------------------------------
// 统计卡（监控/报告页 6 宫格）
// ---------------------------------------------------------------------------
export function StatCard(props: { label: string; value: ReactNode; color?: string; note?: ReactNode; valueSize?: number }) {
  return (
    <div
      style={{
        background: "var(--glass)",
        backdropFilter: "blur(24px)",
        border: "1px solid var(--glassBorder)",
        borderRadius: 14,
        padding: "12px 14px",
        display: "flex",
        flexDirection: "column",
        gap: 2,
        boxShadow: "inset 0 1px 0 var(--hl)",
      }}
    >
      <span style={{ fontSize: 10.5, fontWeight: 600, color: "var(--sub)" }}>{props.label}</span>
      <span
        style={{
          fontFamily: mono,
          fontSize: props.valueSize ?? 21,
          fontWeight: 700,
          color: props.color ?? "var(--ink)",
        }}
      >
        {props.value}
      </span>
      {props.note && <span style={{ fontSize: 10, color: "var(--mut)" }}>{props.note}</span>}
    </div>
  );
}

// ---------------------------------------------------------------------------
// 分段选择（原型 segBase/segAct）
// ---------------------------------------------------------------------------
export function Segmented<T extends string | number>(props: {
  options: { value: T; label: string }[];
  value: T;
  onChange: (v: T) => void;
  small?: boolean;
}) {
  return (
    <div
      style={{
        display: "inline-flex",
        gap: 3,
        background: "var(--dim)",
        borderRadius: 11,
        padding: 3,
        fontSize: props.small ? 11.5 : 12,
        fontWeight: 600,
        width: "fit-content",
      }}
    >
      {props.options.map((o) => {
        const act = o.value === props.value;
        return (
          <span
            key={String(o.value)}
            onClick={() => props.onChange(o.value)}
            style={{
              padding: props.small ? "4px 10px" : "6px 14px",
              borderRadius: 9,
              color: act ? "var(--acc)" : "var(--sub)",
              cursor: "pointer",
              userSelect: "none",
              background: act ? "var(--segAct)" : "transparent",
              boxShadow: act ? "0 2px 6px rgba(24,26,44,.12)" : "none",
              fontWeight: act ? 700 : 600,
              whiteSpace: "nowrap",
            }}
          >
            {o.label}
          </span>
        );
      })}
    </div>
  );
}

// ---------------------------------------------------------------------------
// 数字卡片输入（原型带 ▲▼ 步进）
// ---------------------------------------------------------------------------
export function NumField(props: {
  label: string;
  value: number | null;
  onChange: (v: number | null) => void;
  step?: number;
  min?: number;
  max?: number;
  placeholder?: string;
  dashed?: boolean;
  disabled?: boolean;
  /** 输入框当前是否被清空（编辑中间态）；用于上层做提交前校验，而非每次按键都钳回默认值 */
  onBlankChange?: (blank: boolean) => void;
}) {
  const { step = 1, min = 0, max = Number.MAX_SAFE_INTEGER } = props;
  const clamp = (v: number) => Math.max(min, Math.min(max, v));
  const { text, handleChange } = useIntBuffer(props.value, props.onChange, { min, max });
  const onBlankChange = props.onBlankChange;
  useEffect(() => {
    onBlankChange?.(text.trim() === "");
  }, [text, onBlankChange]);
  const bump = (d: number) => {
    if (props.disabled) return;
    props.onChange(clamp((props.value ?? min) + d * step));
  };
  const arrowStyle: CSSProperties = {
    width: 22,
    height: 16,
    padding: 0,
    border: "1px solid var(--fieldBorder)",
    borderRadius: 5,
    background: "var(--glass2)",
    color: "var(--sub)",
    fontSize: 8,
    lineHeight: 1,
    display: "flex",
    alignItems: "center",
    justifyContent: "center",
  };
  return (
    <label
      style={{
        position: "relative",
        display: "flex",
        flexDirection: "column",
        gap: 2,
        background: props.dashed ? "var(--dimBg)" : "var(--inputBg)",
        border: props.dashed ? "1px dashed var(--dashBorder)" : "1px solid var(--glassBorder2)",
        borderRadius: 12,
        padding: "10px 12px",
        boxShadow: props.dashed ? "none" : "0 1px 4px rgba(24,26,44,.06)",
        opacity: props.disabled ? 0.45 : 1,
      }}
    >
      <span style={{ fontSize: 10.5, fontWeight: 600, color: "var(--sub)" }}>{props.label}</span>
      <input
        type="text"
        inputMode="numeric"
        disabled={props.disabled}
        value={text}
        placeholder={props.placeholder}
        onChange={handleChange}
        style={{
          border: "none",
          background: "transparent",
          fontFamily: mono,
          fontSize: 22,
          fontWeight: 700,
          color: "var(--ink)",
          width: "100%",
          padding: 0,
          paddingRight: 26,
        }}
      />
      {!props.dashed && (
        <span
          style={{
            position: "absolute",
            right: 9,
            top: "50%",
            transform: "translateY(-50%)",
            display: "flex",
            flexDirection: "column",
            gap: 3,
          }}
        >
          <button type="button" onClick={() => bump(1)} style={arrowStyle}>
            ▲
          </button>
          <button type="button" onClick={() => bump(-1)} style={arrowStyle}>
            ▼
          </button>
        </span>
      )}
    </label>
  );
}

// ---------------------------------------------------------------------------
// 下拉选择（原型渠道下拉：触发器 + 全屏遮罩 + 浮层）
// ---------------------------------------------------------------------------
export function Dropdown(props: {
  display: ReactNode;
  items: { key: string | number; label: ReactNode; active?: boolean; onPick: () => void }[];
  width?: number | string;
  disabled?: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [anchor, setAnchor] = useState<{ top: number; left: number; width: number } | null>(null);
  const triggerRef = useRef<HTMLDivElement>(null);
  // GlassCard 使用 backdrop-filter，会创建新的堆叠上下文；历史列表卡片因此可能盖住
  // 筛选下拉菜单。菜单改为 portal 到 .sb-root，并以视口坐标定位，避免受兄弟卡片层级影响。
  const portalTarget = document.querySelector(".sb-root") ?? document.body;

  const toggle = () => {
    if (props.disabled) return;
    if (open) {
      setOpen(false);
      return;
    }
    const rect = triggerRef.current?.getBoundingClientRect();
    if (!rect) return;
    setAnchor({ top: rect.bottom + 5, left: rect.left, width: rect.width });
    setOpen(true);
  };

  useEffect(() => {
    if (!open) return;
    const close = () => setOpen(false);
    window.addEventListener("scroll", close, true);
    window.addEventListener("resize", close);
    return () => {
      window.removeEventListener("scroll", close, true);
      window.removeEventListener("resize", close);
    };
  }, [open]);

  return (
    <div ref={triggerRef} style={{ position: "relative" }}>
      <div
        onClick={toggle}
        style={{
          height: 37,
          padding: "0 12px",
          border: "1px solid var(--glassBorder2)",
          borderRadius: 11,
          background: "var(--inputBg)",
          fontSize: 13,
          fontWeight: 600,
          color: "var(--ink)",
          boxShadow: "0 1px 4px rgba(24,26,44,.06)",
          display: "flex",
          alignItems: "center",
          gap: 8,
          cursor: props.disabled ? "default" : "pointer",
          userSelect: "none",
          opacity: props.disabled ? 0.5 : 1,
        }}
      >
        <span style={{ flex: 1, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
          {props.display}
        </span>
        <svg
          width="11"
          height="7"
          viewBox="0 0 11 7"
          style={{
            flex: "none",
            color: "var(--mut)",
            transform: open ? "rotate(180deg)" : "none",
            transition: "transform .18s",
          }}
        >
          <path d="M1 1l4.5 4.5L10 1" stroke="currentColor" strokeWidth="1.6" fill="none" strokeLinecap="round" strokeLinejoin="round" />
        </svg>
      </div>
      {open && anchor && createPortal(
        <>
          <div onClick={() => setOpen(false)} style={{ position: "fixed", inset: 0, zIndex: 999, cursor: "default" }} />
          <div
            style={{
              position: "fixed",
              top: anchor.top,
              left: anchor.left,
              width: anchor.width,
              minWidth: props.width,
              maxHeight: 280,
              overflowY: "auto",
              background: "var(--modalBg)",
              backdropFilter: "blur(28px)",
              border: "1px solid var(--glassBorder2)",
              borderRadius: 12,
              boxShadow: "0 18px 44px -12px rgba(16,17,32,.45)",
              padding: 5,
              display: "flex",
              flexDirection: "column",
              gap: 2,
              zIndex: 1000,
            }}
          >
            {props.items.length === 0 && (
              <span style={{ padding: "10px 12px", fontSize: 12, color: "var(--mut)" }}>暂无选项</span>
            )}
            {props.items.map((it) => (
              <div
                key={it.key}
                onClick={() => {
                  it.onPick();
                  setOpen(false);
                }}
                style={{
                  display: "flex",
                  alignItems: "center",
                  gap: 4,
                  padding: "8px 10px",
                  borderRadius: 8,
                  fontSize: 12.5,
                  fontWeight: 600,
                  color: it.active ? "var(--acc)" : "var(--ink)",
                  background: it.active ? "rgba(var(--accT),.08)" : "transparent",
                  cursor: "pointer",
                }}
              >
                <span style={{ width: 14, flex: "none", color: "var(--acc)" }}>{it.active ? "✓" : ""}</span>
                <span style={{ flex: 1, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                  {it.label}
                </span>
              </div>
            ))}
          </div>
        </>,
        portalTarget,
      )}
    </div>
  );
}

// ---------------------------------------------------------------------------
// 指标释义 ? 圆点（原型 .sb-tip）
// ---------------------------------------------------------------------------
export function TipDot(props: { tip: string; right?: boolean }) {
  return (
    <span
      className="sb-tip"
      style={{
        position: "relative",
        width: 15,
        height: 15,
        flex: "none",
        borderRadius: "50%",
        border: "1px solid var(--ckBorder)",
        color: "var(--mut)",
        fontSize: 9.5,
        fontWeight: 700,
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        cursor: "help",
      }}
    >
      ?
      <span
        style={{
          position: "absolute",
          bottom: 21,
          [props.right ? "right" : "left"]: -6,
          width: 235,
          background: "rgba(24,24,36,.97)",
          color: "#f2f3f8",
          fontSize: 11,
          fontWeight: 500,
          lineHeight: 1.55,
          padding: "9px 11px",
          borderRadius: 9,
          boxShadow: "0 10px 26px -8px rgba(0,0,0,.6)",
          zIndex: 45,
        } as CSSProperties}
      >
        {props.tip}
      </span>
    </span>
  );
}

// ---------------------------------------------------------------------------
// 危险操作二次确认浮层
// ---------------------------------------------------------------------------
export function ConfirmPop(props: {
  message: string;
  onConfirm: () => void;
  children: ReactNode;
  confirmLabel?: string;
}) {
  const [open, setOpen] = useState(false);
  // 触发按钮在视口里的坐标：弹层不再作为触发按钮的普通子节点渲染（见下方 createPortal），
  // 而是 fixed 定位挂到 document.body，避免被祖先 GlassCard 的 backdrop-filter 裁剪掉
  // （WebKit 下 backdrop-filter 祖先会把超出自身范围的绝对定位子元素直接裁掉，History
  // 列表第一行的删除确认框就是这么"消失"的）。
  const [anchor, setAnchor] = useState<{ top: number; right: number } | null>(null);
  const triggerRef = useRef<HTMLSpanElement>(null);
  const popRef = useRef<HTMLDivElement>(null);

  const openPop = () => {
    const r = triggerRef.current?.getBoundingClientRect();
    if (r) setAnchor({ top: r.top - 8, right: window.innerWidth - r.right });
    setOpen(true);
  };
  const close = () => setOpen(false);
  // 主题色变量（--modalBg/--ink/…）只挂在 .sb-root 类选择器上（见 theme.css），不在
  // :root/body。portal 到 document.body 会跑出这个作用域，导致变量全部取不到值、
  // 弹层背景/边框/文字全透明——视觉上就是“确认框没出来”。挂回 .sb-root 内部，
  // 同时仍然是 position:fixed，不受任何祖先 overflow（如 <main> 的 overflowY:auto）裁剪。
  const portalTarget = document.querySelector(".sb-root") ?? document.body;

  useEffect(() => {
    if (!open) return;
    const onOutside = (e: MouseEvent) => {
      const t = e.target as Node;
      if (triggerRef.current?.contains(t)) return;
      if (popRef.current?.contains(t)) return;
      close();
    };
    document.addEventListener("mousedown", onOutside);
    // 滚动/窗口尺寸变化时锚点坐标会失效，直接收起（弹层本身不会长时间停留）
    window.addEventListener("scroll", close, true);
    window.addEventListener("resize", close);
    return () => {
      document.removeEventListener("mousedown", onOutside);
      window.removeEventListener("scroll", close, true);
      window.removeEventListener("resize", close);
    };
  }, [open]);

  return (
    <span ref={triggerRef} style={{ position: "relative", display: "inline-flex" }}>
      <span onClick={() => (open ? close() : openPop())} style={{ display: "inline-flex" }}>
        {props.children}
      </span>
      {open && anchor && createPortal(
        <div
          ref={popRef}
          style={{
            position: "fixed",
            top: anchor.top,
            right: anchor.right,
            transform: "translateY(-100%)",
            width: 220,
            background: "var(--modalBg)",
            border: "1px solid var(--glassBorder2)",
            borderRadius: 12,
            boxShadow: "0 18px 44px -12px rgba(16,17,32,.45)",
            padding: "12px 14px",
            zIndex: 1000,
            display: "flex",
            flexDirection: "column",
            gap: 10,
          }}
        >
          <span style={{ fontSize: 12, color: "var(--ink)", lineHeight: 1.5 }}>{props.message}</span>
          <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
            <button
              onClick={close}
              style={{
                font: "inherit",
                fontSize: 11.5,
                fontWeight: 600,
                padding: "5px 12px",
                borderRadius: 8,
                border: "1px solid var(--fieldBorder)",
                background: "var(--inputBg)",
                color: "var(--sub2)",
              }}
            >
              取消
            </button>
            <button
              onClick={() => {
                close();
                props.onConfirm();
              }}
              style={{
                font: "inherit",
                fontSize: 11.5,
                fontWeight: 700,
                padding: "5px 12px",
                borderRadius: 8,
                border: "1px solid rgba(194,72,63,.35)",
                background: "rgba(194,72,63,.12)",
                color: "var(--bad)",
              }}
            >
              {props.confirmLabel ?? "确认"}
            </button>
          </div>
        </div>,
        portalTarget,
      )}
    </span>
  );
}

// ---------------------------------------------------------------------------
// 按钮族
// ---------------------------------------------------------------------------

/** 渐变描边主按钮（原型「开始测试」「导出」样式） */
export function GradientButton(props: {
  children: ReactNode;
  onClick?: () => void;
  disabled?: boolean;
  big?: boolean;
  style?: CSSProperties;
  title?: string;
}) {
  const enabled = !props.disabled;
  return (
    <button
      onClick={enabled ? props.onClick : undefined}
      title={props.title}
      style={{
        font: "inherit",
        fontFamily: "'Space Grotesk','PingFang SC',sans-serif",
        fontSize: props.big ? 15 : 12.5,
        fontWeight: 700,
        padding: props.big ? "14px 0" : "8px 16px",
        borderRadius: props.big ? 15 : 11,
        border: "2px solid transparent",
        background: enabled
          ? "linear-gradient(160deg,var(--btnA),var(--btnB)) padding-box, linear-gradient(135deg,var(--accA),var(--accC)) border-box"
          : "var(--dim)",
        color: enabled ? "var(--acc)" : "var(--mut)",
        letterSpacing: props.big ? 0.5 : 0,
        boxShadow: enabled ? "0 8px 22px -10px rgba(var(--accT),.45)" : "none",
        cursor: enabled ? "pointer" : "not-allowed",
        ...props.style,
      }}
    >
      {props.children}
    </button>
  );
}

/** 次级按钮（玻璃底描边） */
export function GhostButton(props: {
  children: ReactNode;
  onClick?: () => void;
  color?: string;
  style?: CSSProperties;
  small?: boolean;
}) {
  return (
    <button
      onClick={props.onClick}
      style={{
        font: "inherit",
        fontSize: props.small ? 11.5 : 12.5,
        fontWeight: 600,
        padding: props.small ? "5px 12px" : "8px 16px",
        borderRadius: props.small ? 9 : 11,
        border: "1px solid var(--glassBorder2)",
        background: "var(--inputBg)",
        color: props.color ?? "var(--sub2)",
        boxShadow: "0 2px 8px rgba(24,26,44,.06)",
        whiteSpace: "nowrap",
        ...props.style,
      }}
    >
      {props.children}
    </button>
  );
}

/** 实心主操作按钮（弹窗确认，原型 confirmStyle） */
export function SolidButton(props: { children: ReactNode; onClick?: () => void; disabled?: boolean }) {
  const enabled = !props.disabled;
  return (
    <button
      onClick={enabled ? props.onClick : undefined}
      style={{
        font: "inherit",
        fontSize: 13,
        fontWeight: 700,
        padding: "9px 22px",
        borderRadius: 10,
        border: "none",
        background: enabled ? "linear-gradient(160deg,var(--btnGA),var(--btnGB))" : "var(--dim)",
        color: enabled ? "#fff" : "var(--mut)",
        cursor: enabled ? "pointer" : "not-allowed",
      }}
    >
      {props.children}
    </button>
  );
}

// ---------------------------------------------------------------------------
// 表单行内小输入
// ---------------------------------------------------------------------------
export const fieldStyle: CSSProperties = {
  height: 36,
  padding: "0 12px",
  border: "1px solid var(--fieldBorder)",
  borderRadius: 10,
  background: "var(--fieldBg)",
  fontFamily: "inherit",
  fontSize: 13,
  color: "var(--ink)",
  fontWeight: 400,
  width: "100%",
};

export const monoFieldStyle: CSSProperties = {
  ...fieldStyle,
  fontFamily: mono,
  fontSize: 12.5,
};

export function Field(props: {
  label: ReactNode;
  required?: boolean;
  children: ReactNode;
  style?: CSSProperties;
}) {
  return (
    <label style={{ display: "flex", flexDirection: "column", gap: 5, fontSize: 12, color: "var(--sub2)", fontWeight: 700, ...props.style }}>
      <span style={{ display: "flex", alignItems: "center", gap: 3 }}>
        {props.label}
        {props.required && <b style={{ color: "var(--bad)" }}>*</b>}
      </span>
      {props.children}
    </label>
  );
}

/**
 * 小数输入的本地文本缓冲：只在数字有效、且不是"小数点结尾"的中间态
 * （如 "2."）时才向上提交，避免受控输入把用户刚打出的小数点在下一次
 * 渲染时吃掉。value 被外部改变时（异步取回预设、载入模板）才重新
 * 同步显示文本。
 */
function useDecimalBuffer(value: number | null, onChange: (v: number | null) => void) {
  const [text, setText] = useState<string>(() => (value == null ? "" : String(value)));
  const lastCommitted = useRef<number | null>(value);

  useEffect(() => {
    if (value !== lastCommitted.current) {
      lastCommitted.current = value;
      setText(value == null ? "" : String(value));
    }
  }, [value]);

  const handleChange = (e: ChangeEvent<HTMLInputElement>) => {
    const raw = e.target.value;
    if (!/^\d*\.?\d*$/.test(raw)) return; // 只接受数字与一个小数点
    setText(raw);
    if (raw.trim() === "") {
      lastCommitted.current = null;
      onChange(null);
      return;
    }
    if (raw.endsWith(".")) return; // 小数点结尾：中间态，先不提交
    const n = Number(raw);
    if (Number.isFinite(n)) {
      lastCommitted.current = n;
      onChange(n);
    }
  };

  return { text, handleChange };
}

/**
 * 整数输入的本地文本缓冲：清空时只保留本地空白显示、不把默认/最小值钳回去
 * （避免受控输入每次按键都被外部 clamp 逻辑"回填"，导致删不干净），只有
 * 解析出合法整数时才 clamp 到 [min,max] 并提交——非空场景下的实时钳位行为
 * 与旧实现保持一致。value 被外部改变时（±按钮、预设/模板载入）才重新同步。
 */
function useIntBuffer(
  value: number | null,
  onChange: (v: number | null) => void,
  opts: { min: number; max: number },
) {
  const [text, setText] = useState<string>(() => (value == null ? "" : String(value)));
  const lastCommitted = useRef<number | null>(value);

  useEffect(() => {
    if (value !== lastCommitted.current) {
      lastCommitted.current = value;
      setText(value == null ? "" : String(value));
    }
  }, [value]);

  const handleChange = (e: ChangeEvent<HTMLInputElement>) => {
    const raw = e.target.value;
    if (!/^\d*$/.test(raw)) return; // 只接受纯数字
    if (raw.trim() === "") {
      setText("");
      lastCommitted.current = null;
      onChange(null);
      return;
    }
    const n = Number(raw);
    if (!Number.isFinite(n)) return;
    const clamped = Math.max(opts.min, Math.min(opts.max, n));
    setText(String(clamped));
    lastCommitted.current = clamped;
    onChange(clamped);
  };

  return { text, handleChange };
}

/** 不带 label 外壳的小数输入框，用于嵌在一行文字中间的场景 */
export function DecimalInput(props: {
  value: number | null;
  onChange: (v: number | null) => void;
  placeholder?: string;
  style?: CSSProperties;
  /** 输入框当前是否被清空（编辑中间态） */
  onBlankChange?: (blank: boolean) => void;
}) {
  const { text, handleChange } = useDecimalBuffer(props.value, props.onChange);
  const onBlankChange = props.onBlankChange;
  useEffect(() => {
    onBlankChange?.(text.trim() === "");
  }, [text, onBlankChange]);
  return (
    <input
      inputMode="decimal"
      value={text}
      placeholder={props.placeholder}
      onChange={handleChange}
      style={props.style ?? monoFieldStyle}
    />
  );
}

/** 不带 label 外壳的整数输入框，用于嵌在一行文字中间的场景（超时/重试次数/熔断阈值等） */
export function IntInput(props: {
  value: number;
  onChange: (v: number | null) => void;
  min?: number;
  max?: number;
  placeholder?: string;
  style?: CSSProperties;
  /** 输入框当前是否被清空（编辑中间态） */
  onBlankChange?: (blank: boolean) => void;
}) {
  const min = props.min ?? 0;
  const max = props.max ?? Number.MAX_SAFE_INTEGER;
  const { text, handleChange } = useIntBuffer(props.value, props.onChange, { min, max });
  const onBlankChange = props.onBlankChange;
  useEffect(() => {
    onBlankChange?.(text.trim() === "");
  }, [text, onBlankChange]);
  return (
    <input
      inputMode="numeric"
      value={text}
      placeholder={props.placeholder}
      onChange={handleChange}
      style={props.style ?? monoFieldStyle}
    />
  );
}

/** 带 label 的小数字段（Field 外壳），用于表单网格布局 */
export function DecimalField(props: {
  label: ReactNode;
  value: number | null;
  onChange: (v: number | null) => void;
  placeholder?: string;
  labelStyle?: CSSProperties;
  inputStyle?: CSSProperties;
  required?: boolean;
}) {
  return (
    <Field label={props.label} required={props.required} style={props.labelStyle}>
      <DecimalInput value={props.value} onChange={props.onChange} placeholder={props.placeholder} style={props.inputStyle} />
    </Field>
  );
}

// ---------------------------------------------------------------------------
// 弹窗骨架（遮罩 + 玻璃面板，原型 modal 样式）
// ---------------------------------------------------------------------------
export function ModalShell(props: { width?: number; onClose: () => void; children: ReactNode }) {
  return (
    <div
      style={{
        position: "absolute",
        inset: 0,
        background: "rgba(8,14,10,.45)",
        backdropFilter: "blur(4px)",
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        zIndex: 50,
      }}
      onMouseDown={(e) => {
        if (e.target === e.currentTarget) props.onClose();
      }}
    >
      <div
        style={{
          width: props.width ?? 480,
          maxHeight: "88vh",
          overflowY: "auto",
          background: "var(--modalBg)",
          backdropFilter: "blur(30px)",
          border: "1px solid var(--glassBorder2)",
          borderRadius: 18,
          boxShadow: "0 24px 70px rgba(16,17,32,.35)",
          padding: "24px 24px 20px",
          display: "flex",
          flexDirection: "column",
          gap: 14,
          animation: "sbUp .25s ease",
        }}
      >
        {props.children}
      </div>
    </div>
  );
}

// ---------------------------------------------------------------------------
// 格式化工具
// ---------------------------------------------------------------------------
export function fmtK(v: number | null | undefined): string {
  if (v == null) return "—";
  if (v >= 1e6) return (v / 1e6).toFixed(1) + "M";
  if (v >= 1e3) return (v / 1e3).toFixed(1) + "K";
  return String(v);
}

export function fmtMs(v: number | null | undefined): string {
  return v == null ? "—" : `${Math.round(v)}ms`;
}

export function fmtPct(v: number | null | undefined): string {
  return v == null ? "—" : `${(v * 100).toFixed(1)}%`;
}

export function fmtBytes(v: number | null | undefined): string {
  if (v == null) return "—";
  if (v >= 1 << 30) return (v / (1 << 30)).toFixed(1) + "GB";
  if (v >= 1 << 20) return (v / (1 << 20)).toFixed(0) + "MB";
  return Math.max(1, Math.round(v / 1024)) + "KB";
}
