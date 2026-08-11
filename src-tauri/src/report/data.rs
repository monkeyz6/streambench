//! 从 DB 组装 ReportData / CompareData（应用内图表与导出报告共用同一形状）。

use std::collections::BTreeMap;

use sqlx::Row;

use crate::commands::row_to_summary;
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::models::*;

/// request_records 的一行（组装用轻量结构）
struct Rec {
    id: i64,
    seq: i64,
    is_stream: bool,
    is_warmup: bool,
    t_start_ms: Option<f64>,
    conn_ms: Option<f64>,
    ttft_ms: Option<f64>,
    e2e_ms: Option<f64>,
    tpot_ms: Option<f64>,
    tps: Option<f64>,
    prompt_tokens: Option<i64>,
    completion_tokens: Option<i64>,
    ok: bool,
    http_code: Option<i64>,
    error_class: Option<String>,
    error_snippet: Option<String>,
}

async fn fetch_records(db: &Db, run_id: i64) -> AppResult<Vec<Rec>> {
    let rows = sqlx::query(
        "SELECT id, seq, is_stream, is_warmup, t_start_ms, conn_ms, ttft_ms, e2e_ms, tpot_ms,
                output_tokens_per_sec, prompt_tokens, completion_tokens, status, http_code, error_class, error_snippet
         FROM request_records WHERE run_id = ? ORDER BY seq",
    )
    .bind(run_id)
    .fetch_all(&db.pool)
    .await?;
    rows.iter()
        .map(|r| {
            Ok(Rec {
                id: r.try_get("id")?,
                seq: r.try_get("seq")?,
                is_stream: r.try_get::<i64, _>("is_stream")? != 0,
                is_warmup: r.try_get::<i64, _>("is_warmup")? != 0,
                t_start_ms: r.try_get("t_start_ms")?,
                conn_ms: r.try_get("conn_ms")?,
                ttft_ms: r.try_get("ttft_ms")?,
                e2e_ms: r.try_get("e2e_ms")?,
                tpot_ms: r.try_get("tpot_ms")?,
                tps: r.try_get("output_tokens_per_sec")?,
                prompt_tokens: r.try_get("prompt_tokens")?,
                completion_tokens: r.try_get("completion_tokens")?,
                ok: r.try_get::<String, _>("status")? == "ok",
                http_code: r.try_get("http_code")?,
                error_class: r.try_get("error_class")?,
                error_snippet: r.try_get("error_snippet")?,
            })
        })
        .collect()
}

fn apply_overrides(recs: &mut [Rec], overrides: &std::collections::HashMap<i64, crate::correction::CorrectionOverride>) {
    for rec in recs {
        let Some(o) = overrides.get(&rec.id) else { continue; };
        if o.ttft_not_applicable { rec.ttft_ms = None; } else if let Some(v) = o.ttft_ms { rec.ttft_ms = Some(v); }
        if let Some(v) = o.e2e_ms { rec.e2e_ms = Some(v); }
        if let Some(v) = o.prompt_tokens { rec.prompt_tokens = Some(v); }
        if let Some(v) = o.completion_tokens { rec.completion_tokens = Some(v); }
        if let Some(status) = &o.status { rec.ok = status == "ok"; }
        if let Some(error) = &o.error_class { rec.error_class = Some(error.clone()); }
        // 服务端修正已经改变延迟或 token 时，不能继续展示本地派生值。
        let changed = o.e2e_ms.is_some() || o.ttft_ms.is_some() || o.ttft_not_applicable || o.completion_tokens.is_some();
        if changed {
            rec.tpot_ms = if rec.is_stream {
                match (rec.ttft_ms, rec.e2e_ms, rec.completion_tokens) {
                    (Some(first), Some(end), Some(tokens)) if tokens >= 2 && end > first => Some((end - first) / (tokens - 1) as f64),
                    _ => None,
                }
            } else { None };
            rec.tps = if rec.is_stream {
                match (rec.ttft_ms, rec.e2e_ms, rec.completion_tokens) {
                    (Some(first), Some(end), Some(tokens)) if tokens > 0 && end > first => Some(tokens as f64 / ((end - first) / 1000.0)),
                    _ => None,
                }
            } else {
                match (rec.e2e_ms, rec.completion_tokens) {
                    (Some(end), Some(tokens)) if end > 0.0 && tokens > 0 => Some(tokens as f64 / (end / 1000.0)),
                    _ => None,
                }
            };
        }
    }
}

fn percentile(sorted: &[f64], q: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let idx = ((sorted.len() as f64 - 1.0) * q).round() as usize;
    Some(sorted[idx.min(sorted.len() - 1)])
}

