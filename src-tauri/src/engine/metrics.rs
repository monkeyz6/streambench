//! 指标采集与聚合（FR-4.7、FR-6、FR-7）：
//! 请求 worker → mpsc → 本 collector 任务（唯一持有直方图与计数），
//! 每 500ms 推快照事件；批量落库 request_records；逐条 append JSONL 冷文件；
//! 结束时写 timeline_samples 并聚合回 test_runs。打点路径不被 IO 阻塞。

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use hdrhistogram::Histogram;
use tauri::Emitter;
use tokio::io::AsyncWriteExt;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::db::Db;
use crate::models::{
    DoneEvent, LogLine, ProgressSnapshot, RunState, TestConfig, EVT_DONE, EVT_LOG, EVT_PROGRESS,
};

use super::request::RequestOutcome;

/// worker → collector 事件
pub enum Event {
    /// 已投放一个请求（含预热）
    Dispatched { warmup: bool },
    /// 一个请求结束（取消中断的请求不发）
    Done(Box<RequestOutcome>),
}

/// 熔断/上限触发信息
#[derive(Debug, Clone)]
pub struct TripInfo {
    pub stop_reason: String,
    pub alert: String,
}

#[derive(Debug, Default, Clone)]
struct SecBucket {
    dispatched: i64,
    done: i64,
    fail: i64,
    tokens: i64,
    inflight_sample: i64,
}

/// collector 最终聚合（scheduler 用于收尾 UPDATE 与 EVT_DONE）
pub struct Aggregates {
    pub trip: Option<TripInfo>,
    pub success: u64,
    pub failed: u64,
}

pub struct CollectorHandles {
    pub tx: mpsc::UnboundedSender<Event>,
    pub join: tokio::task::JoinHandle<Aggregates>,
}

/// 启动 collector 任务。
/// - `inflight`：scheduler 维护的在途计数（快照采样读取）
/// - `trip_cancel`：熔断/上限触发时由 collector cancel，通知调度停止投放并中断在途
#[allow(clippy::too_many_arguments)]
pub fn spawn_collector(
    app: tauri::AppHandle,
    db: Db,
    run_id: i64,
    cfg: TestConfig,
    t0: Instant,
    inflight: Arc<AtomicI64>,
    trip_cancel: CancellationToken,
    paused: tokio::sync::watch::Receiver<bool>,
) -> CollectorHandles {
    let (tx, rx) = mpsc::unbounded_channel();
    let join = tokio::spawn(collector_loop(
        app, db, run_id, cfg, t0, inflight, trip_cancel, paused, rx,
    ));
    CollectorHandles { tx, join }
}

