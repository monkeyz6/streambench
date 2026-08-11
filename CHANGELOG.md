# Changelog

本项目遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/) 与
[Semantic Versioning](https://semver.org/lang/zh-CN/)。

## [1.0.1] - 2026-08-11

### 新增

- 支持导入 JSON、CSV、XLSX 服务端请求日志，以请求 ID 或高置信时间匹配修正报告指标
- 请求记录新增安全响应头与服务端请求 ID 采集；报告、历史、对比、HTML 与 CSV 支持修正审计

## [1.0.0] - 2026-08-08

首个开源版本。

### 新增

- 三协议压测：OpenAI / Claude / Gemini 原生 SSE 流式解析，支持 endpoint 覆盖、
  自定义 Headers、自定义请求体
- 负载模式：固定请求数（fixedN）、固定时长（duration）、匀速 RPM（rpmTarget），
  支持并发上限、令牌桶限速与抖动
- 流式指标：TTFT / TPOT / E2E、实际 RPM / RPS、token 吞吐、在途并发、
  延迟分位数（P50/90/95/99）；usage 缺失时 tiktoken 本地估算兜底
- 控制与保护：暂停 / 恢复 / 停止、自动熔断、token / 费用上限、预热段、
  可选重试（聚合以首试为准）
- 实时监控：500ms 快照指标卡片、RPM 曲线、逐请求日志（失败含状态码与脱敏片段）
- 自包含 HTML 报告：单报告 8 图表（内联 ECharts，断网可开），附失败 Top100 与
  token 来源占比
- 对比报告：2–6 次测试对比，参数差异高亮、指标最优 / 最差标注、自动结论、
  同渠道纵向趋势折线
- 渠道预设：Key 掩码存储、测试连接、单价与备注
- 历史管理：筛选、克隆复跑、修正标签（带审计标记）、CSV / JSONL 导出

[1.0.0]: https://github.com/monkeyz6/streambench/releases/tag/v1.0.0
[1.0.1]: https://github.com/monkeyz6/streambench/releases/tag/v1.0.1