fn pct_row(metric: &str, mut vals: Vec<f64>) -> PercentileRow {
    vals.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let avg = if vals.is_empty() { None } else { Some(vals.iter().sum::<f64>() / vals.len() as f64) };
    PercentileRow {
        metric: metric.to_string(),
        min: vals.first().copied(),
        avg,
        p50: percentile(&vals, 0.50),
        p90: percentile(&vals, 0.90),
        p95: percentile(&vals, 0.95),
        p99: percentile(&vals, 0.99),
        max: vals.last().copied(),
    }
}

/// 自适应直方图：样本量决定桶数（14–24）
fn build_hist(vals: &[f64], p: (f64, f64, f64, f64)) -> Option<HistData> {
    if vals.is_empty() {
        return None;
    }
    let mn = vals.iter().cloned().fold(f64::INFINITY, f64::min);
    let mx = vals.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let bins = (vals.len() as f64).sqrt().round().clamp(14.0, 24.0) as usize;
    let step = ((mx - mn) / bins as f64).max(1e-9);
    let mut counts = vec![0i64; bins];
    for v in vals {
        let i = (((v - mn) / step) as usize).min(bins - 1);
        counts[i] += 1;
    }
    Some(HistData {
        bins: (0..bins).map(|i| mn + i as f64 * step).collect(),
        counts,
        p50: p.0,
        p90: p.1,
        p95: p.2,
        p99: p.3,
    })
}

fn err_display_name(key: &str) -> String {
    match key {
        "http_429" => "429 限速".into(),
        "http_401" => "401 未授权".into(),
        "http_403" => "403 拒绝".into(),
        "http_5xx" => "5xx 服务端".into(),
        "timeout_first_token" => "首包超时".into(),
        "timeout_total" => "总超时".into(),
        "connect_failed" => "连接失败".into(),
        "tls_failed" => "TLS 失败".into(),
        "stream_interrupted" => "流中断".into(),
        "empty_output" => "0 输出".into(),
        "upstream_error" => "上游错误".into(),
        "parse_error" => "解析失败".into(),
        other => other.into(),
    }
}