#[allow(clippy::too_many_arguments)]
async fn collector_loop(
    app: tauri::AppHandle,
    db: Db,
    run_id: i64,
    cfg: TestConfig,
    t0: Instant,
    inflight: Arc<AtomicI64>,
    trip_cancel: CancellationToken,
    paused: tokio::sync::watch::Receiver<bool>,
    mut rx: mpsc::UnboundedReceiver<Event>,
) -> Aggregates {
    // µs 精度直方图，上限 1 小时
    let mk = || Histogram::<u64>::new_with_bounds(1, 3_600_000_000, 3).expect("hist");
    let mut h_ttft_stream = mk();
    let mut h_ttft_ns = mk();
    let mut h_e2e = mk();
    let mut h_tpot = mk();
    let mut h_conn = mk();

    let mut dispatched: u64 = 0;
    let mut warmup_dispatched: u64 = 0;
    let mut warmup_done: u64 = 0;
    let mut success: u64 = 0;
    let mut failed: u64 = 0;
    let mut prompt_tokens: u64 = 0;
    let mut completion_tokens: u64 = 0;
    let mut usage_api_count: u64 = 0;
    let mut sum_ttft_stream = 0.0f64;
    let mut n_ttft_stream = 0u64;
    let mut sum_tps = 0.0f64;
    let mut n_tps = 0u64;
    let mut consecutive_fails: u32 = 0;
    let mut error_breakdown: HashMap<String, i64> = HashMap::new();
    let mut buckets: BTreeMap<u64, SecBucket> = BTreeMap::new();
    let mut first_np_dispatch_ms: Option<f64> = None;
    let mut last_done_ms: Option<f64> = None;
    let mut trip: Option<TripInfo> = None;
    let mut cost_accum = 0.0f64;

    // 批量落库缓冲 + JSONL 冷文件
    let mut batch: Vec<Box<RequestOutcome>> = Vec::with_capacity(64);
    let mut raw_file = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(db.raw_path(run_id))
        .await
        .ok();

    // 成功日志 30% 采样的确定性计数器（避免全局随机源）
    let mut ok_log_counter: u64 = 0;

    let mut tick = tokio::time::interval(Duration::from_millis(500));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    let mut channel_open = true;
    while channel_open {
        tokio::select! {
            ev = rx.recv() => {
                match ev {
                    None => channel_open = false,
                    Some(Event::Dispatched { warmup }) => {
                        dispatched += 1;
                        if warmup {
                            warmup_dispatched += 1;
                        } else if first_np_dispatch_ms.is_none() {
                            first_np_dispatch_ms = Some(dur_ms(t0));
                        }
                        bucket_at(&mut buckets, dur_ms(t0)).dispatched += 1;
                    }
                    Some(Event::Done(o)) => {
                        let end_ms = o.t_start_ms + o.e2e_ms;
                        let b = bucket_at(&mut buckets, end_ms);
                        b.done += 1;
                        if !o.ok { b.fail += 1; }
                        b.tokens += o.completion_tokens.unwrap_or(0) as i64;

                        if o.is_warmup {
                            warmup_done += 1;
                        } else {
                            last_done_ms = Some(end_ms);
                            if o.ok {
                                success += 1;
                                consecutive_fails = 0;
                            } else {
                                failed += 1;
                                consecutive_fails += 1;
                                if let Some(c) = o.error_class {
                                    *error_breakdown.entry(c.breakdown_key(o.http_code)).or_default() += 1;
                                }
                            }
                            // 直方图（仅非预热）
                            if let Some(t) = o.ttft_ms {
                                if o.is_stream {
                                    let _ = h_ttft_stream.record((t * 1000.0) as u64);
                                    sum_ttft_stream += t; n_ttft_stream += 1;
                                } else {
                                    let _ = h_ttft_ns.record((t * 1000.0) as u64);
                                }
                            }
                            if o.ok { let _ = h_e2e.record((o.e2e_ms * 1000.0) as u64); }
                            if let Some(tp) = o.tpot_ms() { let _ = h_tpot.record((tp * 1000.0) as u64); }
                            if let Some(cn) = o.conn_ms { let _ = h_conn.record((cn * 1000.0) as u64); }
                            if let Some(tps) = o.tokens_per_sec() { sum_tps += tps; n_tps += 1; }
                            prompt_tokens += o.prompt_tokens.unwrap_or(0);
                            completion_tokens += o.completion_tokens.unwrap_or(0);
                            if o.usage_from_api { usage_api_count += 1; }
                            if let (Some(pi), Some(po)) = (cfg.price_input, cfg.price_output) {
                                cost_accum += o.prompt_tokens.unwrap_or(0) as f64 * pi / 1e6
                                    + o.completion_tokens.unwrap_or(0) as f64 * po / 1e6;
                            }
                        }

                        // 日志：失败必发，成功 ~30% 采样
                        let should_log = if o.ok {
                            ok_log_counter += 1;
                            ok_log_counter % 10 < 3
                        } else { true };
                        if should_log {
                            let _ = app.emit(EVT_LOG, log_line(&o));
                        }

                        // 熔断 / 上限（仅非预热计入判定）
                        if trip.is_none() && !o.is_warmup {
                            trip = check_trip(&cfg, consecutive_fails, success, failed,
                                              completion_tokens, cost_accum);
                            if let Some(t) = &trip {
                                trip_cancel.cancel();
                                tracing::warn!(run_id, reason = %t.stop_reason, "run tripped");
                            }
                        }

                        // JSONL 冷数据（逐条，含 chunk 时间线）
                        if let Some(f) = raw_file.as_mut() {
                            if let Ok(mut line) = serde_json::to_string(&o) {
                                line.push('\n');
                                let _ = f.write_all(line.as_bytes()).await;
                            }
                        }
                        batch.push(o);
                        if batch.len() >= 50 {
                            flush_batch(&db, run_id, &mut batch).await;
                        }
                    }
                }
            }
            _ = tick.tick() => {
                // 在途采样进当前秒桶
                let now_ms = dur_ms(t0);
                bucket_at(&mut buckets, now_ms).inflight_sample = inflight.load(Ordering::Relaxed);
                flush_batch(&db, run_id, &mut batch).await;
                let snap = snapshot(
                    run_id, &cfg, now_ms, dispatched, warmup_dispatched, warmup_done,
                    success, failed, &inflight, &h_ttft_stream,
                    first_np_dispatch_ms, last_done_ms, &buckets,
                    prompt_tokens, completion_tokens, &trip, &paused,
                );
                let _ = app.emit(EVT_PROGRESS, snap);
            }
        }
    }

    // 通道关闭：final flush + timeline + 聚合
    flush_batch(&db, run_id, &mut batch).await;
    if let Some(f) = raw_file.as_mut() {
        let _ = f.flush().await;
    }
    write_timeline(&db, run_id, &buckets).await;

    let completed_non_warmup = success + failed;
    let elapsed_valid_ms = match (first_np_dispatch_ms, last_done_ms) {
        (Some(a), Some(b)) if b > a => b - a,
        _ => dur_ms(t0).max(1.0),
    };
    let actual_rpm = completed_non_warmup as f64 / (elapsed_valid_ms / 60_000.0);
    let dispatch_rpm = (dispatched - warmup_dispatched) as f64 / (elapsed_valid_ms / 60_000.0);
    let peak_rps = buckets.values().map(|b| b.done).max().unwrap_or(0) as f64;
    let success_rate = if completed_non_warmup > 0 {
        success as f64 / completed_non_warmup as f64
    } else {
        0.0
    };

    let p = |h: &Histogram<u64>, q: f64| -> Option<f64> {
        (!h.is_empty()).then(|| h.value_at_quantile(q) as f64 / 1000.0)
    };
    let avg = |h: &Histogram<u64>| -> Option<f64> { (!h.is_empty()).then(|| h.mean() / 1000.0) };
    let minv = |h: &Histogram<u64>| -> Option<f64> { (!h.is_empty()).then(|| h.min() as f64 / 1000.0) };
    let maxv = |h: &Histogram<u64>| -> Option<f64> { (!h.is_empty()).then(|| h.max() as f64 / 1000.0) };
    let _ = (sum_ttft_stream, n_ttft_stream); // avg 由直方图 mean 提供

    let usage_ratio = if completed_non_warmup > 0 {
        usage_api_count as f64 / completed_non_warmup as f64
    } else {
        0.0
    };
    let err_json = serde_json::to_string(&error_breakdown).unwrap_or_else(|_| "{}".into());
    let tps_avg = (n_tps > 0).then(|| sum_tps / n_tps as f64);
    let cost = (cfg.price_input.is_some() && cfg.price_output.is_some()).then_some(cost_accum);

    let res = sqlx::query(
        r#"UPDATE test_runs SET
            total_requests=?, success_count=?, fail_count=?, success_rate=?,
            expected_rpm=?, actual_rpm=?, dispatch_rpm=?, rps=?, peak_rps=?,
            ttft_min=?, ttft_avg=?, ttft_p50=?, ttft_p90=?, ttft_p95=?, ttft_p99=?, ttft_max=?,
            e2e_p50=?, e2e_p90=?, e2e_p95=?, e2e_p99=?, e2e_avg=?,
            tpot_avg=?, tpot_p50=?, tpot_p99=?,
            tokens_per_sec_avg=?, conn_avg=?,
            prompt_tokens=?, completion_tokens=?, total_tokens=?,
            usage_source_ratio=?, error_breakdown=?, cost_estimate=?,
            duration_ms=?
        WHERE id=?"#,
    )
    .bind(completed_non_warmup as i64)
    .bind(success as i64)
    .bind(failed as i64)
    .bind(success_rate)
    .bind(cfg.rpm_target)
    .bind(actual_rpm)
    .bind(dispatch_rpm)
    .bind(actual_rpm / 60.0)
    .bind(peak_rps)
    .bind(minv(&h_ttft_stream))
    .bind(avg(&h_ttft_stream))
    .bind(p(&h_ttft_stream, 0.50))
    .bind(p(&h_ttft_stream, 0.90))
    .bind(p(&h_ttft_stream, 0.95))
    .bind(p(&h_ttft_stream, 0.99))
    .bind(maxv(&h_ttft_stream))
    .bind(p(&h_e2e, 0.50))
    .bind(p(&h_e2e, 0.90))
    .bind(p(&h_e2e, 0.95))
    .bind(p(&h_e2e, 0.99))
    .bind(avg(&h_e2e))
    .bind(avg(&h_tpot))
    .bind(p(&h_tpot, 0.50))
    .bind(p(&h_tpot, 0.99))
    .bind(tps_avg)
    .bind(avg(&h_conn))
    .bind(prompt_tokens as i64)
    .bind(completion_tokens as i64)
    .bind((prompt_tokens + completion_tokens) as i64)
    .bind(usage_ratio)
    .bind(err_json)
    .bind(cost)
    .bind(dur_ms(t0))
    .bind(run_id)
    .execute(&db.pool)
    .await;
    if let Err(e) = res {
        tracing::error!(run_id, "final aggregate update failed: {e}");
    }

    let _ = completed_non_warmup;
    Aggregates { trip, success, failed }
}

