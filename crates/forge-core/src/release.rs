use serde::Serialize;

pub const RELEASE_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const BUILD_ID: &str = env!("FORGE_BUILD_ID");

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ReleaseIdentity {
    pub release: &'static str,
    pub build: &'static str,
}

pub const fn release_identity() -> ReleaseIdentity {
    ReleaseIdentity {
        release: RELEASE_VERSION,
        build: BUILD_ID,
    }
}