/// 组装单测试报告数据
pub async fn build_report_data(db: &Db, run_id: i64, show_full_url: bool) -> AppResult<ReportData> {
    let row = sqlx::query("SELECT * FROM test_runs WHERE id = ?")
        .bind(run_id)
        .fetch_optional(&db.pool)
        .await?
        .ok_or_else(|| AppError::msg("测试记录不存在"))?;
    let mut run = row_to_summary(&row)?;
    crate::correction::overlay_active_summary(db, &mut run).await?;
    let config_json: String = row.try_get("config_json")?;
    let mut config: TestConfig = serde_json::from_str(&config_json)?;
    // 默认脱敏必须覆盖 JSON 数据块本身：run/config 会整体内嵌进报告 HTML，
    // 只在展示字段脱敏会让完整 baseUrl 从数据里泄漏（页面查看源码可见）。
    if !show_full_url {
        run.base_url = mask_base_url(&run.base_url);
        config.base_url = mask_base_url(&config.base_url);
    }

    let (correction, overrides) = crate::correction::active_overrides(db, run_id).await?;
    let mut recs = fetch_records(db, run_id).await?;
    apply_overrides(&mut recs, &overrides);
    let np: Vec<&Rec> = recs.iter().filter(|r| !r.is_warmup).collect();
    let warmup_excluded = recs.len() as i64 - np.len() as i64;

    // --- TTFT 直方图（流式、成功、非预热） ---
    let ttft_stream: Vec<f64> =
        np.iter().filter(|r| r.is_stream && r.ok).filter_map(|r| r.ttft_ms).collect();
    let hist_p = (
        run.ttft_p50.unwrap_or(0.0),
        run.ttft_p90.unwrap_or(0.0),
        run.ttft_p95.unwrap_or(0.0),
        run.ttft_p99.unwrap_or(0.0),
    );
    let ttft_hist = build_hist(&ttft_stream, hist_p);

    // --- 散点（≤2000 均匀采样） ---
    let stride = (np.len() / 2000).max(1);
    let scatter: Vec<ScatterPoint> = np
        .iter()
        .step_by(stride)
        .filter_map(|r| {
            Some(ScatterPoint {
                t_ms: r.t_start_ms?,
                ttft_ms: r.ttft_ms.filter(|_| r.is_stream),
                e2e_ms: r.e2e_ms?,
                ok: r.ok,
            })
        })
        .collect();

    // --- 时间线曲线 ---
    let tl = sqlx::query(
        "SELECT ts_ms, inflight, dispatched_1s, done_1s, fail_1s, tokens_1s
         FROM timeline_samples WHERE run_id = ? ORDER BY ts_ms",
    )
    .bind(run_id)
    .fetch_all(&db.pool)
    .await?;
    let mut rate_series = Vec::with_capacity(tl.len());
    let mut inflight_series = Vec::with_capacity(tl.len());
    let mut outcome_series = Vec::with_capacity(tl.len());
    let mut tokens_series = Vec::with_capacity(tl.len());
    // 60s 滑窗算逐时刻 RPM
    let mut window: std::collections::VecDeque<(f64, i64, i64)> = Default::default();
    for r in &tl {
        let ts_ms: f64 = r.try_get("ts_ms")?;
        let t_s = ts_ms / 1000.0;
        let done: i64 = r.try_get("done_1s")?;
        let fail: i64 = r.try_get("fail_1s")?;
        let disp: i64 = r.try_get("dispatched_1s")?;
        let tokens: i64 = r.try_get("tokens_1s")?;
        let inflight: i64 = r.try_get("inflight")?;

        window.push_back((t_s, done, disp));
        while window.front().is_some_and(|(t, _, _)| t_s - t >= 60.0) {
            window.pop_front();
        }
        let span = (t_s - window.front().map(|(t, _, _)| *t).unwrap_or(t_s)).max(1.0);
        let win_done: i64 = window.iter().map(|(_, d, _)| d).sum();
        let win_disp: i64 = window.iter().map(|(_, _, d)| d).sum();

        rate_series.push(RateSample {
            t_s,
            rpm: win_done as f64 / span * 60.0,
            rps: done as f64,
            dispatch_rpm: win_disp as f64 / span * 60.0,
        });
        inflight_series.push(TimeCount { t_s, v: inflight as f64 });
        outcome_series.push(OutcomeSample { t_s, ok: done - fail, fail });
        tokens_series.push(TimeCount { t_s, v: tokens as f64 });
    }

    // 成功/失败和 token 是服务端可校正指标；其时间仍以本地投放相对时刻为轴。
    if correction.is_some() {
        let mut buckets: BTreeMap<i64, (i64, i64, i64)> = BTreeMap::new();
        for r in recs.iter().filter(|r| !r.is_warmup) {
            let Some(start) = r.t_start_ms else { continue; };
            let end = start + r.e2e_ms.unwrap_or(0.0);
            let entry = buckets.entry((end / 1000.0).floor() as i64).or_default();
            if r.ok { entry.0 += 1; } else { entry.1 += 1; }
            entry.2 += r.completion_tokens.unwrap_or(0);
        }
        outcome_series = buckets.iter().map(|(second, (ok, fail, _))| OutcomeSample { t_s: *second as f64, ok: *ok, fail: *fail }).collect();
        tokens_series = buckets.iter().map(|(second, (_, _, tokens))| TimeCount { t_s: *second as f64, v: *tokens as f64 }).collect();
    }

    // --- 错误构成 ---
    let breakdown: std::collections::HashMap<String, i64> =
        serde_json::from_str(&run.error_breakdown).unwrap_or_default();
    let mut error_breakdown: Vec<NamedCount> = breakdown
        .into_iter()
        .map(|(k, count)| NamedCount { name: err_display_name(&k), count })
        .collect();
    error_breakdown.sort_by_key(|e| std::cmp::Reverse(e.count));

    // --- 流式 vs 非流式（占比非 0/100 时） ---
    let stream_vs = if config.stream_pct > 0 && config.stream_pct < 100 {
        let part = |stream: bool| -> (Vec<f64>, Vec<f64>, u64, u64, Vec<f64>) {
            let rs: Vec<&&Rec> = np.iter().filter(|r| r.is_stream == stream).collect();
            let ttft: Vec<f64> = rs.iter().filter(|r| r.ok).filter_map(|r| r.ttft_ms).collect();
            let e2e: Vec<f64> = rs.iter().filter(|r| r.ok).filter_map(|r| r.e2e_ms).collect();
            let okn = rs.iter().filter(|r| r.ok).count() as u64;
            let tot = rs.len() as u64;
            let tps: Vec<f64> = rs.iter().filter_map(|r| r.tps).collect();
            (ttft, e2e, okn, tot, tps)
        };
        let (_s_ttft, s_e2e, s_ok, s_tot, s_tps) = part(true);
        let (_n_ttft, n_e2e, n_ok, n_tot, n_tps) = part(false);
        let sorted = |mut v: Vec<f64>| {
            v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            v
        };
        let avg = |v: &[f64]| (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64);
        let s_e2e = sorted(s_e2e);
        let n_e2e = sorted(n_e2e);
        Some(vec![
            StreamVsRow {
                metric: "E2E P99 (ms)".into(),
                stream: percentile(&s_e2e, 0.99),
                non_stream: percentile(&n_e2e, 0.99),
            },
            StreamVsRow {
                metric: "成功率 (%)".into(),
                stream: (s_tot > 0).then(|| s_ok as f64 / s_tot as f64 * 100.0),
                non_stream: (n_tot > 0).then(|| n_ok as f64 / n_tot as f64 * 100.0),
            },
            StreamVsRow { metric: "生成速率 (tok/s)".into(), stream: avg(&s_tps), non_stream: avg(&n_tps) },
        ])
    } else {
        None
    };

    // --- 分位数表（从明细现算） ---
    let percentiles = vec![
        pct_row("ttft", np.iter().filter(|r| r.is_stream && r.ok).filter_map(|r| r.ttft_ms).collect()),
        pct_row("e2e", np.iter().filter(|r| r.ok).filter_map(|r| r.e2e_ms).collect()),
        pct_row("tpot", np.iter().filter_map(|r| r.tpot_ms).collect()),
        pct_row("conn", np.iter().filter_map(|r| r.conn_ms).collect()),
    ];

    // --- 失败明细 Top100 ---
    let failures: Vec<FailureRow> = np
        .iter()
        .filter(|r| !r.ok)
        .take(100)
        .map(|r| FailureRow {
            seq: r.seq,
            at_ms: r.t_start_ms,
            error_class: r.error_class.clone().unwrap_or_else(|| "unknown".into()),
            http_code: r.http_code,
            snippet: r.error_snippet.clone(),
        })
        .collect();

    let base_url_display =
        if show_full_url { run.base_url.clone() } else { mask_base_url(&run.base_url) };

    Ok(ReportData {
        run,
        config,
        base_url_display,
        ttft_hist,
        scatter,
        rate_series,
        inflight_series,
        outcome_series,
        error_breakdown,
        tokens_series,
        stream_vs,
        percentiles,
        failures,
        correction,
        warmup_excluded,
        tool_version: crate::TOOL_VERSION.to_string(),
        generated_at: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
    })
}