// ---------------------------------------------------------------------------

fn dur_ms(t0: Instant) -> f64 {
    t0.elapsed().as_secs_f64() * 1000.0
}

fn bucket_at(buckets: &mut BTreeMap<u64, SecBucket>, ms: f64) -> &mut SecBucket {
    buckets.entry((ms / 1000.0) as u64).or_default()
}

/// 熔断与上限判定（FR-2.A 失败熔断 / token / 花费上限）
pub fn check_trip(
    cfg: &TestConfig,
    consecutive_fails: u32,
    success: u64,
    failed: u64,
    completion_tokens: u64,
    cost_accum: f64,
) -> Option<TripInfo> {
    let completed = success + failed;
    if cfg.breaker.enabled {
        if cfg.breaker.consecutive_fails > 0 && consecutive_fails >= cfg.breaker.consecutive_fails {
            return Some(TripInfo {
                stop_reason: "breaker_consecutive".into(),
                alert: format!("熔断：连续失败 ≥ {} 次，已自动停止", cfg.breaker.consecutive_fails),
            });
        }
        if completed >= cfg.breaker.min_requests as u64 {
            let rate = failed as f64 / completed as f64 * 100.0;
            if rate >= cfg.breaker.fail_rate_pct {
                return Some(TripInfo {
                    stop_reason: "breaker_fail_rate".into(),
                    alert: format!(
                        "熔断：失败率 {:.1}% ≥ {:.0}%（样本 {}），已自动停止",
                        rate, cfg.breaker.fail_rate_pct, completed
                    ),
                });
            }
        }
    }
    if let Some(cap) = cfg.token_cap {
        if completion_tokens >= cap {
            return Some(TripInfo {
                stop_reason: "token_cap".into(),
                alert: format!("输出 token 累计 {completion_tokens} 达上限 {cap}，已自动停止"),
            });
        }
    }
    if let Some(cap) = cfg.cost_cap {
        if cap > 0.0 && cost_accum >= cap {
            return Some(TripInfo {
                stop_reason: "cost_cap".into(),
                alert: format!("累计费用 ¥{cost_accum:.2} 达上限 ¥{cap:.2}，已自动停止"),
            });
        }
    }
    None
}

