//! Tauri 命令层：全部 IPC 入口。签名即契约（与 src/ipc.ts 对应）。

use sqlx::Row;
use tauri::State;
use tokio::time::Instant;

use crate::db::{db_size_bytes, Db};
use crate::error::{AppError, AppResult};
use crate::models::*;
use crate::protocol::adapter_for;

/// 全局状态：lib.rs 在 setup 时注入
pub struct AppState {
    pub db: Db,
    /// 同一时刻至多一个活动 run
    pub active_run: tokio::sync::Mutex<Option<crate::engine::RunHandle>>,
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339()
}

// ---------------------------------------------------------------------------
// 渠道预设（FR-1）
// ---------------------------------------------------------------------------

fn row_to_preset(row: &sqlx::sqlite::SqliteRow) -> AppResult<ChannelPreset> {
    let protocol_str: String = row.try_get("protocol")?;
    let protocol = match protocol_str.as_str() {
        "claude" => Protocol::Claude,
        "gemini" => Protocol::Gemini,
        _ => Protocol::OpenAI,
    };
    let headers_json: String = row.try_get("custom_headers")?;
    Ok(ChannelPreset {
        id: Some(row.try_get("id")?),
        name: row.try_get("name")?,
        protocol,
        base_url: row.try_get("base_url")?,
        api_key: row.try_get("api_key")?,
        default_model: row.try_get("default_model")?,
        custom_headers: serde_json::from_str(&headers_json).unwrap_or_default(),
        request_id_response_header: row
            .try_get::<Option<String>, _>("request_id_response_header")?
            .filter(|v| !v.trim().is_empty())
            .unwrap_or_else(|| "x-oneapi-request-id".into()),
        upstream_request_id_response_header: row.try_get("upstream_request_id_response_header")?,
        endpoint_override: row.try_get("endpoint_override")?,
        price_input: row.try_get("price_input")?,
        price_output: row.try_get("price_output")?,
        note: row.try_get("note")?,
        created_at: row.try_get("created_at")?,
        updated_at: row.try_get("updated_at")?,
    })
}

/// 列表返回时 api_key 字段替换为掩码
#[tauri::command]
pub async fn list_presets(state: State<'_, AppState>) -> AppResult<Vec<ChannelPreset>> {
    let rows = sqlx::query("SELECT * FROM channel_presets ORDER BY updated_at DESC")
        .fetch_all(&state.db.pool)
        .await?;
    rows.iter()
        .map(|r| {
            let mut p = row_to_preset(r)?;
            p.api_key = mask_api_key(&p.api_key);
            Ok(p)
        })
        .collect()
}

