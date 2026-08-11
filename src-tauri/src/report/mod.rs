//! 自包含 HTML 报告生成（FR-8 / FR-10）。
//! echarts.min.js、chartOptions.js（与前端共用）、数据 JSON 全部内联，
//! 离线可开、可直接外发；视觉与应用同款玻璃拟态（深色）。

pub mod data;

use crate::error::AppResult;
use crate::models::{CompareData, MetricCmpRow, ParamDiffRow, ReportData};
use serde::Serialize;
use serde_json::{json, Value};

static REPORT_TPL: &str = include_str!("templates/report.html.tera");
static COMPARE_TPL: &str = include_str!("templates/compare.html.tera");
static ECHARTS_JS: &str = include_str!("assets/echarts.min.js");
static CHARTS_JS: &str = include_str!("../../../src/charts/chartOptions.js");

/// 防 </script> 提前闭合内联数据块
fn escape_script(json: &str) -> String {
    json.replace("</script", "<\\/script")
}

fn render(template: &str, name: &str, title: &str, data_json: String) -> AppResult<String> {
    let mut tera = tera::Tera::default();
    tera.add_raw_template(name, template)?;
    let mut ctx = tera::Context::new();
    ctx.insert("title", title);
    // ECharts 压缩包中含有默认占位符字符；外发报告不应含该占位符。
    let clean_echarts = ECHARTS_JS.replace('—', "");
    let clean_charts = CHARTS_JS.replace('—', "");
    ctx.insert("echarts_js", &clean_echarts);
    ctx.insert("charts_js", &clean_charts);
    ctx.insert("data_json", &escape_script(&data_json));
    Ok(tera.render(name, &ctx)?)
}

/// 面向外发 HTML 的最小数据集。刻意不复用 API DTO，避免在 HTML 源码中留下
/// 修正审计、工具版本、Base URL、认证信息或其他不需要的配置快照。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HtmlReportData<'a> {
    run: Value,
    config: Value,
    ttft_hist: &'a Option<crate::models::HistData>,
    scatter: &'a [crate::models::ScatterPoint],
    rate_series: &'a [crate::models::RateSample],
    inflight_series: &'a [crate::models::TimeCount],
    outcome_series: &'a [crate::models::OutcomeSample],
    error_breakdown: &'a [crate::models::NamedCount],
    tokens_series: &'a [crate::models::TimeCount],
    stream_vs: &'a Option<Vec<crate::models::StreamVsRow>>,
    percentiles: Vec<&'a crate::models::PercentileRow>,
    failures: Vec<&'a crate::models::FailureRow>,
}

fn clean_report_data(data: &ReportData) -> HtmlReportData<'_> {
    let r = &data.run;
    let c = &data.config;
    HtmlReportData {
        run: json!({
            "channelTag": r.channel_tag,
            "note": r.note,
            "protocol": r.protocol,
            "model": r.model,
            "status": r.status,
            "stopReason": r.stop_reason,
            "startedAt": shanghai_time(r.started_at.as_deref()),
            "finishedAt": shanghai_time(r.finished_at.as_deref()),
            "totalRequests": r.total_requests,
            "successCount": r.success_count,
            "failCount": r.fail_count,
            "successRate": r.success_rate,
            "actualRpm": r.actual_rpm,
            "rps": r.rps,
            "ttftP50": r.ttft_p50,
            "ttftP99": r.ttft_p99,
            "totalTokens": r.total_tokens,
            "promptTokens": r.prompt_tokens,
            "completionTokens": r.completion_tokens,
        }),
        config: json!({
            "protocol": c.protocol,
            "model": c.model,
            "mode": c.mode,
            "totalRequests": c.total_requests,
            "durationSecs": c.duration_secs,
            "concurrency": c.concurrency,
            "streamPct": c.stream_pct,
            "maxTokens": c.max_tokens,
            "temperature": c.temperature,
            "topP": c.top_p,
            "jitterMs": c.jitter_ms,
            "retryLabel": if c.retry.enabled { format!("重试×{}", c.retry.max_retries) } else { "不重试".into() },
            "tokenCap": c.token_cap,
            "costCap": c.cost_cap,
            "timeoutSecs": c.timeout_secs,
            "firstTokenTimeoutSecs": c.first_token_timeout_secs,
            "proxy": c.proxy,
            "httpVersion": c.http_version,
            "connectionReuse": c.connection_reuse,
        }),
        ttft_hist: &data.ttft_hist,
        scatter: &data.scatter,
        rate_series: &data.rate_series,
        inflight_series: &data.inflight_series,
        outcome_series: &data.outcome_series,
        error_breakdown: &data.error_breakdown,
        tokens_series: &data.tokens_series,
        stream_vs: &data.stream_vs,
        percentiles: data.percentiles.iter().filter(|r| percentile_has_value(r)).collect(),
        failures: data.failures.iter().collect(),
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct HtmlCompareData<'a> {
    display_tags: &'a [String],
    param_diff: Vec<&'a ParamDiffRow>,
    has_param_diff: bool,
    metrics_table: Vec<&'a MetricCmpRow>,
    ttft_overlay: &'a Option<crate::models::TtftOverlay>,
    percentile_groups: &'a [crate::models::TagSeries],
    success_rates: &'a [Option<f64>],
    actual_rpms: &'a [Option<f64>],
    tokens_per_sec: &'a [Option<f64>],
    error_categories: &'a [String],
    error_matrix: &'a [Vec<i64>],
    auto_summary: &'a str,
    trend: &'a Option<crate::models::TrendData>,
}