/// 监控日志行（格式对齐原型）
pub fn log_line(o: &RequestOutcome) -> LogLine {
    let text = if o.ok {
        let tps = o.tokens_per_sec().map(|t| format!(" · {} tok/s", t.round() as u64)).unwrap_or_default();
        let ttft = o.ttft_ms.map(|t| format!(" · TTFT {}ms", t.round() as u64)).unwrap_or_default();
        format!("#{}  ✓  {}{}{}", o.seq + 1, o.http_code.unwrap_or(200), ttft, tps)
    } else {
        let label = match (o.error_class, o.http_code) {
            (Some(c), Some(code)) if code > 0 && c == crate::models::ErrorClass::HttpError => {
                format!("{} {}", code, http_reason(code))
            }
            (Some(c), _) => err_label(c).to_string(),
            (None, _) => "未知错误".into(),
        };
        format!("#{}  ✗  {}", o.seq + 1, label)
    };
    LogLine { seq: o.seq, ok: o.ok, text }
}

fn err_label(c: crate::models::ErrorClass) -> &'static str {
    use crate::models::ErrorClass::*;
    match c {
        ConnectFailed => "连接失败",
        TlsFailed => "TLS 失败",
        TimeoutFirstToken => "timeout · 首包超时",
        TimeoutTotal => "timeout · 总超时",
        HttpError => "HTTP 错误",
        StreamInterrupted => "SSE 流中断",
        EmptyOutput => "0 输出 token",
        UpstreamError => "上游 error 事件",
        ParseError => "响应解析失败",
    }
}