/// 编辑用：返回完整 Key（仅本机 IPC）
#[tauri::command]
pub async fn get_preset(state: State<'_, AppState>, id: i64) -> AppResult<ChannelPreset> {
    let row = sqlx::query("SELECT * FROM channel_presets WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db.pool)
        .await?
        .ok_or_else(|| AppError::msg("渠道不存在"))?;
    row_to_preset(&row)
}

#[tauri::command]
pub async fn save_preset(state: State<'_, AppState>, preset: ChannelPreset) -> AppResult<i64> {
    if preset.name.trim().is_empty() || preset.base_url.trim().is_empty() {
        return Err(AppError::msg("渠道名称与 baseUrl 必填"));
    }
    let headers_json = serde_json::to_string(&preset.custom_headers)?;
    let ts = now();
    match preset.id {
        Some(id) => {
            sqlx::query(
                r#"UPDATE channel_presets SET name=?, protocol=?, base_url=?, api_key=?,
                   default_model=?, custom_headers=?, request_id_response_header=?, upstream_request_id_response_header=?, endpoint_override=?, price_input=?,
                   price_output=?, note=?, updated_at=? WHERE id=?"#,
            )
            .bind(preset.name.trim())
            .bind(preset.protocol.as_str())
            .bind(preset.base_url.trim())
            .bind(&preset.api_key)
            .bind(&preset.default_model)
            .bind(&headers_json)
            .bind(preset.request_id_response_header.trim())
            .bind(&preset.upstream_request_id_response_header)
            .bind(&preset.endpoint_override)
            .bind(preset.price_input)
            .bind(preset.price_output)
            .bind(&preset.note)
            .bind(&ts)
            .bind(id)
            .execute(&state.db.pool)
            .await?;
            Ok(id)
        }
        None => {
            let res = sqlx::query(
                r#"INSERT INTO channel_presets
                   (name, protocol, base_url, api_key, default_model, custom_headers,
                    request_id_response_header, upstream_request_id_response_header, endpoint_override, price_input, price_output, note, created_at, updated_at)
                   VALUES (?,?,?,?,?,?,?,?,?,?,?,?,?,?)"#,
            )
            .bind(preset.name.trim())
            .bind(preset.protocol.as_str())
            .bind(preset.base_url.trim())
            .bind(&preset.api_key)
            .bind(&preset.default_model)
            .bind(&headers_json)
            .bind(preset.request_id_response_header.trim())
            .bind(&preset.upstream_request_id_response_header)
            .bind(&preset.endpoint_override)
            .bind(preset.price_input)
            .bind(preset.price_output)
            .bind(&preset.note)
            .bind(&ts)
            .bind(&ts)
            .execute(&state.db.pool)
            .await?;
            Ok(res.last_insert_rowid())
        }
    }
}

#[tauri::command]
pub async fn delete_preset(state: State<'_, AppState>, id: i64) -> AppResult<()> {
    sqlx::query("DELETE FROM channel_presets WHERE id = ?")
        .bind(id)
        .execute(&state.db.pool)
        .await?;
    Ok(())
}

/// 连通性快测（FR-1.5）：1 条最小非流式请求，返回状态码 + 首包耗时 + 脱敏摘要
#[tauri::command]
pub async fn test_connection(config: TestConfig) -> AppResult<ConnTestResult> {
    let mut cfg = config;
    cfg.max_tokens = 1;
    let adapter = adapter_for(cfg.protocol);
    let built = adapter.build_request(&cfg, "ping", false);

    let client = crate::engine::client::build_client(&cfg)?;
    let mut req = client.post(&built.url);
    for (k, v) in &built.headers {
        req = req.header(k, v);
    }
    req = req.json(&built.body).timeout(std::time::Duration::from_secs(30));

    let started = Instant::now();
    match req.send().await {
        Ok(resp) => {
            let latency_ms = started.elapsed().as_secs_f64() * 1000.0;
            let code = resp.status().as_u16();
            let body = resp.text().await.unwrap_or_default();
            let summary: String = redact_secret(&body, &cfg.api_key)
                .replace(['\n', '\r'], " ")
                .chars()
                .take(200)
                .collect();
            Ok(ConnTestResult { ok: (200..300).contains(&code), http_code: Some(code), latency_ms, summary })
        }
        Err(e) => {
            let latency_ms = started.elapsed().as_secs_f64() * 1000.0;
            let summary: String =
                redact_secret(&e.to_string(), &cfg.api_key).chars().take(200).collect();
            Ok(ConnTestResult { ok: false, http_code: None, latency_ms, summary })
        }
    }
}

// ---------------------------------------------------------------------------
// 测试控制（FR-3 / FR-4.6）
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn start_test(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    config: TestConfig,
    channel_tag: String,
    note: Option<String>,
) -> AppResult<i64> {
    validate_channel_tag(&channel_tag)?;
    let mut active = state.active_run.lock().await;

    // 已有活动 run：句柄存在且既未取消、DB 状态仍为 running 时拒绝
    if let Some(h) = active.as_ref() {
        if !h.cancel.is_cancelled() {
            let status: Option<String> =
                sqlx::query_scalar("SELECT status FROM test_runs WHERE id = ?")
                    .bind(h.run_id)
                    .fetch_optional(&state.db.pool)
                    .await?;
            if status.as_deref() == Some("running") {
                return Err(AppError::msg("已有测试进行中，请先停止或等待完成"));
            }
        }
    }

    let handle =
        crate::engine::start_run(app, state.db.clone(), config, channel_tag, note).await?;
    let run_id = handle.run_id;
    *active = Some(handle);
    Ok(run_id)
}

#[tauri::command]
pub async fn pause_test(state: State<'_, AppState>) -> AppResult<()> {
    let active = state.active_run.lock().await;
    let h = active.as_ref().ok_or_else(|| AppError::msg("当前没有进行中的测试"))?;
    h.pause();
    Ok(())
}

#[tauri::command]
pub async fn resume_test(state: State<'_, AppState>) -> AppResult<()> {
    let active = state.active_run.lock().await;
    let h = active.as_ref().ok_or_else(|| AppError::msg("当前没有进行中的测试"))?;
    h.resume();
    Ok(())
}

#[tauri::command]
pub async fn stop_test(state: State<'_, AppState>) -> AppResult<()> {
    let active = state.active_run.lock().await;
    let h = active.as_ref().ok_or_else(|| AppError::msg("当前没有进行中的测试"))?;
    h.stop();
    Ok(())
}

// ---------------------------------------------------------------------------
// 历史管理（FR-9）
// ---------------------------------------------------------------------------

pub(crate) fn row_to_summary(row: &sqlx::sqlite::SqliteRow) -> AppResult<RunSummary> {
    Ok(RunSummary {
        id: row.try_get("id")?,
        channel_tag: row.try_get("channel_tag")?,
        note: row.try_get("note")?,
        tag_edited_at: row.try_get("tag_edited_at")?,
        preset_id: row.try_get("preset_id")?,
        protocol: row.try_get("protocol")?,
        model: row.try_get("model")?,
        base_url: row.try_get("base_url")?,
        status: row.try_get("status")?,
        stop_reason: row.try_get("stop_reason")?,
        started_at: row.try_get("started_at")?,
        finished_at: row.try_get("finished_at")?,
        duration_ms: row.try_get("duration_ms")?,
        total_requests: row.try_get("total_requests")?,
        success_count: row.try_get("success_count")?,
        fail_count: row.try_get("fail_count")?,
        success_rate: row.try_get("success_rate")?,
        expected_rpm: row.try_get("expected_rpm")?,
        actual_rpm: row.try_get("actual_rpm")?,
        dispatch_rpm: row.try_get("dispatch_rpm")?,
        rps: row.try_get("rps")?,
        peak_rps: row.try_get("peak_rps")?,
        ttft_min: row.try_get("ttft_min")?,
        ttft_avg: row.try_get("ttft_avg")?,
        ttft_p50: row.try_get("ttft_p50")?,
        ttft_p90: row.try_get("ttft_p90")?,
        ttft_p95: row.try_get("ttft_p95")?,
        ttft_p99: row.try_get("ttft_p99")?,
        ttft_max: row.try_get("ttft_max")?,
        e2e_p50: row.try_get("e2e_p50")?,
        e2e_p90: row.try_get("e2e_p90")?,
        e2e_p95: row.try_get("e2e_p95")?,
        e2e_p99: row.try_get("e2e_p99")?,
        e2e_avg: row.try_get("e2e_avg")?,
        tpot_avg: row.try_get("tpot_avg")?,
        tpot_p50: row.try_get("tpot_p50")?,
        tpot_p99: row.try_get("tpot_p99")?,
        tokens_per_sec_avg: row.try_get("tokens_per_sec_avg")?,
        conn_avg: row.try_get("conn_avg")?,
        prompt_tokens: row.try_get("prompt_tokens")?,
        completion_tokens: row.try_get("completion_tokens")?,
        total_tokens: row.try_get("total_tokens")?,
        usage_source_ratio: row.try_get("usage_source_ratio")?,
        error_breakdown: row.try_get("error_breakdown")?,
        cost_estimate: row.try_get("cost_estimate")?,
        active_correction: None,
    })
}

/// 崩溃遗留恢复：running 但无活动句柄的记录标记为 aborted（PRD 可靠性要求）
async fn recover_crashed_runs(state: &State<'_, AppState>) -> AppResult<()> {
    let active_id = state.active_run.lock().await.as_ref().map(|h| h.run_id).unwrap_or(-1);
    sqlx::query(
        "UPDATE test_runs SET status='aborted', stop_reason='crash_recovered', finished_at=?
         WHERE status='running' AND id != ?",
    )
    .bind(now())
    .bind(active_id)
    .execute(&state.db.pool)
    .await?;
    Ok(())
}

#[tauri::command]
pub async fn list_runs(state: State<'_, AppState>, filter: RunFilter) -> AppResult<Vec<RunSummary>> {
    recover_crashed_runs(&state).await?;

    let mut qb = sqlx::QueryBuilder::new("SELECT * FROM test_runs WHERE 1=1");
    if let Some(tag) = filter.channel_tag.as_deref().filter(|s| !s.trim().is_empty()) {
        qb.push(" AND channel_tag = ").push_bind(tag.trim().to_string());
    }
    if let Some(proto) = filter.protocol.as_deref().filter(|s| !s.trim().is_empty()) {
        qb.push(" AND protocol = ").push_bind(proto.trim().to_string());
    }
    if let Some(model) = filter.model.as_deref().filter(|s| !s.trim().is_empty()) {
        qb.push(" AND model LIKE ").push_bind(format!("%{}%", model.trim()));
    }
    if let Some(from) = filter.date_from.as_deref().filter(|s| !s.trim().is_empty()) {
        qb.push(" AND started_at >= ").push_bind(from.trim().to_string());
    }
    if let Some(to) = filter.date_to.as_deref().filter(|s| !s.trim().is_empty()) {
        // 含当日：加一天
        let next = chrono::NaiveDate::parse_from_str(to.trim(), "%Y-%m-%d")
            .map(|d| (d + chrono::Duration::days(1)).format("%Y-%m-%d").to_string())
            .unwrap_or_else(|_| to.trim().to_string());
        qb.push(" AND started_at < ").push_bind(next);
    }
    if let Some(kw) = filter.keyword.as_deref().filter(|s| !s.trim().is_empty()) {
        let like = format!("%{}%", kw.trim());
        qb.push(" AND (note LIKE ")
            .push_bind(like.clone())
            .push(" OR channel_tag LIKE ")
            .push_bind(like)
            .push(")");
    }
    qb.push(" ORDER BY started_at DESC");

    let rows = qb.build().fetch_all(&state.db.pool).await?;
    let mut summaries = rows.iter().map(row_to_summary).collect::<AppResult<Vec<_>>>()?;
    for summary in &mut summaries {
        crate::correction::overlay_active_summary(&state.db, summary).await?;
    }
    Ok(summaries)
}

#[tauri::command]
pub async fn get_run(state: State<'_, AppState>, id: i64) -> AppResult<RunDetail> {
    let row = sqlx::query("SELECT * FROM test_runs WHERE id = ?")
        .bind(id)
        .fetch_optional(&state.db.pool)
        .await?
        .ok_or_else(|| AppError::msg("测试记录不存在"))?;
    let mut summary = row_to_summary(&row)?;
    crate::correction::overlay_active_summary(&state.db, &mut summary).await?;
    let config_json: String = row.try_get("config_json")?;
    let config: TestConfig = serde_json::from_str(&config_json)?;
    Ok(RunDetail { summary, config })
}

fn row_to_log(row: &sqlx::sqlite::SqliteRow) -> AppResult<RequestLogRow> {
    let correction_batch_id = row.try_get::<Option<i64>, _>("correction_batch_id").unwrap_or(None);
    let correction = correction_batch_id.map(|batch_id| RequestCorrectionInfo {
        batch_id,
        match_method: row.try_get::<String, _>("match_method").unwrap_or_else(|_| "unknown".into()),
        confidence: row.try_get::<f64, _>("confidence").unwrap_or(0.0),
        original_ttft_ms: row.try_get::<Option<f64>, _>("original_ttft_ms").unwrap_or(None),
        effective_status: row.try_get::<String, _>("status").unwrap_or_else(|_| "unknown".into()),
        effective_ttft_ms: row.try_get::<Option<f64>, _>("effective_ttft_ms").unwrap_or(None),
        ttft_not_applicable: row.try_get::<i64, _>("ttft_not_applicable").unwrap_or(0) != 0,
        original_e2e_ms: row.try_get::<Option<f64>, _>("original_e2e_ms").unwrap_or(None),
        effective_e2e_ms: row.try_get::<Option<f64>, _>("effective_e2e_ms").unwrap_or(None),
        original_prompt_tokens: row.try_get::<Option<i64>, _>("original_prompt_tokens").unwrap_or(None),
        effective_prompt_tokens: row.try_get::<Option<i64>, _>("effective_prompt_tokens").unwrap_or(None),
        original_completion_tokens: row.try_get::<Option<i64>, _>("original_completion_tokens").unwrap_or(None),
        effective_completion_tokens: row.try_get::<Option<i64>, _>("effective_completion_tokens").unwrap_or(None),
    });
    Ok(RequestLogRow {
        seq: row.try_get("seq")?,
        is_stream: row.try_get::<i64, _>("is_stream")? != 0,
        is_warmup: row.try_get::<i64, _>("is_warmup")? != 0,
        t_start_ms: row.try_get("t_start_ms")?,
        status: row.try_get("status")?,
        http_code: row.try_get("http_code")?,
        error_class: row.try_get("error_class")?,
        request_url: row.try_get("request_url")?,
        request_body: row.try_get("request_body")?,
        error_snippet: row.try_get("error_snippet")?,
        response_headers: row.try_get::<Option<String>, _>("response_headers").unwrap_or(None),
        request_id: row.try_get::<Option<String>, _>("request_id").unwrap_or(None),
        upstream_request_id: row.try_get::<Option<String>, _>("upstream_request_id").unwrap_or(None),
        correction,
    })
}

/// 请求记录页：分页查询某次测试的逐请求 URL/body/响应头。
/// 成功响应内容按设计不落库；only_failed=true 时仅返回失败请求。
#[tauri::command]
pub async fn get_request_logs(
    state: State<'_, AppState>,
    run_id: i64,
    only_failed: bool,
    offset: i64,
    limit: i64,
) -> AppResult<RequestLogPage> {
    let limit = limit.clamp(1, 500);
    let offset = offset.max(0);

    let mut qb = sqlx::QueryBuilder::new(
        "SELECT r.seq, r.is_stream, r.is_warmup, r.t_start_ms, COALESCE(ci.corrected_status, r.status) AS status, r.http_code, COALESCE(ci.corrected_error_class, r.error_class) AS error_class, r.request_url, r.request_body, r.error_snippet, r.response_headers, r.request_id, r.upstream_request_id, ci.batch_id AS correction_batch_id, ci.match_method, ci.confidence, r.ttft_ms AS original_ttft_ms, r.e2e_ms AS original_e2e_ms, r.prompt_tokens AS original_prompt_tokens, r.completion_tokens AS original_completion_tokens, COALESCE(ci.ttft_not_applicable, 0) AS ttft_not_applicable, CASE WHEN ci.ttft_not_applicable=1 THEN NULL ELSE COALESCE(ci.server_ttft_ms, r.ttft_ms) END AS effective_ttft_ms, COALESCE(ci.server_e2e_ms, r.e2e_ms) AS effective_e2e_ms, COALESCE(ci.server_prompt_tokens, r.prompt_tokens) AS effective_prompt_tokens, COALESCE(ci.server_completion_tokens, r.completion_tokens) AS effective_completion_tokens FROM request_records r LEFT JOIN correction_batches cb ON cb.run_id=r.run_id AND cb.active=1 LEFT JOIN correction_items ci ON ci.batch_id=cb.id AND ci.request_record_id=r.id WHERE r.run_id = ",
    );
    qb.push_bind(run_id);
    if only_failed {
        qb.push(" AND COALESCE(ci.corrected_status, r.status) = 'fail'");
    }
    qb.push(" ORDER BY seq LIMIT ").push_bind(limit).push(" OFFSET ").push_bind(offset);
    let rows = qb.build().fetch_all(&state.db.pool).await?;
    let items = rows.iter().map(row_to_log).collect::<AppResult<Vec<_>>>()?;

    let mut cb = sqlx::QueryBuilder::new("SELECT COUNT(*) FROM request_records r LEFT JOIN correction_batches cb ON cb.run_id=r.run_id AND cb.active=1 LEFT JOIN correction_items ci ON ci.batch_id=cb.id AND ci.request_record_id=r.id WHERE r.run_id = ");
    cb.push_bind(run_id);
    if only_failed {
        cb.push(" AND COALESCE(ci.corrected_status, r.status) = 'fail'");
    }
    let total: i64 = cb.build_query_scalar().fetch_one(&state.db.pool).await?;

    Ok(RequestLogPage { rows: items, total })
}

// ---------------------------------------------------------------------------
// 服务端日志修正
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn preview_data_correction(
    state: State<'_, AppState>,
    run_id: i64,
    path: String,
    options: CorrectionOptions,
) -> AppResult<CorrectionPreview> {
    crate::correction::preview(&state.db, run_id, &path, options).await
}

#[tauri::command]
pub async fn preview_pasted_data_correction(
    state: State<'_, AppState>,
    run_id: i64,
    json_text: String,
    options: CorrectionOptions,
) -> AppResult<CorrectionPreview> {
    crate::correction::preview_pasted(&state.db, run_id, &json_text, options).await
}

#[tauri::command]
pub async fn apply_data_correction(
    state: State<'_, AppState>,
    run_id: i64,
    path: String,
    expected_sha256: String,
    options: CorrectionOptions,
) -> AppResult<CorrectionBatchSummary> {
    crate::correction::apply(&state.db, run_id, &path, &expected_sha256, options).await
}

#[tauri::command]
pub async fn apply_pasted_data_correction(
    state: State<'_, AppState>,
    run_id: i64,
    json_text: String,
    expected_sha256: String,
    options: CorrectionOptions,
) -> AppResult<CorrectionBatchSummary> {
    crate::correction::apply_pasted(&state.db, run_id, &json_text, &expected_sha256, options).await
}

#[tauri::command]
pub async fn list_data_corrections(
    state: State<'_, AppState>,
    run_id: i64,
) -> AppResult<Vec<CorrectionBatchSummary>> {
    crate::correction::list_batches(&state.db, run_id).await
}

#[tauri::command]
pub async fn set_active_data_correction(
    state: State<'_, AppState>,
    run_id: i64,
    batch_id: Option<i64>,
) -> AppResult<()> {
    crate::correction::set_active(&state.db, run_id, batch_id).await
}

/// 删除单条测试记录：级联删表 + 删原始 jsonl 冷日志。单条与批量删除共用此实现。
async fn delete_run_impl(db: &Db, id: i64) -> AppResult<()> {
    let result = sqlx::query("DELETE FROM test_runs WHERE id = ?")
        .bind(id)
        .execute(&db.pool)
        .await?;
    if result.rows_affected() == 0 {
        return Err(AppError::msg("测试记录不存在或已被删除"));
    }
    if let Err(e) = tokio::fs::remove_file(db.raw_path(id)).await {
        if e.kind() != std::io::ErrorKind::NotFound {
            tracing::warn!(run_id = id, "raw log file removal failed: {e}");
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn delete_run(state: State<'_, AppState>, id: i64) -> AppResult<()> {
    delete_run_impl(&state.db, id).await?;
    // 自动整理：删除已经成功了，瘦身失败不应该让这次删除报错，只记警告
    if let Err(e) = vacuum_impl(&state.db).await {
        tracing::warn!("vacuum after delete_run failed: {e}");
    }
    Ok(())
}

async fn delete_runs_impl(db: &Db, ids: Vec<i64>) -> BatchDeleteResult {
    let mut deleted = Vec::with_capacity(ids.len());
    let mut failed = Vec::new();
    for id in ids {
        match delete_run_impl(db, id).await {
            Ok(()) => deleted.push(id),
            Err(e) => failed.push(BatchDeleteFailure { id, reason: e.to_string() }),
        }
    }
    BatchDeleteResult { deleted, failed }
}

/// 批量删除（历史列表勾选后的"批量删除"）：尽量删，单条失败不影响其余，
/// 失败的连同原因一并回传给前端逐条提示（如恰好正在进行中/已被删过）。
#[tauri::command]
pub async fn delete_runs(state: State<'_, AppState>, ids: Vec<i64>) -> AppResult<BatchDeleteResult> {
    let result = delete_runs_impl(&state.db, ids).await;
    // 批量场景只在结尾整理一次，不要在循环里每条都 VACUUM
    if !result.deleted.is_empty() {
        if let Err(e) = vacuum_impl(&state.db).await {
            tracing::warn!("vacuum after delete_runs failed: {e}");
        }
    }
    Ok(result)
}

/// 修正标签/备注（FR-3.4，写 tag_edited_at 审计）
#[tauri::command]
pub async fn update_run_tag(
    state: State<'_, AppState>,
    id: i64,
    channel_tag: String,
    note: Option<String>,
) -> AppResult<()> {
    validate_channel_tag(&channel_tag)?;
    let res = sqlx::query("UPDATE test_runs SET channel_tag=?, note=?, tag_edited_at=? WHERE id=?")
        .bind(channel_tag.trim())
        .bind(&note)
        .bind(now())
        .bind(id)
        .execute(&state.db.pool)
        .await?;
    if res.rows_affected() == 0 {
        return Err(AppError::msg("测试记录不存在"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// 报告（FR-8 / FR-10）
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn get_report_data(state: State<'_, AppState>, id: i64) -> AppResult<ReportData> {
    crate::report::data::build_report_data(&state.db, id, false).await
}

#[tauri::command]
pub async fn get_compare_data(state: State<'_, AppState>, ids: Vec<i64>) -> AppResult<CompareData> {
    if !(2..=6).contains(&ids.len()) {
        return Err(AppError::msg("对比需要勾选 2–6 次测试"));
    }
    crate::report::data::build_compare_data(&state.db, &ids).await
}

#[tauri::command]
pub async fn export_report(
    state: State<'_, AppState>,
    id: i64,
    path: String,
) -> AppResult<String> {
    let data = crate::report::data::build_report_data(&state.db, id, false).await?;
    let html = crate::report::render_report(&data)?;
    tokio::fs::write(&path, html).await?;
    Ok(path)
}

#[tauri::command]
pub async fn export_compare_report(
    state: State<'_, AppState>,
    ids: Vec<i64>,
    path: String,
) -> AppResult<String> {
    if !(2..=6).contains(&ids.len()) {
        return Err(AppError::msg("对比需要勾选 2–6 次测试"));
    }
    let data = crate::report::data::build_compare_data(&state.db, &ids).await?;
    let html = crate::report::render_compare(&data)?;
    tokio::fs::write(&path, html).await?;
    Ok(path)
}

/// 明细导出 CSV：原始本地值与当前生效修正值并列，便于脱离应用审计。
#[tauri::command]
pub async fn export_csv(state: State<'_, AppState>, id: i64, path: String) -> AppResult<String> {
    let rows = sqlx::query(
        "SELECT seq, is_stream, is_warmup, is_retry, t_start_ms, conn_ms, first_byte_ms,
                ttft_ms, e2e_ms, tpot_ms, output_tokens_per_sec, prompt_tokens,
                completion_tokens, usage_from_api, status, http_code, error_class, error_snippet,
                request_id, upstream_request_id,
                ci.batch_id AS correction_batch_id, ci.match_method AS correction_match_method,
                ci.confidence AS correction_confidence, ci.ttft_not_applicable,
                CASE WHEN ci.ttft_not_applicable=1 THEN NULL ELSE COALESCE(ci.server_ttft_ms, r.ttft_ms) END AS effective_ttft_ms,
                COALESCE(ci.server_e2e_ms, r.e2e_ms) AS effective_e2e_ms,
                COALESCE(ci.server_prompt_tokens, r.prompt_tokens) AS effective_prompt_tokens,
                COALESCE(ci.server_completion_tokens, r.completion_tokens) AS effective_completion_tokens,
                COALESCE(ci.corrected_status, r.status) AS effective_status,
                COALESCE(ci.corrected_error_class, r.error_class) AS effective_error_class
         FROM request_records r
         LEFT JOIN correction_batches cb ON cb.run_id=r.run_id AND cb.active=1
         LEFT JOIN correction_items ci ON ci.batch_id=cb.id AND ci.request_record_id=r.id
         WHERE r.run_id = ? ORDER BY r.seq",
    )
    .bind(id)
    .fetch_all(&state.db.pool)
    .await?;

    let mut w = csv::Writer::from_writer(Vec::new());
    w.write_record([
        "seq", "is_stream", "is_warmup", "is_retry", "t_start_ms", "conn_ms", "first_byte_ms",
        "original_ttft_ms", "effective_ttft_ms", "effective_ttft_not_applicable",
        "original_e2e_ms", "effective_e2e_ms", "original_tpot_ms", "effective_tpot_ms",
        "original_output_tokens_per_sec", "effective_output_tokens_per_sec",
        "original_prompt_tokens", "effective_prompt_tokens", "original_completion_tokens", "effective_completion_tokens",
        "original_usage_from_api", "original_status", "effective_status", "original_http_code",
        "original_error_class", "effective_error_class", "error_snippet", "request_id", "upstream_request_id",
        "correction_batch_id", "correction_match_method", "correction_confidence",
    ])
    .map_err(|e| AppError::msg(e.to_string()))?;
    for r in &rows {
        let f64s = |k: &str| -> String {
            r.try_get::<Option<f64>, _>(k).ok().flatten().map(|v| format!("{v:.2}")).unwrap_or_default()
        };
        let i64s = |k: &str| -> String {
            r.try_get::<Option<i64>, _>(k).ok().flatten().map(|v| v.to_string()).unwrap_or_default()
        };
        let is_stream = r.try_get::<i64, _>("is_stream").unwrap_or(0) != 0;
        let has_correction = r.try_get::<Option<i64>, _>("correction_batch_id").ok().flatten().is_some();
        let effective_ttft = r.try_get::<Option<f64>, _>("effective_ttft_ms").ok().flatten();
        let effective_e2e = r.try_get::<Option<f64>, _>("effective_e2e_ms").ok().flatten();
        let effective_completion = r.try_get::<Option<i64>, _>("effective_completion_tokens").ok().flatten();
        let (effective_tpot, effective_tps) = if has_correction {
            let tpot = if is_stream {
                match (effective_ttft, effective_e2e, effective_completion) {
                    (Some(first), Some(end), Some(tokens)) if tokens >= 2 && end > first => Some((end - first) / (tokens - 1) as f64),
                    _ => None,
                }
            } else { None };
            let tps = if is_stream {
                match (effective_ttft, effective_e2e, effective_completion) {
                    (Some(first), Some(end), Some(tokens)) if tokens > 0 && end > first => Some(tokens as f64 / ((end - first) / 1000.0)),
                    _ => None,
                }
            } else {
                match (effective_e2e, effective_completion) {
                    (Some(end), Some(tokens)) if end > 0.0 && tokens > 0 => Some(tokens as f64 / (end / 1000.0)),
                    _ => None,
                }
            };
            (tpot, tps)
        } else {
            (r.try_get::<Option<f64>, _>("tpot_ms").ok().flatten(), r.try_get::<Option<f64>, _>("output_tokens_per_sec").ok().flatten())
        };
        let fmto = |value: Option<f64>| value.map(|v| format!("{v:.2}")).unwrap_or_default();
        let record = [
            r.try_get::<i64, _>("seq").unwrap_or(0).to_string(),
            r.try_get::<i64, _>("is_stream").unwrap_or(0).to_string(),
            r.try_get::<i64, _>("is_warmup").unwrap_or(0).to_string(),
            r.try_get::<i64, _>("is_retry").unwrap_or(0).to_string(),
            f64s("t_start_ms"),
            f64s("conn_ms"),
            f64s("first_byte_ms"),
            f64s("ttft_ms"),
            fmto(effective_ttft),
            r.try_get::<i64, _>("ttft_not_applicable").unwrap_or(0).to_string(),
            f64s("e2e_ms"),
            fmto(effective_e2e),
            f64s("tpot_ms"),
            fmto(effective_tpot),
            f64s("output_tokens_per_sec"),
            fmto(effective_tps),
            i64s("prompt_tokens"),
            i64s("effective_prompt_tokens"),
            i64s("completion_tokens"),
            i64s("effective_completion_tokens"),
            r.try_get::<i64, _>("usage_from_api").unwrap_or(0).to_string(),
            r.try_get::<String, _>("status").unwrap_or_default(),
            r.try_get::<String, _>("effective_status").unwrap_or_default(),
            i64s("http_code"),
            r.try_get::<Option<String>, _>("error_class").ok().flatten().unwrap_or_default(),
            r.try_get::<Option<String>, _>("effective_error_class").ok().flatten().unwrap_or_default(),
            r.try_get::<Option<String>, _>("error_snippet").ok().flatten().unwrap_or_default(),
            r.try_get::<Option<String>, _>("request_id").ok().flatten().unwrap_or_default(),
            r.try_get::<Option<String>, _>("upstream_request_id").ok().flatten().unwrap_or_default(),
            i64s("correction_batch_id"),
            r.try_get::<Option<String>, _>("correction_match_method").ok().flatten().unwrap_or_default(),
            f64s("correction_confidence"),
        ];
        w.write_record(&record).map_err(|e| AppError::msg(e.to_string()))?;
    }
    let bytes = w.into_inner().map_err(|e| AppError::msg(e.to_string()))?;
    tokio::fs::write(&path, bytes).await?;
    Ok(path)
}

/// 原始 JSONL 冷文件拷贝导出
#[tauri::command]
pub async fn export_raw_jsonl(state: State<'_, AppState>, id: i64, path: String) -> AppResult<String> {
    let src = state.db.raw_path(id);
    if !src.exists() {
        return Err(AppError::msg("原始明细文件不存在（可能已被清理）"));
    }
    tokio::fs::copy(&src, &path).await?;
    Ok(path)
}

// ---------------------------------------------------------------------------
// 辅助
// ---------------------------------------------------------------------------

/// 开始前预估（FR-2 预估请求量确认 / ESTIMATE 侧栏）
#[tauri::command]
pub fn estimate(config: TestConfig) -> AppResult<Estimate> {
    const EST_SECS_PER_REQ: f64 = 6.0; // 无限速时单请求耗时粗估
    let requests: u64 = match config.mode {
        LoadMode::FixedN => config.total_requests.unwrap_or(0) as u64,
        LoadMode::Duration => {
            let t = config.duration_secs.unwrap_or(0) as f64;
            match config.rpm_target {
                Some(rpm) => (rpm * t / 60.0).round() as u64,
                None => (config.concurrency as f64 * t / EST_SECS_PER_REQ).round() as u64,
            }
        }
        LoadMode::RpmTarget => match (config.total_requests, config.duration_secs) {
            (Some(n), _) => n as u64,
            (None, Some(t)) => {
                (config.rpm_target.unwrap_or(0.0) * t as f64 / 60.0).round() as u64
            }
            (None, None) => 0,
        },
    };
    let stream_count = requests * config.stream_pct.min(100) as u64 / 100;
    let est_completion_tokens = (requests as f64 * config.max_tokens as f64 * 0.8) as u64;
    // input 按内置 prompt ~50 token 估
    let est_prompt_tokens = requests * 50;
    let est_cost = match (config.price_input, config.price_output) {
        (Some(pi), Some(po)) => Some(
            est_prompt_tokens as f64 * pi / 1e6 + est_completion_tokens as f64 * po / 1e6,
        ),
        _ => None,
    };
    let est_minutes = match config.mode {
        LoadMode::Duration => config.duration_secs.unwrap_or(0) as f64 / 60.0,
        _ => match config.rpm_target {
            Some(rpm) if rpm > 0.0 => requests as f64 / rpm,
            _ => requests as f64 * EST_SECS_PER_REQ / config.concurrency.max(1) as f64 / 60.0,
        },
    };
    Ok(Estimate {
        requests,
        est_completion_tokens,
        est_cost,
        est_minutes,
        stream_count,
        non_stream_count: requests - stream_count,
    })
}

#[tauri::command]
pub async fn model_history(state: State<'_, AppState>) -> AppResult<Vec<String>> {
    let rows =
        sqlx::query_scalar::<_, String>("SELECT model FROM model_history ORDER BY last_used_at DESC LIMIT 50")
            .fetch_all(&state.db.pool)
            .await?;
    Ok(rows)
}

/// 历史 channel_tag 去重列表（最近使用优先，FR-3.2 联想）
#[tauri::command]
pub async fn tag_history(state: State<'_, AppState>) -> AppResult<Vec<String>> {
    let rows = sqlx::query_scalar::<_, String>(
        "SELECT channel_tag FROM test_runs GROUP BY channel_tag ORDER BY MAX(started_at) DESC LIMIT 50",
    )
    .fetch_all(&state.db.pool)
    .await?;
    Ok(rows)
}

async fn db_stats_impl(db: &Db) -> AppResult<DbStats> {
    let run_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM test_runs")
        .fetch_one(&db.pool)
        .await?;
    let record_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM request_records")
        .fetch_one(&db.pool)
        .await?;
    Ok(DbStats { db_size_bytes: db_size_bytes(&db.db_file()), run_count, record_count })
}

#[tauri::command]
pub async fn db_stats(state: State<'_, AppState>) -> AppResult<DbStats> {
    db_stats_impl(&state.db).await
}

/// 整理数据库：SQLite 的 DELETE 只把页标记为空闲、留在文件里复用，不会把磁盘空间还给系统，
/// 需要显式 VACUUM 重建文件才能真正瘦身；WAL 模式下还得先 checkpoint 把 -wal 合并回主文件，
/// 否则 -wal 会一直占着（比如现在这个空库 3.6MB db + 4MB 未合并的 wal）。
async fn vacuum_impl(db: &Db) -> AppResult<()> {
    sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(&db.pool).await?;
    sqlx::query("VACUUM").execute(&db.pool).await?;
    Ok(())
}

/// 侧边栏"整理数据库"按钮：手动触发一次 VACUUM，返回整理后的最新统计供前端直接刷新显示。
#[tauri::command]
pub async fn vacuum_db(state: State<'_, AppState>) -> AppResult<DbStats> {
    vacuum_impl(&state.db).await?;
    db_stats_impl(&state.db).await
}

// ---------------------------------------------------------------------------
// 配置模板（FR-2.A）
// ---------------------------------------------------------------------------

#[tauri::command]
pub async fn list_templates(state: State<'_, AppState>) -> AppResult<Vec<ConfigTemplate>> {
    let rows = sqlx::query("SELECT * FROM config_templates ORDER BY created_at DESC")
        .fetch_all(&state.db.pool)
        .await?;
    rows.iter()
        .map(|r| {
            let config_json: String = r.try_get("config_json")?;
            Ok(ConfigTemplate {
                id: Some(r.try_get("id")?),
                name: r.try_get("name")?,
                config: serde_json::from_str(&config_json)?,
                created_at: r.try_get("created_at")?,
            })
        })
        .collect()
}

#[tauri::command]
pub async fn save_template(state: State<'_, AppState>, template: ConfigTemplate) -> AppResult<i64> {
    if template.name.trim().is_empty() {
        return Err(AppError::msg("模板名称必填"));
    }
    // Key 不进模板
    let config_json = serde_json::to_string(&template.config.sanitized())?;
    let res = sqlx::query("INSERT INTO config_templates (name, config_json, created_at) VALUES (?,?,?)")
        .bind(template.name.trim())
        .bind(&config_json)
        .bind(now())
        .execute(&state.db.pool)
        .await?;
    Ok(res.last_insert_rowid())
}

#[tauri::command]
pub async fn delete_template(state: State<'_, AppState>, id: i64) -> AppResult<()> {
    sqlx::query("DELETE FROM config_templates WHERE id = ?")
        .bind(id)
        .execute(&state.db.pool)
        .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// 校验辅助
// ---------------------------------------------------------------------------

/// 强制标注校验：所有 start 路径必须先过这一关
pub fn validate_channel_tag(tag: &str) -> AppResult<()> {
    if tag.trim().is_empty() {
        return Err(AppError::msg("channel_tag 不能为空：必须显式声明本次测试对象"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::client::tests_cfg;

    #[test]
    fn tag_validation() {
        assert!(validate_channel_tag("A厂-高速渠道").is_ok());
        assert!(validate_channel_tag("").is_err());
        assert!(validate_channel_tag("   ").is_err());
    }

    #[test]
    fn estimate_fixed_n() {
        let mut cfg = tests_cfg();
        cfg.total_requests = Some(200);
        cfg.stream_pct = 90;
        cfg.max_tokens = 512;
        let e = estimate(cfg).unwrap();
        assert_eq!(e.requests, 200);
        assert_eq!(e.stream_count, 180);
        assert_eq!(e.non_stream_count, 20);
        assert_eq!(e.est_completion_tokens, (200.0_f64 * 512.0 * 0.8) as u64);
        assert!(e.est_cost.is_none());
    }

    #[test]
    fn estimate_duration_and_cost() {
        let mut cfg = tests_cfg();
        cfg.mode = LoadMode::Duration;
        cfg.duration_secs = Some(120);
        cfg.rpm_target = Some(300.0);
        cfg.price_input = Some(2.0);
        cfg.price_output = Some(8.0);
        let e = estimate(cfg).unwrap();
        assert_eq!(e.requests, 600);
        assert!((e.est_minutes - 2.0).abs() < 1e-9);
        assert!(e.est_cost.unwrap() > 0.0);
    }

    #[tokio::test]
    async fn preset_roundtrip_in_memory() {
        let dir = std::env::temp_dir().join(format!("sb-test-{}", std::process::id()));
        let db = crate::db::Db::init(dir.clone()).await.unwrap();
        let ts = now();
        sqlx::query(
            "INSERT INTO channel_presets (name, protocol, base_url, api_key, custom_headers, created_at, updated_at)
             VALUES ('t','openai','https://x.com/v1','sk-abc','[[\"a\",\"b\"]]',?,?)",
        )
        .bind(&ts)
        .bind(&ts)
        .execute(&db.pool)
        .await
        .unwrap();
        let row = sqlx::query("SELECT * FROM channel_presets LIMIT 1")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        let p = row_to_preset(&row).unwrap();
        assert_eq!(p.name, "t");
        assert_eq!(p.custom_headers, vec![("a".to_string(), "b".to_string())]);
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn request_logs_pagination_and_failed_filter() {
        let dir = std::env::temp_dir()
            .join(format!("sb-logs-test-{}-{}", std::process::id(), line!()));
        let db = crate::db::Db::init(dir.clone()).await.unwrap();
        let ts = now();
        sqlx::query(
            "INSERT INTO test_runs (channel_tag, protocol, model, base_url, config_json, status, started_at)
             VALUES ('t','openai','m','https://x.com/v1','{}','completed',?)",
        )
        .bind(&ts)
        .execute(&db.pool)
        .await
        .unwrap();
        let run_id = 1i64;
        for seq in 0..5i64 {
            let ok = seq % 2 == 0;
            sqlx::query(
                "INSERT INTO request_records (run_id, seq, is_stream, is_warmup, t_start_ms, status, http_code, error_class, error_snippet, request_url, request_body)
                 VALUES (?, ?, 1, 0, ?, ?, ?, ?, ?, ?, ?)",
            )
            .bind(run_id)
            .bind(seq)
            .bind(seq as f64 * 10.0)
            .bind(if ok { "ok" } else { "fail" })
            .bind(if ok { 200i64 } else { 404i64 })
            .bind(if ok { None } else { Some("http_error") })
            .bind(if ok { None } else { Some("not found") })
            .bind(format!("https://x.com/v1/chat/completions#{seq}"))
            .bind(format!(r#"{{"seq":{seq}}}"#))
            .execute(&db.pool)
            .await
            .unwrap();
        }

        let state_db = db.clone();
        let page = get_request_logs_test_helper(&state_db, run_id, false, 0, 3).await;
        assert_eq!(page.total, 5);
        assert_eq!(page.rows.len(), 3);
        assert_eq!(page.rows[0].seq, 0);
        assert_eq!(page.rows[0].request_url.as_deref(), Some("https://x.com/v1/chat/completions#0"));

        let page2 = get_request_logs_test_helper(&state_db, run_id, false, 3, 3).await;
        assert_eq!(page2.rows.len(), 2, "第二页应只剩 2 条");

        let failed = get_request_logs_test_helper(&state_db, run_id, true, 0, 10).await;
        assert_eq!(failed.total, 2);
        assert!(failed.rows.iter().all(|r| r.status == "fail"));
        assert_eq!(failed.rows[0].error_snippet.as_deref(), Some("not found"));

        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 直接复用 get_request_logs 的查询逻辑（不经 Tauri State 包装）
    async fn get_request_logs_test_helper(
        db: &Db,
        run_id: i64,
        only_failed: bool,
        offset: i64,
        limit: i64,
    ) -> RequestLogPage {
        let limit = limit.clamp(1, 500);
        let offset = offset.max(0);
        let mut qb = sqlx::QueryBuilder::new(
            "SELECT seq, is_stream, is_warmup, t_start_ms, status, http_code, error_class, request_url, request_body, error_snippet FROM request_records WHERE run_id = ",
        );
        qb.push_bind(run_id);
        if only_failed {
            qb.push(" AND status = 'fail'");
        }
        qb.push(" ORDER BY seq LIMIT ").push_bind(limit).push(" OFFSET ").push_bind(offset);
        let rows = qb.build().fetch_all(&db.pool).await.unwrap();
        let items = rows.iter().map(row_to_log).collect::<AppResult<Vec<_>>>().unwrap();

        let mut cb = sqlx::QueryBuilder::new("SELECT COUNT(*) FROM request_records WHERE run_id = ");
        cb.push_bind(run_id);
        if only_failed {
            cb.push(" AND status = 'fail'");
        }
        let total: i64 = cb.build_query_scalar().fetch_one(&db.pool).await.unwrap();
        RequestLogPage { rows: items, total }
    }

    #[tokio::test]
    async fn delete_run_cascades_and_removes_raw_file() {
        let dir = std::env::temp_dir().join(format!("sb-delete-test-{}-{}", std::process::id(), line!()));
        let db = crate::db::Db::init(dir.clone()).await.unwrap();
        let ts = now();
        sqlx::query(
            "INSERT INTO test_runs (channel_tag, protocol, model, base_url, config_json, status, started_at)
             VALUES ('t','openai','m','https://x.com/v1','{}','completed',?)",
        )
        .bind(&ts)
        .execute(&db.pool)
        .await
        .unwrap();
        let run_id = 1i64;
        sqlx::query(
            "INSERT INTO request_records (run_id, seq, is_stream, is_warmup, t_start_ms, status)
             VALUES (?, 0, 1, 0, 0.0, 'ok')",
        )
        .bind(run_id)
        .execute(&db.pool)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO timeline_samples (run_id, ts_ms, inflight, dispatched_1s, done_1s, fail_1s, tokens_1s)
             VALUES (?, 0.0, 1, 1, 0, 0, 0)",
        )
        .bind(run_id)
        .execute(&db.pool)
        .await
        .unwrap();
        let raw = db.raw_path(run_id);
        tokio::fs::write(&raw, b"{}\n").await.unwrap();
        assert!(raw.exists());

        delete_run_impl(&db, run_id).await.unwrap();

        let run_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM test_runs WHERE id = ?")
            .bind(run_id)
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(run_count, 0, "test_runs 应已删除");
        let record_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM request_records WHERE run_id = ?")
            .bind(run_id)
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(record_count, 0, "request_records 应随外键级联删除");
        let timeline_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM timeline_samples WHERE run_id = ?")
            .bind(run_id)
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(timeline_count, 0, "timeline_samples 应随外键级联删除");
        assert!(!raw.exists(), "原始日志 jsonl 文件应一并删除");

        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn delete_run_missing_id_errors() {
        let dir = std::env::temp_dir().join(format!("sb-delete-missing-test-{}-{}", std::process::id(), line!()));
        let db = crate::db::Db::init(dir.clone()).await.unwrap();

        let result = delete_run_impl(&db, 999).await;
        assert!(result.is_err(), "删除不存在的记录应报错，而不是静默返回成功");

        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn delete_runs_batch_best_effort() {
        let dir = std::env::temp_dir().join(format!("sb-delete-batch-test-{}-{}", std::process::id(), line!()));
        let db = crate::db::Db::init(dir.clone()).await.unwrap();
        let ts = now();
        for _ in 0..2 {
            sqlx::query(
                "INSERT INTO test_runs (channel_tag, protocol, model, base_url, config_json, status, started_at)
                 VALUES ('t','openai','m','https://x.com/v1','{}','completed',?)",
            )
            .bind(&ts)
            .execute(&db.pool)
            .await
            .unwrap();
        }
        // 两条真实存在（id 1、2）+ 一条根本不存在（999），模拟"批量勾选里混了一条失效记录"
        let result = delete_runs_impl(&db, vec![1, 2, 999]).await;
        assert_eq!(result.deleted, vec![1, 2], "存在的记录应尽量删掉");
        assert_eq!(result.failed.len(), 1, "不存在的那条应单独记为失败，而不是让整批失败");
        assert_eq!(result.failed[0].id, 999);

        let remaining: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM test_runs")
            .fetch_one(&db.pool)
            .await
            .unwrap();
        assert_eq!(remaining, 0, "两条真实记录应已被删除");

        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 删除只把页标记为空闲、留在文件内部复用，freelist_count 会先涨上去；
    /// vacuum_impl 应该把它重新压到 0（也就是把空间真正还给操作系统）。
    #[tokio::test]
    async fn vacuum_reclaims_freed_pages() {
        let dir = std::env::temp_dir().join(format!("sb-vacuum-test-{}-{}", std::process::id(), line!()));
        let db = crate::db::Db::init(dir.clone()).await.unwrap();
        let ts = now();
        // 塞点体积进去（大 config_json），再删光，制造出可回收的空闲页
        let bloat = "x".repeat(200_000);
        for _ in 0..20 {
            sqlx::query(
                "INSERT INTO test_runs (channel_tag, protocol, model, base_url, config_json, status, started_at)
                 VALUES ('t','openai','m','https://x.com/v1',?,'completed',?)",
            )
            .bind(&bloat)
            .bind(&ts)
            .execute(&db.pool)
            .await
            .unwrap();
        }
        sqlx::query("DELETE FROM test_runs").execute(&db.pool).await.unwrap();

        let freelist_before: i64 = sqlx::query_scalar("PRAGMA freelist_count").fetch_one(&db.pool).await.unwrap();
        assert!(freelist_before > 0, "删除后应该先攒出一堆空闲页（否则这个测试没测到点子上）");

        vacuum_impl(&db).await.unwrap();

        let freelist_after: i64 = sqlx::query_scalar("PRAGMA freelist_count").fetch_one(&db.pool).await.unwrap();
        assert_eq!(freelist_after, 0, "vacuum 后空闲页应清零，磁盘空间才算真正还回去");

        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }
}
