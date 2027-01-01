use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tracing::{debug, info, warn};

use crate::backend::BackendSet;
use crate::error::{CoreError, HRESULT_PACKAGE_IN_USE, HRESULT_REMOVAL_FAILED};
use crate::journal::{current_unix_timestamp, JournalEntry, RemovalJournal};
use crate::model::{
    ExecutionReport, InUsePolicy, PackageExecutionOutcome, PackageExecutionResult, PlanAction,
    ProgressEvent, ProgressStage, RemovalMode, RemovalPlan, RestorePointStatus,
};

/// Executes a pre-built `RemovalPlan` using the supplied backends.
pub fn execute_plan(
    plan: &RemovalPlan,
    backends: &BackendSet,
    on_progress: &dyn Fn(ProgressEvent),
    cancel: &AtomicBool,
) -> Result<ExecutionReport, CoreError> {
    let env = backends.preflight.check_environment();
    on_progress(ProgressEvent {
        package_full_name: None,
        stage: ProgressStage::Preflight,
        percent: 0,
        message: format!(
            "Windows build {} ({}), elevated={}",
            env.windows_build, env.windows_edition, env.is_elevated
        ),
    });

    if !env.is_elevated {
        return Err(CoreError::ElevationRequired {
            action: "Removing and deprovisioning AppX packages for all users".to_string(),
        });
    }

    let restore_point = if plan.create_restore_point && !plan.items.is_empty() {
        on_progress(ProgressEvent {
            package_full_name: None,
            stage: ProgressStage::CreatingRestorePoint,
            percent: 2,
            message: "Creating Windows System Restore Point...".to_string(),
        });
        backends
            .restore_point
            .create_restore_point("LunqDebloater UWP Removal")
    } else {
        RestorePointStatus::Skipped
    };

    let mut journal = RemovalJournal::new(env.windows_build);
    let mut results = Vec::with_capacity(plan.items.len());
    let total = plan.items.len().max(1);

    // When terminating running processes across multiple packages (e.g. WebExperience +
    // WidgetsPlatformRuntime), stop all planned targets up front so coupled apps do not
    // immediately respawn each other while an earlier package is being removed.
    let mut pre_terminated_pids: Vec<Vec<u32>> = vec![Vec::new(); plan.items.len()];
    if plan.in_use_policy == InUsePolicy::TerminateRunning && plan.items.len() > 1 {
        for (idx, item) in plan.items.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err(CoreError::Cancelled);
            }
            if let Some(path) = item.installed_path.as_deref() {
                on_progress(ProgressEvent {
                    package_full_name: Some(item.full_name.clone()),
                    stage: ProgressStage::TerminatingProcesses,
                    percent: 3,
                    message: format!("Stopping running processes for {}", item.display_name),
                });
                match backends.processes.terminate_processes_in_dir(path) {
                    Ok(pids) => pre_terminated_pids[idx] = pids,
                    Err(err) => {
                        debug!(
                            path,
                            error = %err,
                            "Pre-removal process termination returned an error"
                        );
                    }
                }
            }
        }
    }

    for (idx, item) in plan.items.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err(CoreError::Cancelled);
        }

        let base_percent = ((idx * 100) / total).min(99) as u8;
        let span_percent = (100 / total).max(1) as u8;

        let mut dism_fallback_used = false;
        let mut end_of_life_applied = false;
        let mut terminated_pids = std::mem::take(&mut pre_terminated_pids[idx]);
        let mut created_registry_keys = Vec::new();

        let manifest_path = item
            .installed_path
            .as_deref()
            .map(|dir| Path::new(dir).join("AppxManifest.xml"))
            .filter(|p| p.exists())
            .map(|p| p.to_string_lossy().into_owned());

        let has_deprovision = item
            .actions
            .iter()
            .any(|a| matches!(a, PlanAction::DeprovisionWinRt { .. }));
        let planned_mark_store = item.actions.iter().find_map(|a| match a {
            PlanAction::MarkAppxAllUserStore { user_sids, .. } => Some(user_sids.clone()),
            _ => None,
        });

        // Step A: Deprovision strictly BEFORE removal.
        if has_deprovision {
            on_progress(ProgressEvent {
                package_full_name: Some(item.full_name.clone()),
                stage: ProgressStage::Deprovisioning,
                percent: base_percent,
                message: format!("Deprovisioning {}", item.display_name),
            });

            let dep_res = backends.packages.deprovision_for_all_users(
                &item.family_name,
                &|pct| {
                    let scaled = base_percent
                        .saturating_add(((u16::from(pct) * u16::from(span_percent)) / 300) as u8);
                    on_progress(ProgressEvent {
                        package_full_name: Some(item.full_name.clone()),
                        stage: ProgressStage::Deprovisioning,
                        percent: scaled.min(99),
                        message: format!("Deprovisioning {} ({}%)", item.display_name, pct),
                    });
                },
                cancel,
            );

            let winrt_deprov_ok = matches!(&dep_res, Ok(out) if out.success);
            if !winrt_deprov_ok {
                warn!(
                    family = %item.family_name,
                    result = ?dep_res,
                    "WinRT deprovision failed; attempting lazy DISM fallback"
                );
                on_progress(ProgressEvent {
                    package_full_name: Some(item.full_name.clone()),
                    stage: ProgressStage::FallbackDism,
                    percent: base_percent,
                    message: format!("Falling back to DISM for {}", item.display_name),
                });

                let provisioned_name = item
                    .actions
                    .iter()
                    .find_map(|a| match a {
                        PlanAction::FallbackDismDeprovision { provisioned_name } => {
                            Some(provisioned_name.clone())
                        }
                        _ => None,
                    })
                    .or_else(|| {
                        backends
                            .dism
                            .find_provisioned_name(&item.family_name)
                            .ok()
                            .flatten()
                    });

                if let Some(prov_name) = provisioned_name {
                    match backends.dism.remove_provisioned_package(&prov_name) {
                        Ok(()) => {
                            dism_fallback_used = true;
                            info!(package = %prov_name, "DISM fallback deprovision succeeded");
                        }
                        Err(err) => {
                            warn!(package = %prov_name, error = %err, "DISM fallback failed");
                        }
                    }
                }
            }
        }

        // Step B: In Expert mode, apply AppxAllUserStore\Deprovisioned & EndOfLife
        // inside a short RAII TrustedInstaller scope that ALWAYS reverts before WinRT calls.
        if let Some(user_sids) = planned_mark_store {
            on_progress(ProgressEvent {
                package_full_name: Some(item.full_name.clone()),
                stage: ProgressStage::ApplyingEndOfLife,
                percent: base_percent,
                message: format!("Marking {} as EndOfLife (Expert mode)", item.display_name),
            });

            match mark_appx_store_as_trusted_installer(
                backends,
                &item.family_name,
                &item.full_name,
                &user_sids,
            ) {
                Ok(keys) => {
                    end_of_life_applied = true;
                    created_registry_keys.extend(keys);
                }
                Err(err) => {
                    warn!(package = %item.full_name, error = %err, "Failed to mark EndOfLife under TrustedInstaller");
                }
            }
        }

        // Step C: Optionally terminate running processes from the package's install directory.
        if plan.in_use_policy == InUsePolicy::TerminateRunning {
            if let Some(path) = item.installed_path.as_deref() {
                on_progress(ProgressEvent {
                    package_full_name: Some(item.full_name.clone()),
                    stage: ProgressStage::TerminatingProcesses,
                    percent: base_percent,
                    message: format!("Stopping running processes for {}", item.display_name),
                });
                match backends.processes.terminate_processes_in_dir(path) {
                    Ok(pids) => merge_unique_pids(&mut terminated_pids, &pids),
                    Err(err) => {
                        debug!(path, error = %err, "Process termination step returned an error");
                    }
                }
            }
        }

        // Step D: Call WinRT RemovePackageWithOptionsAsync (NEVER while impersonating TrustedInstaller).
        // Always attempt immediate removal first (`defer_if_in_use = false`) so WinRT surfaces
        // `0x80073D02` when a package is in use instead of silently deferring with `S_OK`.
        on_progress(ProgressEvent {
            package_full_name: Some(item.full_name.clone()),
            stage: ProgressStage::RemovingPackage,
            percent: base_percent,
            message: format!("Removing {}", item.display_name),
        });

        let mut remove_res = backends.packages.remove_package_all_users(
            &item.full_name,
            false,
            &|pct| {
                let scaled = base_percent
                    .saturating_add(((u16::from(pct) * u16::from(span_percent)) / 100) as u8);
                on_progress(ProgressEvent {
                    package_full_name: Some(item.full_name.clone()),
                    stage: ProgressStage::RemovingPackage,
                    percent: scaled.min(99),
                    message: format!("Removing {} ({}%)", item.display_name, pct),
                });
            },
            cancel,
        );

        let mut used_defer_retry = false;

        // Retry once with Expert EndOfLife if removal failed with 0x80073CFA.
        if plan.mode == RemovalMode::Expert && !end_of_life_applied {
            if let Ok(out) = &remove_res {
                if !out.success && out.effective_hresult() == HRESULT_REMOVAL_FAILED {
                    let sids = backends
                        .registry
                        .list_user_sids()
                        .unwrap_or_else(|_| vec!["S-1-5-18".to_string()]);
                    on_progress(ProgressEvent {
                        package_full_name: Some(item.full_name.clone()),
                        stage: ProgressStage::ApplyingEndOfLife,
                        percent: base_percent,
                        message: format!(
                            "0x80073CFA on {}; applying EndOfLife and retrying",
                            item.display_name
                        ),
                    });
                    if let Ok(keys) = mark_appx_store_as_trusted_installer(
                        backends,
                        &item.family_name,
                        &item.full_name,
                        &sids,
                    ) {
                        end_of_life_applied = true;
                        created_registry_keys.extend(keys);
                        remove_res = backends.packages.remove_package_all_users(
                            &item.full_name,
                            false,
                            &|_| {},
                            cancel,
                        );
                    }
                }
            }
        }

        // If still in use (0x80073D02) under TerminateRunning, check once for respawned
        // processes (new PIDs) and retry immediate removal before falling back to defer.
        if plan.in_use_policy == InUsePolicy::TerminateRunning {
            if let Ok(out) = &remove_res {
                if !out.success && out.effective_hresult() == HRESULT_PACKAGE_IN_USE {
                    if let Some(path) = item.installed_path.as_deref() {
                        if let Ok(pids) = backends.processes.terminate_processes_in_dir(path) {
                            let prev_count = terminated_pids.len();
                            merge_unique_pids(&mut terminated_pids, &pids);
                            if terminated_pids.len() > prev_count {
                                remove_res = backends.packages.remove_package_all_users(
                                    &item.full_name,
                                    false,
                                    &|_| {},
                                    cancel,
                                );
                            }
                        }
                    }
                }
            }
        }

        // Retry once with DeferRemovalWhenPackagesAreInUse on 0x80073D02 so the
        // outcome is accurately reported as DeferredUntilReboot rather than Removed.
        if let Ok(out) = &remove_res {
            if !out.success && out.effective_hresult() == HRESULT_PACKAGE_IN_USE {
                used_defer_retry = true;
                remove_res = backends.packages.remove_package_all_users(
                    &item.full_name,
                    true,
                    &|_| {},
                    cancel,
                );
            }
        }

        let outcome = match remove_res {
            Ok(out) if out.success => {
                if used_defer_retry {
                    on_progress(ProgressEvent {
                        package_full_name: Some(item.full_name.clone()),
                        stage: ProgressStage::DeferredUntilReboot,
                        percent: (((idx + 1) * 100) / total) as u8,
                        message: format!(
                            "{} is in use; removal deferred until reboot",
                            item.display_name
                        ),
                    });
                    PackageExecutionOutcome::DeferredUntilReboot
                } else {
                    on_progress(ProgressEvent {
                        package_full_name: Some(item.full_name.clone()),
                        stage: ProgressStage::Completed,
                        percent: (((idx + 1) * 100) / total) as u8,
                        message: format!("Removed {}", item.display_name),
                    });
                    PackageExecutionOutcome::Removed
                }
            }
            Ok(out) => {
                let hr = out.effective_hresult();
                let event_log = out
                    .activity_id
                    .as_deref()
                    .map(|aid| backends.event_log.query_appx_deployment_events(aid, 5))
                    .unwrap_or_default();
                let message = if out.error_text.is_empty() {
                    format!("Deployment failed with HRESULT 0x{hr:08X}")
                } else {
                    out.error_text
                };
                on_progress(ProgressEvent {
                    package_full_name: Some(item.full_name.clone()),
                    stage: ProgressStage::Failed,
                    percent: (((idx + 1) * 100) / total) as u8,
                    message: format!("Failed to remove {}: {}", item.display_name, message),
                });
                PackageExecutionOutcome::Failed {
                    error: message,
                    hresult: Some(hr),
                    activity_id: out.activity_id,
                    event_log,
                }
            }
            Err(CoreError::Cancelled) => return Err(CoreError::Cancelled),
            Err(err) => {
                on_progress(ProgressEvent {
                    package_full_name: Some(item.full_name.clone()),
                    stage: ProgressStage::Failed,
                    percent: (((idx + 1) * 100) / total) as u8,
                    message: format!("Failed to remove {}: {}", item.display_name, err),
                });
                PackageExecutionOutcome::Failed {
                    error: err.to_string(),
                    hresult: None,
                    activity_id: None,
                    event_log: Vec::new(),
                }
            }
        };

        let result = PackageExecutionResult {
            full_name: item.full_name.clone(),
            family_name: item.family_name.clone(),
            display_name: item.display_name.clone(),
            outcome: outcome.clone(),
            dism_fallback_used,
            end_of_life_applied,
            terminated_pids,
            created_registry_keys: created_registry_keys.clone(),
        };

        journal.push(JournalEntry {
            timestamp_unix: current_unix_timestamp(),
            full_name: item.full_name.clone(),
            family_name: item.family_name.clone(),
            display_name: item.display_name.clone(),
            manifest_path,
            created_registry_keys,
            used_expert_mode: plan.mode == RemovalMode::Expert,
            outcome,
        });

        results.push(result);
    }

    Ok(ExecutionReport {
        restore_point,
        results,
        journal,
    })
}

fn merge_unique_pids(dest: &mut Vec<u32>, incoming: &[u32]) {
    for &pid in incoming {
        if !dest.contains(&pid) {
            dest.push(pid);
        }
    }
}

fn mark_appx_store_as_trusted_installer(
    backends: &BackendSet,
    family_name: &str,
    full_name: &str,
    user_sids: &[String],
) -> Result<Vec<String>, CoreError> {
    let registry = Arc::clone(&backends.registry);
    let mut created_keys = Vec::new();
    let family = family_name.to_string();
    let full = full_name.to_string();
    let sids = user_sids.to_vec();

    backends.privileges.run_as_trusted_installer(&mut || {
        let deprov_key = registry.mark_deprovisioned(&family)?;
        created_keys.push(deprov_key);
        for sid in &sids {
            let eol_key = registry.mark_end_of_life(sid, &full)?;
            created_keys.push(eol_key);
        }
        Ok(())
    })?;

    Ok(created_keys)
}
