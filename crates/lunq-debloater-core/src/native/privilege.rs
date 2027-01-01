use std::ffi::c_void;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID};
use windows::Win32::Security::{
    AdjustTokenPrivileges, DuplicateTokenEx, ImpersonateLoggedOnUser, LookupPrivilegeValueW,
    RevertToSelf, SecurityImpersonation, TokenImpersonation, LUID_AND_ATTRIBUTES,
    SE_PRIVILEGE_ENABLED, TOKEN_ADJUST_PRIVILEGES, TOKEN_DUPLICATE, TOKEN_IMPERSONATE,
    TOKEN_PRIVILEGES, TOKEN_QUERY,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, StartServiceW,
    SC_MANAGER_CONNECT, SC_STATUS_PROCESS_INFO, SERVICE_QUERY_STATUS, SERVICE_START,
    SERVICE_STATUS_PROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
};

use crate::backend::PrivilegeProvider;
use crate::error::CoreError;
use crate::native::com_worker::ComWorker;
use crate::native::{from_wide_null, to_wide_null};

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0 .0.is_null() {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

struct ImpersonationGuard;

impl Drop for ImpersonationGuard {
    fn drop(&mut self) {
        let _ = unsafe { RevertToSelf() };
    }
}

/// Runs registry operations under a short RAII `TrustedInstaller` impersonation scope
/// on the dedicated COM MTA worker thread so impersonation NEVER leaks onto caller or
/// async pool threads and is guaranteed to revert before any WinRT call.
pub struct NativePrivilegeProvider {
    worker: Arc<ComWorker>,
}

impl NativePrivilegeProvider {
    pub fn new(worker: Arc<ComWorker>) -> Self {
        Self { worker }
    }
}

impl PrivilegeProvider for NativePrivilegeProvider {
    fn run_as_trusted_installer(
        &self,
        f: &mut dyn FnMut() -> Result<(), CoreError>,
    ) -> Result<(), CoreError> {
        // Send is upheld because we wait synchronously for the closure on ComWorker.
        struct SyncMut<'a>(&'a mut dyn FnMut() -> Result<(), CoreError>);
        unsafe impl Send for SyncMut<'_> {}

        let mut wrapper = SyncMut(f);
        self.worker.exec(move || {
            let wrapper_ref = &mut wrapper;
            enable_current_privilege("SeDebugPrivilege")?;
            let _ = enable_current_privilege("SeImpersonatePrivilege");

            // Step 1: Briefly impersonate SYSTEM via winlogon.exe to ensure TrustedInstaller is started.
            let winlogon_pid = find_process_pid("winlogon.exe").ok_or_else(|| {
                CoreError::TrustedInstallerUnavailable("winlogon.exe not found".to_string())
            })?;
            let ti_pid = {
                let _sys_guard = impersonate_process_token(winlogon_pid)?;
                ensure_trusted_installer_running()?
            };
            // _sys_guard dropped here -> RevertToSelf().

            // Step 2: Impersonate TrustedInstaller strictly for the duration of `f()`.
            let _ti_guard = impersonate_process_token(ti_pid)?;
            let res = (wrapper_ref.0)();
            drop(_ti_guard);
            res
        })?
    }
}

pub(crate) fn enable_privilege(priv_name: &str) -> Result<(), String> {
    let name_w = to_wide_null(priv_name);
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )
        .map_err(|e| format!("OpenProcessToken failed: {e}"))?;
        let token_guard = HandleGuard(token);

        let mut luid = LUID::default();
        LookupPrivilegeValueW(None, PCWSTR(name_w.as_ptr()), &mut luid)
            .map_err(|e| format!("LookupPrivilegeValueW({priv_name}) failed: {e}"))?;

        let tp = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };

        AdjustTokenPrivileges(token_guard.0, false, Some(&tp), 0, None, None)
            .map_err(|e| format!("AdjustTokenPrivileges({priv_name}) failed: {e}"))?;
    }
    Ok(())
}

