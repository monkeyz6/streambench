//! 压测执行引擎（FR-4）。对外 API：`RunHandle` / `start_run`。
//! 内部：scheduler（调度编排）、request（单请求执行）、metrics（采集聚合）、
//! prompt（Prompt 来源）、client（HTTP 客户端构建）。

pub mod client;
pub mod metrics;
pub mod prompt;
pub mod request;
pub mod scheduler;

use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::models::TestConfig;

/// 活动测试的控制句柄（同一时刻至多一个活动 run）
pub struct RunHandle {
    pub run_id: i64,
    pub pause_tx: watch::Sender<bool>,
    pub cancel: CancellationToken,
}

impl RunHandle {
    /// 暂停：停止投放，在途请求跑完（FR-4.6）
    pub fn pause(&self) {
        let _ = self.pause_tx.send(true);
    }
    pub fn resume(&self) {
        let _ = self.pause_tx.send(false);
    }
    /// 立即停止：取消在途，已完成部分正常保存并标注 aborted
    pub fn stop(&self) {
        self.cancel.cancel();
    }
}

/// 启动一次压测：插入 test_runs（running）→ 记录 model 历史 → spawn 调度器 → 返回句柄。
pub async fn start_run(
    app: tauri::AppHandle,
    db: Db,
    config: TestConfig,
    channel_tag: String,
    note: Option<String>,
) -> AppResult<RunHandle> {
    if channel_tag.trim().is_empty() {
        return Err(AppError::msg("channel_tag 不能为空"));
    }
    if config.base_url.trim().is_empty() {
        return Err(AppError::msg("baseUrl 不能为空"));
    }
    let now = chrono::Utc::now().to_rfc3339();
    let config_json = serde_json::to_string(&config.sanitized())?;

    let run_id = sqlx::query(
        r#"INSERT INTO test_runs
            (channel_tag, note, preset_id, protocol, model, base_url, config_json,
             status, started_at, expected_rpm, error_breakdown)
           VALUES (?, ?, ?, ?, ?, ?, ?, 'running', ?, ?, '{}')"#,
    )
    .bind(channel_tag.trim())
    .bind(&note)
    .bind(config.preset_id)
    .bind(config.protocol.as_str())
    .bind(&config.model)
    .bind(&config.base_url)
    .bind(&config_json)
    .bind(&now)
    .bind(config.rpm_target)
    .execute(&db.pool)
    .await?
    .last_insert_rowid();

    // 模型名进入历史下拉（FR-1.6）
    let _ = sqlx::query(
        "INSERT INTO model_history (model, last_used_at) VALUES (?, ?)
         ON CONFLICT(model) DO UPDATE SET last_used_at = excluded.last_used_at",
    )
    .bind(&config.model)
    .bind(&now)
    .execute(&db.pool)
    .await;

    let (pause_tx, pause_rx) = watch::channel(false);
    let cancel = CancellationToken::new();

    tokio::spawn(scheduler::orchestrate(
        app,
        db,
        config,
        run_id,
        pause_rx,
        cancel.clone(),
    ));

    tracing::info!(run_id, tag = %channel_tag, "run started");
    Ok(RunHandle { run_id, pause_tx, cancel })
}
