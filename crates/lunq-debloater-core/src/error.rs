use thiserror::Error;

/// Well-known AppX / WinRT deployment HRESULTs (unsigned 32-bit representation).
pub const HRESULT_DEPENDENCY_CONFLICT: u32 = 0x80073CF3;
pub const HRESULT_REMOVAL_FAILED: u32 = 0x80073CFA;
pub const HRESULT_PACKAGE_IN_USE: u32 = 0x80073D02;
pub const HRESULT_ACCESS_DENIED: u32 = 0x80070005;

/// Core error type returned by `lunq-debloater-core`.
#[derive(Debug, Error)]
pub enum CoreError {
    #[error("Administrator elevation is required for: {action}")]
    ElevationRequired { action: String },

    #[error("TrustedInstaller privilege escalation unavailable: {0}")]
    TrustedInstallerUnavailable(String),

    #[error("Package not found: {0}")]
    PackageNotFound(String),

    #[error("Critical system package blocked ({family_name}): {reason}")]
    CriticalPackageBlocked { family_name: String, reason: String },

    #[error("Dependency conflict for {package}; still required by: {dependents:?}")]
    DependencyConflict {
        package: String,
        dependents: Vec<String>,
    },

    #[error("Deployment failed for {package} (HRESULT 0x{hresult:08X}): {message}")]
    DeploymentFailed {
        package: String,
        hresult: u32,
        extended_hresult: Option<u32>,
        message: String,
        activity_id: Option<String>,
        event_log_details: Vec<String>,
    },

    #[error("DISM API error (HRESULT 0x{hresult:08X}): {message}")]
    DismError { hresult: u32, message: String },

    #[error("Registry operation failed at '{path}': {message}")]
    RegistryError { path: String, message: String },

    #[error("Restore failed: {0}")]
    RestoreError(String),

    #[error("Operation cancelled by caller")]
    Cancelled,

    #[error("Internal COM MTA worker thread has shut down")]
    ComWorkerClosed,

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("Platform error: {0}")]
    Platform(String),
}
