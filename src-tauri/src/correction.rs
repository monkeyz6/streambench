//! 服务端日志导入、匹配和报告修正。
//!
//! 这里刻意只写 correction_* 表：request_records 是本地压测的不可变原始观测。

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::Cursor;
use std::path::Path;

use calamine::{open_workbook_auto_from_rs, Reader};
use sha2::{Digest, Sha256};
use sqlx::Row;

use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::models::{
    CorrectionBadge, CorrectionBatchSummary, CorrectionMetricDelta, CorrectionOptions,
    CorrectionPreview, CorrectionPreviewRow, RunSummary,
};

const MAX_IMPORT_BYTES: u64 = 50 * 1024 * 1024;
const MAX_IMPORT_ROWS: usize = 200_000;
const REQUIRED_COLUMNS: &[&str] = &[
    "created_at",
    "use_time",
    "is_stream",
    "prompt_tokens",
    "completion_tokens",
    "other",
];

#[derive(Debug, Clone)]
struct ServerRow {
    source_row: i64,
    request_id: Option<String>,
    upstream_request_id: Option<String>,
    created_at_ms: i64,
    model_name: Option<String>,
    is_stream: bool,
    prompt_tokens: Option<i64>,
    completion_tokens: Option<i64>,
    use_time_ms: f64,
    frt_ms: Option<f64>,
    stream_status: Option<String>,
    end_reason: Option<String>,
}

#[derive(Debug, Clone)]
struct LocalRow {
    id: i64,
    seq: i64,
    is_stream: bool,
    is_warmup: bool,
    t_start_ms: Option<f64>,
    ttft_ms: Option<f64>,
    e2e_ms: Option<f64>,
    tpot_ms: Option<f64>,
    tps: Option<f64>,
    prompt_tokens: Option<i64>,
    completion_tokens: Option<i64>,
    status: String,
    error_class: Option<String>,
    request_id: Option<String>,
    upstream_request_id: Option<String>,
    response_headers: Option<String>,
}

