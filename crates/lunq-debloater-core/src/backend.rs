use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use crate::error::CoreError;
use crate::model::{EnvironmentCheck, RawPackageInfo, RegistryRoot, RestorePointStatus};
use crate::onedrive::OneDriveStatus;

/// Standardized result from a WinRT `PackageManager` async deployment call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeploymentOutcome {
    pub success: bool,
    pub hresult: u32,
    pub extended_hresult: Option<u32>,
    pub error_text: String,
    pub activity_id: Option<String>,
}

impl DeploymentOutcome {
    pub fn ok() -> Self {
        Self {
            success: true,
            hresult: 0,
            extended_hresult: None,
            error_text: String::new(),
            activity_id: None,
        }
    }

    pub fn failed(
        hresult: u32,
        extended_hresult: Option<u32>,
        error_text: impl Into<String>,
    ) -> Self {
        Self {
            success: false,
            hresult,
            extended_hresult,
            error_text: error_text.into(),
            activity_id: None,
        }
    }

    pub fn with_activity_id(mut self, activity_id: Option<String>) -> Self {
        self.activity_id = activity_id;
        self
    }

    /// Returns the most specific HRESULT available (`extended_hresult` if present and non-zero).
    pub fn effective_hresult(&self) -> u32 {
        self.extended_hresult
            .filter(|code| *code != 0)
            .unwrap_or(self.hresult)
    }
}

/// WinRT `PackageManager` abstraction.
pub trait PackageBackend: Send + Sync {
    fn enumerate_packages(&self, include_all_users: bool)
        -> Result<Vec<RawPackageInfo>, CoreError>;

    fn deprovision_for_all_users(
        &self,
        family_name: &str,
        on_progress: &dyn Fn(u8),
        cancel: &AtomicBool,
    ) -> Result<DeploymentOutcome, CoreError>;

    fn remove_package_all_users(
        &self,
        full_name: &str,
        defer_if_in_use: bool,
        on_progress: &dyn Fn(u8),
        cancel: &AtomicBool,
    ) -> Result<DeploymentOutcome, CoreError>;

    fn register_package_by_manifest(
        &self,
        manifest_path: &str,
    ) -> Result<DeploymentOutcome, CoreError>;
}

/// Lazy `dismapi.dll` fallback abstraction.
pub trait DismBackend: Send + Sync {
    fn find_provisioned_name(&self, family_name: &str) -> Result<Option<String>, CoreError>;
    fn remove_provisioned_package(&self, package_name: &str) -> Result<(), CoreError>;
}

/// Windows Registry abstraction covering `AppxAllUserStore` and opt-in policy keys.
pub trait RegistryBackend: Send + Sync {
    fn list_user_sids(&self) -> Result<Vec<String>, CoreError>;
    fn mark_deprovisioned(&self, family_name: &str) -> Result<String, CoreError>;
    fn mark_end_of_life(&self, sid: &str, full_name: &str) -> Result<String, CoreError>;
    fn delete_key_tree(&self, hklm_subkey: &str) -> Result<(), CoreError>;
    fn read_dword(
        &self,
        root: RegistryRoot,
        subkey: &str,
        value_name: &str,
    ) -> Result<Option<u32>, CoreError>;
    fn write_dword(
        &self,
        root: RegistryRoot,
        subkey: &str,
        value_name: &str,
        data: u32,
    ) -> Result<(), CoreError>;
    fn write_string(
        &self,
        root: RegistryRoot,
        subkey: &str,
        value_name: &str,
        data: &str,
    ) -> Result<(), CoreError>;
    fn write_multi_sz(
        &self,
        root: RegistryRoot,
        subkey: &str,
        value_name: &str,
        items: &[String],
    ) -> Result<(), CoreError>;
    fn delete_value(
        &self,
        root: RegistryRoot,
        subkey: &str,
        value_name: &str,
    ) -> Result<(), CoreError>;
    /// Temporarily loads `C:\Users\Default\NTUSER.DAT` under an `HKLM` subkey prefix,
    /// invokes `f(mounted_prefix)`, and unconditionally unloads the hive before returning.
    fn with_default_user_hive(
        &self,
        f: &mut dyn FnMut(&str) -> Result<(), CoreError>,
    ) -> Result<(), CoreError>;
}

/// Executes a closure while impersonating `TrustedInstaller`.
/// Implementations MUST unconditionally revert impersonation before returning.
pub trait PrivilegeProvider: Send + Sync {
    fn run_as_trusted_installer(
        &self,
        f: &mut dyn FnMut() -> Result<(), CoreError>,
    ) -> Result<(), CoreError>;
}

/// Enumerates and terminates processes running from a package installation directory.
pub trait ProcessBackend: Send + Sync {
    fn terminate_processes_in_dir(&self, dir_path: &str) -> Result<Vec<u32>, CoreError>;
}

/// Reads AppX deployment diagnostics by correlation `ActivityId`.
pub trait EventLogBackend: Send + Sync {
    fn query_appx_deployment_events(&self, activity_id: &str, max_events: usize) -> Vec<String>;
}

/// Creates native Windows System Restore Points (`srclient.dll`).
pub trait RestorePointBackend: Send + Sync {
    fn create_restore_point(&self, description: &str) -> RestorePointStatus;
}

/// Inspects current OS elevation, build, edition, and servicing stack status.
pub trait PreflightBackend: Send + Sync {
    fn check_environment(&self) -> EnvironmentCheck;
}

/// Optional metadata enrichment (localized names, icons, disk size).
pub trait MetadataBackend: Send + Sync {
    fn resolve_localized_name(&self, raw: &RawPackageInfo) -> Option<String>;
    fn resolve_icon_path(&self, raw: &RawPackageInfo) -> Option<String>;
    fn calculate_disk_size(&self, installed_path: &str) -> Option<u64>;
}

/// Native Microsoft OneDrive detection, process termination, and setup runner abstraction.
pub trait OneDriveBackend: Send + Sync {
    fn detect_status(&self) -> OneDriveStatus;
    fn terminate_onedrive(&self) -> Result<Vec<u32>, CoreError>;
    fn run_setup(
        &self,
        setup_exe: &str,
        args: &[&str],
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<i32, CoreError>;
}

/// Container bundling all backend traits for `UwpEngine`.
#[derive(Clone)]
pub struct BackendSet {
    pub packages: Arc<dyn PackageBackend>,
    pub dism: Arc<dyn DismBackend>,
    pub registry: Arc<dyn RegistryBackend>,
    pub privileges: Arc<dyn PrivilegeProvider>,
    pub processes: Arc<dyn ProcessBackend>,
    pub event_log: Arc<dyn EventLogBackend>,
    pub restore_point: Arc<dyn RestorePointBackend>,
    pub preflight: Arc<dyn PreflightBackend>,
    pub metadata: Arc<dyn MetadataBackend>,
    pub onedrive: Arc<dyn OneDriveBackend>,
}
