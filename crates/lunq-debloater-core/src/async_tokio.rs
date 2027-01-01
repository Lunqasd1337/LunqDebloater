use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use tokio::sync::mpsc::UnboundedSender;

use crate::anti_resurrection::{AntiResurrectionConfig, AntiResurrectionReport};
use crate::engine::UwpEngine;
use crate::error::CoreError;
use crate::guard::GuardPolicy;
use crate::journal::RemovalJournal;
use crate::model::{
    EnvironmentCheck, ExecutionReport, InUsePolicy, PackageInfo, ProgressEvent, RemovalMode,
    RemovalPlan, RestoreOutcome, ScanOptions,
};
use crate::onedrive::{OneDrivePlan, OneDriveRemovalOptions, OneDriveReport, OneDriveStatus};

/// Optional `tokio` async wrapper around `UwpEngine`.
/// All blocking WinRT/COM work runs inside `tokio::task::spawn_blocking`
/// and is further isolated onto `ComWorker`'s dedicated MTA thread.
#[derive(Clone)]
pub struct AsyncUwpEngine {
    inner: Arc<UwpEngine>,
}

impl AsyncUwpEngine {
    pub fn new(engine: UwpEngine) -> Self {
        Self {
            inner: Arc::new(engine),
        }
    }

    pub fn from_arc(inner: Arc<UwpEngine>) -> Self {
        Self { inner }
    }

    pub async fn preflight(&self) -> Result<EnvironmentCheck, CoreError> {
        let engine = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || engine.preflight())
            .await
            .map_err(|e| CoreError::Platform(format!("Tokio join error: {e}")))
    }

    pub async fn scan(
        &self,
        options: ScanOptions,
        policy: Arc<dyn GuardPolicy>,
    ) -> Result<Vec<PackageInfo>, CoreError> {
        let engine = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || engine.scan(&options, policy.as_ref()))
            .await
            .map_err(|e| CoreError::Platform(format!("Tokio join error: {e}")))?
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn build_plan(
        &self,
        packages: Vec<PackageInfo>,
        target_full_names: Vec<String>,
        mode: RemovalMode,
        in_use_policy: InUsePolicy,
        create_restore_point: bool,
        policy: Arc<dyn GuardPolicy>,
    ) -> Result<RemovalPlan, CoreError> {
        let engine = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || {
            engine.build_plan(
                &packages,
                &target_full_names,
                mode,
                in_use_policy,
                create_restore_point,
                policy.as_ref(),
            )
        })
        .await
        .map_err(|e| CoreError::Platform(format!("Tokio join error: {e}")))?
    }

    pub async fn execute(
        &self,
        plan: RemovalPlan,
        progress_tx: UnboundedSender<ProgressEvent>,
        cancel: Arc<AtomicBool>,
    ) -> Result<ExecutionReport, CoreError> {
        let engine = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || {
            engine.execute(
                &plan,
                |event| {
                    let _ = progress_tx.send(event);
                },
                cancel.as_ref(),
            )
        })
        .await
        .map_err(|e| CoreError::Platform(format!("Tokio join error: {e}")))?
    }

    pub async fn restore_journal(
        &self,
        journal: RemovalJournal,
    ) -> Result<Vec<(String, RestoreOutcome)>, CoreError> {
        let engine = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || engine.restore_journal(&journal))
            .await
            .map_err(|e| CoreError::Platform(format!("Tokio join error: {e}")))
    }

    pub async fn apply_anti_resurrection(
        &self,
        family_names: Vec<String>,
        config: AntiResurrectionConfig,
    ) -> Result<AntiResurrectionReport, CoreError> {
        let engine = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || engine.apply_anti_resurrection(&family_names, &config))
            .await
            .map_err(|e| CoreError::Platform(format!("Tokio join error: {e}")))?
    }

    pub async fn onedrive_status(&self) -> Result<OneDriveStatus, CoreError> {
        let engine = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || engine.onedrive_status())
            .await
            .map_err(|e| CoreError::Platform(format!("Tokio join error: {e}")))
    }

    pub async fn plan_onedrive_removal(
        &self,
        options: OneDriveRemovalOptions,
    ) -> Result<OneDrivePlan, CoreError> {
        let engine = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || engine.plan_onedrive_removal(&options))
            .await
            .map_err(|e| CoreError::Platform(format!("Tokio join error: {e}")))
    }

    pub async fn remove_onedrive(
        &self,
        options: OneDriveRemovalOptions,
        cancel: Arc<AtomicBool>,
    ) -> Result<OneDriveReport, CoreError> {
        let engine = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || engine.remove_onedrive(&options, cancel.as_ref()))
            .await
            .map_err(|e| CoreError::Platform(format!("Tokio join error: {e}")))?
    }
}
