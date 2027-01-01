use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use windows::core::{Interface, GUID, HSTRING};
use windows::ApplicationModel::{Package, PackageSignatureKind};
use windows::Foundation::{
    AsyncOperationProgressHandler, AsyncOperationWithProgressCompletedHandler, AsyncStatus,
    IAsyncInfo, IAsyncOperationWithProgress, Uri,
};
use windows::Management::Deployment::{
    DeploymentProgress, DeploymentResult, PackageManager, RegisterPackageOptions, RemovalOptions,
};
use windows::System::ProcessorArchitecture;

/// `RemovalOptions::DeferRemovalWhenPackagesAreInUse` (0x2000 / 8192), omitted from
/// `windows 0.58.0` generated enum constants but supported on Windows 10 2004+ / 11 26H2.
const DEFER_REMOVAL_WHEN_PACKAGES_ARE_IN_USE: RemovalOptions = RemovalOptions(8192);

use crate::backend::{DeploymentOutcome, PackageBackend};
use crate::error::CoreError;
use crate::model::{RawPackageInfo, SignatureKind};
use crate::native::com_worker::ComWorker;

/// Native WinRT `Windows.Management.Deployment.PackageManager` backend
/// executing all calls on the shared dedicated COM MTA worker thread.
pub struct NativePackageBackend {
    worker: Arc<ComWorker>,
}

impl NativePackageBackend {
    pub fn new(worker: Arc<ComWorker>) -> Self {
        Self { worker }
    }
}

impl PackageBackend for NativePackageBackend {
    fn enumerate_packages(&self, include_all_users: bool) -> Result<Vec<RawPackageInfo>, CoreError> {
        self.worker.exec(move || {
            let pm = PackageManager::new().map_err(|e| {
                CoreError::Platform(format!("PackageManager::new() failed: {e}"))
            })?;

            // Map provisioned packages first (may fail with E_ACCESSDENIED when non-elevated).
            let mut provisioned_map: HashMap<String, String> = HashMap::new();
            if include_all_users {
                if let Ok(prov_list) = pm.FindProvisionedPackages() {
                    for pkg in prov_list {
                        if let Ok(id) = pkg.Id() {
                            if let (Ok(fam), Ok(full)) = (id.FamilyName(), id.FullName()) {
                                provisioned_map.insert(fam.to_string(), full.to_string());
                            }
                        }
                    }
                }
            }

            let iterable = if include_all_users {
                pm.FindPackages()
                    .or_else(|_| pm.FindPackagesByUserSecurityId(&HSTRING::new()))
            } else {
                pm.FindPackagesByUserSecurityId(&HSTRING::new())
            }
            .map_err(|e| CoreError::Platform(format!("FindPackages failed: {e}")))?;

            let mut results = Vec::new();
            for pkg in iterable {
                if let Some(raw) = extract_package_info(&pkg, &provisioned_map) {
                    results.push(raw);
                }
            }

            Ok(results)
        })?
    }

    fn deprovision_for_all_users(
        &self,
        family_name: &str,
        on_progress: &dyn Fn(u8),
        cancel: &AtomicBool,
    ) -> Result<DeploymentOutcome, CoreError> {
        let fam = family_name.to_string();
        let cb_ref = SyncProgressCb(on_progress);
        self.worker.exec(move || {
            let cb = cb_ref;
            let pm = PackageManager::new().map_err(|e| {
                CoreError::Platform(format!("PackageManager::new() failed: {e}"))
            })?;
            let op = pm
                .DeprovisionPackageForAllUsersAsync(&HSTRING::from(fam.as_str()))
                .map_err(|e| {
                    CoreError::Platform(format!("DeprovisionPackageForAllUsersAsync failed: {e}"))
                })?;
            await_deployment_op(&op, cb.0, cancel)
        })?
    }

    fn remove_package_all_users(
        &self,
        full_name: &str,
        defer_if_in_use: bool,
        on_progress: &dyn Fn(u8),
        cancel: &AtomicBool,
    ) -> Result<DeploymentOutcome, CoreError> {
        let full = full_name.to_string();
        let cb_ref = SyncProgressCb(on_progress);
        self.worker.exec(move || {
            let cb = cb_ref;
            let pm = PackageManager::new().map_err(|e| {
                CoreError::Platform(format!("PackageManager::new() failed: {e}"))
            })?;
            let mut opts = RemovalOptions::RemoveForAllUsers;
            if defer_if_in_use {
                opts |= DEFER_REMOVAL_WHEN_PACKAGES_ARE_IN_USE;
            }
            let op = pm
                .RemovePackageWithOptionsAsync(&HSTRING::from(full.as_str()), opts)
                .map_err(|e| {
                    CoreError::Platform(format!("RemovePackageWithOptionsAsync failed: {e}"))
                })?;
            await_deployment_op(&op, cb.0, cancel)
        })?
    }