fn clean_compare_data(data: &CompareData) -> HtmlCompareData<'_> {
    let blocked_params = ["期望 RPM", "预热", "熔断", "baseUrl"];
    HtmlCompareData {
        display_tags: &data.display_tags,
        param_diff: data
            .param_diff
            .iter()
            .filter(|row| !blocked_params.iter().any(|name| row.name.contains(name)))
            .filter(|row| row.values.iter().all(|v| !v.is_empty() && v != "—"))
            .collect(),
        has_param_diff: data.param_diff.iter().any(|row| {
            !blocked_params.iter().any(|name| row.name.contains(name))
                && row.values.iter().all(|v| !v.is_empty() && v != "—")
                && row.differs
        }),
        metrics_table: data
            .metrics_table
            .iter()
            .filter(|row| row.name != "RPM 达成率")
            .filter(|row| row.values.iter().all(Option::is_some))
            .collect(),
        ttft_overlay: &data.ttft_overlay,
        percentile_groups: &data.percentile_groups,
        success_rates: &data.success_rates,
        actual_rpms: &data.actual_rpms,
        tokens_per_sec: &data.tokens_per_sec,
        error_categories: &data.error_categories,
        error_matrix: &data.error_matrix,
        auto_summary: &data.auto_summary,
        trend: &data.trend,
    }
}

fn percentile_has_value(row: &crate::models::PercentileRow) -> bool {
    [row.min, row.avg, row.p50, row.p90, row.p95, row.p99, row.max]
        .iter()
        .any(Option::is_some)
}

fn shanghai_time(value: Option<&str>) -> Option<String> {
    let offset = chrono::FixedOffset::east_opt(8 * 3600).expect("UTC+08:00 is valid");
    value
        .and_then(|raw| chrono::DateTime::parse_from_rfc3339(raw).ok())
        .map(|dt| dt.with_timezone(&offset).format("%Y-%m-%d %H:%M:%S").to_string())
}

/// 渲染单测试自包含 HTML
pub fn render_report(data: &ReportData) -> AppResult<String> {
    let title = format!("{} · 压测报告", data.run.channel_tag);
    render(REPORT_TPL, "report", &title, serde_json::to_string(&clean_report_data(data))?)
}

