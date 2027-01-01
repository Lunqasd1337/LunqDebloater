use serde::{Deserialize, Serialize};

use crate::journal::RemovalJournal;

/// Mirrors `Windows.ApplicationModel.PackageSignatureKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SignatureKind {
    None,
    Developer,
    Enterprise,
    Store,
    System,
    Unknown(i32),
}

/// Classification assigned by a `GuardPolicy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RiskLevel {
    /// Safe to deprovision and remove for all users in Safe mode.
    Removable,
    /// System / inbox / `SystemApps` package; blocked in Safe mode, allowed in Expert mode.
    SystemNonRemovable,
    /// Framework package with active dependents outside the removal set.
    FrameworkInUse,
    /// Critical Windows OS component; blocked by default in both Safe and Expert modes.
    Critical,
}

/// Controls how aggressively the engine attempts to remove packages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RemovalMode {
    /// Only WinRT deprovision (with DISM fallback) and standard `RemoveForAllUsers`.
    Safe,
    /// Allows removing `SystemNonRemovable` packages via `AppxAllUserStore` `EndOfLife`
    /// under a short RAII `TrustedInstaller` scope before reverting to invoke WinRT.
    Expert,
}

/// Policy for packages whose files are currently in use (`0x80073D02`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum InUsePolicy {
    /// Use `RemovalOptions::DeferRemovalWhenPackagesAreInUse` (never kill processes).
    DeferUntilReboot,
    /// Terminate running processes whose executables reside in the package's install directory.
    TerminateRunning,
}

/// Controls optional metadata enrichment during `UwpEngine::scan`.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct ScanOptions {
    pub resolve_localized_names: bool,
    pub resolve_icon_paths: bool,
    pub calculate_disk_size: bool,
}

/// Raw package metadata returned by the package enumeration backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RawPackageInfo {
    pub full_name: String,
    pub family_name: String,
    pub name: String,
    pub publisher: String,
    pub display_name: String,
    pub version: String,
    pub architecture: String,
    pub signature_kind: SignatureKind,
    pub is_framework: bool,
    pub is_bundle: bool,
    pub is_resource_package: bool,
    pub is_optional: bool,
    pub is_provisioned: bool,
    pub provisioned_package_name: Option<String>,
    pub installed_path: Option<String>,
    pub logo_uri: Option<String>,
    pub dependencies: Vec<String>,
}

/// Enriched package metadata including classification and reverse dependency info.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageInfo {
    #[serde(flatten)]
    pub raw: RawPackageInfo,
    pub localized_name: Option<String>,
    pub icon_path: Option<String>,
    pub disk_size_bytes: Option<u64>,
    pub risk_level: RiskLevel,
    pub risk_reason: String,
    pub reverse_dependents: Vec<String>,
}

impl PackageInfo {
    /// Best human-readable display name available.
    pub fn best_display_name(&self) -> &str {
        if let Some(loc) = self.localized_name.as_deref() {
            if !loc.is_empty() {
                return loc;
            }
        }
        if !self.raw.display_name.is_empty() && !self.raw.display_name.starts_with("ms-resource:")
        {
            return &self.raw.display_name;
        }
        &self.raw.name
    }
}

/// Result of `UwpEngine::preflight`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EnvironmentCheck {
    pub is_elevated: bool,
    pub can_impersonate_trusted_installer: bool,
    pub windows_build: u32,
    pub windows_edition: String,
    pub supports_store_removal_policy: bool,
    pub appxsvc_running: bool,
    pub state_repository_running: bool,
    pub trusted_installer_available: bool,
}

/// Outcome of attempting to create a Windows System Restore Point.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RestorePointStatus {
    Created { sequence_number: i64 },
    DisabledBySystem,
    Skipped,
    Failed(String),
}

/// Atomic action planned for a single package during `build_plan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlanAction {
    DeprovisionWinRt {
        family_name: String,
    },
    FallbackDismDeprovision {
        provisioned_name: String,
    },
    MarkAppxAllUserStore {
        family_name: String,
        full_name: String,
        user_sids: Vec<String>,
    },
    TerminatePackageProcesses {
        installed_path: String,
    },
    RemovePackageAllUsers {
        full_name: String,
        defer_if_in_use: bool,
    },
}

/// A single package approved for removal inside a `RemovalPlan`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedPackage {
    pub full_name: String,
    pub family_name: String,
    pub display_name: String,
    pub installed_path: Option<String>,
    pub risk_level: RiskLevel,
    pub actions: Vec<PlanAction>,
    pub warnings: Vec<String>,
}

/// A requested package excluded from execution by guard rules or dependency conflicts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockedPackage {
    pub full_name: String,
    pub family_name: String,
    pub reason: String,
}

/// Dry-run plan produced by `UwpEngine::build_plan` and consumed by `UwpEngine::execute`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovalPlan {
    pub mode: RemovalMode,
    pub in_use_policy: InUsePolicy,
    pub create_restore_point: bool,
    pub items: Vec<PlannedPackage>,
    pub blocked: Vec<BlockedPackage>,
}

/// High-level stage reported in `ProgressEvent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProgressStage {
    Preflight,
    CreatingRestorePoint,
    Deprovisioning,
    ApplyingEndOfLife,
    TerminatingProcesses,
    RemovingPackage,
    FallbackDism,
    Completed,
    Failed,
    DeferredUntilReboot,
}

/// Progress notification sent to UI/CLI callers during execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProgressEvent {
    pub package_full_name: Option<String>,
    pub stage: ProgressStage,
    pub percent: u8,
    pub message: String,
}

/// Per-package execution outcome.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PackageExecutionOutcome {
    Removed,
    DeferredUntilReboot,
    Failed {
        error: String,
        hresult: Option<u32>,
        activity_id: Option<String>,
        event_log: Vec<String>,
    },
    Skipped(String),
}

/// Per-package execution result paired with identifying fields.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageExecutionResult {
    pub full_name: String,
    pub family_name: String,
    pub display_name: String,
    pub outcome: PackageExecutionOutcome,
    pub dism_fallback_used: bool,
    pub end_of_life_applied: bool,
    pub terminated_pids: Vec<u32>,
    pub created_registry_keys: Vec<String>,
}

/// Summary returned by `UwpEngine::execute`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExecutionReport {
    pub restore_point: RestorePointStatus,
    pub results: Vec<PackageExecutionResult>,
    pub journal: RemovalJournal,
}

/// Outcome of attempting to restore a previously removed package from the journal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RestoreOutcome {
    Reregistered {
        full_name: String,
    },
    NeedsRedownload {
        family_name: String,
        store_uri: String,
        winget_hint: String,
    },
    Failed(String),
}

/// Registry hive selector for `RegistryBackend`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RegistryRoot {
    Hklm,
    Hkcu,
}
