pub mod anti_resurrection;
pub mod backend;
pub mod engine;
pub mod error;
pub mod executor;
pub mod guard;
pub mod journal;
pub mod model;
pub mod onedrive;
pub mod planner;
pub mod presets;
pub mod restorer;

#[cfg(feature = "tokio")]
pub mod async_tokio;

#[cfg(windows)]
pub mod native;

pub use anti_resurrection::{
    AntiResurrectionConfig, AntiResurrectionReport, RegistryDwordBackup, ADMX_KNOWN_STORE_PFNS,
    CLOUD_CONTENT_VALUES, CONTENT_DELIVERY_VALUES,
};
#[cfg(feature = "tokio")]
pub use async_tokio::AsyncUwpEngine;
pub use backend::{
    BackendSet, DeploymentOutcome, DismBackend, EventLogBackend, MetadataBackend, OneDriveBackend,
    PackageBackend, PreflightBackend, PrivilegeProvider, ProcessBackend, RegistryBackend,
    RestorePointBackend,
};
pub use engine::UwpEngine;
pub use error::{
    CoreError, HRESULT_ACCESS_DENIED, HRESULT_DEPENDENCY_CONFLICT, HRESULT_PACKAGE_IN_USE,
    HRESULT_REMOVAL_FAILED,
};
pub use guard::{DefaultGuardPolicy, DependencyGraph, GuardPolicy};
pub use journal::{JournalEntry, RemovalJournal};
pub use model::{
    BlockedPackage, EnvironmentCheck, ExecutionReport, InUsePolicy, PackageExecutionOutcome,
    PackageExecutionResult, PackageInfo, PlanAction, PlannedPackage, ProgressEvent, ProgressStage,
    RawPackageInfo, RegistryRoot, RemovalMode, RemovalPlan, RestoreOutcome, RestorePointStatus,
    RiskLevel, ScanOptions, SignatureKind,
};
pub use onedrive::{
    OneDrivePlan, OneDriveRemovalOptions, OneDriveReport, OneDriveStatus,
    DEFAULT_USER_ONEDRIVE_VALUE, DEFAULT_USER_RUN_KEY, ONEDRIVE_DISABLE_FILE_SYNC_VALUE,
    ONEDRIVE_POLICY_KEY,
};
pub use presets::{builtin_presets, Preset};