fn enable_current_privilege(priv_name: &str) -> Result<(), CoreError> {
    enable_privilege(priv_name).map_err(CoreError::TrustedInstallerUnavailable)
}

fn find_process_pid(exe_name: &str) -> Option<u32> {
    let target = exe_name.to_ascii_lowercase();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let _snap_guard = HandleGuard(snapshot);

        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };

        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let name = from_wide_null(&entry.szExeFile);
                if name.to_ascii_lowercase() == target {
                    return Some(entry.th32ProcessID);
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
    }
    None
}

fn ensure_trusted_installer_running() -> Result<u32, CoreError> {
    let svc_name = to_wide_null("TrustedInstaller");
    unsafe {
        let scm = OpenSCManagerW(None, None, SC_MANAGER_CONNECT).map_err(|e| {
            CoreError::TrustedInstallerUnavailable(format!("OpenSCManagerW failed: {e}"))
        })?;
        let svc = OpenServiceW(
            scm,
            PCWSTR(svc_name.as_ptr()),
            SERVICE_QUERY_STATUS | SERVICE_START,
        )
        .map_err(|e| {
            let _ = CloseServiceHandle(scm);
            CoreError::TrustedInstallerUnavailable(format!(
                "OpenServiceW(TrustedInstaller) failed: {e}"
            ))
        })?;

        let mut status = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0u32;

        let mut started_attempted = false;
        for _ in 0..20 {
            let buf = std::slice::from_raw_parts_mut(
                &mut status as *mut _ as *mut u8,
                std::mem::size_of::<SERVICE_STATUS_PROCESS>(),
            );
            if QueryServiceStatusEx(svc, SC_STATUS_PROCESS_INFO, Some(buf), &mut needed).is_ok()
                && status.dwProcessId != 0
            {
                let _ = CloseServiceHandle(svc);
                let _ = CloseServiceHandle(scm);
                return Ok(status.dwProcessId);
            }

            if !started_attempted {
                let _ = StartServiceW(svc, None);
                started_attempted = true;
            }
            thread::sleep(Duration::from_millis(100));
        }

        let _ = CloseServiceHandle(svc);
        let _ = CloseServiceHandle(scm);
    }

    Err(CoreError::TrustedInstallerUnavailable(
        "Timed out waiting for TrustedInstaller service PID".to_string(),
    ))
}

fn impersonate_process_token(pid: u32) -> Result<ImpersonationGuard, CoreError> {
    unsafe {
        let proc_handle =
            OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).map_err(|e| {
                CoreError::TrustedInstallerUnavailable(format!("OpenProcess({pid}) failed: {e}"))
            })?;
        let proc_guard = HandleGuard(proc_handle);

        let mut token = HANDLE::default();
        OpenProcessToken(
            proc_guard.0,
            TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_IMPERSONATE,
            &mut token,
        )
        .map_err(|e| {
            CoreError::TrustedInstallerUnavailable(format!("OpenProcessToken({pid}) failed: {e}"))
        })?;
        let token_guard = HandleGuard(token);

        let mut dup_token = HANDLE::default();
        DuplicateTokenEx(
            token_guard.0,
            TOKEN_IMPERSONATE | TOKEN_QUERY | TOKEN_DUPLICATE,
            None,
            SecurityImpersonation,
            TokenImpersonation,
            &mut dup_token,
        )
        .map_err(|e| {
            CoreError::TrustedInstallerUnavailable(format!("DuplicateTokenEx failed: {e}"))
        })?;
        let dup_guard = HandleGuard(dup_token);

        let _ = std::ptr::null::<c_void>();
        ImpersonateLoggedOnUser(dup_guard.0).map_err(|e| {
            CoreError::TrustedInstallerUnavailable(format!("ImpersonateLoggedOnUser failed: {e}"))
        })?;

        Ok(ImpersonationGuard)
    }
}
