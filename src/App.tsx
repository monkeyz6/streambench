// 应用骨架：206px 侧边导航 + 页面切换 + Toast（布局对齐原型 sb-root）。
// 窗口为 titleBarStyle=Overlay：nav 顶部留 50px 给 macOS 交通灯，不画假灯。
import { CSSProperties, useState } from "react";
import { fmtBytes } from "./components/ui";
import { vacuumDb } from "./ipc";
import Channels from "./pages/Channels";
import Compare from "./pages/Compare";
import History from "./pages/History";
import Logs from "./pages/Logs";
import Monitor from "./pages/Monitor";
import NewTest from "./pages/NewTest";
import Report from "./pages/Report";
import { Page, useAppStore } from "./stores/app";

const NAV: { page: Page; icon: string; text: string }[] = [
  { page: "new", icon: "▶", text: "新建测试" },
  { page: "monitor", icon: "◉", text: "实时监控" },
  { page: "history", icon: "≡", text: "历史测试" },
  { page: "logs", icon: "▤", text: "请求记录" },
  { page: "compare", icon: "⇄", text: "对比报告" },
  { page: "channels", icon: "⌘", text: "渠道预设" },
];

export default function App() {
  const { page, theme, toastMsg, compareIds, dbStats, go, toggleTheme, toast } = useAppStore();
  const [vacuuming, setVacuuming] = useState(false);

  // 手动整理数据库：删除记录只会把页标记为空闲留着复用，不会把空间还给系统，
  // 需要 VACUUM 才能真正瘦身（单条/批量删除后端已经自动做过一次，这个按钮用于
  // 其他场景下想立刻回收空间，比如清完历史后手动确认一下）。
  const doVacuum = async () => {
    if (vacuuming) return;
    setVacuuming(true);
    try {
      const stats = await vacuumDb();
      useAppStore.setState({ dbStats: stats });
      toast("数据库已整理");
    } catch (e) {
      toast(String(e));
    } finally {
      setVacuuming(false);
    }
  };

  const baseNav: CSSProperties = {
    display: "flex",
    alignItems: "center",
    gap: 11,
    padding: "10px 13px",
    borderRadius: 12,
    color: "var(--sub)",
    cursor: "pointer",
    fontWeight: 600,
    border: "1px solid transparent",
    transition: "all .18s ease",
    userSelect: "none",
  };
  const actNav: CSSProperties = {
    ...baseNav,
    background: "linear-gradient(135deg,rgba(var(--accT),.2),rgba(200,245,66,.12))",
    border: "1px solid rgba(var(--accT),.4)",
    color: "var(--acc)",
    fontWeight: 700,
    boxShadow: "0 8px 18px -10px rgba(var(--accT),.55), inset 0 1px 0 rgba(255,255,255,.55)",
  };
  // 报告页归属历史导航高亮（原型行为）
  const pageKey = page === "report" ? "history" : page;

  const navigate = (target: Page) => {
    if (target === "compare" && compareIds.length < 2) {
      toast("请先在历史列表勾选 2–6 次测试");
      go("history");
      return;
    }
    go(target);
  };

  return (
    <div
      className="sb-root"
      data-theme={theme}
      style={{
        position: "relative",
        height: "100vh",
        minHeight: 640,
        overflow: "hidden",
        background: "var(--bg)",
        fontFamily: "'Space Grotesk',-apple-system,'PingFang SC',sans-serif",
        display: "flex",
      }}
    >
      {/* 浅色主题光晕（深色由 CSS 隐藏） */}
      <div className="sb-blob" style={{ position: "absolute", width: 520, height: 520, borderRadius: "50%", background: "radial-gradient(circle,rgba(var(--accT),.35),transparent 65%)", top: -180, left: "24%", filter: "blur(10px)", pointerEvents: "none" }} />
      <div className="sb-blob" style={{ position: "absolute", width: 460, height: 460, borderRadius: "50%", background: "radial-gradient(circle,rgba(var(--accBT),.4),transparent 65%)", bottom: -160, right: -80, filter: "blur(10px)", pointerEvents: "none" }} />
      <div className="sb-blob" style={{ position: "absolute", width: 400, height: 400, borderRadius: "50%", background: "radial-gradient(circle,rgba(64,210,255,.22),transparent 65%)", bottom: -100, left: -120, filter: "blur(10px)", pointerEvents: "none" }} />

      <nav
        style={{
          position: "relative",
          width: 206,
          flex: "none",
          background: "var(--navBg)",
          backdropFilter: "blur(32px) saturate(1.6)",
          borderRight: "1px solid var(--glassBorder)",
          boxShadow: "inset 0 1px 0 var(--hl), 10px 0 34px -22px rgba(24,26,44,.35)",
          display: "flex",
          flexDirection: "column",
          zIndex: 5,
        }}
      >
        {/* macOS 交通灯区域（Overlay 标题栏），可拖拽 */}
        <div data-tauri-drag-region style={{ height: 50, flex: "none" }} />
        <div data-tauri-drag-region style={{ padding: "6px 16px 22px", display: "flex", alignItems: "center", gap: 9 }}>
          <span
            style={{
              width: 29,
              height: 29,
              borderRadius: 9,
              background: "linear-gradient(135deg,var(--accA),var(--accB))",
              boxShadow: "0 4px 12px rgba(var(--accT),.4)",
              display: "flex",
              alignItems: "center",
              justifyContent: "center",
              fontWeight: 700,
              fontSize: 14,
              color: "var(--onAcc)",
            }}
          >
            S
          </span>
          <span style={{ fontSize: 15, fontWeight: 700, color: "var(--ink)" }}>StreamBench</span>
        </div>
        <div style={{ padding: "0 10px", display: "flex", flexDirection: "column", gap: 3, fontSize: 13 }}>
          {NAV.map((n) => (
            <div key={n.page} onClick={() => navigate(n.page)} style={n.page === pageKey ? actNav : baseNav}>
              <span style={{ width: 18, flex: "none", textAlign: "center", fontSize: 12 }}>{n.icon}</span>
              <span>{n.text}</span>
            </div>
          ))}
        </div>
        <div style={{ marginTop: "auto", padding: "0 10px 8px" }}>
          <button
            onClick={toggleTheme}
            style={{
              width: "100%",
              font: "inherit",
              fontSize: 12,
              fontWeight: 600,
              padding: "8px 0",
              borderRadius: 10,
              border: "1px solid var(--glassBorder2)",
              background: "var(--inputBg)",
              color: "var(--sub2)",
            }}
          >
            {theme === "dark" ? "☀ 浅色模式" : "☾ 深色模式"}
          </button>
        </div>
        <div style={{ padding: "6px 16px 14px", display: "flex", alignItems: "center", gap: 8, fontFamily: "'JetBrains Mono',monospace", fontSize: 10.5, color: "var(--mut)" }}>
          <span>db {dbStats ? fmtBytes(dbStats.dbSizeBytes) : "—"} · v1.0.1</span>
          <span
            onClick={() => void doVacuum()}
            title="删除记录不会自动把磁盘空间还给系统，点这里手动整理一次（VACUUM）"
            style={{
              marginLeft: "auto",
              cursor: vacuuming ? "default" : "pointer",
              color: vacuuming ? "var(--mut)" : "var(--acc)",
              opacity: vacuuming ? 0.6 : 1,
              userSelect: "none",
            }}
          >
            {vacuuming ? "整理中…" : "整理数据库"}
          </span>
        </div>
      </nav>

      <main style={{ position: "relative", flex: 1, overflowY: "auto", zIndex: 2 }}>
        {page === "new" && <NewTest />}
        {page === "monitor" && <Monitor />}
        {page === "history" && <History />}
        {page === "logs" && <Logs />}
        {page === "compare" && <Compare />}
        {page === "report" && <Report />}
        {page === "channels" && <Channels />}
      </main>

      {toastMsg && (
        <div
          style={{
            position: "absolute",
            left: "50%",
            bottom: 28,
            transform: "translateX(-50%)",
            background: "rgba(18,40,26,.92)",
            color: "#eef8f1",
            fontSize: 12.5,
            fontWeight: 600,
            padding: "10px 18px",
            borderRadius: 12,
            boxShadow: "0 12px 30px -8px rgba(16,17,32,.5)",
            zIndex: 60,
            animation: "sbUp .25s ease",
            maxWidth: "70%",
          }}
        >
          {toastMsg}
        </div>
      )}
    </div>
  );
}