#[derive(Debug, Clone)]
struct ResolvedMatch {
    server_index: usize,
    local_index: usize,
    method: &'static str,
    confidence: f64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct BatchStats {
    valid_rows: i64,
    invalid_rows: i64,
    matched_records: i64,
    request_id_matches: i64,
    upstream_request_id_matches: i64,
    time_matches: i64,
    ambiguous_rows: i64,
    unmatched_external_rows: i64,
    unmatched_local_records: i64,
    clock_offset_ms: i64,
    metrics: Vec<CorrectionMetricDelta>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ComputedSummary {
    success_count: i64,
    fail_count: i64,
    success_rate: Option<f64>,
    ttft_min: Option<f64>,
    ttft_avg: Option<f64>,
    ttft_p50: Option<f64>,
    ttft_p90: Option<f64>,
    ttft_p95: Option<f64>,
    ttft_p99: Option<f64>,
    ttft_max: Option<f64>,
    e2e_p50: Option<f64>,
    e2e_p90: Option<f64>,
    e2e_p95: Option<f64>,
    e2e_p99: Option<f64>,
    e2e_avg: Option<f64>,
    tpot_avg: Option<f64>,
    tpot_p50: Option<f64>,
    tpot_p99: Option<f64>,
    tokens_per_sec_avg: Option<f64>,
    prompt_tokens: i64,
    completion_tokens: i64,
    total_tokens: i64,
    error_breakdown: String,
    cost_estimate: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct CorrectionOverride {
    pub ttft_ms: Option<f64>,
    pub ttft_not_applicable: bool,
    pub e2e_ms: Option<f64>,
    pub prompt_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    pub status: Option<String>,
    pub error_class: Option<String>,
}

#[derive(Debug, Clone)]
struct ParsedImport {
    source_name: String,
    source_format: String,
    source_sha256: String,
    selected_sheet: Option<String>,
    candidate_sheets: Vec<String>,
    rows: Vec<ServerRow>,
    invalid_rows: i64,
}

#[derive(Debug, Clone)]
struct PreparedImport {
    parsed: ParsedImport,
    locals: Vec<LocalRow>,
    matches: Vec<ResolvedMatch>,
    rows: Vec<CorrectionPreviewRow>,
    stats: BatchStats,
    computed: ComputedSummary,
}

pub async fn preview(
    db: &Db,
    run_id: i64,
    path: &str,
    options: CorrectionOptions,
) -> AppResult<CorrectionPreview> {
    let prepared = prepare(db, run_id, path, options).await?;
    let s = &prepared.stats;
    Ok(CorrectionPreview {
        source_name: prepared.parsed.source_name,
        source_format: prepared.parsed.source_format,
        source_sha256: prepared.parsed.source_sha256,
        selected_sheet: prepared.parsed.selected_sheet,
        candidate_sheets: prepared.parsed.candidate_sheets,
        valid_rows: s.valid_rows,
        invalid_rows: s.invalid_rows,
        matched_records: s.matched_records,
        request_id_matches: s.request_id_matches,
        upstream_request_id_matches: s.upstream_request_id_matches,
        time_matches: s.time_matches,
        ambiguous_rows: s.ambiguous_rows,
        unmatched_external_rows: s.unmatched_external_rows,
        unmatched_local_records: s.unmatched_local_records,
        clock_offset_ms: s.clock_offset_ms,
        metrics: s.metrics.clone(),
        rows: prepared.rows.into_iter().take(200).collect(),
    })
}

/// 预览直接粘贴的 JSON 日志。原文只在本次调用内存中解析，不会写入数据库。
pub async fn preview_pasted(
    db: &Db,
    run_id: i64,
    json_text: &str,
    options: CorrectionOptions,
) -> AppResult<CorrectionPreview> {
    let parsed = parse_pasted_json(json_text)?;
    let prepared = prepare_parsed(db, run_id, parsed, options).await?;
    let s = &prepared.stats;
    Ok(CorrectionPreview {
        source_name: prepared.parsed.source_name,
        source_format: prepared.parsed.source_format,
        source_sha256: prepared.parsed.source_sha256,
        selected_sheet: prepared.parsed.selected_sheet,
        candidate_sheets: prepared.parsed.candidate_sheets,
        valid_rows: s.valid_rows,
        invalid_rows: s.invalid_rows,
        matched_records: s.matched_records,
        request_id_matches: s.request_id_matches,
        upstream_request_id_matches: s.upstream_request_id_matches,
        time_matches: s.time_matches,
        ambiguous_rows: s.ambiguous_rows,
        unmatched_external_rows: s.unmatched_external_rows,
        unmatched_local_records: s.unmatched_local_records,
        clock_offset_ms: s.clock_offset_ms,
        metrics: s.metrics.clone(),
        rows: prepared.rows.into_iter().take(200).collect(),
    })
}

pub async fn apply(
    db: &Db,
    run_id: i64,
    path: &str,
    expected_sha256: &str,
    options: CorrectionOptions,
) -> AppResult<CorrectionBatchSummary> {
    let prepared = prepare(db, run_id, path, options.clone()).await?;
    apply_prepared(db, run_id, prepared, expected_sha256, options).await
}

/// 应用直接粘贴的 JSON 日志；重新计算哈希以拒绝预览后被替换的内容。
pub async fn apply_pasted(
    db: &Db,
    run_id: i64,
    json_text: &str,
    expected_sha256: &str,
    options: CorrectionOptions,
) -> AppResult<CorrectionBatchSummary> {
    let parsed = parse_pasted_json(json_text)?;
    let prepared = prepare_parsed(db, run_id, parsed, options.clone()).await?;
    apply_prepared(db, run_id, prepared, expected_sha256, options).await
}

async fn apply_prepared(
    db: &Db,
    run_id: i64,
    prepared: PreparedImport,
    expected_sha256: &str,
    options: CorrectionOptions,
) -> AppResult<CorrectionBatchSummary> {
    if prepared.parsed.source_sha256 != expected_sha256 {
        return Err(AppError::msg("导入内容已变化，请重新预览后再应用"));
    }
    let now = chrono::Utc::now().to_rfc3339();
    let stats_json = serde_json::to_string(&prepared.stats)?;
    let summary_json = serde_json::to_string(&prepared.computed)?;
    let options_json = serde_json::to_string(&options)?;
    let mut tx = db.pool.begin().await?;
    // 部分唯一索引要求先取消旧批次，再启用新批次。
    sqlx::query("UPDATE correction_batches SET active=0 WHERE run_id=? AND active=1")
        .bind(run_id)
        .execute(&mut *tx)
        .await?;
    let result = sqlx::query(
        "INSERT INTO correction_batches (run_id, source_name, source_format, source_sha256, options_json, stats_json, summary_json, imported_at, active) VALUES (?,?,?,?,?,?,?,?,1)",
    )
    .bind(run_id)
    .bind(&prepared.parsed.source_name)
    .bind(&prepared.parsed.source_format)
    .bind(&prepared.parsed.source_sha256)
    .bind(options_json)
    .bind(stats_json)
    .bind(summary_json)
    .bind(&now)
    .execute(&mut *tx)
    .await?;
    let batch_id = result.last_insert_rowid();

    let mut qb = sqlx::QueryBuilder::new(
        "INSERT INTO correction_items (batch_id, request_record_id, source_row, match_method, confidence, external_request_id, external_upstream_request_id, external_created_at_ms, external_is_stream, server_ttft_ms, ttft_not_applicable, server_e2e_ms, server_prompt_tokens, server_completion_tokens, corrected_status, corrected_error_class, server_status, server_end_reason) ",
    );
    qb.push_values(prepared.matches.iter(), |mut b, m| {
        let source = &prepared.parsed.rows[m.server_index];
        let local = &prepared.locals[m.local_index];
        let (ttft, ttft_na, status, error_class) = correction_values(source, local);
        b.push_bind(batch_id)
            .push_bind(local.id)
            .push_bind(source.source_row)
            .push_bind(m.method)
            .push_bind(m.confidence)
            .push_bind(&source.request_id)
            .push_bind(&source.upstream_request_id)
            .push_bind(source.created_at_ms)
            .push_bind(source.is_stream as i64)
            .push_bind(ttft)
            .push_bind(ttft_na as i64)
            .push_bind(source.use_time_ms)
            .push_bind(source.prompt_tokens)
            .push_bind(source.completion_tokens)
            .push_bind(status)
            .push_bind(error_class)
            .push_bind(&source.stream_status)
            .push_bind(&source.end_reason);
    });
    if !prepared.matches.is_empty() {
        qb.build().execute(&mut *tx).await?;
    }
    tx.commit().await?;
    batch_summary_from_prepared(batch_id, run_id, &prepared, now, true)
}

pub async fn list_batches(db: &Db, run_id: i64) -> AppResult<Vec<CorrectionBatchSummary>> {
    let rows = sqlx::query(
        "SELECT id, run_id, source_name, source_format, source_sha256, stats_json, imported_at, active FROM correction_batches WHERE run_id=? ORDER BY imported_at DESC",
    )
    .bind(run_id)
    .fetch_all(&db.pool)
    .await?;
    rows.iter().map(batch_summary_from_row).collect()
}

pub async fn set_active(db: &Db, run_id: i64, batch_id: Option<i64>) -> AppResult<()> {
    let mut tx = db.pool.begin().await?;
    sqlx::query("UPDATE correction_batches SET active=0 WHERE run_id=? AND active=1")
        .bind(run_id)
        .execute(&mut *tx)
        .await?;
    if let Some(id) = batch_id {
        let res = sqlx::query("UPDATE correction_batches SET active=1 WHERE id=? AND run_id=?")
            .bind(id)
            .bind(run_id)
            .execute(&mut *tx)
            .await?;
        if res.rows_affected() == 0 {
            return Err(AppError::msg("修正批次不存在或不属于该测试"));
        }
    }
    tx.commit().await?;
    Ok(())
}

pub async fn active_batch(db: &Db, run_id: i64) -> AppResult<Option<CorrectionBatchSummary>> {
    let row = sqlx::query(
        "SELECT id, run_id, source_name, source_format, source_sha256, stats_json, imported_at, active FROM correction_batches WHERE run_id=? AND active=1",
    )
    .bind(run_id)
    .fetch_optional(&db.pool)
    .await?;
    row.as_ref().map(batch_summary_from_row).transpose()
}

pub async fn active_overrides(
    db: &Db,
    run_id: i64,
) -> AppResult<(Option<CorrectionBatchSummary>, HashMap<i64, CorrectionOverride>)> {
    let Some(batch) = active_batch(db, run_id).await? else {
        return Ok((None, HashMap::new()));
    };
    let rows = sqlx::query(
        "SELECT request_record_id, server_ttft_ms, ttft_not_applicable, server_e2e_ms, server_prompt_tokens, server_completion_tokens, corrected_status, corrected_error_class FROM correction_items WHERE batch_id=?",
    )
    .bind(batch.batch_id)
    .fetch_all(&db.pool)
    .await?;
    let mut result = HashMap::with_capacity(rows.len());
    for r in rows {
        let id: i64 = r.try_get("request_record_id")?;
        result.insert(
            id,
            CorrectionOverride {
                ttft_ms: r.try_get("server_ttft_ms")?,
                ttft_not_applicable: r.try_get::<i64, _>("ttft_not_applicable")? != 0,
                e2e_ms: r.try_get("server_e2e_ms")?,
                prompt_tokens: r.try_get("server_prompt_tokens")?,
                completion_tokens: r.try_get("server_completion_tokens")?,
                status: r.try_get("corrected_status")?,
                error_class: r.try_get("corrected_error_class")?,
            },
        );
    }
    Ok((Some(batch), result))
}

pub async fn overlay_active_summary(db: &Db, summary: &mut RunSummary) -> AppResult<()> {
    let row = sqlx::query(
        "SELECT id, source_name, imported_at, stats_json, summary_json FROM correction_batches WHERE run_id=? AND active=1",
    )
    .bind(summary.id)
    .fetch_optional(&db.pool)
    .await?;
    let Some(row) = row else { return Ok(()); };
    let stats: BatchStats = serde_json::from_str(&row.try_get::<String, _>("stats_json")?)?;
    let computed: ComputedSummary = serde_json::from_str(&row.try_get::<String, _>("summary_json")?)?;
    overlay_summary(summary, &computed);
    summary.active_correction = Some(CorrectionBadge {
        batch_id: row.try_get("id")?,
        source_name: row.try_get("source_name")?,
        imported_at: row.try_get("imported_at")?,
        matched_records: stats.matched_records,
        total_records: summary.total_requests,
    });
    Ok(())
}

fn batch_summary_from_row(row: &sqlx::sqlite::SqliteRow) -> AppResult<CorrectionBatchSummary> {
    let stats: BatchStats = serde_json::from_str(&row.try_get::<String, _>("stats_json")?)?;
    Ok(CorrectionBatchSummary {
        batch_id: row.try_get("id")?,
        run_id: row.try_get("run_id")?,
        source_name: row.try_get("source_name")?,
        source_format: row.try_get("source_format")?,
        source_sha256: row.try_get("source_sha256")?,
        imported_at: row.try_get("imported_at")?,
        active: row.try_get::<i64, _>("active")? != 0,
        valid_rows: stats.valid_rows,
        invalid_rows: stats.invalid_rows,
        matched_records: stats.matched_records,
        request_id_matches: stats.request_id_matches,
        upstream_request_id_matches: stats.upstream_request_id_matches,
        time_matches: stats.time_matches,
        ambiguous_rows: stats.ambiguous_rows,
        unmatched_external_rows: stats.unmatched_external_rows,
        unmatched_local_records: stats.unmatched_local_records,
        clock_offset_ms: stats.clock_offset_ms,
        metrics: stats.metrics,
    })
}

fn batch_summary_from_prepared(
    batch_id: i64,
    run_id: i64,
    prepared: &PreparedImport,
    imported_at: String,
    active: bool,
) -> AppResult<CorrectionBatchSummary> {
    let s = &prepared.stats;
    Ok(CorrectionBatchSummary {
        batch_id,
        run_id,
        source_name: prepared.parsed.source_name.clone(),
        source_format: prepared.parsed.source_format.clone(),
        source_sha256: prepared.parsed.source_sha256.clone(),
        imported_at,
        active,
        valid_rows: s.valid_rows,
        invalid_rows: s.invalid_rows,
        matched_records: s.matched_records,
        request_id_matches: s.request_id_matches,
        upstream_request_id_matches: s.upstream_request_id_matches,
        time_matches: s.time_matches,
        ambiguous_rows: s.ambiguous_rows,
        unmatched_external_rows: s.unmatched_external_rows,
        unmatched_local_records: s.unmatched_local_records,
        clock_offset_ms: s.clock_offset_ms,
        metrics: s.metrics.clone(),
    })
}

async fn prepare(db: &Db, run_id: i64, path: &str, options: CorrectionOptions) -> AppResult<PreparedImport> {
    let parsed = parse_import(path, &options)?;
    prepare_parsed(db, run_id, parsed, options).await
}

async fn prepare_parsed(
    db: &Db,
    run_id: i64,
    parsed: ParsedImport,
    options: CorrectionOptions,
) -> AppResult<PreparedImport> {
    let run = sqlx::query("SELECT * FROM test_runs WHERE id=?")
        .bind(run_id)
        .fetch_optional(&db.pool)
        .await?
        .ok_or_else(|| AppError::msg("测试记录不存在"))?;
    let status: String = run.try_get("status")?;
    if !matches!(status.as_str(), "completed" | "aborted") {
        return Err(AppError::msg("仅已完成或已中止的测试可以导入修正数据"));
    }
    let summary = crate::commands::row_to_summary(&run)?;
    let started_at: Option<String> = run.try_get("started_at")?;
    let started_at_ms = started_at
        .as_deref()
        .and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok())
        .map(|v| v.timestamp_millis())
        .ok_or_else(|| AppError::msg("测试缺少可解析的开始时间，无法按时间关联"))?;
    let config_json: String = run.try_get("config_json")?;
    let config: crate::models::TestConfig = serde_json::from_str(&config_json)?;
    let mut locals = fetch_local_rows(db, run_id).await?;
    resolve_header_ids(&mut locals, &options, &config);
    let (matches, rows, mut stats) = match_rows(
        &parsed.rows,
        &locals,
        started_at_ms,
        &summary.model,
        &options,
    );
    stats.invalid_rows = parsed.invalid_rows;
    let computed = compute_summary(&summary, &locals, &parsed.rows, &matches, config.price_input, config.price_output);
    stats.metrics = metric_deltas(&summary, &computed);
    Ok(PreparedImport { parsed, locals, matches, rows, stats, computed })
}

fn parse_import(path: &str, options: &CorrectionOptions) -> AppResult<ParsedImport> {
    let source = Path::new(path);
    let metadata = std::fs::metadata(source)?;
    if metadata.len() > MAX_IMPORT_BYTES {
        return Err(AppError::msg("导入文件超过 50 MiB 上限"));
    }
    let source_name = source
        .file_name()
        .and_then(|v| v.to_str())
        .unwrap_or("server-log")
        .to_string();
    let bytes = std::fs::read(source)?;
    if bytes.len() as u64 > MAX_IMPORT_BYTES {
        return Err(AppError::msg("导入文件超过 50 MiB 上限"));
    }
    let source_sha256 = format!("{:x}", Sha256::digest(&bytes));
    let ext = source.extension().and_then(|v| v.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "json" => parse_json(&bytes, source_name, source_sha256),
        "csv" => parse_csv(&bytes, source_name, source_sha256),
        "xlsx" => parse_xlsx(&bytes, source_name, source_sha256, options.selected_sheet.as_deref()),
        _ => Err(AppError::msg("仅支持 JSON、CSV 或 XLSX 服务端日志文件")),
    }
}

fn parse_pasted_json(json_text: &str) -> AppResult<ParsedImport> {
    let bytes = json_text.as_bytes();
    if bytes.len() as u64 > MAX_IMPORT_BYTES {
        return Err(AppError::msg("粘贴内容超过 50 MiB 上限"));
    }
    let source_sha256 = format!("{:x}", Sha256::digest(bytes));
    parse_json(bytes, "粘贴 JSON".into(), source_sha256)
}

fn parse_json(bytes: &[u8], source_name: String, source_sha256: String) -> AppResult<ParsedImport> {
    let value: serde_json::Value = serde_json::from_slice(bytes)?;
    let rows = value.as_array().ok_or_else(|| AppError::msg("JSON 顶层必须是日志数组"))?;
    if rows.len() > MAX_IMPORT_ROWS {
        return Err(AppError::msg("导入记录超过 20 万行上限"));
    }
    let mut valid = Vec::new();
    let mut invalid = 0;
    for (i, value) in rows.iter().enumerate() {
        match parse_json_row(value, i as i64 + 2) {
            Ok(row) => valid.push(row),
            Err(_) => invalid += 1,
        }
    }
    if valid.is_empty() {
        return Err(AppError::msg("未读取到任何有效服务端日志行"));
    }
    Ok(ParsedImport { source_name, source_format: "json".into(), source_sha256, selected_sheet: None, candidate_sheets: vec![], rows: valid, invalid_rows: invalid })
}

fn parse_csv(bytes: &[u8], source_name: String, source_sha256: String) -> AppResult<ParsedImport> {
    let mut reader = csv::ReaderBuilder::new().flexible(true).from_reader(bytes);
    let headers = reader.headers().map_err(|e| AppError::msg(format!("CSV 表头读取失败: {e}")))?.clone();
    let map = header_map(headers.iter().map(str::to_string).collect())?;
    let mut valid = Vec::new();
    let mut invalid = 0;
    for (idx, record) in reader.records().enumerate() {
        if idx >= MAX_IMPORT_ROWS {
            return Err(AppError::msg("导入记录超过 20 万行上限"));
        }
        match record {
            Ok(record) => match parse_cells(&map, &record.iter().map(str::to_string).collect::<Vec<_>>(), idx as i64 + 2) {
                Ok(row) => valid.push(row),
                Err(_) => invalid += 1,
            },
            Err(_) => invalid += 1,
        }
    }
    if valid.is_empty() { return Err(AppError::msg("未读取到任何有效服务端日志行")); }
    Ok(ParsedImport { source_name, source_format: "csv".into(), source_sha256, selected_sheet: None, candidate_sheets: vec![], rows: valid, invalid_rows: invalid })
}

fn parse_xlsx(bytes: &[u8], source_name: String, source_sha256: String, requested_sheet: Option<&str>) -> AppResult<ParsedImport> {
    let mut workbook = open_workbook_auto_from_rs(Cursor::new(bytes)).map_err(|e| AppError::msg(format!("XLSX 打开失败: {e}")))?;
    let sheets = workbook.sheet_names().to_owned();
    let mut candidates: Vec<(String, Vec<Vec<String>>, HashMap<String, usize>)> = Vec::new();
    for name in sheets {
        let range = workbook
            .worksheet_range(&name)
            .map_err(|e| AppError::msg(format!("XLSX 工作表读取失败: {e}")))?;
        let values: Vec<Vec<String>> = range.rows().map(|r| r.iter().map(ToString::to_string).collect()).collect();
        let Some(header) = values.first() else { continue; };
        if let Ok(map) = header_map(header.clone()) {
            candidates.push((name, values, map));
        }
    }
    if candidates.is_empty() {
        return Err(AppError::msg("XLSX 中没有包含服务端日志必需字段的工作表"));
    }
    let candidate_sheets = candidates.iter().map(|(name, _, _)| name.clone()).collect::<Vec<_>>();
    let selected_index = match requested_sheet.map(str::trim).filter(|name| !name.is_empty()) {
        Some(requested) => candidates.iter().position(|(name, _, _)| name == requested)
            .ok_or_else(|| AppError::msg(format!("所选工作表不包含必需字段，可选：{}", candidate_sheets.join("、"))))?,
        None => 0,
    };
    let (sheet, values, map) = candidates.swap_remove(selected_index);
    if values.len().saturating_sub(1) > MAX_IMPORT_ROWS {
        return Err(AppError::msg("导入记录超过 20 万行上限"));
    }
    let mut valid = Vec::new();
    let mut invalid = 0;
    for (idx, cells) in values.iter().skip(1).enumerate() {
        match parse_cells(&map, cells, idx as i64 + 2) {
            Ok(row) => valid.push(row),
            Err(_) => invalid += 1,
        }
    }
    if valid.is_empty() { return Err(AppError::msg("未读取到任何有效服务端日志行")); }
    Ok(ParsedImport { source_name, source_format: "xlsx".into(), source_sha256, selected_sheet: Some(sheet), candidate_sheets, rows: valid, invalid_rows: invalid })
}

fn normalize_header(value: &str) -> String {
    value.trim_start_matches('\u{feff}').trim().to_ascii_lowercase()
}

fn header_map(headers: Vec<String>) -> AppResult<HashMap<String, usize>> {
    let map: HashMap<String, usize> = headers.into_iter().enumerate().map(|(i, h)| (normalize_header(&h), i)).collect();
    let missing: Vec<_> = REQUIRED_COLUMNS.iter().filter(|key| !map.contains_key(**key)).copied().collect();
    if !missing.is_empty() {
        return Err(AppError::msg(format!("缺少必需字段: {}", missing.join(", "))));
    }
    Ok(map)
}

fn parse_json_row(value: &serde_json::Value, source_row: i64) -> Result<ServerRow, String> {
    let object = value.as_object().ok_or_else(|| "非对象".to_string())?;
    for key in REQUIRED_COLUMNS {
        if !object.contains_key(*key) { return Err(format!("缺少 {key}")); }
    }
    let get = |key: &str| object.get(key).cloned().unwrap_or(serde_json::Value::Null);
    parse_server_values(
        source_row,
        get("request_id"), get("upstream_request_id"), get("created_at"), get("model_name"),
        get("is_stream"), get("prompt_tokens"), get("completion_tokens"), get("use_time"), get("other"),
    )
}

fn parse_cells(map: &HashMap<String, usize>, cells: &[String], source_row: i64) -> Result<ServerRow, String> {
    let get = |key: &str| -> serde_json::Value {
        map.get(key).and_then(|i| cells.get(*i)).map(|v| serde_json::Value::String(v.clone())).unwrap_or(serde_json::Value::Null)
    };
    parse_server_values(
        source_row,
        get("request_id"), get("upstream_request_id"), get("created_at"), get("model_name"),
        get("is_stream"), get("prompt_tokens"), get("completion_tokens"), get("use_time"), get("other"),
    )
}

fn as_text(value: serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(v) => (!v.trim().is_empty()).then(|| v.trim().to_string()),
        serde_json::Value::Number(v) => Some(v.to_string()),
        _ => None,
    }
}

fn as_f64(value: serde_json::Value) -> Option<f64> {
    match value {
        serde_json::Value::Number(v) => v.as_f64(),
        serde_json::Value::String(v) => v.trim().parse().ok(),
        _ => None,
    }
}

fn as_i64(value: serde_json::Value) -> Option<i64> {
    as_f64(value).filter(|v| v.is_finite()).map(|v| v.round() as i64)
}

fn as_stream(value: serde_json::Value) -> Option<bool> {
    match value {
        serde_json::Value::Bool(v) => Some(v),
        serde_json::Value::Number(v) => v.as_i64().map(|v| v != 0),
        serde_json::Value::String(v) => match v.trim().to_ascii_lowercase().as_str() {
            "1" | "true" => Some(true),
            "0" | "false" => Some(false),
            _ => None,
        },
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn parse_server_values(
    source_row: i64,
    request_id: serde_json::Value,
    upstream_request_id: serde_json::Value,
    created_at: serde_json::Value,
    model_name: serde_json::Value,
    is_stream: serde_json::Value,
    prompt_tokens: serde_json::Value,
    completion_tokens: serde_json::Value,
    use_time: serde_json::Value,
    other: serde_json::Value,
) -> Result<ServerRow, String> {
    let created_at = as_i64(created_at).filter(|v| *v > 0).ok_or_else(|| "created_at 非法".to_string())?;
    let is_stream = as_stream(is_stream).ok_or_else(|| "is_stream 非法".to_string())?;
    let use_time_ms = as_f64(use_time).filter(|v| v.is_finite() && *v >= 0.0).ok_or_else(|| "use_time 非法".to_string())? * 1000.0;
    let other: serde_json::Value = match other {
        serde_json::Value::String(v) => serde_json::from_str(&v).map_err(|_| "other JSON 解析失败".to_string())?,
        serde_json::Value::Object(_) => other,
        _ => return Err("other 缺失".into()),
    };
    let frt_ms = other.get("frt").and_then(|v| as_f64(v.clone()));
    let stream_status = other.get("stream_status").and_then(|v| v.get("status")).and_then(|v| as_text(v.clone())).map(|v| v.to_ascii_lowercase());
    let end_reason = other.get("stream_status").and_then(|v| v.get("end_reason")).and_then(|v| as_text(v.clone())).map(|v| v.to_ascii_lowercase());
    let prompt_tokens = as_i64(prompt_tokens).filter(|v| *v >= 0);
    let completion_tokens = as_i64(completion_tokens).filter(|v| *v >= 0);
    Ok(ServerRow {
        source_row,
        request_id: as_text(request_id),
        upstream_request_id: as_text(upstream_request_id),
        created_at_ms: created_at.saturating_mul(1000),
        model_name: as_text(model_name),
        is_stream,
        prompt_tokens,
        completion_tokens,
        use_time_ms,
        frt_ms,
        stream_status,
        end_reason,
    })
}

async fn fetch_local_rows(db: &Db, run_id: i64) -> AppResult<Vec<LocalRow>> {
    let rows = sqlx::query(
        "SELECT id, seq, is_stream, is_warmup, t_start_ms, ttft_ms, e2e_ms, tpot_ms, output_tokens_per_sec, prompt_tokens, completion_tokens, status, error_class, request_id, upstream_request_id, response_headers FROM request_records WHERE run_id=? ORDER BY seq",
    )
    .bind(run_id)
    .fetch_all(&db.pool)
    .await?;
    rows.iter().map(|r| Ok(LocalRow {
        id: r.try_get("id")?, seq: r.try_get("seq")?, is_stream: r.try_get::<i64, _>("is_stream")? != 0,
        is_warmup: r.try_get::<i64, _>("is_warmup")? != 0, t_start_ms: r.try_get("t_start_ms")?,
        ttft_ms: r.try_get("ttft_ms")?, e2e_ms: r.try_get("e2e_ms")?, tpot_ms: r.try_get("tpot_ms")?,
        tps: r.try_get("output_tokens_per_sec")?, prompt_tokens: r.try_get("prompt_tokens")?,
        completion_tokens: r.try_get("completion_tokens")?, status: r.try_get("status")?, error_class: r.try_get("error_class")?,
        request_id: r.try_get("request_id")?, upstream_request_id: r.try_get("upstream_request_id")?, response_headers: r.try_get("response_headers")?,
    })).collect()
}

fn resolve_header_ids(locals: &mut [LocalRow], options: &CorrectionOptions, config: &crate::models::TestConfig) {
    let request_header = options.request_id_header.as_deref().unwrap_or(&config.request_id_response_header).trim().to_ascii_lowercase();
    let upstream_header = options.upstream_request_id_header.as_deref()
        .or(config.upstream_request_id_response_header.as_deref())
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| !v.is_empty());
    for row in locals {
        let parsed: Option<serde_json::Map<String, serde_json::Value>> = row.response_headers.as_deref()
            .and_then(|v| serde_json::from_str::<serde_json::Value>(v).ok())
            .and_then(|v| v.as_object().cloned());
        if let Some(map) = parsed {
            if !request_header.is_empty() {
                row.request_id = map.get(&request_header).and_then(|v| v.as_str()).map(str::to_string).or(row.request_id.clone());
            }
            if let Some(header) = upstream_header.as_deref() {
                row.upstream_request_id = map.get(header).and_then(|v| v.as_str()).map(str::to_string).or(row.upstream_request_id.clone());
            }
        }
    }
}

fn match_rows(
    servers: &[ServerRow],
    locals: &[LocalRow],
    started_at_ms: i64,
    model: &str,
    options: &CorrectionOptions,
) -> (Vec<ResolvedMatch>, Vec<CorrectionPreviewRow>, BatchStats) {
    let mut state = vec!["unmatched".to_string(); servers.len()];
    let mut reason: Vec<Option<String>> = vec![None; servers.len()];
    let mut matched: Vec<Option<ResolvedMatch>> = vec![None; servers.len()];
    let mut used = HashSet::new();
    let mut id_map: HashMap<String, Vec<usize>> = HashMap::new();
    let mut upstream_map: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, row) in locals.iter().enumerate() {
        if let Some(id) = row.request_id.as_deref().filter(|v| !v.is_empty()) { id_map.entry(id.to_string()).or_default().push(i); }
        if let Some(id) = row.upstream_request_id.as_deref().filter(|v| !v.is_empty()) { upstream_map.entry(id.to_string()).or_default().push(i); }
    }
    let duplicate_server_ids: HashSet<String> = duplicates(servers.iter().filter_map(|s| s.request_id.clone()));
    let duplicate_upstream_ids: HashSet<String> = duplicates(servers.iter().filter_map(|s| s.upstream_request_id.clone()));
    let model_mismatch = |server: &ServerRow| !options.allow_model_mismatch && server.model_name.as_deref().is_some_and(|v| !v.eq_ignore_ascii_case(model));

    for (si, server) in servers.iter().enumerate() {
        if model_mismatch(server) {
            reason[si] = Some("model_name 与当前测试不一致".into());
            continue;
        }
        if let Some(id) = server.request_id.as_deref() {
            if duplicate_server_ids.contains(id) { state[si] = "ambiguous".into(); reason[si] = Some("外部 request_id 重复".into()); continue; }
            let candidates = id_map.get(id).cloned().unwrap_or_default();
            if candidates.len() == 1 && locals[candidates[0]].is_stream == server.is_stream && !used.contains(&candidates[0]) {
                let m = ResolvedMatch { server_index: si, local_index: candidates[0], method: "request_id", confidence: 1.0 };
                used.insert(candidates[0]); state[si] = "matched".into(); matched[si] = Some(m);
                continue;
            }
            if candidates.len() > 1 { state[si] = "ambiguous".into(); reason[si] = Some("本地 request_id 不唯一".into()); continue; }
        }
        if let Some(id) = server.upstream_request_id.as_deref() {
            if duplicate_upstream_ids.contains(id) { state[si] = "ambiguous".into(); reason[si] = Some("外部 upstream_request_id 重复".into()); continue; }
            let candidates = upstream_map.get(id).cloned().unwrap_or_default();
            if candidates.len() == 1 && locals[candidates[0]].is_stream == server.is_stream && !used.contains(&candidates[0]) {
                let m = ResolvedMatch { server_index: si, local_index: candidates[0], method: "upstream_request_id", confidence: 1.0 };
                used.insert(candidates[0]); state[si] = "matched".into(); matched[si] = Some(m);
                continue;
            }
            if candidates.len() > 1 { state[si] = "ambiguous".into(); reason[si] = Some("本地 upstream_request_id 不唯一".into()); continue; }
        }
    }

    let exact: Vec<_> = matched.iter().flatten().cloned().collect();
    let offset = options.clock_offset_ms.unwrap_or_else(|| estimate_offset(servers, locals, started_at_ms, &exact));
    let window = options.time_window_ms.unwrap_or(5_000).clamp(500, 60_000) as f64;
    let mut candidates: Vec<Vec<(usize, f64)>> = vec![Vec::new(); servers.len()];
    for (si, server) in servers.iter().enumerate() {
        if matched[si].is_some() || state[si] == "ambiguous" || model_mismatch(server) { continue; }
        for (li, local) in locals.iter().enumerate() {
            if used.contains(&li) || local.is_stream != server.is_stream { continue; }
            let Some(start) = local.t_start_ms else { continue; };
            let Some(e2e) = local.e2e_ms else { continue; };
            let end = started_at_ms as f64 + start + e2e + offset as f64;
            let residual = (server.created_at_ms as f64 - end).abs();
            if residual > window { continue; }
            let score = score(server, local, residual, window);
            candidates[si].push((li, score));
        }
        candidates[si].sort_by(|a, b| b.1.total_cmp(&a.1));
    }
    let mut best_for_local: HashMap<usize, (usize, f64)> = HashMap::new();
    for (si, values) in candidates.iter().enumerate() {
        if let Some((li, score)) = values.first() {
            let entry = best_for_local.entry(*li).or_insert((si, *score));
            if *score > entry.1 { *entry = (si, *score); }
        }
    }
    for (si, values) in candidates.iter().enumerate() {
        if values.is_empty() { reason[si] = Some("时间窗口内没有同类型候选".into()); continue; }
        let (li, score) = values[0];
        let next = values.get(1).map(|v| v.1).unwrap_or(0.0);
        let mutual = best_for_local.get(&li).is_some_and(|(other, _)| *other == si);
        if score >= 0.80 && score - next >= 0.10 && mutual {
            used.insert(li); state[si] = "matched".into();
            matched[si] = Some(ResolvedMatch { server_index: si, local_index: li, method: "time", confidence: score });
        } else {
            state[si] = "ambiguous".into();
            reason[si] = Some("时间候选不唯一或置信度不足".into());
        }
    }
    let matches: Vec<_> = matched.into_iter().flatten().collect();
    let mut stats = BatchStats {
        valid_rows: servers.len() as i64, invalid_rows: 0, matched_records: matches.len() as i64,
        request_id_matches: matches.iter().filter(|m| m.method == "request_id").count() as i64,
        upstream_request_id_matches: matches.iter().filter(|m| m.method == "upstream_request_id").count() as i64,
        time_matches: matches.iter().filter(|m| m.method == "time").count() as i64,
        ambiguous_rows: state.iter().filter(|v| v.as_str() == "ambiguous").count() as i64,
        unmatched_external_rows: state.iter().filter(|v| v.as_str() == "unmatched").count() as i64,
        unmatched_local_records: (locals.len() - used.len()) as i64,
        clock_offset_ms: offset, metrics: vec![],
    };
    let by_server: HashMap<usize, &ResolvedMatch> = matches.iter().map(|m| (m.server_index, m)).collect();
    let preview_rows = servers.iter().enumerate().map(|(si, server)| {
        let m = by_server.get(&si).copied();
        CorrectionPreviewRow {
            source_row: server.source_row,
            request_seq: m.map(|m| locals[m.local_index].seq),
            state: state[si].clone(), match_method: m.map(|m| m.method.to_string()), confidence: m.map(|m| m.confidence), reason: reason[si].clone(),
        }
    }).collect();
    // `invalid_rows` belongs to ParsedImport; prepare fills it in afterwards.
    stats.valid_rows = servers.len() as i64;
    (matches, preview_rows, stats)
}

fn duplicates(values: impl Iterator<Item = String>) -> HashSet<String> {
    let mut counts = HashMap::new();
    for value in values { *counts.entry(value).or_insert(0usize) += 1; }
    counts.into_iter().filter_map(|(value, count)| (count > 1).then_some(value)).collect()
}

fn estimate_offset(servers: &[ServerRow], locals: &[LocalRow], started_at_ms: i64, exact: &[ResolvedMatch]) -> i64 {
    let mut differences: Vec<i64> = exact.iter().filter_map(|m| {
        let local = &locals[m.local_index];
        Some(servers[m.server_index].created_at_ms - (started_at_ms as f64 + local.t_start_ms? + local.e2e_ms?).round() as i64)
    }).collect();
    if differences.is_empty() {
        let mut external: Vec<i64> = servers.iter().map(|s| s.created_at_ms).collect();
        let mut local: Vec<i64> = locals.iter().filter_map(|l| Some((started_at_ms as f64 + l.t_start_ms? + l.e2e_ms?).round() as i64)).collect();
        external.sort_unstable(); local.sort_unstable();
        let n = external.len().min(local.len()).min(101);
        for i in 0..n {
            let a = if n <= 1 { 0 } else { i * (external.len() - 1) / (n - 1) };
            let b = if n <= 1 { 0 } else { i * (local.len() - 1) / (n - 1) };
            differences.push(external[a] - local[b]);
        }
    }
    differences.sort_unstable();
    differences.get(differences.len() / 2).copied().unwrap_or(0)
}

fn score(server: &ServerRow, local: &LocalRow, residual: f64, window: f64) -> f64 {
    let time = (1.0 - residual / window).clamp(0.0, 1.0);
    let duration = local.e2e_ms.map(|local_ms| {
        (1.0 - (local_ms - server.use_time_ms).abs() / server.use_time_ms.max(5_000.0)).clamp(0.0, 1.0)
    }).unwrap_or(0.5);
    let token_score = |a: Option<i64>, b: Option<i64>| match (a, b) {
        (Some(a), Some(b)) => (1.0 - (a - b).unsigned_abs() as f64 / b.max(1) as f64).clamp(0.0, 1.0),
        _ => 0.5,
    };
    0.55 * time + 0.20 * duration + 0.10 * token_score(server.prompt_tokens, local.prompt_tokens) + 0.15 * token_score(server.completion_tokens, local.completion_tokens)
}

fn correction_values(server: &ServerRow, local: &LocalRow) -> (Option<f64>, bool, Option<String>, Option<String>) {
    let ttft = (server.is_stream && server.frt_ms.is_some_and(|v| v >= 0.0)).then_some(server.frt_ms).flatten();
    let ttft_na = !server.is_stream && server.frt_ms == Some(-1000.0);
    let failed = server.stream_status.as_deref() == Some("fail")
        || matches!(server.end_reason.as_deref(), Some("timeout" | "fail" | "error" | "cancelled"));
    let success = server.stream_status.as_deref() == Some("ok")
        && matches!(server.end_reason.as_deref(), Some("done" | "eof" | "stop"));
    let non_stream_success = !server.is_stream && server.stream_status.is_none()
        && server.use_time_ms >= 0.0 && server.completion_tokens.unwrap_or(0) > 0;
    let status = if failed { Some("fail".into()) } else if success || non_stream_success { Some("ok".into()) } else { None };
    let error_class = if status.as_deref() == Some("fail") {
        Some(if server.end_reason.as_deref() == Some("timeout") { "server_timeout".into() } else { "server_fail".into() })
    } else { local.error_class.clone().filter(|_| false) };
    (ttft, ttft_na, status, error_class)
}

fn effective_values(server: &ServerRow, local: &LocalRow) -> (Option<f64>, Option<f64>, Option<i64>, Option<i64>, String, Option<String>) {
    let (ttft, ttft_na, status, error) = correction_values(server, local);
    let ttft = if ttft_na { None } else { ttft.or(local.ttft_ms) };
    (
        ttft,
        Some(server.use_time_ms),
        server.prompt_tokens.or(local.prompt_tokens),
        server.completion_tokens.or(local.completion_tokens),
        status.unwrap_or_else(|| local.status.clone()),
        error.or_else(|| local.error_class.clone()),
    )
}

fn compute_summary(
    original: &RunSummary,
    locals: &[LocalRow],
    servers: &[ServerRow],
    matches: &[ResolvedMatch],
    price_input: Option<f64>,
    price_output: Option<f64>,
) -> ComputedSummary {
    let match_by_local: HashMap<usize, &ServerRow> = matches.iter().map(|m| (m.local_index, &servers[m.server_index])).collect();
    let mut ttft = Vec::new(); let mut e2e = Vec::new(); let mut tpot = Vec::new(); let mut tps = Vec::new();
    let mut success = 0i64; let mut failed = 0i64; let mut prompt = 0i64; let mut completion = 0i64; let mut errors: BTreeMap<String, i64> = BTreeMap::new();
    for (index, local) in locals.iter().enumerate() {
        let values = match_by_local.get(&index).map(|server| effective_values(server, local));
        let (eff_ttft, eff_e2e, eff_prompt, eff_completion, eff_status, eff_error) = values.unwrap_or_else(|| (
            local.ttft_ms, local.e2e_ms, local.prompt_tokens, local.completion_tokens, local.status.clone(), local.error_class.clone(),
        ));
        if local.is_warmup { continue; }
        prompt += eff_prompt.unwrap_or(0); completion += eff_completion.unwrap_or(0);
        if eff_status == "ok" {
            success += 1;
            if local.is_stream { if let Some(v) = eff_ttft { ttft.push(v); } }
            if let Some(v) = eff_e2e { e2e.push(v); }
            if match_by_local.contains_key(&index) {
                let rate = if local.is_stream {
                    match (eff_ttft, eff_e2e, eff_completion) { (Some(first), Some(end), Some(tokens)) if tokens >= 2 && end > first => Some((end - first) / (tokens - 1) as f64), _ => None }
                } else { None };
                if let Some(v) = rate { tpot.push(v); }
                let speed = if local.is_stream {
                    match (eff_ttft, eff_e2e, eff_completion) { (Some(first), Some(end), Some(tokens)) if end > first && tokens > 0 => Some(tokens as f64 / ((end - first) / 1000.0)), _ => None }
                } else { match (eff_e2e, eff_completion) { (Some(end), Some(tokens)) if end > 0.0 && tokens > 0 => Some(tokens as f64 / (end / 1000.0)), _ => None } };
                if let Some(v) = speed { tps.push(v); }
            } else {
                if let Some(v) = local.tpot_ms { tpot.push(v); }
                if let Some(v) = local.tps { tps.push(v); }
            }
        } else {
            failed += 1;
            *errors.entry(eff_error.unwrap_or_else(|| "unknown".into())).or_default() += 1;
        }
    }
    let pct = |values: &mut Vec<f64>, q: f64| -> Option<f64> { values.sort_by(f64::total_cmp); (!values.is_empty()).then(|| values[((values.len() as f64 - 1.0) * q).round() as usize]) };
    let avg = |values: &[f64]| (!values.is_empty()).then(|| values.iter().sum::<f64>() / values.len() as f64);
    let mut ttft_sorted = ttft.clone(); let mut e2e_sorted = e2e.clone(); let mut tpot_sorted = tpot.clone();
    let cost = match (price_input, price_output) { (Some(i), Some(o)) => Some(prompt as f64 * i / 1e6 + completion as f64 * o / 1e6), _ => original.cost_estimate };
    ComputedSummary {
        success_count: success, fail_count: failed, success_rate: (success + failed > 0).then(|| success as f64 / (success + failed) as f64),
        ttft_min: ttft.iter().copied().reduce(f64::min), ttft_avg: avg(&ttft), ttft_p50: pct(&mut ttft_sorted, 0.50), ttft_p90: pct(&mut ttft_sorted, 0.90), ttft_p95: pct(&mut ttft_sorted, 0.95), ttft_p99: pct(&mut ttft_sorted, 0.99), ttft_max: ttft.iter().copied().reduce(f64::max),
        e2e_p50: pct(&mut e2e_sorted, 0.50), e2e_p90: pct(&mut e2e_sorted, 0.90), e2e_p95: pct(&mut e2e_sorted, 0.95), e2e_p99: pct(&mut e2e_sorted, 0.99), e2e_avg: avg(&e2e),
        tpot_avg: avg(&tpot), tpot_p50: pct(&mut tpot_sorted, 0.50), tpot_p99: pct(&mut tpot_sorted, 0.99), tokens_per_sec_avg: avg(&tps),
        prompt_tokens: prompt, completion_tokens: completion, total_tokens: prompt + completion, error_breakdown: serde_json::to_string(&errors).unwrap_or_else(|_| "{}".into()), cost_estimate: cost,
    }
}

fn metric_deltas(original: &RunSummary, corrected: &ComputedSummary) -> Vec<CorrectionMetricDelta> {
    vec![
        delta("成功率", "%", original.success_rate.map(|v| v * 100.0), corrected.success_rate.map(|v| v * 100.0)),
        delta("TTFT P50", "ms", original.ttft_p50, corrected.ttft_p50), delta("TTFT P99", "ms", original.ttft_p99, corrected.ttft_p99),
        delta("E2E P50", "ms", original.e2e_p50, corrected.e2e_p50), delta("E2E P99", "ms", original.e2e_p99, corrected.e2e_p99),
        delta("TPOT 均值", "ms", original.tpot_avg, corrected.tpot_avg), delta("生成速率", "tok/s", original.tokens_per_sec_avg, corrected.tokens_per_sec_avg),
        delta("输入 tokens", "", Some(original.prompt_tokens as f64), Some(corrected.prompt_tokens as f64)), delta("输出 tokens", "", Some(original.completion_tokens as f64), Some(corrected.completion_tokens as f64)),
        delta("总 tokens", "", Some(original.total_tokens as f64), Some(corrected.total_tokens as f64)),
        delta("预估费用", "¥", original.cost_estimate, corrected.cost_estimate),
    ]
}

fn delta(name: &str, unit: &str, original: Option<f64>, corrected: Option<f64>) -> CorrectionMetricDelta {
    CorrectionMetricDelta { name: name.into(), unit: unit.into(), original, corrected }
}

fn overlay_summary(summary: &mut RunSummary, c: &ComputedSummary) {
    summary.success_count = c.success_count; summary.fail_count = c.fail_count; summary.success_rate = c.success_rate;
    summary.ttft_min = c.ttft_min; summary.ttft_avg = c.ttft_avg; summary.ttft_p50 = c.ttft_p50; summary.ttft_p90 = c.ttft_p90; summary.ttft_p95 = c.ttft_p95; summary.ttft_p99 = c.ttft_p99; summary.ttft_max = c.ttft_max;
    summary.e2e_p50 = c.e2e_p50; summary.e2e_p90 = c.e2e_p90; summary.e2e_p95 = c.e2e_p95; summary.e2e_p99 = c.e2e_p99; summary.e2e_avg = c.e2e_avg;
    summary.tpot_avg = c.tpot_avg; summary.tpot_p50 = c.tpot_p50; summary.tpot_p99 = c.tpot_p99; summary.tokens_per_sec_avg = c.tokens_per_sec_avg;
    summary.prompt_tokens = c.prompt_tokens; summary.completion_tokens = c.completion_tokens; summary.total_tokens = c.total_tokens; summary.error_breakdown = c.error_breakdown.clone(); summary.cost_estimate = c.cost_estimate;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn server(request_id: Option<&str>, created_at_ms: i64, stream: bool) -> ServerRow {
        ServerRow {
            source_row: 2,
            request_id: request_id.map(str::to_string),
            upstream_request_id: None,
            created_at_ms,
            model_name: Some("model-a".into()),
            is_stream: stream,
            prompt_tokens: Some(10),
            completion_tokens: Some(20),
            use_time_ms: 5_000.0,
            frt_ms: Some(if stream { 800.0 } else { -1000.0 }),
            stream_status: if stream { Some("ok".into()) } else { None },
            end_reason: if stream { Some("done".into()) } else { None },
        }
    }

    fn local(request_id: Option<&str>, start_ms: f64, stream: bool) -> LocalRow {
        LocalRow {
            id: 7,
            seq: 3,
            is_stream: stream,
            is_warmup: false,
            t_start_ms: Some(start_ms),
            ttft_ms: Some(900.0),
            e2e_ms: Some(5_000.0),
            tpot_ms: Some(100.0),
            tps: Some(10.0),
            prompt_tokens: Some(10),
            completion_tokens: Some(20),
            status: "ok".into(),
            error_class: None,
            request_id: request_id.map(str::to_string),
            upstream_request_id: None,
            response_headers: None,
        }
    }

    #[test]
    fn parses_bom_csv_and_nested_other() {
        let mut writer = csv::Writer::from_writer(Vec::new());
        writer.write_record([
            " created_at ", "use_time", "is_stream", "prompt_tokens", "completion_tokens", "other", "request_id", "model_name",
        ]).unwrap();
        writer.write_record([
            "1785318047", "6", "1", "33", "191",
            r#"{"frt":2659,"stream_status":{"status":"ok","end_reason":"done"}}"#,
            "req-1", "model-a",
        ]).unwrap();
        let mut bytes = b"\xef\xbb\xbf".to_vec();
        bytes.extend(writer.into_inner().unwrap());
        let parsed = parse_csv(&bytes, "server.csv".into(), "hash".into()).unwrap();
        assert_eq!(parsed.rows.len(), 1);
        assert_eq!(parsed.rows[0].request_id.as_deref(), Some("req-1"));
        assert_eq!(parsed.rows[0].frt_ms, Some(2659.0));
        assert_eq!(parsed.rows[0].stream_status.as_deref(), Some("ok"));
    }

    #[test]
    fn parses_json_other_object_and_marks_non_stream_ttft_not_applicable() {
        let raw = br#"[{"created_at":1785318047,"use_time":6,"is_stream":0,"prompt_tokens":33,"completion_tokens":191,"other":{"frt":-1000}}]"#;
        let parsed = parse_json(raw, "server.json".into(), "hash".into()).unwrap();
        let (ttft, not_applicable, status, _) = correction_values(&parsed.rows[0], &local(None, 0.0, false));
        assert_eq!(ttft, None);
        assert!(not_applicable);
        assert_eq!(status.as_deref(), Some("ok"));
    }

    #[test]
    fn parses_pasted_json_and_hashes_the_exact_input() {
        let raw = r#"[{"created_at":1785318047,"use_time":6,"is_stream":1,"prompt_tokens":33,"completion_tokens":191,"other":"{\"frt\":2659}"}]"#;
        let parsed = parse_pasted_json(raw).unwrap();
        assert_eq!(parsed.source_name, "粘贴 JSON");
        assert_eq!(parsed.source_format, "json");
        assert_eq!(parsed.rows.len(), 1);
        assert_eq!(parsed.source_sha256, format!("{:x}", Sha256::digest(raw.as_bytes())));
        assert!(parse_pasted_json("{}").is_err(), "粘贴内容必须是 JSON 数组");
    }

    #[test]
    fn matches_unique_ids_then_high_confidence_time_fallback() {
        let exact = match_rows(
            &[server(Some("req-1"), 1_006_000, true)],
            &[local(Some("req-1"), 1_000.0, true)],
            1_000_000,
            "model-a",
            &CorrectionOptions::default(),
        );
        assert_eq!(exact.0.len(), 1);
        assert_eq!(exact.0[0].method, "request_id");

        let timed = match_rows(
            &[server(None, 1_006_000, true)],
            &[local(None, 1_000.0, true)],
            1_000_000,
            "model-a",
            &CorrectionOptions::default(),
        );
        assert_eq!(timed.0.len(), 1);
        assert_eq!(timed.0[0].method, "time");
        assert!(timed.0[0].confidence >= 0.80);
    }

    #[test]
    fn duplicate_ids_and_server_timeout_are_never_silently_accepted() {
        let matches = match_rows(
            &[server(Some("same"), 1_006_000, true), server(Some("same"), 1_006_000, true)],
            &[local(Some("same"), 1_000.0, true)],
            1_000_000,
            "model-a",
            &CorrectionOptions::default(),
        );
        assert!(matches.0.is_empty());
        assert_eq!(matches.2.ambiguous_rows, 2);

        let mut timed_out = server(None, 1, true);
        timed_out.stream_status = Some("fail".into());
        timed_out.end_reason = Some("timeout".into());
        let (_, _, status, error) = correction_values(&timed_out, &local(None, 0.0, true));
        assert_eq!(status.as_deref(), Some("fail"));
        assert_eq!(error.as_deref(), Some("server_timeout"));
    }

    #[tokio::test]
    async fn apply_creates_auditable_batch_without_mutating_local_records() {
        let dir = std::env::temp_dir().join(format!("sb-correction-{}-{}", std::process::id(), line!()));
        let db = crate::db::Db::init(dir.clone()).await.unwrap();
        let config = crate::engine::client::tests_cfg().sanitized();
        sqlx::query(
            "INSERT INTO test_runs (channel_tag, protocol, model, base_url, config_json, status, started_at, total_requests, success_count, fail_count, error_breakdown) VALUES ('t','openai','m','https://example.test/v1',?,'completed','2026-01-01T00:00:00Z',1,0,1,'{\"local_failure\":1}')",
        )
        .bind(serde_json::to_string(&config).unwrap())
        .execute(&db.pool).await.unwrap();
        sqlx::query(
            "INSERT INTO request_records (run_id, seq, is_stream, is_warmup, t_start_ms, ttft_ms, e2e_ms, prompt_tokens, completion_tokens, status, error_class, request_id) VALUES (1,0,1,0,0,1500,9000,1,2,'fail','local_failure','req-1')",
        )
        .execute(&db.pool).await.unwrap();
        let source = dir.join("server.json");
        std::fs::write(&source, serde_json::json!([{
            "created_at": 1767225609i64, "use_time": 5, "is_stream": 1,
            "prompt_tokens": 10, "completion_tokens": 20, "request_id": "req-1", "model_name": "m",
            "other": {"frt": 800, "stream_status": {"status":"ok", "end_reason":"done"}}
        }]).to_string()).unwrap();

        let path = source.to_string_lossy().to_string();
        let previewed = preview(&db, 1, &path, CorrectionOptions::default()).await.unwrap();
        assert_eq!(previewed.matched_records, 1);
        let batch = apply(&db, 1, &path, &previewed.source_sha256, CorrectionOptions::default()).await.unwrap();
        assert!(batch.active);
        assert_eq!(batch.request_id_matches, 1);
        let original: (Option<f64>, Option<i64>, String) = sqlx::query_as(
            "SELECT ttft_ms, completion_tokens, status FROM request_records WHERE run_id=1",
        ).fetch_one(&db.pool).await.unwrap();
        assert_eq!(original, (Some(1500.0), Some(2), "fail".into()));

        let report = crate::report::data::build_report_data(&db, 1, false).await.unwrap();
        assert!(report.correction.is_some());
        assert_eq!(report.run.success_count, 1);
        assert_eq!(report.run.ttft_p50, Some(800.0));
        assert_eq!(report.run.completion_tokens, 20);
        let html = crate::report::render_report(&report).unwrap();
        assert!(!html.contains("服务端数据修正"));
        assert!(!html.contains("server.json"));
        set_active(&db, 1, None).await.unwrap();
        assert!(active_batch(&db, 1).await.unwrap().is_none());

        let pasted = serde_json::json!([{
            "created_at": 1767225609i64, "use_time": 5, "is_stream": 1,
            "prompt_tokens": 10, "completion_tokens": 20, "request_id": "req-1", "model_name": "m",
            "other": {"frt": 800, "stream_status": {"status":"ok", "end_reason":"done"}}
        }]).to_string();
        let previewed = preview_pasted(&db, 1, &pasted, CorrectionOptions::default()).await.unwrap();
        let changed = format!(" {pasted}");
        assert!(apply_pasted(&db, 1, &changed, &previewed.source_sha256, CorrectionOptions::default())
            .await
            .is_err(), "预览后的粘贴内容变化必须拒绝应用");
        let pasted_batch = apply_pasted(&db, 1, &pasted, &previewed.source_sha256, CorrectionOptions::default()).await.unwrap();
        assert_eq!(pasted_batch.source_name, "粘贴 JSON");
        let stored_name: String = sqlx::query_scalar("SELECT source_name FROM correction_batches WHERE id=?")
            .bind(pasted_batch.batch_id)
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(stored_name, "粘贴 JSON");

        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    #[ignore = "requires the user-provided wangxian_kimi_k3.xlsx fixture"]
    fn wangxian_xlsx_acceptance_fixture() {
        let path = "/Users/wuwei/Downloads/wangxian_kimi_k3.xlsx";
        let parsed = parse_import(path, &CorrectionOptions::default()).unwrap();
        assert_eq!(parsed.selected_sheet.as_deref(), parsed.candidate_sheets.first().map(String::as_str));
        assert_eq!(parsed.rows.len(), 100);
        assert_eq!(parsed.rows.iter().filter(|row| row.is_stream).count(), 90);
        assert_eq!(parsed.rows.iter().filter(|row| !row.is_stream).count(), 10);
        assert_eq!(parsed.rows.iter().filter(|row| !row.is_stream && row.frt_ms == Some(-1000.0)).count(), 10);
    }
}
