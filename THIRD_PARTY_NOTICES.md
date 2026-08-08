# 第三方组件声明

本项目分发的第三方组件及其许可如下。

## 字体（随包分发，位于 `src/assets/fonts/`）

### Space Grotesk

- 许可：SIL Open Font License 1.1
- 来源：https://github.com/floriankarsten/space-grotesk
- 本包中文件：`space-grotesk-latin.woff2`、`space-grotesk-latin-ext.woff2`

### JetBrains Mono

- 许可：SIL Open Font License 1.1
- 来源：https://github.com/JetBrains/JetBrainsMono
- 本包中文件：`jetbrains-mono-latin.woff2`、`jetbrains-mono-latin-ext.woff2`

SIL OFL 1.1 许可全文见 https://openfontlicense.org/ 。

## 运行时依赖

- 前端：React、ReactDOM、zustand、echarts、@tauri-apps/api
- 后端（Rust）：tauri、reqwest、tokio、governor、hdrhistogram、tiktoken-rs、
  sqlx、tera 等，许可见对应 crate 的 `Cargo.lock` 与上游仓库