    fn register_package_by_manifest(
        &self,
        manifest_path: &str,
    ) -> Result<DeploymentOutcome, CoreError> {
        let normalized = manifest_path.replace('\\', "/");
        let uri_str = if normalized.starts_with("file:///") {
            normalized
        } else {
            format!("file:///{normalized}")
        };
        let cancel = AtomicBool::new(false);

        self.worker.exec(move || {
            let pm = PackageManager::new().map_err(|e| {
                CoreError::Platform(format!("PackageManager::new() failed: {e}"))
            })?;
            let uri = Uri::CreateUri(&HSTRING::from(uri_str.as_str()))
                .map_err(|e| CoreError::RestoreError(format!("Invalid manifest URI: {e}")))?;
            let options = RegisterPackageOptions::new().map_err(|e| {
                CoreError::RestoreError(format!("RegisterPackageOptions::new() failed: {e}"))
            })?;
            let _ = options.SetDeveloperMode(true);
            let op = pm
                .RegisterPackageByUriAsync(&uri, &options)
                .map_err(|e| {
                    CoreError::RestoreError(format!("RegisterPackageByUriAsync failed: {e}"))
                })?;
            await_deployment_op(&op, &|_| {}, &cancel)
        })?
    }
}

struct SyncProgressCb<'a>(&'a dyn Fn(u8));
unsafe impl Send for SyncProgressCb<'_> {}

fn extract_package_info(
    pkg: &Package,
    provisioned_map: &HashMap<String, String>,
) -> Option<RawPackageInfo> {
    let id = pkg.Id().ok()?;
    let full_name = id.FullName().ok()?.to_string();
    let family_name = id.FamilyName().ok()?.to_string();
    let name = id.Name().ok().map(|s| s.to_string()).unwrap_or_default();
    let publisher = id
        .Publisher()
        .ok()
        .map(|s| s.to_string())
        .unwrap_or_default();

    let version = id
        .Version()
        .ok()
        .map(|v| format!("{}.{}.{}.{}", v.Major, v.Minor, v.Build, v.Revision))
        .unwrap_or_default();

    let architecture = id
        .Architecture()
        .ok()
        .map(|a| match a {
            ProcessorArchitecture::X86 => "X86",
            ProcessorArchitecture::Arm => "Arm",
            ProcessorArchitecture::X64 => "X64",
            ProcessorArchitecture::Neutral => "Neutral",
            ProcessorArchitecture::Arm64 => "Arm64",
            ProcessorArchitecture::X86OnArm64 => "X86OnArm64",
            _ => "Unknown",
        })
        .unwrap_or("Unknown")
        .to_string();

    let display_name = pkg
        .DisplayName()
        .ok()
        .map(|s| s.to_string())
        .unwrap_or_default();

    let signature_kind = pkg
        .SignatureKind()
        .ok()
        .map(|k| match k {
            PackageSignatureKind::None => SignatureKind::None,
            PackageSignatureKind::Developer => SignatureKind::Developer,
            PackageSignatureKind::Enterprise => SignatureKind::Enterprise,
            PackageSignatureKind::Store => SignatureKind::Store,
            PackageSignatureKind::System => SignatureKind::System,
            other => SignatureKind::Unknown(other.0),
        })
        .unwrap_or(SignatureKind::Unknown(-1));

    let is_framework = pkg.IsFramework().unwrap_or(false);
    let is_bundle = pkg.IsBundle().unwrap_or(false);
    let is_resource_package = pkg.IsResourcePackage().unwrap_or(false);
    let is_optional = pkg.IsOptional().unwrap_or(false);

    // InstalledPath() and Logo() can fail for stub/framework/resource packages — treat as None.
    let installed_path = pkg
        .InstalledPath()
        .ok()
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());

    let logo_uri = pkg
        .Logo()
        .ok()
        .and_then(|u| u.AbsoluteUri().ok())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());

    let mut dependencies = Vec::new();
    if let Ok(deps) = pkg.Dependencies() {
        for dep in deps {
            if let Ok(dep_id) = dep.Id() {
                if let Ok(dep_full) = dep_id.FullName() {
                    dependencies.push(dep_full.to_string());
                }
            }
        }
    }

    let provisioned_package_name = provisioned_map.get(&family_name).cloned();
    let is_provisioned = provisioned_package_name.is_some();

    Some(RawPackageInfo {
        full_name,
        family_name,
        name,
        publisher,
        display_name,
        version,
        architecture,
        signature_kind,
        is_framework,
        is_bundle,
        is_resource_package,
        is_optional,
        is_provisioned,
        provisioned_package_name,
        installed_path,
        logo_uri,
        dependencies,
    })
}

