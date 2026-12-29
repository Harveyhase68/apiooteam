use crate::error::StorageError;
use serde::{Deserialize, Serialize};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

pub const BOOTSTRAP_FORMAT_VERSION: u32 = 1;
pub const PORTABLE_MARKER_FILE: &str = "apioteam.portable";
pub const DEFAULT_DB_FILENAME: &str = "apioteam.db";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BootstrapConfig {
    pub format_version: u32,
    pub database_path: PathBuf,
    pub previous_database_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedDatabaseLocation {
    pub database_path: PathBuf,
    pub bootstrap_file: PathBuf,
    pub is_portable: bool,
}

impl BootstrapConfig {
    pub fn new(database_path: PathBuf) -> Self {
        Self {
            format_version: BOOTSTRAP_FORMAT_VERSION,
            database_path,
            previous_database_path: None,
        }
    }

    /// Resolves the SQLite database location, honoring portable mode (`apioteam.portable`
    /// next to executable) or `bootstrap.json` in the OS app config directory.
    pub fn resolve(
        app_config_dir: &Path,
        app_data_dir: &Path,
        exe_dir: Option<&Path>,
    ) -> Result<ResolvedDatabaseLocation, StorageError> {
        if let Some(dir) = exe_dir {
            if dir.join(PORTABLE_MARKER_FILE).exists() {
                let portable_data = dir.join("data");
                fs::create_dir_all(&portable_data)?;
                let bootstrap_file = portable_data.join("bootstrap.json");
                let db_path = if bootstrap_file.exists() {
                    let cfg = Self::load(&bootstrap_file)?;
                    cfg.database_path
                } else {
                    let default_db = portable_data.join(DEFAULT_DB_FILENAME);
                    Self::new(default_db.clone()).save_atomic(&bootstrap_file)?;
                    default_db
                };
                return Ok(ResolvedDatabaseLocation {
                    database_path: db_path,
                    bootstrap_file,
                    is_portable: true,
                });
            }
        }

        fs::create_dir_all(app_config_dir)?;
        fs::create_dir_all(app_data_dir)?;
        let bootstrap_file = app_config_dir.join("bootstrap.json");
        let db_path = if bootstrap_file.exists() {
            Self::load(&bootstrap_file)?.database_path
        } else {
            let default_db = app_data_dir.join(DEFAULT_DB_FILENAME);
            Self::new(default_db.clone()).save_atomic(&bootstrap_file)?;
            default_db
        };

        Ok(ResolvedDatabaseLocation {
            database_path: db_path,
            bootstrap_file,
            is_portable: false,
        })
    }

    pub fn load(path: &Path) -> Result<Self, StorageError> {
        let content = fs::read_to_string(path)?;
        Ok(serde_json::from_str(&content)?)
    }

    /// Atomically writes `bootstrap.json` using temp file + fsync + rename.
    pub fn save_atomic(&self, path: &Path) -> Result<(), StorageError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp_path = path.with_extension("json.tmp");
        let payload = serde_json::to_vec_pretty(self)?;
        {
            let mut file = File::create(&tmp_path)?;
            file.write_all(&payload)?;
            file.write_all(b"\n")?;
            file.sync_all()?;
        }
        fs::rename(&tmp_path, path)?;
        Ok(())
    }
}
