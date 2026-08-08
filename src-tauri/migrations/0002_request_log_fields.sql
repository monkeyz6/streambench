-- 日志页（请求 URL / body）支持：为每条请求明细补充实际发出的请求信息。
-- 成功响应内容按设计不落库（见 request_records.error_snippet 已覆盖失败响应）。
ALTER TABLE request_records ADD COLUMN request_url TEXT;
ALTER TABLE request_records ADD COLUMN request_body TEXT;
