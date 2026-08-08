-- StreamBench v1 初始 schema（对齐 PRD §7，含既定偏差：api_key 明文，见下）
PRAGMA foreign_keys = ON;

CREATE TABLE channel_presets (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL,
  protocol TEXT NOT NULL CHECK(protocol IN ('openai','claude','gemini')),
  base_url TEXT NOT NULL,
  -- TODO(security): v1 按用户决策明文存储；v1.1 迁移到 Keychain 主密钥 + AES-GCM（PRD FR-1.4）
  api_key TEXT NOT NULL DEFAULT '',
  default_model TEXT,
  custom_headers TEXT NOT NULL DEFAULT '[]',   -- JSON [["k","v"],...]
  endpoint_override TEXT,
  price_input REAL,                            -- ¥ / 1M tokens
  price_output REAL,
  note TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE test_runs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  channel_tag TEXT NOT NULL,                   -- 强制标注，第一维度
  note TEXT,
  tag_edited_at TEXT,                          -- FR-3.4 修正审计
  preset_id INTEGER REFERENCES channel_presets(id) ON DELETE SET NULL,
  protocol TEXT NOT NULL,
  model TEXT NOT NULL,
  base_url TEXT NOT NULL,
  config_json TEXT NOT NULL,                   -- TestConfig 完整快照（api_key 字段落库前置空）
  status TEXT NOT NULL CHECK(status IN ('running','completed','aborted','failed')),
  stop_reason TEXT,                            -- breaker_fail_rate / breaker_consecutive / token_cap / cost_cap / user_stop / null
  started_at TEXT,
  finished_at TEXT,
  duration_ms REAL,
  -- 聚合冗余（加速列表与对比）
  total_requests INTEGER NOT NULL DEFAULT 0,
  success_count INTEGER NOT NULL DEFAULT 0,
  fail_count INTEGER NOT NULL DEFAULT 0,
  success_rate REAL,
  expected_rpm REAL,
  actual_rpm REAL,
  dispatch_rpm REAL,
  rps REAL,
  peak_rps REAL,
  ttft_min REAL, ttft_avg REAL, ttft_p50 REAL, ttft_p90 REAL, ttft_p95 REAL, ttft_p99 REAL, ttft_max REAL,
  e2e_p50 REAL, e2e_p90 REAL, e2e_p95 REAL, e2e_p99 REAL, e2e_avg REAL,
  tpot_avg REAL, tpot_p50 REAL, tpot_p99 REAL,
  tokens_per_sec_avg REAL,
  conn_avg REAL,
  prompt_tokens INTEGER NOT NULL DEFAULT 0,
  completion_tokens INTEGER NOT NULL DEFAULT 0,
  total_tokens INTEGER NOT NULL DEFAULT 0,
  usage_source_ratio REAL,                     -- API 返回 usage 的请求占比 0..1
  error_breakdown TEXT NOT NULL DEFAULT '{}',  -- JSON {"http_429":12,"timeout_total":3,...}
  cost_estimate REAL
);
CREATE INDEX idx_runs_tag ON test_runs(channel_tag, started_at);
CREATE INDEX idx_runs_started ON test_runs(started_at);

-- 逐请求明细（热数据）
CREATE TABLE request_records (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  run_id INTEGER NOT NULL REFERENCES test_runs(id) ON DELETE CASCADE,
  seq INTEGER NOT NULL,
  is_stream INTEGER NOT NULL,
  is_warmup INTEGER NOT NULL DEFAULT 0,
  is_retry INTEGER NOT NULL DEFAULT 0,
  t_start_ms REAL,                             -- 相对 run 开始的偏移
  conn_ms REAL,                                -- 仅"每请求新建连接"模式有值
  first_byte_ms REAL,
  ttft_ms REAL,
  e2e_ms REAL,
  tpot_ms REAL,
  output_tokens_per_sec REAL,
  prompt_tokens INTEGER,
  completion_tokens INTEGER,
  usage_from_api INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL CHECK(status IN ('ok','fail')),
  http_code INTEGER,
  error_class TEXT,                            -- ErrorClass 序列化标签
  error_snippet TEXT                           -- 截断脱敏后的原始片段（FR-5.3）
);
CREATE INDEX idx_records_run ON request_records(run_id);

-- 每秒时间线（吞吐/并发曲线；冷数据另落 JSONL）
CREATE TABLE timeline_samples (
  run_id INTEGER NOT NULL REFERENCES test_runs(id) ON DELETE CASCADE,
  ts_ms REAL NOT NULL,                         -- 相对 run 开始
  inflight INTEGER NOT NULL DEFAULT 0,
  dispatched_1s INTEGER NOT NULL DEFAULT 0,
  done_1s INTEGER NOT NULL DEFAULT 0,
  fail_1s INTEGER NOT NULL DEFAULT 0,
  tokens_1s INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX idx_timeline_run ON timeline_samples(run_id);

-- 整套测试配置模板（FR-2.A 配置预设保存）
CREATE TABLE config_templates (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  name TEXT NOT NULL,
  config_json TEXT NOT NULL,
  created_at TEXT NOT NULL
);

-- 模型名历史下拉（FR-1.6）
CREATE TABLE model_history (
  model TEXT PRIMARY KEY,
  last_used_at TEXT NOT NULL
);
