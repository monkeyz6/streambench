//! SQLite（sqlx，WAL）初始化与应用数据目录。
//! 明细冷数据 JSONL 落在 data_dir/raw/{run_id}.jsonl。

use std::path::{Path, PathBuf};

use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::SqlitePool;

use crate::error::AppResult;

#[derive(Clone)]
pub struct Db {
    pub pool: SqlitePool,
    pub data_dir: PathBuf,
}

impl Db {
    pub async fn init(data_dir: PathBuf) -> AppResult<Self> {
        std::fs::create_dir_all(&data_dir)?;
        std::fs::create_dir_all(data_dir.join("raw"))?;
        let db_path = data_dir.join("streambench.db");
        // 用 filename() 而非 URL 解析：macOS 数据目录含空格（Application Support）
        let opts = SqliteConnectOptions::new()
            .filename(&db_path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(8)
            .connect_with(opts)
            .await?;
        sqlx::migrate!("./migrations").run(&pool).await.map_err(sqlx::Error::from)?;
        Ok(Db { pool, data_dir })
    }

    /// 逐请求原始明细 JSONL 冷文件路径
    pub fn raw_path(&self, run_id: i64) -> PathBuf {
        self.data_dir.join("raw").join(format!("{run_id}.jsonl"))
    }

    pub fn db_file(&self) -> PathBuf {
        self.data_dir.join("streambench.db")
    }
}

/// 数据库主文件 + WAL/SHM 的总体积
pub fn db_size_bytes(db_file: &Path) -> u64 {
    let mut total = 0u64;
    for suffix in ["", "-wal", "-shm"] {
        let p = PathBuf::from(format!("{}{}", db_file.display(), suffix));
        if let Ok(meta) = std::fs::metadata(&p) {
            total += meta.len();
        }
    }
    total
}