// ---------------------------------------------------------------------------
// 对比
// ---------------------------------------------------------------------------

fn fmt_opt<T: std::fmt::Display>(v: &Option<T>) -> String {
    v.as_ref().map(|x| x.to_string()).unwrap_or_else(|| "—".into())
}

/// 报告显示统一按上海时区；数据库内仍保存 RFC3339 UTC 原值。
fn shanghai_label(value: Option<&str>, format: &str) -> String {
    let offset = chrono::FixedOffset::east_opt(8 * 3600).expect("UTC+08:00 is valid");
    value
        .and_then(|raw| chrono::DateTime::parse_from_rfc3339(raw).ok())
        .map(|dt| dt.with_timezone(&offset).format(format).to_string())
        .unwrap_or_default()
}

fn prompt_source_label(p: &PromptSource) -> String {
    match p {
        PromptSource::Builtin => "内置默认".into(),
        PromptSource::Single { .. } => "自定义单条".into(),
        PromptSource::Rotate { items } => format!("多条轮换×{}", items.len()),
        PromptSource::RandomLength { min_tokens, max_tokens } => {
            format!("随机长度 {min_tokens}–{max_tokens}tk")
        }
    }
}

fn mode_label(c: &TestConfig) -> String {
    match c.mode {
        LoadMode::FixedN => format!("固定 {} 请求", fmt_opt(&c.total_requests)),
        LoadMode::Duration => format!("时长 {}s", fmt_opt(&c.duration_secs)),
        LoadMode::RpmTarget => format!(
            "RPM 达标（N={} T={}s）",
            fmt_opt(&c.total_requests),
            fmt_opt(&c.duration_secs)
        ),
    }
}

