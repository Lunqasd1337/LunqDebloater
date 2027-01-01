use std::sync::atomic::AtomicBool;

use crate::anti_resurrection::{
    apply_anti_resurrection, revert_anti_resurrection, AntiResurrectionConfig,
    AntiResurrectionReport,
};
use crate::backend::BackendSet;
use crate::error::CoreError;
use crate::executor::execute_plan;
use crate::guard::{DependencyGraph, GuardPolicy};
use crate::journal::RemovalJournal;
use crate::model::{
    EnvironmentCheck, ExecutionReport, InUsePolicy, PackageInfo, ProgressEvent, RemovalMode,
    RemovalPlan, RestoreOutcome, ScanOptions,
};
use crate::onedrive::{
    detect_onedrive_status, plan_onedrive_removal, reinstall_onedrive, remove_onedrive,
    revert_onedrive_policies, OneDrivePlan, OneDriveRemovalOptions, OneDriveReport, OneDriveStatus,
};
use crate::planner::build_plan;
use crate::restorer::restore_journal;

/// Main facade for `lunq-debloater-core`.
#[derive(Clone)]
pub struct UwpEngine {
    backends: BackendSet,
}

impl UwpEngine {
    /// Creates an engine wired to native Windows APIs sharing a single COM MTA worker thread.
    #[cfg(windows)]
    pub fn new() -> Result<Self, CoreError> {
        let backends = crate::native::build_native_backends()?;
        Ok(Self { backends })
    }

    /// Returns [`CoreError::Platform`] on non-Windows hosts where native WinRT/Win32 APIs are unavailable.
    #[cfg(not(windows))]
    pub fn new() -> Result<Self, CoreError> {
        Err(CoreError::Platform(
            "LunqDebloater native engine requires Windows 11 (24H2-26H2)".to_string(),
        ))
    }

    /// Creates an engine with custom or mock backends (used for unit testing).
    pub fn with_backends(backends: BackendSet) -> Self {
        Self { backends }
    }

    /// Runs environment preflight checks (elevation, Windows build/edition, services).
    pub fn preflight(&self) -> EnvironmentCheck {
        self.backends.preflight.check_environment()
    }

    /// Scans installed/provisioned packages and classifies them using `policy`.
    pub fn scan(
        &self,
        options: &ScanOptions,
        policy: &dyn GuardPolicy,
    ) -> Result<Vec<PackageInfo>, CoreError> {
        let env = self.backends.preflight.check_environment();
        let raw_list = self.backends.packages.enumerate_packages(env.is_elevated)?;
        let graph = DependencyGraph::from_packages(&raw_list);

        let mut enriched = Vec::with_capacity(raw_list.len());
        for raw in raw_list {
            let (risk_level, risk_reason) = policy.classify(&raw, &graph);
            let reverse_dependents = graph.dependents_of(&raw.full_name).to_vec();

            let localized_name = if options.resolve_localized_names {
                self.backends.metadata.resolve_localized_name(&raw)
            } else {
                None
            };
            let icon_path = if options.resolve_icon_paths {
                self.backends.metadata.resolve_icon_path(&raw)
            } else {
                None
            };
            let disk_size_bytes = if options.calculate_disk_size {
                raw.installed_path
                    .as_deref()
                    .and_then(|p| self.backends.metadata.calculate_disk_size(p))
            } else {
                None
            };

            enriched.push(PackageInfo {
                raw,
                localized_name,
                icon_path,
                disk_size_bytes,
                risk_level,
                risk_reason,
                reverse_dependents,
            });
        }

        enriched.sort_by_key(|a| a.best_display_name().to_ascii_lowercase());
        Ok(enriched)
    }

    /// Builds a dry-run `RemovalPlan` without modifying the system.
    #[allow(clippy::too_many_arguments)]
    pub fn build_plan(
        &self,
        packages: &[PackageInfo],
        target_full_names: &[String],
        mode: RemovalMode,
        in_use_policy: InUsePolicy,
        create_restore_point: bool,
        policy: &dyn GuardPolicy,
    ) -> Result<RemovalPlan, CoreError> {
        let user_sids = if mode == RemovalMode::Expert {
            self.backends
                .registry
                .list_user_sids()
                .unwrap_or_else(|_| vec!["S-1-5-18".to_string()])
        } else {
            Vec::new()
        };

        Ok(build_plan(
            packages,
            target_full_names,
            mode,
            in_use_policy,
            create_restore_point,
            policy,
            &user_sids,
        ))
    }

    /// Executes a `RemovalPlan` synchronously on the caller/worker threads.
    pub fn execute(
        &self,
        plan: &RemovalPlan,
        on_progress: impl Fn(ProgressEvent),
        cancel: &AtomicBool,
    ) -> Result<ExecutionReport, CoreError> {
        execute_plan(plan, &self.backends, &on_progress, cancel)
    }

    /// Performs a soft native restore for every entry in a `RemovalJournal`.
    pub fn restore_journal(&self, journal: &RemovalJournal) -> Vec<(String, RestoreOutcome)> {
        restore_journal(journal, &self.backends)
    }

    /// Opt-in helper applying anti-resurrection registry policies.
    pub fn apply_anti_resurrection(
        &self,
        family_names: &[String],
        config: &AntiResurrectionConfig,
    ) -> Result<AntiResurrectionReport, CoreError> {
        let env = self.preflight();
        apply_anti_resurrection(family_names, config, &env, self.backends.registry.as_ref())
    }

    /// Reverts opt-in anti-resurrection tweaks recorded in `report`.
    pub fn revert_anti_resurrection(
        &self,
        report: &AntiResurrectionReport,
    ) -> Result<(), CoreError> {
        revert_anti_resurrection(report, self.backends.registry.as_ref())
    }

    /// Detects Microsoft OneDrive installation, running processes, setup binary path, and policy state.
    pub fn onedrive_status(&self) -> OneDriveStatus {
        detect_onedrive_status(
            self.backends.onedrive.as_ref(),
            self.backends.registry.as_ref(),
        )
    }

    /// Builds a dry-run preview plan for removing Microsoft OneDrive.
    pub fn plan_onedrive_removal(&self, options: &OneDriveRemovalOptions) -> OneDrivePlan {
        let status = self.onedrive_status();
        plan_onedrive_removal(&status, options)
    }

    /// Uninstalls Microsoft OneDrive via `OneDriveSetup.exe /uninstall` and applies optional policies.
    pub fn remove_onedrive(
        &self,
        options: &OneDriveRemovalOptions,
        cancel: &AtomicBool,
    ) -> Result<OneDriveReport, CoreError> {
        remove_onedrive(options, &self.backends, cancel)
    }

    /// Reverts OneDrive policy changes recorded in `report`.
    pub fn revert_onedrive_policies(&self, report: &OneDriveReport) -> Result<(), CoreError> {
        revert_onedrive_policies(report, self.backends.registry.as_ref())
    }

    /// Reinstalls Microsoft OneDrive by executing `OneDriveSetup.exe` when present on disk.
    pub fn reinstall_onedrive(&self, cancel: &AtomicBool) -> Result<(String, i32), CoreError> {
        reinstall_onedrive(&self.backends, cancel)
    }
}
