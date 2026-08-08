# StreamBench 技术架构

本文描述 StreamBench 的内部实现：压测引擎、协议解析、指标口径与报告生成。
面向维护者与有兴趣深入代码的读者。

## 模块总览

```
src-tauri/src/
├── engine/        压测引擎
│   ├── scheduler  并发池 + 令牌桶限速 + 负载模式 + 暂停/停止/熔断
│   ├── request    单请求计时打点
│   ├── metrics    HDR 直方图 + 500ms 快照 + 批量落库
│   ├── prompt     请求体组装
│   └── client     HTTP 客户端（连接复用 / 代理）
├── protocol/      openai / claude / gemini SSE 状态机
│   └── estimator  tiktoken 用量估算兜底
├── report/        Tera 模板渲染自包含 HTML（内联 ECharts）
├── db.rs          SQLite 访问与 JSONL 冷数据
├── commands.rs    Tauri IPC 命令层（26 个命令）
├── models.rs      DTO 契约（serde camelCase，与 src/types.ts 镜像）
└── error.rs       统一错误类型 AppError

src/
├── pages/         新建测试 / 实时监控 / 历史 / 日志 / 对比 / 报告 / 渠道预设
├── modals/        channel_tag 强制标注 / 渠道编辑
├── charts/        图表配置（应用内与导出报告共用一份）
├── ipc.ts         invoke/listen 封装（命令名即前后端契约）
├── stores/app.ts  全局状态（zustand，无路由库，page 即页面）
└── theme.css      设计 token（浅/深两套 CSS 变量）
```

## 压测引擎

### 并发与限速

- 并发上限：`tokio::sync::Semaphore(concurrency)`
- 限速：`governor` 令牌桶按 `rpm_target` 控制请求**投放**，与并发信号量叠加
- 抖动：取得令牌后追加 `±jitter_ms` 随机 sleep

### 负载模式

| 模式 | 行为 |
|---|---|
| fixedN | 发满 N 个请求 |
| duration | 到 T 停止投放，在途跑完 |
| rpmTarget | 匀速投放直至 N 或 T，二者先到为准 |

### 请求生命周期

每个请求记录以下时间点（`std::time::Instant`，相对 run 起点 t0 的偏移毫秒）：

- `t_start`：投放
- `t_conn`：建连（仅 `connection_reuse=false` 时，用预连接测量 TCP+TLS 握手，不阻塞主请求计时）
- `t_first_byte`：响应头或首个 body chunk
- `t_first_token`：**首个含实际内容的解析事件**（流式 TTFT 口径）
- `t_last_token` / `t_end`

非流式请求的 TTFT 单列（first_byte 语义），不与流式混合。

### 控制与保护

- **暂停**：`watch::<bool>`，停止投放、在途跑完
- **停止**：`CancellationToken`，abort 在途请求，已完成数据保存，状态标为中止
- **熔断**（默认开启）：连续失败 ≥ `consecutive_fails`，或完成数 ≥ `min_requests`
  且失败率 ≥ `fail_rate_pct` → 停止并告警
- **上限**：累计 token 或费用达到 `token_cap` / `cost_cap` 同样自动停止

### 预热与重试

- 前 `warmup_requests` 个请求标记 `is_warmup=1`，单列保存但不进聚合与直方图
- 重试默认关闭；开启时重试记录标记 `is_retry=1`，聚合以首试为准，报告标注重试次数

### 指标采集

请求 worker 通过 `mpsc` 把 `RecordEvent` 发给 collector 任务；collector 持有：

- HDR 直方图（TTFT / E2E / TPOT / 建连，µs 精度）
- 每秒 timeline 桶（RPM / RPS / 在途 / token）
- 累计计数

每 500ms `app.emit(EVT_PROGRESS, snapshot)` 推给前端；每完成一个请求
emit `EVT_LOG`（成功日志 30% 采样，失败必发）。数据每 50 条或 500ms 批量
INSERT `request_records`，同时逐条 append JSONL（含逐 chunk 时间线采样）。
采样打点路径上无同步 IO，避免阻塞压测。

### 成功判定

2xx ∧ 流正常终止标记 ∧ `completion_tokens > 0`。

usage 缺失时用 `estimator::estimate_tokens`（拼接全部 content，tiktoken）兜底，
`usage_from_api=0`。

## 协议解析

三个协议各自实现一个 SSE 状态机（`ProtocolAdapter` / `StreamParser` trait）。

### OpenAI