/// 渲染对比报告自包含 HTML
pub fn render_compare(data: &CompareData) -> AppResult<String> {
    let title = format!("{} · 压测对比报告", data.display_tags.join(" vs "));
    render(COMPARE_TPL, "compare", &title, serde_json::to_string(&clean_compare_data(data))?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::*;

    fn min_run(tag: &str) -> RunSummary {
        RunSummary {
            id: 1,
            channel_tag: tag.into(),
            note: Some("验收".into()),
            tag_edited_at: None,
            preset_id: None,
            protocol: "openai".into(),
            model: "gpt-4o-mini".into(),
            base_url: "https://relay.example.com/v1".into(),
            status: "completed".into(),
            stop_reason: None,
            started_at: Some("2026-07-03T10:00:00Z".into()),
            finished_at: Some("2026-07-03T10:05:00Z".into()),
            duration_ms: Some(300_000.0),
            total_requests: 100,
            success_count: 98,
            fail_count: 2,
            success_rate: Some(0.98),
            expected_rpm: Some(300.0),
            actual_rpm: Some(280.0),
            dispatch_rpm: Some(300.0),
            rps: Some(4.7),
            peak_rps: Some(8.0),
            ttft_min: Some(200.0),
            ttft_avg: Some(520.0),
            ttft_p50: Some(500.0),
            ttft_p90: Some(900.0),
            ttft_p95: Some(1100.0),
            ttft_p99: Some(1500.0),
            ttft_max: Some(2100.0),
            e2e_p50: Some(3000.0),
            e2e_p90: Some(5000.0),
            e2e_p95: Some(6000.0),
            e2e_p99: Some(8000.0),
            e2e_avg: Some(3500.0),
            tpot_avg: Some(25.0),
            tpot_p50: Some(22.0),
            tpot_p99: Some(50.0),
            tokens_per_sec_avg: Some(40.0),
            conn_avg: None,
            prompt_tokens: 5000,
            completion_tokens: 40000,
            total_tokens: 45000,
            usage_source_ratio: Some(0.92),
            error_breakdown: r#"{"http_429":2}"#.into(),
            cost_estimate: None,
            active_correction: None,
        }
    }

    fn min_cfg() -> TestConfig {
        serde_json::from_value(serde_json::json!({
            "presetId": null, "protocol": "openai", "baseUrl": "https://relay.example.com/v1",
            "apiKey": "", "model": "gpt-4o-mini", "customHeaders": [], "endpointOverride": null,
            "priceInput": null, "priceOutput": null, "mode": "fixedN", "totalRequests": 100,
            "durationSecs": null, "concurrency": 20, "rpmTarget": 300.0, "jitterMs": null,
            "warmupRequests": 5, "streamPct": 90, "promptSource": {"kind": "builtin"},
            "maxTokens": 512, "temperature": 0.7, "topP": null, "systemPrompt": null,
            "extraBody": null, "timeoutSecs": 120, "firstTokenTimeoutSecs": 30,
            "retry": {"enabled": false, "maxRetries": 0, "backoffMs": 500},
            "breaker": {"enabled": true, "consecutiveFails": 20, "failRatePct": 30.0, "minRequests": 20},
            "tokenCap": null, "costCap": null, "proxy": null, "httpVersion": "auto",
            "connectionReuse": true
        }))
        .unwrap()
    }

    fn min_report() -> ReportData {
        ReportData {
            run: min_run("A厂-高速渠道"),
            config: min_cfg(),
            base_url_display: "https://relay.••.com/v1".into(),
            ttft_hist: Some(HistData {
                bins: vec![200.0, 400.0, 600.0],
                counts: vec![10, 60, 28],
                p50: 500.0,
                p90: 900.0,
                p95: 1100.0,
                p99: 1500.0,
            }),
            scatter: vec![ScatterPoint { t_ms: 100.0, ttft_ms: Some(500.0), e2e_ms: 3000.0, ok: true }],
            rate_series: vec![RateSample { t_s: 1.0, rpm: 280.0, rps: 4.0, dispatch_rpm: 300.0 }],
            inflight_series: vec![TimeCount { t_s: 1.0, v: 18.0 }],
            outcome_series: vec![OutcomeSample { t_s: 1.0, ok: 4, fail: 0 }],
            error_breakdown: vec![NamedCount { name: "429 限速".into(), count: 2 }],
            tokens_series: vec![TimeCount { t_s: 1.0, v: 500.0 }],
            stream_vs: Some(vec![StreamVsRow {
                metric: "TTFT 均值 (ms)".into(),
                stream: Some(520.0),
                non_stream: Some(2900.0),
            }]),
            percentiles: vec![PercentileRow {
                metric: "ttft".into(),
                min: Some(200.0),
                avg: Some(520.0),
                p50: Some(500.0),
                p90: Some(900.0),
                p95: Some(1100.0),
                p99: Some(1500.0),
                max: Some(2100.0),
            }],
            failures: vec![FailureRow {
                seq: 3,
                at_ms: Some(1200.0),
                error_class: "http_error".into(),
                http_code: Some(429),
                snippet: Some("rate limited </script> sk-should-not-appear".into()),
            }],
            warmup_excluded: 5,
            tool_version: "1.0.0".into(),
            generated_at: "2026-07-03 12:00".into(),
            correction: None,
        }
    }

    #[test]
    fn report_renders_self_contained() {
        let html = render_report(&min_report()).unwrap();
        assert!(html.contains("A厂-高速渠道"));
        assert!(html.len() > 1_000_000, "echarts 应已内联，实际 {} bytes", html.len());
        assert!(html.contains("SBCharts"), "chartOptions.js 应已内联");
        // </script> 已转义，不会提前截断数据块
        assert!(html.contains(r#"rate limited <\/script>"#));
        assert!(html.contains("压测报告"));
        assert!(html.contains("2026-07-03 18:00:00"));
        assert!(!html.contains("UTC+08:00"));
        for forbidden in [
            "STREAMBENCH",
            "StreamBench",
            "baseUrl",
            "relay.example.com",
            "correction",
            "已修正",
            "工具版本",
            "期望 RPM",
            "预热",
            "熔断",
            "—",
            "ttftNonStream",
            "非流式首字节",
        ] {
            assert!(!html.contains(forbidden), "HTML 泄漏了 {forbidden}");
        }
        // 深/浅双主题：两套变量 + 切换按钮 + 图表重建入口
        assert!(html.contains(r#"html[data-theme="dark"]"#));
        assert!(html.contains(r#"html[data-theme="light"]"#));
        assert!(html.contains("theme-toggle"));
        assert!(html.contains("sb-report-theme"), "主题偏好应写 localStorage");
        assert!(html.contains("renderCharts"), "切换主题需重建图表");
    }

    /// 手动验证用：产出真实可开的样例报告（cargo test --lib -- --ignored write_sample）
    #[test]
    #[ignore]
    fn write_sample_report_html() {
        let html = render_report(&min_report()).unwrap();
        let path = std::env::temp_dir().join("sb-sample-report.html");
        std::fs::write(&path, html).unwrap();
        eprintln!("sample written: {}", path.display());
    }

    #[test]
    fn compare_renders() {
        let cmp = CompareData {
            runs: vec![min_run("A厂"), min_run("B厂")],
            display_tags: vec!["A厂".into(), "B厂".into()],
            param_diff: vec![ParamDiffRow {
                name: "最大并发".into(),
                values: vec!["20".into(), "50".into()],
                differs: true,
            }, ParamDiffRow {
                name: "期望 RPM".into(),
                values: vec!["300".into(), "500".into()],
                differs: true,
            }],
            has_param_diff: true,
            metrics_table: vec![MetricCmpRow {
                name: "成功率".into(),
                unit: "%".into(),
                better: Some("max".into()),
                values: vec![Some(98.0), Some(93.2)],
            }],
            ttft_overlay: Some(TtftOverlay {
                bins: vec![200.0, 400.0],
                series: vec![
                    TagSeries { tag: "A厂".into(), values: vec![5.0, 3.0] },
                    TagSeries { tag: "B厂".into(), values: vec![2.0, 6.0] },
                ],
            }),
            percentile_groups: vec![
                TagSeries { tag: "A厂".into(), values: vec![500.0, 900.0, 1100.0, 1500.0] },
                TagSeries { tag: "B厂".into(), values: vec![800.0, 1500.0, 2000.0, 4000.0] },
            ],
            success_rates: vec![Some(98.0), Some(93.2)],
            actual_rpms: vec![Some(280.0), Some(260.0)],
            tokens_per_sec: vec![Some(40.0), Some(31.0)],
            error_categories: vec!["429 限速".into()],
            error_matrix: vec![vec![2], vec![10]],
            auto_summary: "「A厂」TTFT P99 比「B厂」低 62%".into(),
            trend: None,
            tool_version: "1.0.0".into(),
            generated_at: "2026-07-03 12:00".into(),
        };
        let html = render_compare(&cmp).unwrap();
        assert!(html.contains("A厂 vs B厂"));
        assert!(html.contains("AUTO SUMMARY") || html.contains("autoSummary"));
        assert!(html.len() > 1_000_000);
        for forbidden in ["StreamBench", "baseUrl", "relay.example.com", "已修正", "期望 RPM", "—"] {
            assert!(!html.contains(forbidden), "对比 HTML 泄漏了 {forbidden}");
        }
    }
}