fn http_reason(code: u16) -> &'static str {
    match code {
        401 => "unauthorized",
        403 => "forbidden",
        404 => "not_found",
        429 => "rate_limited",
        500 => "internal_error",
        502 => "bad_gateway",
        503 => "unavailable",
        504 => "gateway_timeout",
        _ => "",
    }
}

#[allow(clippy::too_many_arguments)]
fn snapshot(
    run_id: i64,
    cfg: &TestConfig,
    now_ms: f64,
    dispatched: u64,
    warmup_dispatched: u64,
    warmup_done: u64,
    success: u64,
    failed: u64,
    inflight: &Arc<AtomicI64>,
    h_ttft: &Histogram<u64>,
    first_np_dispatch_ms: Option<f64>,
    last_done_ms: Option<f64>,
    buckets: &BTreeMap<u64, SecBucket>,
    prompt_tokens: u64,
    completion_tokens: u64,
    trip: &Option<TripInfo>,
    paused: &tokio::sync::watch::Receiver<bool>,
) -> ProgressSnapshot {
    let completed = success + failed;
    let valid_ms = match (first_np_dispatch_ms, last_done_ms.or(Some(now_ms))) {
        (Some(a), Some(b)) if b > a => b - a,
        _ => now_ms.max(1.0),
    };
    let last_full_sec = (now_ms / 1000.0) as u64;
    let rps_1s = buckets
        .get(&last_full_sec.saturating_sub(1))
        .map(|b| b.done as f64)
        .unwrap_or(0.0);

    let progress_pct = match cfg.mode {
        crate::models::LoadMode::Duration => cfg
            .duration_secs
            .map(|t| (now_ms / (t as f64 * 1000.0) * 100.0).min(100.0))
            .unwrap_or(0.0),
        _ => {
            let total = cfg.total_requests.unwrap_or(0) as f64;
            if total > 0.0 {
                ((completed + warmup_done) as f64 / total * 100.0).min(100.0)
            } else {
                0.0
            }
        }
    };

    ProgressSnapshot {
        run_id,
        state: if *paused.borrow() { RunState::Paused } else { RunState::Running },
        elapsed_ms: now_ms,
        dispatched,
        completed,
        success,
        failed,
        warmup_done,
        inflight: inflight.load(Ordering::Relaxed).max(0) as u32,
        success_rate: (completed > 0).then(|| success as f64 / completed as f64 * 100.0),
        ttft_p50_ms: (!h_ttft.is_empty()).then(|| h_ttft.value_at_quantile(0.5) as f64 / 1000.0),
        ttft_p99_ms: (!h_ttft.is_empty()).then(|| h_ttft.value_at_quantile(0.99) as f64 / 1000.0),
        actual_rpm: completed as f64 / (valid_ms / 60_000.0),
        dispatch_rpm: (dispatched - warmup_dispatched) as f64 / (valid_ms / 60_000.0),
        rps_1s,
        prompt_tokens,
        completion_tokens,
        progress_pct,
        alert: trip.as_ref().map(|t| t.alert.clone()),
    }
}