- `POST {base}/chat/completions`，`Authorization: Bearer`
- 流式请求带 `stream_options: { include_usage: true }`
- `choices[0].delta.content` 非空即首 token
- `data: [DONE]` 正常终止；usage 在末尾 chunk（choices 为空数组）返回

### Claude

- `POST {base}/messages`，`x-api-key` + `anthropic-version: 2023-06-01`
- 事件流：`message_start`（input_tokens）→ `content_block_delta`
  （text_delta 判首 token）→ `message_delta`（output_tokens、stop_reason）→
  `message_stop`（终止）
- 上游错误经 `event: error` 上报

### Gemini

- `POST {base}/models/{model}:streamGenerateContent?alt=sse`，`x-goog-api-key`
- `candidates[0].content.parts[].text` 判首 token；每 chunk 的 usageMetadata 取最后一份
- 终止 = 收到含 `finishReason` 的 chunk（Gemini 无 `[DONE]`；EOF 时若已见
  finishReason 算正常结束）
- 非流式路径 `:generateContent`

### 通用行为

- `endpoint_override` 存在时作为完整 URL（仍做 `{model}` 占位替换）
- `custom_headers` 最后写入，可覆盖默认头；`extra_body` 深合并进请求体顶层
- 温度 / top_p / system 仅在显式给出时写入；max_tokens 必写
  （gemini 为 `generationConfig.maxOutputTokens`）
- 解析失败上报 `StreamUpdate::parse_error`，引擎保留 ≤500 字符脱敏片段
  （`redact_secret` 抹掉 Key 与敏感头）

## 指标口径

- **TTFT（流式）**：请求发出 → 首个含实际内容的增量事件
- **成功**：2xx ∧ 正常终止 ∧ `completion_tokens > 0`
- **实际 RPM**：完成请求数 ÷ 有效时长 × 60（剔除预热段；peak_rps 取 1s 窗口最大完成数）
- **channel_tag**：被测渠道的唯一标识，开始测试前强制标注（前后端双重校验），
  历史筛选、对比分组与报告标题都依赖它

## 报告

Tera 模板渲染，产物是**完全自包含**的 HTML：

- 内联 `echarts.min.js`、`chartOptions.js`（`include_str!`）、报告数据 JSON
- 数据 JSON 序列化后做 `</script>` → `<\/script>` 转义
- 主题 token 子集 + 玻璃拟态卡片样式（深浅双主题，导出默认浅色）
- `chartOptions.js` 是无 import/export 的经典脚本，挂在 `globalThis.SBCharts`，
  前端与导出报告共用同一份图表配置

### 单报告（8 项）

1. TTFT 直方图 + 分位线
2. TTFT / E2E 时间散点
3. 实际 RPM / RPS 曲线（叠期望 RPM 虚线）
4. 在途并发曲线
5. 成功 / 失败堆叠 + 错误环形图
6. token 吞吐曲线
7. 流式 vs 非流式分组柱状（占比非 0/100 时）
8. 延迟分位数表（TTFT / E2E / TPOT × P50/90/95/99）

报告头包含：channel_tag 大标题、note、时间、协议、模型、baseUrl（默认脱敏）、
完整参数快照、工具版本。附录为失败 Top100 表，页脚标注 token 来源占比
（API 返回 vs 本地估算）。

### 对比报告

- 参数差异行黄色高亮 + 免责提示
- 指标行最优绿 / 最差红 + 相对差百分比
- 自动结论段（并发不同、吞吐差异、稳定性差异等规则归纳）
- 全部同 tag 时输出「同渠道纵向趋势」折线

## 前端

- 无路由库：zustand 持有 `page` 状态（new / monitor / history / logs / compare /
  report / channels），页面切换即换页
- 样式为 JSX 内联 style + `theme.css` 变量（玻璃拟态、Space Grotesk / JetBrains Mono）
- macOS 原生标题栏（`titleBarStyle: Overlay`），侧边栏顶部留交通灯区域
- 监控页 RPM 曲线用轻量 SVG polyline；报告 / 对比页用 ECharts，主题切换时
  dispose 重建
- 所有 IPC 错误 toast 展示

## 数据与存储

- SQLite（`migrations/0001_init.sql` + `0002_request_log_fields.sql`）
- 数据目录：`~/Library/Application Support/com.streambench.app/`
  - `streambench.db`：渠道、测试运行、请求明细、timeline 快照
  - `raw/{run_id}.jsonl`：逐请求逐 chunk 的冷数据
- API Key 存本机 SQLite，界面掩码展示，报告 / 日志 / 导出全文脱敏
