//! 调度编排（FR-4.1/4.2/4.6）：Semaphore 并发池 + governor 令牌桶投放 +
//! 三种压测模式 + 暂停/立即停止 + 预热 + 抖动 + 重试；收尾聚合与状态落库。

use std::num::NonZeroU32;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use governor::{Quota, RateLimiter};
use tokio::sync::{watch, Semaphore};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::db::Db;
use crate::models::{LoadMode, TestConfig};
use crate::protocol::adapter_for;

use super::client::build_client;
use super::metrics::{self, Event};
use super::prompt::PromptGen;
use super::request::execute_one;

/// 投放循环的停止判定（纯函数，可测）：
/// 返回 true 表示不再投放新请求。
pub fn dispatch_finished(
    mode: LoadMode,
    dispatched: u64,
    total_requests: Option<u32>,
    elapsed: Duration,
    duration_secs: Option<u64>,
) -> bool {
    let n_done = |n: Option<u32>| n.map(|n| dispatched >= n as u64).unwrap_or(false);
    let t_done =
        |t: Option<u64>| t.map(|t| elapsed >= Duration::from_secs(t)).unwrap_or(false);
    match mode {
        // 固定请求数：发满 N
        LoadMode::FixedN => total_requests.map(|n| dispatched >= n as u64).unwrap_or(true),
        // 固定时长：到 T 停止投放
        LoadMode::Duration => t_done(duration_secs),
        // RPM 达标：满 N 或到 T，任一满足即止（都未设置则视为设置缺失，立即止）
        LoadMode::RpmTarget => {
            if total_requests.is_none() && duration_secs.is_none() {
                true
            } else {
                n_done(total_requests) || t_done(duration_secs)
            }
        }
    }
}

/// 请求间抖动 ±jitter_ms（确定性伪随机，独立于全局随机源）
pub fn jitter_delay(jitter_ms: Option<u64>, seq: u64) -> Option<Duration> {
    let j = jitter_ms?;
    if j == 0 {
        return None;
    }
    let r = seq
        .wrapping_mul(0x9E3779B97F4A7C15)
        .wrapping_add(0x2545F4914F6CDD1D);
    // [0, 2j] 均匀取值（相对基准间隔即 ±j）
    Some(Duration::from_millis(r % (2 * j + 1)))
}