async fn flush_batch(db: &Db, run_id: i64, batch: &mut Vec<Box<RequestOutcome>>) {
    if batch.is_empty() {
        return;
    }
    let mut qb = sqlx::QueryBuilder::new(
        "INSERT INTO request_records (run_id, seq, is_stream, is_warmup, is_retry, t_start_ms, conn_ms, first_byte_ms, ttft_ms, e2e_ms, tpot_ms, output_tokens_per_sec, prompt_tokens, completion_tokens, usage_from_api, status, http_code, error_class, error_snippet, request_url, request_body, response_headers, request_id, upstream_request_id) ",
    );
    let items: Vec<_> = std::mem::take(batch);
    qb.push_values(items.iter(), |mut b, o| {
        b.push_bind(run_id)
            .push_bind(o.seq as i64)
            .push_bind(o.is_stream as i64)
            .push_bind(o.is_warmup as i64)
            .push_bind(o.is_retry as i64)
            .push_bind(o.t_start_ms)
            .push_bind(o.conn_ms)
            .push_bind(o.first_byte_ms)
            .push_bind(o.ttft_ms)
            .push_bind(o.e2e_ms)
            .push_bind(o.tpot_ms())
            .push_bind(o.tokens_per_sec())
            .push_bind(o.prompt_tokens.map(|v| v as i64))
            .push_bind(o.completion_tokens.map(|v| v as i64))
            .push_bind(o.usage_from_api as i64)
            .push_bind(if o.ok { "ok" } else { "fail" })
            .push_bind(o.http_code.map(|v| v as i64))
            .push_bind(o.error_class.map(|c| c.as_str()))
            .push_bind(o.error_snippet.clone())
            .push_bind(o.request_url.clone())
            .push_bind(o.request_body.clone())
            .push_bind(o.response_headers.clone())
            .push_bind(o.request_id.clone())
            .push_bind(o.upstream_request_id.clone());
    });
    if let Err(e) = qb.build().execute(&db.pool).await {
        tracing::error!(run_id, "request_records batch insert failed: {e}");
    }
}

async fn write_timeline(db: &Db, run_id: i64, buckets: &BTreeMap<u64, SecBucket>) {
    if buckets.is_empty() {
        return;
    }
    // 分块插入，避免超过 SQLite 变量上限
    let entries: Vec<_> = buckets.iter().collect();
    for chunk in entries.chunks(150) {
        let mut qb = sqlx::QueryBuilder::new(
            "INSERT INTO timeline_samples (run_id, ts_ms, inflight, dispatched_1s, done_1s, fail_1s, tokens_1s) ",
        );
        qb.push_values(chunk.iter(), |mut b, (sec, v)| {
            b.push_bind(run_id)
                .push_bind((**sec * 1000) as f64)
                .push_bind(v.inflight_sample)
                .push_bind(v.dispatched)
                .push_bind(v.done)
                .push_bind(v.fail)
                .push_bind(v.tokens);
        });
        if let Err(e) = qb.build().execute(&db.pool).await {
            tracing::error!(run_id, "timeline insert failed: {e}");
        }
    }
}

