use std::ffi::c_void;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Security::{GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY};
use windows::Win32::System::Registry::{
    RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_LOCAL_MACHINE, KEY_READ, REG_SZ,
};
use windows::Win32::System::Services::{
    CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatusEx, SC_MANAGER_CONNECT,
    SC_STATUS_PROCESS_INFO, SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS_PROCESS,
};
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::backend::PreflightBackend;
use crate::model::EnvironmentCheck;
use crate::native::{from_wide_null, to_wide_null};

pub struct NativePreflightBackend;

impl NativePreflightBackend {
    pub fn new() -> Self {
        Self
    }
}

impl Default for NativePreflightBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl PreflightBackend for NativePreflightBackend {
    fn check_environment(&self) -> EnvironmentCheck {
        let is_elevated = is_process_elevated();
        let windows_build = read_hklm_string(
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "CurrentBuildNumber",
        )
        .and_then(|s| s.trim().parse::<u32>().ok())
        .unwrap_or(0);

        let windows_edition = read_hklm_string(
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion",
            "EditionID",
        )
        .unwrap_or_else(|| "Unknown".to_string());

        let edition_lower = windows_edition.to_ascii_lowercase();
        let is_enterprise_or_edu = edition_lower.contains("enterprise")
            || edition_lower.contains("education")
            || edition_lower.contains("iotenterprise")
            || edition_lower.contains("server");
        let supports_store_removal_policy = windows_build >= 26100 && is_enterprise_or_edu;

        let appxsvc_running = query_service_running("AppXSvc").unwrap_or(false);
        let state_repository_running = query_service_running("StateRepository").unwrap_or(false);
        let trusted_installer_available = query_service_exists("TrustedInstaller");

        EnvironmentCheck {
            is_elevated,
            can_impersonate_trusted_installer: is_elevated && trusted_installer_available,
            windows_build,
            windows_edition,
            supports_store_removal_policy,
            appxsvc_running,
            state_repository_running,
            trusted_installer_available,
        }
    }
}

pub fn is_process_elevated() -> bool {
    unsafe {
        let mut token = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token).is_err() {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION::default();
        let mut return_len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            Some(&mut elevation as *mut _ as *mut c_void),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut return_len,
        )
        .is_ok();
        let _ = CloseHandle(token);
        ok && elevation.TokenIsElevated != 0
    }
}

fn read_hklm_string(subkey: &str, value_name: &str) -> Option<String> {
    let subkey_w = to_wide_null(subkey);
    let value_w = to_wide_null(value_name);
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(subkey_w.as_ptr()),
            0,
            KEY_READ,
            &mut hkey,
        )
        .is_err()
        {
            return None;
        }

        let mut data_type = REG_SZ;
        let mut byte_len = 0u32;
        let query_size = RegQueryValueExW(
            hkey,
            PCWSTR(value_w.as_ptr()),
            None,
            Some(&mut data_type),
            None,
            Some(&mut byte_len),
        );
        if query_size.is_err() || byte_len == 0 {
            let _ = RegCloseKey(hkey);
            return None;
        }

        let mut buf = vec![0u16; (byte_len as usize).div_ceil(2)];
        let query_data = RegQueryValueExW(
            hkey,
            PCWSTR(value_w.as_ptr()),
            None,
            Some(&mut data_type),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut byte_len),
        );
        let _ = RegCloseKey(hkey);
        if query_data.is_err() {
            return None;
        }
        Some(from_wide_null(&buf))
    }
}

fn query_service_running(name: &str) -> Option<bool> {
    let name_w = to_wide_null(name);
    unsafe {
        let scm = OpenSCManagerW(None, None, SC_MANAGER_CONNECT).ok()?;
        let svc = match OpenServiceW(scm, PCWSTR(name_w.as_ptr()), SERVICE_QUERY_STATUS) {
            Ok(s) => s,
            Err(_) => {
                let _ = CloseServiceHandle(scm);
                return None;
            }
        };

        let mut status = SERVICE_STATUS_PROCESS::default();
        let mut needed = 0u32;
        let ok = QueryServiceStatusEx(
            svc,
            SC_STATUS_PROCESS_INFO,
            Some(std::slice::from_raw_parts_mut(
                &mut status as *mut _ as *mut u8,
                std::mem::size_of::<SERVICE_STATUS_PROCESS>(),
            )),
            &mut needed,
        )
        .is_ok();

        let _ = CloseServiceHandle(svc);
        let _ = CloseServiceHandle(scm);
        ok.then_some(status.dwCurrentState == SERVICE_RUNNING)
    }
}

fn query_service_exists(name: &str) -> bool {
    query_service_running(name).is_some()
}
