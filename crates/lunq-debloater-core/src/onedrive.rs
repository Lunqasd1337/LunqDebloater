use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tracing::{debug, info};

use crate::anti_resurrection::RegistryDwordBackup;
use crate::backend::{BackendSet, OneDriveBackend, RegistryBackend};
use crate::error::CoreError;
use crate::model::{RegistryRoot, RestorePointStatus};

/// Official Windows Group Policy key disabling OneDrive file sync (`OneDrive.admx`).
pub const ONEDRIVE_POLICY_KEY: &str = r"SOFTWARE\Policies\Microsoft\Windows\OneDrive";
pub const ONEDRIVE_DISABLE_FILE_SYNC_VALUE: &str = "DisableFileSyncNGSC";

/// `Run` key inside `C:\Users\Default\NTUSER.DAT` where Windows seeds `OneDriveSetup` for new profiles.
pub const DEFAULT_USER_RUN_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
pub const DEFAULT_USER_ONEDRIVE_VALUE: &str = "OneDriveSetup";

/// Maximum duration to wait for `OneDriveSetup.exe` before aborting.
pub const ONEDRIVE_SETUP_TIMEOUT: Duration = Duration::from_secs(120);

/// Detected Microsoft OneDrive state on the host.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OneDriveStatus {
    /// Whether `OneDrive.exe` is currently present in a standard installation directory.
    pub installed: bool,
    /// Resolved path to `OneDriveSetup.exe` (`System32` preferred, `SysWOW64` fallback).
    pub setup_exe_path: Option<String>,
    /// Existing `OneDrive.exe` paths discovered on disk.
    pub install_paths: Vec<String>,
    /// Running `OneDrive.exe` process IDs.
    pub running_pids: Vec<u32>,
    /// Whether `HKLM\...\OneDrive\DisableFileSyncNGSC` is currently set to `1`.
    pub policy_disabled: bool,
}

/// Options controlling `remove_onedrive`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OneDriveRemovalOptions {
    /// Create a Windows System Restore Point before uninstalling.
    pub create_restore_point: bool,
    /// Set `HKLM\SOFTWARE\Policies\Microsoft\Windows\OneDrive\DisableFileSyncNGSC = 1`.
    pub disable_policy: bool,
    /// Delete `OneDriveSetup` from `C:\Users\Default\NTUSER.DAT\...\Run` for new user profiles.
    pub clean_default_user_run: bool,
    /// Run `OneDriveSetup.exe /uninstall` even if OneDrive is not detected as installed.
    #[serde(default)]
    pub force_uninstall: bool,
}

impl Default for OneDriveRemovalOptions {
    fn default() -> Self {
        Self {
            create_restore_point: true,
            disable_policy: false,
            clean_default_user_run: false,
            force_uninstall: false,
        }
    }
}

/// Dry-run preview plan for OneDrive removal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OneDrivePlan {
    pub status: OneDriveStatus,
    pub options: OneDriveRemovalOptions,
    pub actions: Vec<String>,
    pub warnings: Vec<String>,
}

/// Execution report and reversible policy snapshot returned by `remove_onedrive`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OneDriveReport {
    pub restore_point: RestorePointStatus,
    pub setup_exe_path: Option<String>,
    pub terminated_pids: Vec<u32>,
    pub uninstall_exit_code: Option<i32>,
    pub uninstalled: bool,
    pub policy_disabled: bool,
    pub default_user_cleaned: bool,
    #[serde(default)]
    pub dword_backups: Vec<RegistryDwordBackup>,
    pub reinstall_hint: Option<String>,
}

/// Detects OneDrive installation, running processes, setup binary path, and policy state.
pub fn detect_onedrive_status(
    onedrive: &dyn OneDriveBackend,
    registry: &dyn RegistryBackend,
) -> OneDriveStatus {
    let mut status = onedrive.detect_status();
    status.policy_disabled = matches!(
        registry.read_dword(
            RegistryRoot::Hklm,
            ONEDRIVE_POLICY_KEY,
            ONEDRIVE_DISABLE_FILE_SYNC_VALUE,
        ),
        Ok(Some(1))
    );
    status
}

fn should_run_uninstall(status: &OneDriveStatus, options: &OneDriveRemovalOptions) -> bool {
    status.installed || !status.running_pids.is_empty() || options.force_uninstall
}