/// scheduler 收尾：更新状态并广播完成事件
pub async fn finalize_run(
    app: &tauri::AppHandle,
    db: &Db,
    run_id: i64,
    status: &str,
    stop_reason: Option<String>,
) {
    let now = chrono::Utc::now().to_rfc3339();
    if let Err(e) = sqlx::query(
        "UPDATE test_runs SET status=?, stop_reason=?, finished_at=? WHERE id=?",
    )
    .bind(status)
    .bind(&stop_reason)
    .bind(&now)
    .bind(run_id)
    .execute(&db.pool)
    .await
    {
        tracing::error!(run_id, "finalize update failed: {e}");
    }
    let _ = app.emit(
        EVT_DONE,
        DoneEvent { run_id, status: status.to_string(), stop_reason },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::client::tests_cfg;

    #[test]
    fn breaker_consecutive_trips() {
        let mut cfg = tests_cfg();
        cfg.breaker.enabled = true;
        cfg.breaker.consecutive_fails = 5;
        cfg.breaker.min_requests = 1000; // 失败率路径不触发
        assert!(check_trip(&cfg, 4, 10, 4, 0, 0.0).is_none());
        let t = check_trip(&cfg, 5, 10, 5, 0, 0.0).unwrap();
        assert_eq!(t.stop_reason, "breaker_consecutive");
    }

    #[test]
    fn breaker_fail_rate_needs_min_samples() {
        let mut cfg = tests_cfg();
        cfg.breaker.enabled = true;
        cfg.breaker.consecutive_fails = 999;
        cfg.breaker.fail_rate_pct = 30.0;
        cfg.breaker.min_requests = 20;
        // 样本不足：10 完成、50% 失败也不触发
        assert!(check_trip(&cfg, 1, 5, 5, 0, 0.0).is_none());
        // 样本够且失败率过线
        let t = check_trip(&cfg, 1, 13, 7, 0, 0.0).unwrap();
        assert_eq!(t.stop_reason, "breaker_fail_rate");
        // 关闭熔断则不触发
        cfg.breaker.enabled = false;
        assert!(check_trip(&cfg, 100, 0, 100, 0, 0.0).is_none());
    }

    #[test]
    fn caps_trip() {
        let mut cfg = tests_cfg();
        cfg.breaker.enabled = false;
        cfg.token_cap = Some(1000);
        assert!(check_trip(&cfg, 0, 1, 0, 999, 0.0).is_none());
        assert_eq!(check_trip(&cfg, 0, 1, 0, 1000, 0.0).unwrap().stop_reason, "token_cap");
        cfg.token_cap = None;
        cfg.cost_cap = Some(2.5);
        assert_eq!(check_trip(&cfg, 0, 1, 0, 0, 2.5).unwrap().stop_reason, "cost_cap");
    }

    #[test]
    fn log_line_formats() {
        use super::super::request::RequestOutcome;
        let mut o = RequestOutcome {
            seq: 11,
            is_stream: true,
            is_warmup: false,
            is_retry: false,
            t_start_ms: 0.0,
            conn_ms: None,
            first_byte_ms: Some(50.0),
            ttft_ms: Some(512.0),
            last_token_ms: Some(1512.0),
            e2e_ms: 1600.0,
            prompt_tokens: Some(10),
            completion_tokens: Some(45),
            usage_from_api: true,
            ok: true,
            http_code: Some(200),
            error_class: None,
            error_snippet: None,
            content_chars: 100,
            chunks: vec![],
            request_url: Some("https://api.openai.com/v1/chat/completions".into()),
            request_body: Some(r#"{"model":"gpt-4o-mini"}"#.into()),
            response_headers: None,
            request_id: None,
            upstream_request_id: None,
        };
        let l = log_line(&o);
        assert!(l.text.contains("#12"), "{}", l.text);
        assert!(l.text.contains("✓"));
        assert!(l.text.contains("TTFT 512ms"));

        o.ok = false;
        o.http_code = Some(429);
        o.error_class = Some(crate::models::ErrorClass::HttpError);
        let l = log_line(&o);
        assert!(l.text.contains("429 rate_limited"), "{}", l.text);
    }
}