fn await_deployment_op(
    op: &IAsyncOperationWithProgress<DeploymentResult, DeploymentProgress>,
    on_progress: &dyn Fn(u8),
    cancel: &AtomicBool,
) -> Result<DeploymentOutcome, CoreError> {
    let signal = Arc::new((Mutex::new((false, 0u8)), Condvar::new()));
    let signal_prog = Arc::clone(&signal);
    let signal_done = Arc::clone(&signal);

    let _ = op.SetProgress(&AsyncOperationProgressHandler::<
        DeploymentResult,
        DeploymentProgress,
    >::new(move |_op, progress| {
        let pct = progress.percentage.min(100) as u8;
        let (lock, cvar) = &*signal_prog;
        if let Ok(mut state) = lock.lock() {
            state.1 = pct;
            cvar.notify_all();
        }
        Ok(())
    }));

    let _ = op.SetCompleted(&AsyncOperationWithProgressCompletedHandler::<
        DeploymentResult,
        DeploymentProgress,
    >::new(move |_op, _status| {
        let (lock, cvar) = &*signal_done;
        if let Ok(mut state) = lock.lock() {
            state.0 = true;
            cvar.notify_all();
        }
        Ok(())
    }));

    let info: IAsyncInfo = op
        .cast()
        .map_err(|e| CoreError::Platform(format!("Cast to IAsyncInfo failed: {e}")))?;

    let (lock, cvar) = &*signal;
    let mut cancelled_sent = false;
    let mut last_pct = 0u8;
    loop {
        let (done, pct) = {
            let guard = lock
                .lock()
                .map_err(|_| CoreError::Platform("Condvar mutex poisoned".to_string()))?;
            if guard.0 {
                (true, guard.1)
            } else {
                let (next_guard, _) = cvar
                    .wait_timeout(guard, Duration::from_millis(100))
                    .map_err(|_| CoreError::Platform("Condvar wait poisoned".to_string()))?;
                (next_guard.0, next_guard.1)
            }
        };

        if pct != last_pct {
            last_pct = pct;
            on_progress(pct);
        }

        if done {
            break;
        }
        if !cancelled_sent && cancel.load(Ordering::Relaxed) {
            let _ = info.Cancel();
            cancelled_sent = true;
        }
    }

    let status = info
        .Status()
        .map_err(|e| CoreError::Platform(format!("IAsyncInfo::Status failed: {e}")))?;

    if status == AsyncStatus::Canceled {
        return Err(CoreError::Cancelled);
    }

    match op.GetResults() {
        Ok(res) => {
            let ext_hr = res.ExtendedErrorCode().ok().map(|hr| hr.0 as u32);
            let error_text = res
                .ErrorText()
                .ok()
                .map(|s| s.to_string())
                .unwrap_or_default();
            let activity_id = res.ActivityId().ok().map(format_guid);
            let failed = status == AsyncStatus::Error
                || ext_hr.map(|h| h != 0).unwrap_or(false);

            if failed {
                Ok(DeploymentOutcome::failed(
                    ext_hr.unwrap_or(0x80004005),
                    ext_hr,
                    error_text,
                )
                .with_activity_id(activity_id))
            } else {
                Ok(DeploymentOutcome::ok().with_activity_id(activity_id))
            }
        }
        Err(err) => Ok(DeploymentOutcome::failed(
            err.code().0 as u32,
            None,
            err.message(),
        )),
    }
}

fn format_guid(g: GUID) -> String {
    format!(
        "{{{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}}}",
        g.data1,
        g.data2,
        g.data3,
        g.data4[0],
        g.data4[1],
        g.data4[2],
        g.data4[3],
        g.data4[4],
        g.data4[5],
        g.data4[6],
        g.data4[7],
    )
}