/// 编排主体：由 engine::start_run spawn。
pub async fn orchestrate(
    app: tauri::AppHandle,
    db: Db,
    cfg: TestConfig,
    run_id: i64,
    pause_rx: watch::Receiver<bool>,
    cancel: CancellationToken,
) {
    let t0 = Instant::now();
    let http = match build_client(&cfg) {
        Ok(c) => c,
        Err(e) => {
            tracing::error!(run_id, "client build failed: {e}");
            metrics::finalize_run(&app, &db, run_id, "failed", Some(format!("客户端构建失败: {e}")))
                .await;
            return;
        }
    };
    let adapter: Arc<dyn crate::protocol::ProtocolAdapter> = Arc::from(adapter_for(cfg.protocol));
    let prompts = Arc::new(PromptGen::new(cfg.prompt_source.clone()));
    let sem = Arc::new(Semaphore::new(cfg.concurrency.max(1) as usize));
    let inflight = Arc::new(AtomicI64::new(0));

    // trip_cancel：collector 触发熔断/上限时取消（是 cancel 的子 token，用户停止也会传导）
    let trip_cancel = cancel.child_token();

    let collector = metrics::spawn_collector(
        app.clone(),
        db.clone(),
        run_id,
        cfg.clone(),
        t0,
        inflight.clone(),
        trip_cancel.clone(),
        pause_rx.clone(),
    );
    let tx = collector.tx.clone();

    // 令牌桶（期望 RPM → 每分钟配额；burst=1 平滑投放）
    let limiter = cfg.rpm_target.and_then(|rpm| {
        let per_min = NonZeroU32::new(rpm.round().max(1.0) as u32)?;
        Some(Arc::new(RateLimiter::direct(
            Quota::per_minute(per_min).allow_burst(NonZeroU32::new(1).unwrap()),
        )))
    });

    let mut join = tokio::task::JoinSet::new();
    let mut dispatched: u64 = 0;
    let warmup_n = cfg.warmup_requests as u64;
    // 流式/非流式按占比确定性交错分配（比例精确，无随机偏差）
    let stream_pct = cfg.stream_pct.min(100) as u64;
    let mut pause_rx_loop = pause_rx.clone();

    'dispatch: loop {
        if trip_cancel.is_cancelled() {
            break;
        }
        if dispatch_finished(cfg.mode, dispatched, cfg.total_requests, t0.elapsed(), cfg.duration_secs)
        {
            break;
        }

        // 暂停：停止投放，在途请求照常跑完（FR-4.6）
        while *pause_rx_loop.borrow() {
            tokio::select! {
                _ = trip_cancel.cancelled() => break 'dispatch,
                r = pause_rx_loop.changed() => { if r.is_err() { break 'dispatch; } }
            }
        }

        // 限速投放
        if let Some(lim) = &limiter {
            tokio::select! {
                _ = trip_cancel.cancelled() => break 'dispatch,
                _ = lim.until_ready() => {}
            }
        }
        // 抖动
        if let Some(d) = jitter_delay(cfg.jitter_ms, dispatched) {
            tokio::select! {
                _ = trip_cancel.cancelled() => break 'dispatch,
                _ = tokio::time::sleep(d) => {}
            }
        }

        // 并发上限
        let permit = tokio::select! {
            _ = trip_cancel.cancelled() => break 'dispatch,
            p = sem.clone().acquire_owned() => match p {
                Ok(p) => p,
                Err(_) => break 'dispatch,
            }
        };

        let seq = dispatched;
        dispatched += 1;
        let is_warmup = seq < warmup_n;
        // 交错分配保证长期比例精确：比较累计应发流式数
        let is_stream = (seq * stream_pct).div_euclid(100) < ((seq + 1) * stream_pct).div_euclid(100)
            || stream_pct == 100;

        let _ = tx.send(Event::Dispatched { warmup: is_warmup });
        inflight.fetch_add(1, Ordering::Relaxed);

        let http = http.clone();
        let cfg2 = cfg.clone();
        let adapter2 = adapter.clone();
        let prompts2 = prompts.clone();
        let tx2 = tx.clone();
        let inflight2 = inflight.clone();
        let cancel2 = trip_cancel.clone();

        join.spawn(async move {
            let _permit = permit;
            let mut attempt: u32 = 0;
            loop {
                let prompt = prompts2.next(seq);
                let res = execute_one(
                    &http, &cfg2, adapter2.as_ref(), &prompt, seq, is_stream, is_warmup,
                    attempt > 0, t0, &cancel2,
                )
                .await;
                match res {
                    Err(_cancelled) => break, // 取消：不产生记录（口径：aborted 请求不落库）
                    Ok(outcome) => {
                        let ok = outcome.ok;
                        let _ = tx2.send(Event::Done(Box::new(outcome)));
                        // 重试策略（默认关闭；预热请求不重试）
                        if !ok
                            && !is_warmup
                            && cfg2.retry.enabled
                            && attempt < cfg2.retry.max_retries
                            && !cancel2.is_cancelled()
                        {
                            attempt += 1;
                            let backoff = cfg2.retry.backoff_ms.saturating_mul(attempt as u64);
                            tokio::select! {
                                _ = cancel2.cancelled() => break,
                                _ = tokio::time::sleep(Duration::from_millis(backoff)) => {}
                            }
                            continue;
                        }
                        break;
                    }
                }
            }
            inflight2.fetch_sub(1, Ordering::Relaxed);
        });

        // 及时回收已完成任务，防 JoinSet 无界增长
        while join.try_join_next().is_some() {}
    }

    // 投放结束：等在途跑完（取消场景下 worker 会快速退出）
    while join.join_next().await.is_some() {}

    // 关闭采集通道 → collector 完成聚合
    drop(tx);
    drop(collector.tx);
    let aggregates = match collector.join.await {
        Ok(a) => a,
        Err(e) => {
            tracing::error!(run_id, "collector join failed: {e}");
            metrics::finalize_run(&app, &db, run_id, "failed", Some("采集器异常退出".into())).await;
            return;
        }
    };

    // 状态判定：熔断/上限 → aborted(reason)；用户停止 → aborted(user_stop)；否则 completed
    let (status, reason) = if let Some(trip) = &aggregates.trip {
        ("aborted", Some(trip.stop_reason.clone()))
    } else if cancel.is_cancelled() {
        ("aborted", Some("user_stop".into()))
    } else {
        ("completed", None)
    };
    tracing::info!(
        run_id, status, success = aggregates.success, failed = aggregates.failed,
        "run finished"
    );
    metrics::finalize_run(&app, &db, run_id, status, reason).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_n_stops_at_n() {
        assert!(!dispatch_finished(LoadMode::FixedN, 99, Some(100), Duration::ZERO, None));
        assert!(dispatch_finished(LoadMode::FixedN, 100, Some(100), Duration::ZERO, None));
        // N 缺失视为配置缺陷，立即停止而非无限投放
        assert!(dispatch_finished(LoadMode::FixedN, 0, None, Duration::ZERO, None));
    }

    #[test]
    fn duration_stops_at_t() {
        assert!(!dispatch_finished(LoadMode::Duration, 5, None, Duration::from_secs(9), Some(10)));
        assert!(dispatch_finished(LoadMode::Duration, 5, None, Duration::from_secs(10), Some(10)));
    }

    #[test]
    fn rpm_mode_stops_at_n_or_t() {
        // 满 N 停
        assert!(dispatch_finished(LoadMode::RpmTarget, 50, Some(50), Duration::from_secs(1), Some(600)));
        // 到 T 停
        assert!(dispatch_finished(LoadMode::RpmTarget, 10, Some(50), Duration::from_secs(600), Some(600)));
        // 都未到不停
        assert!(!dispatch_finished(LoadMode::RpmTarget, 10, Some(50), Duration::from_secs(1), Some(600)));
        // 只设了 N
        assert!(!dispatch_finished(LoadMode::RpmTarget, 10, Some(50), Duration::from_secs(9999), None));
        // 都没设：立即停（防呆）
        assert!(dispatch_finished(LoadMode::RpmTarget, 0, None, Duration::ZERO, None));
    }

    #[test]
    fn jitter_bounded_and_deterministic() {
        assert!(jitter_delay(None, 3).is_none());
        assert!(jitter_delay(Some(0), 3).is_none());
        for seq in 0..200 {
            let d = jitter_delay(Some(50), seq).unwrap();
            assert!(d <= Duration::from_millis(100), "jitter out of bound: {d:?}");
        }
        assert_eq!(jitter_delay(Some(50), 7), jitter_delay(Some(50), 7));
    }

    #[test]
    fn stream_interleave_ratio_is_exact() {
        // 复刻调度里的交错分配逻辑，验证长期比例
        let pct: u64 = 80;
        let assigned = |seq: u64| {
            (seq * pct).div_euclid(100) < ((seq + 1) * pct).div_euclid(100) || pct == 100
        };
        let n = 1000u64;
        let streams = (0..n).filter(|s| assigned(*s)).count();
        assert_eq!(streams, 800);
    }
}
