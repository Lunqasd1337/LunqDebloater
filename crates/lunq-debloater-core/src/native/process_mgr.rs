use std::time::{Duration, Instant};

use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
    WaitForSingleObject, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
};

use crate::backend::ProcessBackend;
use crate::error::CoreError;
use crate::native::from_wide_null;

const PROCESS_EXIT_WAIT_BUDGET: Duration = Duration::from_secs(3);

struct HandleGuard(HANDLE);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() && !self.0 .0.is_null() {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}

pub struct NativeProcessBackend;

impl NativeProcessBackend {
    pub fn new() -> Self {
        Self
    }
}

impl Default for NativeProcessBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl ProcessBackend for NativeProcessBackend {
    fn terminate_processes_in_dir(&self, dir_path: &str) -> Result<Vec<u32>, CoreError> {
        let mut prefix = dir_path.trim().to_ascii_lowercase();
        if prefix.is_empty() {
            return Ok(Vec::new());
        }
        if !prefix.ends_with('\\') {
            prefix.push('\\');
        }

        let current_pid = unsafe { GetCurrentProcessId() };
        let mut terminated = Vec::new();
        let mut wait_handles: Vec<HandleGuard> = Vec::new();

        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map_err(|e| {
                CoreError::Platform(format!("CreateToolhelp32Snapshot failed: {e}"))
            })?;
            let _snap_guard = HandleGuard(snapshot);

            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };

            if Process32FirstW(snapshot, &mut entry).is_ok() {
                loop {
                    let pid = entry.th32ProcessID;
                    // Never terminate System Idle (0), System (4), or ourselves.
                    if pid != 0 && pid != 4 && pid != current_pid {
                        if let Some(image_path) = query_image_path(pid) {
                            if image_path.to_ascii_lowercase().starts_with(&prefix) {
                                if let Some(wait_handle) = terminate_pid(pid) {
                                    terminated.push(pid);
                                    if let Some(guard) = wait_handle {
                                        wait_handles.push(guard);
                                    }
                                }
                            }
                        }
                    }

                    if Process32NextW(snapshot, &mut entry).is_err() {
                        break;
                    }
                }
            }
        }

        // Wait for terminated processes to actually exit and release file handles inside
        // the package directory before WinRT RemovePackageWithOptionsAsync runs.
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
}

fn query_image_path(pid: u32) -> Option<String> {
    unsafe {
        let handle: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let _guard = HandleGuard(handle);
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        ok.then(|| from_wide_null(&buf[..len as usize]))
    }
}

/// Terminates `pid` and returns `Some(Some(handle))` when the caller can wait on process exit,
/// `Some(None)` if terminated without `SYNCHRONIZE` access, or `None` if termination failed.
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
