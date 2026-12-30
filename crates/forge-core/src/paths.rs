use std::path::{Path, PathBuf};

use serde_json::json;

use crate::{BUILD_KIND, BuildKind, CoreError, ErrorCode, ForgeStore, Result};

const STORE_FILENAME: &str = "forge.sqlite3";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DataProfile {
    /// The data of an installed app, which each kind of build has its own of.
    Production(BuildKind),
    Development,
    Test,
}

fn resolve_data_path(profile: DataProfile, override_directory: Option<&Path>) -> Result<PathBuf> {
    if let Some(directory) = override_directory {
        return Ok(directory.join(STORE_FILENAME));
    }
    let profile_directory = match profile {
        DataProfile::Production(BuildKind::Release) => PathBuf::from("dev.danieljosef.forge"),
        // Managed worktrees are recorded by absolute path, so the older folder stays.
        DataProfile::Production(BuildKind::Developer) => PathBuf::from("Forge"),
        DataProfile::Development => Path::new("Forge").join("development"),
        DataProfile::Test => {
            return Err(CoreError::new(
                ErrorCode::InvalidInput,
                "Tests require an explicit isolated data directory.",
                json!({ "environment_variable": "FORGE_DATA_DIR" }),
            ));
        }
    };
    let base = dirs::data_dir().ok_or_else(|| {
        CoreError::new(
            ErrorCode::Storage,
            "The account data directory is unavailable.",
            json!({}),
        )
    })?;
    Ok(base.join(profile_directory).join(STORE_FILENAME))
}

fn profile_from_environment() -> Result<DataProfile> {
    match std::env::var("FORGE_ENV").ok().as_deref() {
        Some("production") => Ok(DataProfile::Production(BUILD_KIND)),
        Some("development") => Ok(DataProfile::Development),
        Some("test") => Ok(DataProfile::Test),
        Some(value) => Err(CoreError::new(
            ErrorCode::InvalidInput,
            "FORGE_ENV is not supported.",
            json!({ "value": value }),
        )),
        None if cfg!(debug_assertions) => Ok(DataProfile::Development),
        None => Ok(DataProfile::Production(BUILD_KIND)),
    }
}

pub fn default_data_path() -> Result<PathBuf> {
    let profile = profile_from_environment()?;
    let override_directory = std::env::var_os("FORGE_DATA_DIR").map(PathBuf::from);
    resolve_data_path(profile, override_directory.as_deref())
}

pub fn open_default_store() -> Result<ForgeStore> {
    ForgeStore::initialize(default_data_path()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_data_paths_by_profile() {
        let directory = Path::new("isolated");
        for profile in [
            DataProfile::Production(BuildKind::Release),
            DataProfile::Production(BuildKind::Developer),
            DataProfile::Development,
            DataProfile::Test,
        ] {
            assert_eq!(
                resolve_data_path(profile, Some(directory)).unwrap(),
                directory.join("forge.sqlite3")
            );
        }
        assert_eq!(
            resolve_data_path(DataProfile::Production(BuildKind::Release), None).ok(),
            dirs::data_dir().map(|dir| dir.join("dev.danieljosef.forge").join("forge.sqlite3"))
        );
        let base = dirs::data_dir().map(|dir| dir.join("Forge"));
        assert_eq!(
            resolve_data_path(DataProfile::Production(BuildKind::Developer), None).ok(),
            base.as_ref().map(|dir| dir.join("forge.sqlite3"))
        );
        assert_eq!(
            resolve_data_path(DataProfile::Development, None).ok(),
            base.map(|dir| dir.join("development").join("forge.sqlite3"))
        );
        let error = resolve_data_path(DataProfile::Test, None).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidInput);
        assert_eq!(error.details, json!({ "environment_variable": "FORGE_DATA_DIR" }));
    }
}
