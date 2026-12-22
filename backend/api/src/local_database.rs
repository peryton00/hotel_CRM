use serde::{Deserialize, Serialize};
use sqlx::sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous};
use sqlx::SqlitePool;
use std::{
    ffi::OsStr,
    path::{Component, Path, PathBuf},
    time::Duration,
};

pub const DEFAULT_RETENTION_COUNT: usize = 14;
const BACKUP_CONFIG_FILE: &str = "backup_config.json";
const BACKUP_PREFIX: &str = "restaurant-backup-";
const RESTORE_STAGE_FILE: &str = "restaurant.sqlite3.restore";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BackupConfig {
    pub destination_dir: Option<String>,
    pub retention_count: usize,
    pub auto_backup_enabled: bool,
    pub last_backup_at: Option<String>,
    pub last_backup_size_bytes: Option<u64>,
    pub last_backup_status: Option<String>,
    pub last_backup_error: Option<String>,
}

impl Default for BackupConfig {
    fn default() -> Self {
        Self {
            destination_dir: None,
            retention_count: DEFAULT_RETENTION_COUNT,
            auto_backup_enabled: true,
            last_backup_at: None,
            last_backup_size_bytes: None,
            last_backup_status: None,
            last_backup_error: None,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BackupEntry {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub created_at: String,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct BackupCreated {
    pub name: String,
    pub path: String,
    pub size_bytes: u64,
    pub created_at: String,
    pub reason: String,
    pub integrity_ok: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct RestoreResult {
    pub staged: bool,
    pub restart_required: bool,
    pub safety_backup: Option<String>,
}

pub enum RestoreSource<'a> {
    Name(&'a str),
    Bytes(&'a [u8]),
}

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("{0}")]
    InvalidInput(String),
    #[error("Backup not found: {0}")]
    NotFound(String),
    #[error("Database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Serialization error: {0}")]
    Json(#[from] serde_json::Error),
}

pub fn load_config(data_dir: &Path) -> BackupConfig {
    let path = data_dir.join(BACKUP_CONFIG_FILE);
    let Ok(bytes) = std::fs::read(path) else {
        return BackupConfig::default();
    };
    let mut cfg: BackupConfig = serde_json::from_slice(&bytes).unwrap_or_default();
    if cfg.retention_count == 0 {
        cfg.retention_count = DEFAULT_RETENTION_COUNT;
    }
    cfg
}

pub fn save_config(data_dir: &Path, config: &BackupConfig) -> Result<(), BackupError> {
    std::fs::create_dir_all(data_dir)?;
    let bytes = serde_json::to_vec_pretty(config)?;
    std::fs::write(data_dir.join(BACKUP_CONFIG_FILE), bytes)?;
    Ok(())
}

pub fn validate_destination_dir(
    data_dir: &Path,
    raw: Option<&str>,
) -> Result<Option<String>, BackupError> {
    let Some(trimmed) = raw.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    if trimmed.contains('\0') {
        return Err(BackupError::InvalidInput(
            "Destination path contains invalid characters".into(),
        ));
    }
    let candidate = Path::new(trimmed);
    for component in candidate.components() {
        if matches!(component, Component::ParentDir) {
            return Err(BackupError::InvalidInput(
                "Destination path cannot contain '..'".into(),
            ));
        }
    }
    let resolved = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        data_dir.join(candidate)
    };
    std::fs::create_dir_all(&resolved)?;
    Ok(Some(trimmed.to_string()))
}

pub fn resolve_backup_dir(data_dir: &Path, config: &BackupConfig) -> Result<PathBuf, BackupError> {
    let Some(ref dest) = config.destination_dir else {
        return Ok(data_dir.join("backups"));
    };
    let candidate = Path::new(dest);
    for component in candidate.components() {
        if matches!(component, Component::ParentDir) {
            return Err(BackupError::InvalidInput(
                "Configured destination path cannot contain '..'".into(),
            ));
        }
    }
    Ok(if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        data_dir.join(candidate)
    })
}

pub fn validate_backup_filename(name: &str) -> Result<(), BackupError> {
    if name.is_empty()
        || name.contains('/')
        || name.contains('\\')
        || name.contains("..")
        || name.contains('\0')
        || !name.ends_with(".sqlite3")
        || Path::new(name).file_name() != Some(OsStr::new(name))
    {
        return Err(BackupError::InvalidInput("Invalid backup filename".into()));
    }
    Ok(())
}

pub fn resolve_backup_file(data_dir: &Path, name: &str) -> Result<PathBuf, BackupError> {
    validate_backup_filename(name)?;
    let config = load_config(data_dir);
    let backup_dir = resolve_backup_dir(data_dir, &config)?;
    let path = backup_dir.join(name);
    if path.parent() != Some(backup_dir.as_path()) {
        return Err(BackupError::InvalidInput("Invalid backup filename".into()));
    }
    if !path.is_file() {
        return Err(BackupError::NotFound(name.to_string()));
    }
    Ok(path)
}

pub async fn verify_backup(path: &Path) -> Result<(), BackupError> {
    let meta = std::fs::metadata(path).map_err(|_| {
        BackupError::InvalidInput(format!("Backup file not found: {}", path.display()))
    })?;
    if meta.len() < 100 {
        return Err(BackupError::InvalidInput(
            "Backup file is empty or truncated".into(),
        ));
    }
    let mut file = std::fs::File::open(path)?;
    let mut header = [0u8; 16];
    std::io::Read::read_exact(&mut file, &mut header).map_err(|_| {
        BackupError::InvalidInput("Backup file is empty or truncated".into())
    })?;
    if &header != b"SQLite format 3\0" {
        return Err(BackupError::InvalidInput(
            "File is not a valid SQLite database".into(),
        ));
    }

    let options = SqliteConnectOptions::new()
        .filename(path)
        .read_only(true)
        .busy_timeout(Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(options)
        .await?;

    let check_res: Result<(), BackupError> = async {
        let integrity: String = sqlx::query_scalar("PRAGMA integrity_check")
            .fetch_one(&pool)
            .await?;
        if !integrity.eq_ignore_ascii_case("ok") {
            return Err(BackupError::InvalidInput(format!(
                "SQLite integrity check failed: {integrity}"
            )));
        }
        let table_count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM sqlite_master WHERE type='table' AND name IN ('users', 'orders')",
        )
        .fetch_one(&pool)
        .await?;
        if table_count < 2 {
            return Err(BackupError::InvalidInput(
                "Backup database is missing required tables (users, orders)".into(),
            ));
        }
        Ok(())
    }
    .await;

    pool.close().await;
    check_res
}

fn sanitize_reason(reason: &str) -> String {
    let cleaned: String = reason
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = cleaned.trim_matches('-');
    if trimmed.is_empty() {
        "manual".to_string()
    } else {
        trimmed.chars().take(32).collect()
    }
}

fn prune_backups(backup_dir: &Path, retention_count: usize) -> Result<(), BackupError> {
    let keep = retention_count.max(1);
    let mut files: Vec<(String, PathBuf)> = std::fs::read_dir(backup_dir)?
        .filter_map(|entry| entry.ok())
        .filter_map(|entry| {
            let path = entry.path();
            if !path.is_file() {
                return None;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with(BACKUP_PREFIX) && name.ends_with(".sqlite3") {
                Some((name, path))
            } else {
                None
            }
        })
        .collect();

    // Filenames begin with YYYYMMDD-HHMMSS-mmm so descending lexicographical order is newest-first.
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, old_path) in files.into_iter().skip(keep) {
        let _ = std::fs::remove_file(old_path);
    }
    Ok(())
}

pub async fn create_backup(
    pool: &SqlitePool,
    data_dir: &Path,
    reason: &str,
) -> Result<BackupCreated, BackupError> {
    let mut config = load_config(data_dir);
    let backup_dir = resolve_backup_dir(data_dir, &config)?;
    std::fs::create_dir_all(&backup_dir)?;

    let now = chrono::Utc::now();
    let safe_reason = sanitize_reason(reason);
    let mut filename = format!(
        "{BACKUP_PREFIX}{}-{safe_reason}.sqlite3",
        now.format("%Y%m%d-%H%M%S-%3f")
    );
    let mut dest = backup_dir.join(&filename);
    if dest.exists() {
        let short = &uuid::Uuid::new_v4().simple().to_string()[..6];
        filename = format!(
            "{BACKUP_PREFIX}{}-{short}-{safe_reason}.sqlite3",
            now.format("%Y%m%d-%H%M%S-%3f")
        );
        dest = backup_dir.join(&filename);
    }

    let vacuum_result = sqlx::query("VACUUM INTO ?")
        .bind(dest.to_string_lossy().as_ref())
        .execute(pool)
        .await;

    if let Err(err) = vacuum_result {
        let _ = std::fs::remove_file(&dest);
        config.last_backup_status = Some("error".into());
        config.last_backup_error = Some(err.to_string());
        let _ = save_config(data_dir, &config);
        return Err(err.into());
    }

    if let Err(err) = verify_backup(&dest).await {
        let _ = std::fs::remove_file(&dest);
        config.last_backup_status = Some("error".into());
        config.last_backup_error = Some(err.to_string());
        let _ = save_config(data_dir, &config);
        return Err(err);
    }

    let size_bytes = std::fs::metadata(&dest)?.len();
    let created_at = now.to_rfc3339();
    config.last_backup_at = Some(created_at.clone());
    config.last_backup_size_bytes = Some(size_bytes);
    config.last_backup_status = Some("ok".into());
    config.last_backup_error = None;
    save_config(data_dir, &config)?;

    prune_backups(&backup_dir, config.retention_count)?;

    Ok(BackupCreated {
        name: filename,
        path: dest.to_string_lossy().to_string(),
        size_bytes,
        created_at,
        reason: safe_reason,
        integrity_ok: true,
    })
}

pub fn list_backups(
    data_dir: &Path,
) -> Result<(BackupConfig, PathBuf, Vec<BackupEntry>), BackupError> {
    let config = load_config(data_dir);
    let backup_dir = resolve_backup_dir(data_dir, &config)?;
    let mut entries = Vec::new();
    if backup_dir.exists() {
        for entry in std::fs::read_dir(&backup_dir)?.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = entry.file_name().to_string_lossy().to_string();
            if !name.starts_with(BACKUP_PREFIX) || !name.ends_with(".sqlite3") {
                continue;
            }
            let meta = entry.metadata()?;
            let created_at = meta
                .modified()
                .ok()
                .map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339())
                .unwrap_or_default();
            let stem = name
                .trim_start_matches(BACKUP_PREFIX)
                .trim_end_matches(".sqlite3");
            // Format: YYYYMMDD-HHMMSS-mmm-<reason>
            let reason = stem.splitn(4, '-').nth(3).unwrap_or("backup").to_string();
            entries.push(BackupEntry {
                name,
                path: path.to_string_lossy().to_string(),
                size_bytes: meta.len(),
                created_at,
                reason,
            });
        }
    }
    entries.sort_by(|a, b| b.name.cmp(&a.name));
    Ok((config, backup_dir, entries))
}

pub async fn restore_backup(
    data_dir: &Path,
    source: RestoreSource<'_>,
) -> Result<RestoreResult, BackupError> {
    std::fs::create_dir_all(data_dir)?;
    let mut temp_file: Option<PathBuf> = None;

    let source_path = match source {
        RestoreSource::Name(name) => resolve_backup_file(data_dir, name)?,
        RestoreSource::Bytes(bytes) => {
            let tmp = data_dir.join(format!(
                "{RESTORE_STAGE_FILE}.{}.tmp",
                uuid::Uuid::new_v4().simple()
            ));
            std::fs::write(&tmp, bytes)?;
            temp_file = Some(tmp.clone());
            tmp
        }
    };

    if let Err(err) = verify_backup(&source_path).await {
        if let Some(tmp) = temp_file {
            let _ = std::fs::remove_file(tmp);
        }
        return Err(err);
    }

    let db_path = data_dir.join("restaurant.sqlite3");
    let safety_backup = if db_path.exists()
        && std::fs::metadata(&db_path)
            .map(|m| m.len() > 0)
            .unwrap_or(false)
    {
        let options = SqliteConnectOptions::new()
            .filename(&db_path)
            .read_only(true)
            .busy_timeout(Duration::from_secs(5));
        let safety_pool = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(options)
            .await?;
        let created = create_backup(&safety_pool, data_dir, "pre-restore").await;
        safety_pool.close().await;
        Some(created?.name)
    } else {
        None
    };

    let stage_path = data_dir.join(RESTORE_STAGE_FILE);
    if let Some(tmp) = temp_file {
        if stage_path.exists() {
            let _ = std::fs::remove_file(&stage_path);
        }
        std::fs::rename(tmp, &stage_path)?;
    } else {
        std::fs::copy(&source_path, &stage_path)?;
    }

    Ok(RestoreResult {
        staged: true,
        restart_required: true,
        safety_backup,
    })
}

async fn apply_pending_restore(
    directory: &Path,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let stage_path = directory.join(RESTORE_STAGE_FILE);
    if !stage_path.exists() {
        return Ok(());
    }
    verify_backup(&stage_path).await?;
    let db_path = directory.join("restaurant.sqlite3");
    for suffix in ["-wal", "-shm"] {
        let sidecar = directory.join(format!("restaurant.sqlite3{suffix}"));
        if sidecar.exists() {
            let _ = tokio::fs::remove_file(&sidecar).await;
        }
    }
    if db_path.exists() {
        tokio::fs::remove_file(&db_path).await?;
    }
    tokio::fs::rename(&stage_path, &db_path).await?;
    Ok(())
}

/// Open the till database under the caller's application data directory.
pub async fn open(
    directory: &Path,
) -> Result<SqlitePool, Box<dyn std::error::Error + Send + Sync>> {
    tokio::fs::create_dir_all(directory).await?;
    apply_pending_restore(directory).await?;

    let db_path = directory.join("restaurant.sqlite3");
    let exists_non_empty = db_path.exists()
        && std::fs::metadata(&db_path)
            .map(|m| m.len() > 0)
            .unwrap_or(false);

    let options = SqliteConnectOptions::new()
        .filename(&db_path)
        .create_if_missing(true)
        .foreign_keys(true)
        .journal_mode(SqliteJournalMode::Wal)
        .synchronous(SqliteSynchronous::Full)
        .busy_timeout(Duration::from_secs(5));
    let pool = SqlitePoolOptions::new()
        .max_connections(4)
        .connect_with(options)
        .await?;

    if exists_non_empty {
        if let Err(err) = create_backup(&pool, directory, "pre-migration").await {
            tracing::warn!("Pre-migration backup failed: {}", err);
        }
    }

    sqlx::migrate!("./migrations_sqlite").run(&pool).await?;
    Ok(pool)
}

fn load_or_create_session_secret(directory: &Path) -> String {
    if let Ok(env_secret) = std::env::var("POS_SESSION_SECRET") {
        let trimmed = env_secret.trim();
        if trimmed.len() >= 32 {
            return trimmed.to_string();
        }
    }
    let secret_path = directory.join("session.secret");
    if let Ok(existing) = std::fs::read_to_string(&secret_path) {
        let trimmed = existing.trim();
        if trimmed.len() >= 32 {
            return trimmed.to_string();
        }
    }
    let generated = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    let _ = std::fs::write(&secret_path, &generated);
    generated
}

/// Serve the SQLite-backed desktop endpoints on the till's loopback interface.
pub async fn serve(
    directory: &Path,
    shutdown: tokio::sync::oneshot::Receiver<()>,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use axum::{extract::State, http::StatusCode, routing::get, Json, Router};

    async fn health(State(pool): State<SqlitePool>) -> Result<Json<serde_json::Value>, StatusCode> {
        sqlx::query("SELECT 1")
            .execute(&pool)
            .await
            .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
        Ok(Json(serde_json::json!({"status":"ok","database":"sqlite"})))
    }

    let pool = open(directory).await?;
    let worker_pool = pool.clone();
    let backup_pool = pool.clone();
    let wa_pool = pool.clone();
    let backup_dir = directory.to_path_buf();
    let session_secret = load_or_create_session_secret(directory);
    let staff = crate::sqlite_staff::routes_with_secret(pool.clone(), session_secret);
    let router = Router::new()
        .route("/api/v1/health", get(health)).route("/health",get(health)).route("/health/live",get(crate::routes::health::liveness)).route("/health/ready",get(health)).route("/api/v1/health/live",get(crate::routes::health::liveness)).route("/api/v1/health/ready",get(health))
        .fallback(|| async {
            (StatusCode::SERVICE_UNAVAILABLE, Json(serde_json::json!({
                "error": {"message": "This operation is not available on the SQLite backend yet."}
            })))
        })
        .with_state(pool)
        .merge(staff)
        .layer(tower_http::cors::CorsLayer::new().allow_origin(["http://localhost:4200","http://127.0.0.1:4200","http://tauri.localhost","https://tauri.localhost","tauri://localhost"].map(|s| s.parse::<axum::http::HeaderValue>().unwrap())).allow_methods(tower_http::cors::Any).allow_headers(tower_http::cors::Any));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:3000").await?;
    let worker = match (
        std::env::var("DEVICE_SYNC_URL"),
        std::env::var("DEVICE_SYNC_TOKEN"),
    ) {
        (Ok(url), Ok(token)) => Some(tokio::spawn(crate::sync::sqlite::run(
            worker_pool,
            crate::sync::device::DeviceClient::new(&url, token)?,
        ))),
        _ => None,
    };
    let daily_backup = tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_secs(24 * 60 * 60));
        interval.tick().await;
        loop {
            interval.tick().await;
            let cfg = load_config(&backup_dir);
            if cfg.auto_backup_enabled {
                if let Err(err) = create_backup(&backup_pool, &backup_dir, "daily").await {
                    tracing::warn!("Scheduled daily backup failed: {}", err);
                }
            }
        }
    });
    let wa_worker = tokio::spawn(crate::services::WhatsAppService::run_outbox_worker(wa_pool));
    let result = axum::serve(listener, router)
        .with_graceful_shutdown(async {
            let _ = shutdown.await;
        })
        .await;
    if let Some(task) = worker {
        task.abort();
    }
    wa_worker.abort();
    daily_backup.abort();
    result?;
    Ok(())
}

