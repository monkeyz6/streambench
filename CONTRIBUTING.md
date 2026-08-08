# 贡献指南

感谢你考虑为 StreamBench 贡献代码。以下约定保证大家协作顺畅。

## 环境要求

- macOS 12+
- Rust 工具链（stable，`cargo --version`）
- Node.js ≥ 18 与 pnpm

```bash
export PATH="$HOME/.cargo/bin:$PATH"
pnpm install
pnpm tauri dev        # 启动开发模式
```

## 提交 PR 前的检查

```bash
cd src-tauri && cargo test --lib     # 单元测试全绿（67 个）
cd src-tauri && cargo clippy         # 无 error
pnpm build                           # tsc + vite build 通过
```

三条全部通过后再开 PR。

## 代码约定

### Rust（src-tauri/）

- 引擎与协议解析路径禁止 `panic` / `unwrap`（`#[cfg(test)]` 除外），错误统一走
  `AppError`（src-tauri/src/error.rs）
- 关键事件用 `tracing` 记录
- 时间戳统一为 f64 毫秒的相对偏移
- 新增协议解析必须带固定 SSE 报文做单元测试
- 前后端契约以 `models.rs`（Rust）与 `src/types.ts`（TS）镜像同步，改动需两侧一致

### TypeScript（src/）

- `strict` 模式，组件函数式
- 不引入 UI 组件库；样式用内联 style + `src/theme.css` 变量
- 图表配置集中在 `src/charts/`，**应用内与导出报告必须共用同一份**，不要各自维护

## 工作流

1. Fork 本仓库，新建分支：`feature/xxx` 或 `fix/xxx`
2. 小步提交，提交信息用中文或英文均可，说明「改了什么、为什么」
3. 开 PR 时描述改动内容；涉及前后端契约 / 指标口径的改动，务必在 PR 描述中显式列出
4. 维护者 review 通过后合并

## 问题反馈

遇到问题欢迎直接开 GitHub Issue，附上：复现步骤、期望行为、实际行为、应用版本与平台。
隐私相关的注意事项见 [SECURITY.md](SECURITY.md)。