/// Builds a dry-run preview plan for removing OneDrive without modifying the system.
pub fn plan_onedrive_removal(
    status: &OneDriveStatus,
    options: &OneDriveRemovalOptions,
) -> OneDrivePlan {
    let mut actions = Vec::new();
    let mut warnings = Vec::new();

    let run_uninstall = should_run_uninstall(status, options);
    let will_uninstall = run_uninstall && status.setup_exe_path.is_some();
    let has_work = will_uninstall || options.disable_policy || options.clean_default_user_run;

    if will_uninstall {
        warnings.push("User files inside %USERPROFILE%\\OneDrive will NOT be deleted.".to_string());
    }

    if options.create_restore_point && has_work {
        actions.push("Create Windows System Restore Point".to_string());
    }

    if run_uninstall {
        if !status.running_pids.is_empty() {
            actions.push(format!(
                "Stop {} running OneDrive.exe process(es)",
                status.running_pids.len()
            ));
        } else if status.setup_exe_path.is_some() {
            actions.push("Stop any running OneDrive.exe processes".to_string());
        }

        if let Some(exe) = status.setup_exe_path.as_deref() {
            actions.push(format!("Run {exe} /uninstall"));
        } else {
            warnings.push(
                "OneDriveSetup.exe was not found in System32 or SysWOW64; uninstall binary step will be skipped."
                    .to_string(),
            );
        }
    } else {
        warnings.push(
            "Microsoft OneDrive is already uninstalled; skipping OneDriveSetup.exe /uninstall."
                .to_string(),
        );
    }

    if options.disable_policy {
        actions.push(format!(
            r"Set HKLM\{ONEDRIVE_POLICY_KEY}\{ONEDRIVE_DISABLE_FILE_SYNC_VALUE} = 1"
        ));
    }

    if options.clean_default_user_run {
        actions.push(format!(
            r"Remove {DEFAULT_USER_ONEDRIVE_VALUE} from C:\Users\Default\NTUSER.DAT\{DEFAULT_USER_RUN_KEY}"
        ));
    }

    OneDrivePlan {
        status: status.clone(),
        options: options.clone(),
        actions,
        warnings,
    }
}