#[cfg(test)]
pub(crate) async fn remove_test_database(directory: &Path) {
    // WAL mode may leave sidecar files alongside the database. On Windows the
    // SQLite workers can briefly hold those files after the pool closes.
    for attempt in 1..=20 {
        match std::fs::remove_dir_all(directory) {
            Ok(()) => return,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound && !directory.exists() => return,
            Err(err)
                if attempt < 20
                    && (err.kind() == std::io::ErrorKind::DirectoryNotEmpty
                        || (cfg!(windows) && matches!(err.raw_os_error(), Some(5 | 32 | 33)))) =>
            {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            Err(err) => panic!("Cannot remove test database {}: {err}", directory.display()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn reopening_preserves_restaurant_and_migration_history() {
        let directory =
            std::env::temp_dir().join(format!("restaurant-db-{}", uuid::Uuid::new_v4()));
        let pool = open(&directory).await.unwrap();
        sqlx::query("INSERT INTO restaurants (id, slug, name) VALUES ('r', 'r', 'Test')")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;
        let pool = open(&directory).await.unwrap();
        let name: String = sqlx::query_scalar("SELECT name FROM restaurants WHERE id='r'")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(name, "Test");
        assert_eq!(
            sqlx::query_scalar::<_, i64>("PRAGMA foreign_keys")
                .fetch_one(&pool)
                .await
                .unwrap(),
            1
        );
        pool.close().await;
        remove_test_database(&directory).await;
    }

    #[tokio::test]
    async fn create_backup_and_verify_integrity_succeeds() {
        let directory =
            std::env::temp_dir().join(format!("restaurant-backup-{}", uuid::Uuid::new_v4()));
        let pool = open(&directory).await.unwrap();
        sqlx::query("INSERT INTO restaurants (id, slug, name) VALUES ('r1', 'r1', 'Backup Cafe')")
            .execute(&pool)
            .await
            .unwrap();

        let created = create_backup(&pool, &directory, "manual").await.unwrap();
        assert!(created.integrity_ok);
        assert!(created.size_bytes > 0);
        assert!(Path::new(&created.path).exists());

        verify_backup(Path::new(&created.path)).await.unwrap();

        let (cfg, _, list) = list_backups(&directory).unwrap();
        assert_eq!(cfg.last_backup_status.as_deref(), Some("ok"));
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, created.name);

        pool.close().await;
        remove_test_database(&directory).await;
    }

    #[tokio::test]
    async fn verify_backup_rejects_corrupt_or_incomplete_files() {
        let directory =
            std::env::temp_dir().join(format!("restaurant-corrupt-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();
        let bad_file = directory.join("bad.sqlite3");
        std::fs::write(&bad_file, vec![0u8; 512]).unwrap();
        assert!(verify_backup(&bad_file).await.is_err());

        // Valid SQLite DB missing users/orders tables
        let empty_db = directory.join("empty.sqlite3");
        let opts = SqliteConnectOptions::new()
            .filename(&empty_db)
            .create_if_missing(true);
        let p = SqlitePoolOptions::new()
            .max_connections(1)
            .connect_with(opts)
            .await
            .unwrap();
        sqlx::query("CREATE TABLE dummy (id INT)")
            .execute(&p)
            .await
            .unwrap();
        p.close().await;
        assert!(verify_backup(&empty_db).await.is_err());

        remove_test_database(&directory).await;
    }

    #[tokio::test]
    async fn retention_pruning_keeps_configured_count() {
        let directory =
            std::env::temp_dir().join(format!("restaurant-prune-{}", uuid::Uuid::new_v4()));
        let pool = open(&directory).await.unwrap();
        let mut cfg = load_config(&directory);
        cfg.retention_count = 3;
        save_config(&directory, &cfg).unwrap();

        for i in 0..5 {
            create_backup(&pool, &directory, &format!("manual-{i}"))
                .await
                .unwrap();
            tokio::time::sleep(Duration::from_millis(5)).await;
        }

        let (_, _, list) = list_backups(&directory).unwrap();
        assert_eq!(list.len(), 3);

        pool.close().await;
        remove_test_database(&directory).await;
    }

    #[tokio::test]
    async fn path_traversal_is_rejected_on_filename_and_destination() {
        let directory =
            std::env::temp_dir().join(format!("restaurant-trav-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&directory).unwrap();

        assert!(validate_backup_filename("../evil.sqlite3").is_err());
        assert!(validate_backup_filename("sub/evil.sqlite3").is_err());
        assert!(validate_backup_filename("sub\\evil.sqlite3").is_err());
        assert!(validate_backup_filename("evil.txt").is_err());
        assert!(validate_destination_dir(&directory, Some("../escape")).is_err());
        assert!(validate_destination_dir(&directory, Some("custom_backups")).is_ok());

        remove_test_database(&directory).await;
    }

    #[tokio::test]
    async fn restore_stages_and_applies_on_open() {
        let directory =
            std::env::temp_dir().join(format!("restaurant-restore-{}", uuid::Uuid::new_v4()));
        let pool = open(&directory).await.unwrap();
        sqlx::query(
            "INSERT INTO restaurants (id, slug, name) VALUES ('r1', 'r1', 'Original Name')",
        )
        .execute(&pool)
        .await
        .unwrap();
        let backup = create_backup(&pool, &directory, "snapshot").await.unwrap();

        // Mutate live DB after backup
        sqlx::query("UPDATE restaurants SET name = 'Corrupted Name' WHERE id = 'r1'")
            .execute(&pool)
            .await
            .unwrap();
        pool.close().await;

        let res = restore_backup(&directory, RestoreSource::Name(&backup.name))
            .await
            .unwrap();
        assert!(res.staged);
        assert!(res.restart_required);
        assert!(res.safety_backup.is_some());
        assert!(directory.join(RESTORE_STAGE_FILE).exists());

        // Reopening applies .restore before opening pool
        let reopened = open(&directory).await.unwrap();
        assert!(!directory.join(RESTORE_STAGE_FILE).exists());
        let name: String = sqlx::query_scalar("SELECT name FROM restaurants WHERE id = 'r1'")
            .fetch_one(&reopened)
            .await
            .unwrap();
        assert_eq!(name, "Original Name");

        reopened.close().await;
        remove_test_database(&directory).await;
    }
}
