use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
    PROCESS_TERMINATE,
};

use crate::backend::OneDriveBackend;
use crate::error::CoreError;
use crate::native::from_wide_null;
use crate::onedrive::OneDriveStatus;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const PROCESS_EXIT_WAIT_BUDGET: Duration = Duration::from_secs(3);
const SETUP_POLL_INTERVAL: Duration = Duration::from_millis(150);

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0 .0.is_null() {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

/// Native Windows OneDrive detector, process stopper, and `OneDriveSetup.exe` runner.
pub struct NativeOneDriveBackend;

impl NativeOneDriveBackend {
    pub fn new() -> Self {
        Self
    }
}

impl Default for NativeOneDriveBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl OneDriveBackend for NativeOneDriveBackend {
    fn detect_status(&self) -> OneDriveStatus {
        let setup_exe_path = find_setup_exe();
        let install_paths = find_install_paths();
        let running_pids = find_onedrive_pids();

        OneDriveStatus {
            installed: !install_paths.is_empty(),
            setup_exe_path,
            install_paths,
            running_pids,
            policy_disabled: false,
        }
    }

    fn terminate_onedrive(&self) -> Result<Vec<u32>, CoreError> {
        let pids = find_onedrive_pids();
        let mut terminated = Vec::new();
        let mut wait_handles: Vec<HandleGuard> = Vec::new();

        for pid in pids {
            if let Some(wait_handle) = terminate_pid(pid) {
                terminated.push(pid);
                if let Some(guard) = wait_handle {
                    wait_handles.push(guard);
                }
            }
        }

        if !wait_handles.is_empty() {
            let deadline = Instant::now() + PROCESS_EXIT_WAIT_BUDGET;
            for guard in &wait_handles {
                let remaining = deadline.saturating_duration_since(Instant::now());
                let timeout_ms = remaining.as_millis().min(u32::MAX as u128) as u32;
                if timeout_ms == 0 {
                    break;
                }
                let _ = unsafe { WaitForSingleObject(guard.0, timeout_ms) };
            }
        }

        Ok(terminated)
    }

    fn run_setup(
        &self,
        setup_exe: &str,
        args: &[&str],
        timeout: Duration,
        cancel: &AtomicBool,
    ) -> Result<i32, CoreError> {
        if cancel.load(Ordering::Relaxed) {
            return Err(CoreError::Cancelled);
        }

        let mut child = Command::new(setup_exe)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| CoreError::Platform(format!("Failed to launch '{setup_exe}': {e}")))?;

        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = child.try_wait().map_err(|e| {
                CoreError::Platform(format!("Failed while waiting for '{setup_exe}': {e}"))
            })? {
                return Ok(status.code().unwrap_or(-1));
            }

            if cancel.load(Ordering::Relaxed) {
                let _ = child.kill();
                let _ = child.wait();
                return Err(CoreError::Cancelled);
            }

            if Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                return Err(CoreError::Platform(format!(
                    "Timed out after {}s waiting for '{setup_exe}'",
                    timeout.as_secs()
                )));
            }

            thread::sleep(SETUP_POLL_INTERVAL);
        }
    }
}

fn find_setup_exe() -> Option<String> {
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let candidates = [
        PathBuf::from(&system_root)
            .join("System32")
            .join("OneDriveSetup.exe"),
        PathBuf::from(&system_root)
            .join("SysWOW64")
            .join("OneDriveSetup.exe"),
    ];

    candidates
        .into_iter()
        .find(|p| p.is_file())
        .map(|p| p.to_string_lossy().into_owned())
}

fn find_install_paths() -> Vec<String> {
    let mut candidates = Vec::new();
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        candidates.push(
            PathBuf::from(local_app_data)
                .join("Microsoft")
                .join("OneDrive")
                .join("OneDrive.exe"),
        );
    }
    if let Ok(pf) = std::env::var("ProgramFiles") {
        candidates.push(
            PathBuf::from(pf)
                .join("Microsoft OneDrive")
                .join("OneDrive.exe"),
        );
    }
    if let Ok(pf86) = std::env::var("ProgramFiles(x86)") {
        candidates.push(
            PathBuf::from(pf86)
                .join("Microsoft OneDrive")
                .join("OneDrive.exe"),
        );
    }

    let mut found = Vec::new();
    for path in candidates {
        if path.is_file() {
            let s = path.to_string_lossy().into_owned();
            if !found.iter().any(|p: &String| p.eq_ignore_ascii_case(&s)) {
                found.push(s);
            }
        }
    }
    found
}

fn find_onedrive_pids() -> Vec<u32> {
    let current_pid = unsafe { GetCurrentProcessId() };
    let mut pids = Vec::new();

    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return pids;
        };
        let _snap_guard = HandleGuard(snapshot);

        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };

        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let pid = entry.th32ProcessID;
                if pid != 0 && pid != 4 && pid != current_pid {
                    let exe_name = from_wide_null(&entry.szExeFile);
                    if exe_name.eq_ignore_ascii_case("onedrive.exe") {
                        pids.push(pid);
                    }
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
    }

    pids
}

fn terminate_pid(pid: u32) -> Option<Option<HandleGuard>> {
    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, false, pid) {
            let guard = HandleGuard(handle);
            if TerminateProcess(guard.0, 1).is_ok() {
                return Some(Some(guard));
            }
            return None;
        }

        let handle = OpenProcess(PROCESS_TERMINATE, false, pid).ok()?;
        let guard = HandleGuard(handle);
        TerminateProcess(guard.0, 1).is_ok().then_some(None)
    }
}