/// Uninstalls Microsoft OneDrive via `OneDriveSetup.exe /uninstall` and applies optional policies.
pub fn remove_onedrive(
    options: &OneDriveRemovalOptions,
    backends: &BackendSet,
    cancel: &AtomicBool,
) -> Result<OneDriveReport, CoreError> {
    let env = backends.preflight.check_environment();
    if !env.is_elevated {
        return Err(CoreError::ElevationRequired {
            action: "Uninstalling Microsoft OneDrive and configuring policies".to_string(),
        });
    }

    if cancel.load(Ordering::Relaxed) {
        return Err(CoreError::Cancelled);
    }

    let status = detect_onedrive_status(backends.onedrive.as_ref(), backends.registry.as_ref());
    let run_uninstall = should_run_uninstall(&status, options);

    if run_uninstall
        && status.setup_exe_path.is_none()
        && !options.disable_policy
        && !options.clean_default_user_run
    {
        return Err(CoreError::Platform(
            "OneDriveSetup.exe was not found in System32 or SysWOW64".to_string(),
        ));
    }

    let will_uninstall = run_uninstall && status.setup_exe_path.is_some();
    let has_work = will_uninstall || options.disable_policy || options.clean_default_user_run;

    let reinstall_hint = status
        .setup_exe_path
        .clone()
        .or_else(|| Some("winget install Microsoft.OneDrive".to_string()));

    if !has_work {
        return Ok(OneDriveReport {
            restore_point: RestorePointStatus::Skipped,
            setup_exe_path: status.setup_exe_path,
            terminated_pids: Vec::new(),
            uninstall_exit_code: None,
            uninstalled: false,
            policy_disabled: false,
            default_user_cleaned: false,
            dword_backups: Vec::new(),
            reinstall_hint,
        });
    }

    let restore_point = if options.create_restore_point {
        backends
            .restore_point
            .create_restore_point("LunqDebloater OneDrive Removal")
    } else {
        RestorePointStatus::Skipped
    };

    if cancel.load(Ordering::Relaxed) {
        return Err(CoreError::Cancelled);
    }

    let mut terminated_pids = Vec::new();
    let mut uninstall_exit_code = None;
    let mut uninstalled = false;

    if will_uninstall {
        if let Some(exe_path) = status.setup_exe_path.as_deref() {
            match backends.onedrive.terminate_onedrive() {
                Ok(pids) => terminated_pids = pids,
                Err(err) => {
                    debug!(error = %err, "Failed to terminate running OneDrive.exe processes");
                }
            }

            if cancel.load(Ordering::Relaxed) {
                return Err(CoreError::Cancelled);
            }

            info!(exe = exe_path, "Running OneDriveSetup.exe /uninstall");
            let code = backends.onedrive.run_setup(
                exe_path,
                &["/uninstall"],
                ONEDRIVE_SETUP_TIMEOUT,
                cancel,
            )?;
            uninstall_exit_code = Some(code);

            if code != 0 {
                return Err(CoreError::Platform(format!(
                    "{exe_path} /uninstall failed with exit code {code} (0x{:08X})",
                    code as u32
                )));
            }
            uninstalled = true;
        }
    }

    let mut dword_backups = Vec::new();
    let mut policy_disabled = false;
    if options.disable_policy {
        let previous = backends.registry.read_dword(
            RegistryRoot::Hklm,
            ONEDRIVE_POLICY_KEY,
            ONEDRIVE_DISABLE_FILE_SYNC_VALUE,
        )?;
        backends.registry.write_dword(
            RegistryRoot::Hklm,
            ONEDRIVE_POLICY_KEY,
            ONEDRIVE_DISABLE_FILE_SYNC_VALUE,
            1,
        )?;
        dword_backups.push(RegistryDwordBackup {
            root: RegistryRoot::Hklm,
            subkey: ONEDRIVE_POLICY_KEY.to_string(),
            value_name: ONEDRIVE_DISABLE_FILE_SYNC_VALUE.to_string(),
            previous,
            in_default_user_hive: false,
        });
        policy_disabled = true;
    }

    let mut default_user_cleaned = false;
    if options.clean_default_user_run {
        let registry = backends.registry.as_ref();
        registry.with_default_user_hive(&mut |prefix| {
            let mounted_run_key = format!(r"{prefix}\{DEFAULT_USER_RUN_KEY}");
            registry.delete_value(
                RegistryRoot::Hklm,
                &mounted_run_key,
                DEFAULT_USER_ONEDRIVE_VALUE,
            )
        })?;
        default_user_cleaned = true;
    }

    Ok(OneDriveReport {
        restore_point,
        setup_exe_path: status.setup_exe_path,
        terminated_pids,
        uninstall_exit_code,
        uninstalled,
        policy_disabled,
        default_user_cleaned,
        dword_backups,
        reinstall_hint,
    })
}

/// Reverts OneDrive policy changes recorded in `OneDriveReport`.
pub fn revert_onedrive_policies(
    report: &OneDriveReport,
    registry: &dyn RegistryBackend,
) -> Result<(), CoreError> {
    if !report.dword_backups.is_empty() {
        for backup in &report.dword_backups {
            match backup.previous {
                Some(prev) => {
                    registry.write_dword(backup.root, &backup.subkey, &backup.value_name, prev)?
                }
                None => registry.delete_value(backup.root, &backup.subkey, &backup.value_name)?,
            }
        }
        return Ok(());
    }

    if report.policy_disabled {
        registry.delete_value(
            RegistryRoot::Hklm,
            ONEDRIVE_POLICY_KEY,
            ONEDRIVE_DISABLE_FILE_SYNC_VALUE,
        )?;
    }
    Ok(())
}

/// Reinstalls Microsoft OneDrive by running `OneDriveSetup.exe` (when present on disk).
pub fn reinstall_onedrive(
    backends: &BackendSet,
    cancel: &AtomicBool,
) -> Result<(String, i32), CoreError> {
    let status = detect_onedrive_status(backends.onedrive.as_ref(), backends.registry.as_ref());
    let exe_path = status.setup_exe_path.ok_or_else(|| {
        CoreError::Platform(
            "OneDriveSetup.exe was not found in System32 or SysWOW64; install via `winget install Microsoft.OneDrive`"
                .to_string(),
        )
    })?;

    let code = backends
        .onedrive
        .run_setup(&exe_path, &[], ONEDRIVE_SETUP_TIMEOUT, cancel)?;
    if code != 0 {
        return Err(CoreError::Platform(format!(
            "{exe_path} failed with exit code {code} (0x{:08X})",
            code as u32
        )));
    }
    Ok((exe_path, code))
}
