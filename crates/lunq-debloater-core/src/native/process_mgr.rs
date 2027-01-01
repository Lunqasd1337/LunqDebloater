use windows::core::PWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    GetCurrentProcessId, OpenProcess, QueryFullProcessImageNameW, TerminateProcess,
    PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
};

use crate::backend::ProcessBackend;
use crate::error::CoreError;
use crate::native::from_wide_null;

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

        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map_err(|e| {
                CoreError::Platform(format!("CreateToolhelp32Snapshot failed: {e}"))
            })?;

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
                            if image_path.to_ascii_lowercase().starts_with(&prefix)
                                && terminate_pid(pid)
                            {
                                terminated.push(pid);
                            }
                        }
                    }

                    if Process32NextW(snapshot, &mut entry).is_err() {
                        break;
                    }
                }
            }

            let _ = CloseHandle(snapshot);
        }

        Ok(terminated)
    }
}

fn query_image_path(pid: u32) -> Option<String> {
    unsafe {
        let handle: HANDLE = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        ok.then(|| from_wide_null(&buf[..len as usize]))
    }
}

fn terminate_pid(pid: u32) -> bool {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_TERMINATE, false, pid) else {
            return false;
        };
        let ok = TerminateProcess(handle, 1).is_ok();
        let _ = CloseHandle(handle);
        ok
    }
}
