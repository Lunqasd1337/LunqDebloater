pub mod com_worker;
pub mod dism_ffi;
pub mod event_log;
pub mod manifest_meta;
pub mod onedrive;
pub mod preflight;
pub mod privilege;
pub mod process_mgr;
pub mod registry_store;
pub mod restore_point;
pub mod winrt_pm;

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::sync::Arc;

use crate::backend::BackendSet;
use crate::error::CoreError;

/// Encodes a Rust string slice as a null-terminated UTF-16 vector for Win32 APIs.
pub(crate) fn to_wide_null(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Converts a null-terminated UTF-16 buffer into a Rust `String`.
pub(crate) fn from_wide_null(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Builds the default production `BackendSet` wired to native Windows APIs
/// sharing a single dedicated COM MTA worker thread.
pub fn build_native_backends() -> Result<BackendSet, CoreError> {
    let worker = Arc::new(com_worker::ComWorker::new()?);
    Ok(BackendSet {
        packages: Arc::new(winrt_pm::NativePackageBackend::new(Arc::clone(&worker))),
        dism: Arc::new(dism_ffi::NativeDismBackend::new()),
        registry: Arc::new(registry_store::NativeRegistryBackend::new()),
        privileges: Arc::new(privilege::NativePrivilegeProvider::new(Arc::clone(&worker))),
        processes: Arc::new(process_mgr::NativeProcessBackend::new()),
        event_log: Arc::new(event_log::NativeEventLogBackend::new()),
        restore_point: Arc::new(restore_point::NativeRestorePointBackend::new()),
        preflight: Arc::new(preflight::NativePreflightBackend::new()),
        metadata: Arc::new(manifest_meta::NativeMetadataBackend::new()),
        onedrive: Arc::new(onedrive::NativeOneDriveBackend::new()),
    })
}
