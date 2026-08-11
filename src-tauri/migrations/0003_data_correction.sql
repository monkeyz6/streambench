-- 服务端日志导入与报告修正：原始 request_records 永不覆盖。
ALTER TABLE channel_presets ADD COLUMN request_id_response_header TEXT NOT NULL DEFAULT 'x-oneapi-request-id';
ALTER TABLE channel_presets ADD COLUMN upstream_request_id_response_header TEXT;

ALTER TABLE request_records ADD COLUMN response_headers TEXT;
ALTER TABLE request_records ADD COLUMN request_id TEXT;
ALTER TABLE request_records ADD COLUMN upstream_request_id TEXT;
CREATE INDEX idx_records_request_id ON request_records(request_id);
CREATE INDEX idx_records_upstream_request_id ON request_records(upstream_request_id);

CREATE TABLE correction_batches (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  run_id INTEGER NOT NULL REFERENCES test_runs(id) ON DELETE CASCADE,
  source_name TEXT NOT NULL,
  source_format TEXT NOT NULL,
  source_sha256 TEXT NOT NULL,
  options_json TEXT NOT NULL,
  stats_json TEXT NOT NULL,
  summary_json TEXT NOT NULL,
  imported_at TEXT NOT NULL,
  active INTEGER NOT NULL DEFAULT 0 CHECK(active IN (0,1))
);
CREATE UNIQUE INDEX idx_correction_one_active_per_run ON correction_batches(run_id) WHERE active = 1;
CREATE INDEX idx_correction_batches_run ON correction_batches(run_id, imported_at DESC);

CREATE TABLE correction_items (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  batch_id INTEGER NOT NULL REFERENCES correction_batches(id) ON DELETE CASCADE,
  request_record_id INTEGER NOT NULL REFERENCES request_records(id) ON DELETE CASCADE,
  source_row INTEGER NOT NULL,
  match_method TEXT NOT NULL CHECK(match_method IN ('request_id','upstream_request_id','time')),
  confidence REAL NOT NULL,
  external_request_id TEXT,
  external_upstream_request_id TEXT,
  external_created_at_ms INTEGER NOT NULL,
  external_is_stream INTEGER NOT NULL,
  server_ttft_ms REAL,
  ttft_not_applicable INTEGER NOT NULL DEFAULT 0 CHECK(ttft_not_applicable IN (0,1)),
  server_e2e_ms REAL,
  server_prompt_tokens INTEGER,
  server_completion_tokens INTEGER,
  corrected_status TEXT CHECK(corrected_status IN ('ok','fail')),
  corrected_error_class TEXT,
  server_status TEXT,
  server_end_reason TEXT,
  UNIQUE(batch_id, request_record_id)
);
CREATE INDEX idx_correction_items_batch ON correction_items(batch_id);
