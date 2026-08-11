mod commands;
mod correction;
mod db;
mod engine;
mod error;
mod models;
mod protocol;
mod report;

use commands::AppState;
use tauri::Manager;

pub const TOOL_VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "streambench=info".into()),
        )
        .init();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app
                .path()
                .app_data_dir()
                .expect("no app data dir");
            let db = tauri::async_runtime::block_on(db::Db::init(data_dir))
                .expect("db init failed");
            app.manage(AppState {
                db,
                active_run: tokio::sync::Mutex::new(None),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_presets,
            commands::get_preset,
            commands::save_preset,
            commands::delete_preset,
            commands::test_connection,
            commands::start_test,
            commands::pause_test,
            commands::resume_test,
            commands::stop_test,
            commands::list_runs,
            commands::get_run,
            commands::get_request_logs,
            commands::preview_data_correction,
            commands::preview_pasted_data_correction,
            commands::apply_data_correction,
            commands::apply_pasted_data_correction,
            commands::list_data_corrections,
            commands::set_active_data_correction,
            commands::delete_run,
            commands::delete_runs,
            commands::update_run_tag,
            commands::get_report_data,
            commands::get_compare_data,
            commands::export_report,
            commands::export_compare_report,
            commands::export_csv,
            commands::export_raw_jsonl,
            commands::estimate,
            commands::model_history,
            commands::tag_history,
            commands::db_stats,
            commands::vacuum_db,
            commands::list_templates,
            commands::save_template,
            commands::delete_template,
        ])
        .run(tauri::generate_context!())
        .expect("error while running StreamBench");
}
