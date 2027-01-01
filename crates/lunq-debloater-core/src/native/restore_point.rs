use std::ffi::c_void;

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::backend::RestorePointBackend;
use crate::model::RestorePointStatus;
use crate::native::to_wide_null;

const BEGIN_SYSTEM_CHANGE: u32 = 100;
const APPLICATION_UNINSTALL: u32 = 1;
const MAX_DESC_W: usize = 256;
const ERROR_SERVICE_DISABLED: u32 = 1058;

#[repr(C, packed(1))]
struct RestorePointInfoW {
    dw_event_type: u32,
    dw_restore_pt_type: u32,
    ll_sequence_number: i64,
    sz_description: [u16; MAX_DESC_W],
}

#[repr(C, packed(1))]
struct StateMgrStatus {
    n_status: u32,
    ll_sequence_number: i64,
}

type SrSetRestorePointWFn = unsafe extern "system" fn(
    p_restore_pt_spec: *const RestorePointInfoW,
    p_smgr_status: *mut StateMgrStatus,
) -> i32;

struct ModuleGuard(HMODULE);

impl Drop for ModuleGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { FreeLibrary(self.0) };
        }
    }
}

/// Native Windows System Restore Point backend using `srclient.dll` (`SRSetRestorePointW`).
/// Does not depend on PowerShell or deprecated WMIC.
pub struct NativeRestorePointBackend;

impl NativeRestorePointBackend {
    pub fn new() -> Self {
        Self
    }
}

impl Default for NativeRestorePointBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl RestorePointBackend for NativeRestorePointBackend {
    fn create_restore_point(&self, description: &str) -> RestorePointStatus {
        let dll = to_wide_null("srclient.dll");
        let hmod = match unsafe { LoadLibraryW(PCWSTR(dll.as_ptr())) } {
            Ok(h) => ModuleGuard(h),
            Err(err) => {
                return RestorePointStatus::Failed(format!("Failed to load srclient.dll: {err}"));
            }
        };

        let proc =
            unsafe { GetProcAddress(hmod.0, PCSTR(c"SRSetRestorePointW".as_ptr().cast::<u8>())) };
        let Some(func_ptr) = proc else {
            return RestorePointStatus::Failed(
                "SRSetRestorePointW export not found in srclient.dll".to_string(),
            );
        };

        let sr_set: SrSetRestorePointWFn = unsafe {
            std::mem::transmute::<*const c_void, SrSetRestorePointWFn>(func_ptr as *const c_void)
        };

        let mut desc_buf = [0u16; MAX_DESC_W];
        let desc_w = to_wide_null(description);
        let copy_len = desc_w.len().min(MAX_DESC_W - 1);
        desc_buf[..copy_len].copy_from_slice(&desc_w[..copy_len]);

        let info = RestorePointInfoW {
            dw_event_type: BEGIN_SYSTEM_CHANGE,
            dw_restore_pt_type: APPLICATION_UNINSTALL,
            ll_sequence_number: 0,
            sz_description: desc_buf,
        };

        let mut status = StateMgrStatus {
            n_status: 0,
            ll_sequence_number: 0,
        };

        let ok = unsafe { sr_set(&info, &mut status) };
        let n_status = status.n_status;
        let sequence_number = status.ll_sequence_number;
        if ok != 0 && n_status == 0 {
            RestorePointStatus::Created { sequence_number }
        } else if n_status == ERROR_SERVICE_DISABLED {
            RestorePointStatus::DisabledBySystem
        } else {
            RestorePointStatus::Failed(format!(
                "SRSetRestorePointW returned {ok}, nStatus={n_status}"
            ))
        }
    }
}