/// 组装对比数据（2–6 个 run，保持传入顺序）
pub async fn build_compare_data(db: &Db, run_ids: &[i64]) -> AppResult<CompareData> {
    if !(2..=6).contains(&run_ids.len()) {
        return Err(AppError::msg("对比需要 2–6 次测试"));
    }
    let mut runs: Vec<RunSummary> = Vec::new();
    let mut configs: Vec<TestConfig> = Vec::new();
    for id in run_ids {
        let row = sqlx::query("SELECT * FROM test_runs WHERE id = ?")
            .bind(id)
            .fetch_optional(&db.pool)
            .await?
            .ok_or_else(|| AppError::msg(format!("测试记录 {id} 不存在")))?;
        let config_json: String = row.try_get("config_json")?;
        let mut config: TestConfig = serde_json::from_str(&config_json)?;
        let mut run = row_to_summary(&row)?;
        crate::correction::overlay_active_summary(db, &mut run).await?;
        // 对比报告无"完整显示"选项，内嵌数据一律脱敏 baseUrl
        config.base_url = mask_base_url(&config.base_url);
        run.base_url = mask_base_url(&run.base_url);
        configs.push(config);
        runs.push(run);
    }

    // 展示标签：同名 tag 追加日期后缀去重
    let mut display_tags: Vec<String> = Vec::new();
    for r in &runs {
        let dup = runs.iter().filter(|x| x.channel_tag == r.channel_tag).count() > 1;
        if dup {
            let date = r
                .started_at
                .as_deref()
                .and_then(|s| s.get(5..16))
                .unwrap_or("")
                .replace('T', " ");
            display_tags.push(format!("{} ({})", r.channel_tag, date));
        } else {
            display_tags.push(r.channel_tag.clone());
        }
    }

    // --- 参数差异表 ---
    let mk_row = |name: &str, values: Vec<String>| {
        let differs = values.iter().any(|v| v != &values[0]);
        ParamDiffRow { name: name.into(), values, differs }
    };
    let param_diff = vec![
        mk_row("模型", configs.iter().map(|c| c.model.clone()).collect()),
        mk_row("协议", configs.iter().map(|c| c.protocol.as_str().to_string()).collect()),
        mk_row("压测模式", configs.iter().map(mode_label).collect()),
        mk_row("最大并发", configs.iter().map(|c| c.concurrency.to_string()).collect()),
        mk_row(
            "期望 RPM",
            configs
                .iter()
                .map(|c| c.rpm_target.map(|v| v.to_string()).unwrap_or_else(|| "未限速".into()))
                .collect(),
        ),
        mk_row("流式占比", configs.iter().map(|c| format!("{}%", c.stream_pct)).collect()),
        mk_row("max_tokens", configs.iter().map(|c| c.max_tokens.to_string()).collect()),
        mk_row(
            "超时",
            configs
                .iter()
                .map(|c| format!("{}s / 首包 {}s", c.timeout_secs, c.first_token_timeout_secs))
                .collect(),
        ),
        mk_row(
            "重试",
            configs
                .iter()
                .map(|c| {
                    if c.retry.enabled { format!("重试×{}", c.retry.max_retries) } else { "不重试".into() }
                })
                .collect(),
        ),
        mk_row("预热", configs.iter().map(|c| c.warmup_requests.to_string()).collect()),
        mk_row("Prompt 来源", configs.iter().map(|c| prompt_source_label(&c.prompt_source)).collect()),
    ];
    let has_param_diff = param_diff.iter().any(|r| r.differs);

    // --- 指标对比表 ---
    let pct100 = |v: Option<f64>| v.map(|x| x * 100.0);
    let metrics_table = vec![
        MetricCmpRow { name: "成功率".into(), unit: "%".into(), better: Some("max".into()),
            values: runs.iter().map(|r| pct100(r.success_rate)).collect() },
        MetricCmpRow { name: "TTFT P50".into(), unit: "ms".into(), better: Some("min".into()),
            values: runs.iter().map(|r| r.ttft_p50).collect() },
        MetricCmpRow { name: "TTFT P99".into(), unit: "ms".into(), better: Some("min".into()),
            values: runs.iter().map(|r| r.ttft_p99).collect() },
        MetricCmpRow { name: "E2E P99".into(), unit: "ms".into(), better: Some("min".into()),
            values: runs.iter().map(|r| r.e2e_p99).collect() },
        MetricCmpRow { name: "TPOT 均值".into(), unit: "ms".into(), better: Some("min".into()),
            values: runs.iter().map(|r| r.tpot_avg).collect() },
        MetricCmpRow { name: "生成速率".into(), unit: "tok/s".into(), better: Some("max".into()),
            values: runs.iter().map(|r| r.tokens_per_sec_avg).collect() },
        MetricCmpRow { name: "实际 RPM".into(), unit: "".into(), better: Some("max".into()),
            values: runs.iter().map(|r| r.actual_rpm).collect() },
        MetricCmpRow { name: "RPS".into(), unit: "".into(), better: Some("max".into()),
            values: runs.iter().map(|r| r.rps).collect() },
        MetricCmpRow { name: "RPM 达成率".into(), unit: "%".into(), better: Some("max".into()),
            values: runs.iter().map(|r| match (r.actual_rpm, r.expected_rpm) {
                (Some(a), Some(e)) if e > 0.0 => Some(a / e * 100.0),
                _ => None,
            }).collect() },
        MetricCmpRow { name: "token/请求".into(), unit: "".into(), better: None,
            values: runs.iter().map(|r| (r.success_count > 0)
                .then(|| r.completion_tokens as f64 / r.success_count as f64)).collect() },
        MetricCmpRow { name: "总 tokens".into(), unit: "".into(), better: None,
            values: runs.iter().map(|r| Some(r.total_tokens as f64)).collect() },
    ];

    // --- TTFT 分布叠加（共用 20 桶） ---
    let mut all_ttfts: Vec<Vec<f64>> = Vec::new();
    for id in run_ids {
        let (_, overrides) = crate::correction::active_overrides(db, *id).await?;
        let mut recs = fetch_records(db, *id).await?;
        apply_overrides(&mut recs, &overrides);
        all_ttfts.push(
            recs.iter()
                .filter(|r| !r.is_warmup && r.is_stream && r.ok)
                .filter_map(|r| r.ttft_ms)
                .collect(),
        );
    }
    let (mut mn, mut mx) = (f64::INFINITY, f64::NEG_INFINITY);
    for v in all_ttfts.iter().flatten() {
        mn = mn.min(*v);
        mx = mx.max(*v);
    }
    let ttft_overlay = if mn.is_finite() && mx > mn {
        let bins = 20usize;
        let step = (mx - mn) / bins as f64;
        Some(TtftOverlay {
            bins: (0..bins).map(|i| mn + i as f64 * step).collect(),
            series: all_ttfts
                .iter()
                .zip(&display_tags)
                .map(|(vals, tag)| {
                    let mut counts = vec![0f64; bins];
                    for v in vals {
                        let i = (((v - mn) / step) as usize).min(bins - 1);
                        counts[i] += 1.0;
                    }
                    TagSeries { tag: tag.clone(), values: counts }
                })
                .collect(),
        })
    } else {
        None
    };

    // --- 分位数分组（P50/P90/P95/P99） ---
    let percentile_groups: Vec<TagSeries> = runs
        .iter()
        .zip(&display_tags)
        .map(|(r, tag)| TagSeries {
            tag: tag.clone(),
            values: vec![
                r.ttft_p50.unwrap_or(0.0),
                r.ttft_p90.unwrap_or(0.0),
                r.ttft_p95.unwrap_or(0.0),
                r.ttft_p99.unwrap_or(0.0),
            ],
        })
        .collect();

    // --- 错误矩阵（统一类别） ---
    let mut cat_set: BTreeMap<String, ()> = BTreeMap::new();
    let breakdowns: Vec<std::collections::HashMap<String, i64>> = runs
        .iter()
        .map(|r| serde_json::from_str(&r.error_breakdown).unwrap_or_default())
        .collect();
    for b in &breakdowns {
        for k in b.keys() {
            cat_set.insert(k.clone(), ());
        }
    }
    let error_categories: Vec<String> =
        cat_set.keys().map(|k| err_display_name(k)).collect();
    let error_matrix: Vec<Vec<i64>> = breakdowns
        .iter()
        .map(|b| cat_set.keys().map(|k| *b.get(k).unwrap_or(&0)).collect())
        .collect();

    // --- 自动结论（FR-10.3.4） ---
    let mut auto_summary = String::new();
    {
        let with = |f: fn(&RunSummary) -> Option<f64>| -> Vec<(usize, f64)> {
            runs.iter().enumerate().filter_map(|(i, r)| f(r).map(|v| (i, v))).collect()
        };
        let ttfts = with(|r| r.ttft_p99);
        if ttfts.len() >= 2 {
            let best = ttfts.iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            let worst = ttfts.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            if worst.1 > 0.0 && best.0 != worst.0 {
                auto_summary.push_str(&format!(
                    "「{}」TTFT P99 比「{}」低 {}%；",
                    display_tags[best.0],
                    display_tags[worst.0],
                    ((1.0 - best.1 / worst.1) * 100.0).round()
                ));
            }
        }
        let succ = with(|r| r.success_rate);
        if succ.len() >= 2 {
            let best = succ.iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            let worst = succ.iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
            auto_summary.push_str(&format!(
                "「{}」成功率最高（{:.1}%），高出最低者 {:.1}pp；",
                display_tags[best.0],
                best.1 * 100.0,
                (best.1 - worst.1) * 100.0
            ));
        }
        let rpm = with(|r| r.actual_rpm);
        if let Some(best) = rpm.iter().max_by(|a, b| a.1.total_cmp(&b.1)) {
            auto_summary.push_str(&format!(
                "「{}」实际 RPM 最高（{}）。",
                display_tags[best.0],
                best.1.round()
            ));
        }
        if has_param_diff {
            auto_summary.push_str("注意：本次为非同参对比，结论仅供参考。");
        }
    }

    // --- 同 tag 趋势（FR-10.4） ---
    let all_same_tag = runs.iter().all(|r| r.channel_tag == runs[0].channel_tag);
    let trend = if all_same_tag {
        let mut ordered: Vec<&RunSummary> = runs.iter().collect();
        ordered.sort_by(|a, b| a.started_at.cmp(&b.started_at));
        Some(TrendData {
            dates: ordered
                .iter()
                .map(|r| {
                    r.started_at
                        .as_deref()
                        .map(|s| shanghai_label(Some(s), "%m-%d %H:%M"))
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "?".into())
                })
                .collect(),
            success_rate: ordered.iter().map(|r| pct100(r.success_rate)).collect(),
            ttft_p99: ordered.iter().map(|r| r.ttft_p99).collect(),
            actual_rpm: ordered.iter().map(|r| r.actual_rpm).collect(),
        })
    } else {
        None
    };

    let tokens_per_sec = runs.iter().map(|r| r.tokens_per_sec_avg).collect();
    let success_rates = runs.iter().map(|r| pct100(r.success_rate)).collect();
    let actual_rpms = runs.iter().map(|r| r.actual_rpm).collect();

    Ok(CompareData {
        runs,
        display_tags,
        param_diff,
        has_param_diff,
        metrics_table,
        ttft_overlay,
        percentile_groups,
        success_rates,
        actual_rpms,
        tokens_per_sec,
        error_categories,
        error_matrix,
        auto_summary,
        trend,
        tool_version: crate::TOOL_VERSION.to_string(),
        generated_at: chrono::Local::now().format("%Y-%m-%d %H:%M").to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn seed_db() -> (Db, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("sb-report-{}-{}", std::process::id(), rand_suffix()));
        let db = Db::init(dir.clone()).await.unwrap();
        for (id, tag, p50, p99) in [(0, "A厂", 500.0, 1200.0), (1, "B厂", 800.0, 4000.0)] {
            let cfg = serde_json::json!({
                "presetId": null, "protocol": "openai", "baseUrl": "https://relay.example.com/v1",
                "apiKey": "", "model": "gpt-4o-mini", "customHeaders": [], "endpointOverride": null,
                "priceInput": null, "priceOutput": null, "mode": "fixedN", "totalRequests": 10,
                "durationSecs": null, "concurrency": if id == 0 { 10 } else { 20 }, "rpmTarget": null,
                "jitterMs": null, "warmupRequests": 0, "streamPct": 50,
                "promptSource": {"kind": "builtin"}, "maxTokens": 128, "temperature": null,
                "topP": null, "systemPrompt": null, "extraBody": null, "timeoutSecs": 120,
                "firstTokenTimeoutSecs": 30,
                "retry": {"enabled": false, "maxRetries": 0, "backoffMs": 500},
                "breaker": {"enabled": true, "consecutiveFails": 20, "failRatePct": 30.0, "minRequests": 20},
                "tokenCap": null, "costCap": null, "proxy": null, "httpVersion": "auto",
                "connectionReuse": true
            });
            sqlx::query(
                r#"INSERT INTO test_runs (channel_tag, note, protocol, model, base_url, config_json,
                    status, started_at, total_requests, success_count, fail_count, success_rate,
                    actual_rpm, ttft_p50, ttft_p90, ttft_p95, ttft_p99, tokens_per_sec_avg,
                    completion_tokens, total_tokens, error_breakdown)
                   VALUES (?, 'n', 'openai', 'gpt-4o-mini', 'https://relay.example.com/v1', ?,
                    'completed', ?, 10, 9, 1, 0.9, 300.0, ?, ?, ?, ?, 40.0, 900, 1000,
                    '{"http_429": 1}')"#,
            )
            .bind(tag)
            .bind(cfg.to_string())
            .bind(format!("2026-07-0{}T10:00:00Z", id + 1))
            .bind(p50)
            .bind(p50 * 1.5)
            .bind(p50 * 1.8)
            .bind(p99)
            .execute(&db.pool)
            .await
            .unwrap();
            let run_id = id as i64 + 1;
            for seq in 0..10 {
                let stream = seq % 2 == 0;
                let ok = seq != 3;
                sqlx::query(
                    r#"INSERT INTO request_records (run_id, seq, is_stream, is_warmup, t_start_ms,
                        ttft_ms, e2e_ms, tpot_ms, output_tokens_per_sec, prompt_tokens,
                        completion_tokens, usage_from_api, status, http_code, error_class)
                       VALUES (?, ?, ?, 0, ?, ?, ?, 20.0, 40.0, 50, 100, 1, ?, ?, ?)"#,
                )
                .bind(run_id)
                .bind(seq)
                .bind(stream as i64)
                .bind(seq as f64 * 100.0)
                .bind(p50 + seq as f64 * 10.0)
                .bind(p50 * 3.0)
                .bind(if ok { "ok" } else { "fail" })
                .bind(if ok { 200i64 } else { 429 })
                .bind(if ok { None } else { Some("http_error") })
                .execute(&db.pool)
                .await
                .unwrap();
            }
            sqlx::query(
                "INSERT INTO timeline_samples (run_id, ts_ms, inflight, dispatched_1s, done_1s, fail_1s, tokens_1s)
                 VALUES (?, 1000, 5, 3, 2, 0, 200), (?, 2000, 6, 3, 3, 1, 300)",
            )
            .bind(run_id)
            .bind(run_id)
            .execute(&db.pool)
            .await
            .unwrap();
        }
        (db, dir)
    }

    fn rand_suffix() -> u64 {
        use std::time::{SystemTime, UNIX_EPOCH};
        SystemTime::now().duration_since(UNIX_EPOCH).unwrap().subsec_nanos() as u64
    }

    #[tokio::test]
    async fn report_data_assembles() {
        let (db, dir) = seed_db().await;
        let d = build_report_data(&db, 1, false).await.unwrap();
        assert_eq!(d.run.channel_tag, "A厂");
        // 直方图总数 = 流式成功请求数（5 流式中 seq3 非流式失败→流式全成功 5 条？seq 0,2,4,6,8 流式，seq3 失败非流式）
        let hist_total: i64 = d.ttft_hist.as_ref().unwrap().counts.iter().sum();
        assert_eq!(hist_total, 5);
        assert_eq!(d.scatter.len(), 10);
        assert_eq!(d.rate_series.len(), 2);
        assert!(d.stream_vs.is_some(), "50% 流式占比应有对比");
        assert_eq!(d.percentiles.len(), 4);
        assert!(d.percentiles.iter().all(|row| row.metric != "ttftNonStream"));
        assert!(d.stream_vs.as_ref().unwrap().iter().all(|row| !row.metric.starts_with("TTFT")));
        assert_eq!(d.failures.len(), 1);
        // 脱敏：展示字段与内嵌数据（run/config 会整体进报告 HTML）都不得含完整域名
        assert!(d.base_url_display.contains("••"));
        let blob = serde_json::to_string(&d).unwrap();
        assert!(!blob.contains("relay.example.com"), "默认导出的数据块泄漏了完整 baseUrl");
        let full = build_report_data(&db, 1, true).await.unwrap();
        assert_eq!(full.base_url_display, "https://relay.example.com/v1");
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[tokio::test]
    async fn compare_data_assembles() {
        let (db, dir) = seed_db().await;
        let d = build_compare_data(&db, &[1, 2]).await.unwrap();
        assert_eq!(d.runs.len(), 2);
        assert_eq!(d.display_tags, vec!["A厂", "B厂"]);
        // 并发不同 → differs
        let conc = d.param_diff.iter().find(|r| r.name == "最大并发").unwrap();
        assert!(conc.differs);
        assert!(d.has_param_diff);
        // 模型相同 → 不 differs
        let model = d.param_diff.iter().find(|r| r.name == "模型").unwrap();
        assert!(!model.differs);
        assert!(!d.auto_summary.is_empty());
        assert!(d.auto_summary.contains("TTFT P99"));
        assert!(d.ttft_overlay.is_some());
        assert!(d.trend.is_none(), "不同 tag 不出趋势");
        // 错误矩阵维度
        assert_eq!(d.error_matrix.len(), 2);
        assert_eq!(d.error_matrix[0].len(), d.error_categories.len());
        drop(db);
        let _ = std::fs::remove_dir_all(dir);
    }
}
