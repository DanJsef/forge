use serde::Serialize;
use ts_rs::TS;

pub const RELEASE_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const BUILD_ID: &str = env!("FORGE_BUILD_ID");
pub const BUILD_KIND: BuildKind = if cfg!(forge_release) {
    BuildKind::Release
} else {
    BuildKind::Developer
};

/// Fixed when Forge is built: only `scripts/build-release.sh` makes a release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BuildKind {
    Release,
    Developer,
}

impl BuildKind {
    pub const fn app_name(self) -> &'static str {
        match self {
            Self::Release => "Forge",
            Self::Developer => "Forge Dev",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
pub struct ReleaseIdentity {
    pub release: &'static str,
    pub build: &'static str,
    pub kind: BuildKind,
    /// Of a developer build made from a Git checkout.
    pub commit: Option<&'static str>,
    pub uncommitted_changes: Option<bool>,
}

pub fn release_identity() -> ReleaseIdentity {
    ReleaseIdentity {
        release: RELEASE_VERSION,
        build: BUILD_ID,
        kind: BUILD_KIND,
        commit: option_env!("FORGE_BUILD_COMMIT"),
        uncommitted_changes: option_env!("FORGE_BUILD_UNCOMMITTED").map(|value| value == "true"),
    }
}
