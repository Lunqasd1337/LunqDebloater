use std::ffi::c_void;

use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};

use crate::backend::DismBackend;
use crate::error::CoreError;
use crate::native::to_wide_null;

const DISM_LOG_ERRORS_WARNINGS: i32 = 1;
const DISM_ONLINE_IMAGE: &str = "DISM_{53BFAE52-B167-4E2F-A258-0A37B57FF845}";

#[repr(C)]
struct DismAppxPackage {
    package_name: *const u16,
    display_name: *const u16,
    publisher_id: *const u16,
    major_version: u32,
    minor_version: u32,
    build: u32,
    revision: u32,
    architecture: u32,
    resource_id: *const u16,
    install_location: *const u16,
    regions: *const u16,
}

type DismInitializeFn = unsafe extern "system" fn(
    log_level: i32,
    log_file_path: *const u16,
    scratch_dir: *const u16,
) -> i32;
type DismShutdownFn = unsafe extern "system" fn() -> i32;
type DismOpenSessionFn = unsafe extern "system" fn(
    image_path: *const u16,
    windows_dir: *const u16,
    system_drive: *const u16,
    session: *mut u32,
) -> i32;
type DismCloseSessionFn = unsafe extern "system" fn(session: u32) -> i32;
type DismGetProvisionedAppxPackagesFn = unsafe extern "system" fn(
    session: u32,
    packages: *mut *mut DismAppxPackage,
    count: *mut u32,
) -> i32;
type DismRemoveProvisionedAppxPackageFn =
    unsafe extern "system" fn(session: u32, package_name: *const u16) -> i32;
type DismDeleteFn = unsafe extern "system" fn(dism_structure: *mut c_void) -> i32;

struct DismApi {
    module: HMODULE,
    initialize: DismInitializeFn,
    shutdown: DismShutdownFn,
    open_session: DismOpenSessionFn,
    close_session: DismCloseSessionFn,
    get_provisioned: DismGetProvisionedAppxPackagesFn,
    remove_provisioned: DismRemoveProvisionedAppxPackageFn,
    delete: DismDeleteFn,
}

impl DismApi {
    fn load() -> Result<Self, CoreError> {
        let dll = to_wide_null("dismapi.dll");
        let module =
            unsafe { LoadLibraryW(PCWSTR(dll.as_ptr())) }.map_err(|e| CoreError::DismError {
                hresult: e.code().0 as u32,
                message: format!("Failed to load dismapi.dll: {e}"),
            })?;

        unsafe fn load_sym<T: Copy>(h: HMODULE, name: &[u8]) -> Result<T, CoreError> {
            let proc =
                GetProcAddress(h, PCSTR(name.as_ptr())).ok_or_else(|| CoreError::DismError {
                    hresult: 0x8007007F,
                    message: format!(
                        "Missing dismapi.dll export: {}",
                        String::from_utf8_lossy(&name[..name.len().saturating_sub(1)])
                    ),
                })?;
            Ok(std::mem::transmute_copy::<*const c_void, T>(
                &(proc as *const c_void),
            ))
        }

        unsafe {
            let initialize: DismInitializeFn = load_sym(module, b"DismInitialize\0")?;
            let shutdown: DismShutdownFn = load_sym(module, b"DismShutdown\0")?;
            let open_session: DismOpenSessionFn = load_sym(module, b"DismOpenSession\0")?;
            let close_session: DismCloseSessionFn = load_sym(module, b"DismCloseSession\0")?;
            let get_provisioned: DismGetProvisionedAppxPackagesFn =
                load_sym(module, b"DismGetProvisionedAppxPackages\0")?;
            let remove_provisioned: DismRemoveProvisionedAppxPackageFn =
                load_sym(module, b"DismRemoveProvisionedAppxPackage\0")?;
            let delete: DismDeleteFn = load_sym(module, b"DismDelete\0")?;

            let hr = initialize(DISM_LOG_ERRORS_WARNINGS, std::ptr::null(), std::ptr::null());
            if hr < 0 {
                let _ = FreeLibrary(module);
                return Err(CoreError::DismError {
                    hresult: hr as u32,
                    message: "DismInitialize failed".to_string(),
                });
            }

            Ok(Self {
                module,
                initialize,
                shutdown,
                open_session,
                close_session,
                get_provisioned,
                remove_provisioned,
                delete,
            })
        }
    }

    fn open_online_session(&self) -> Result<DismSession<'_>, CoreError> {
        let _ = self.initialize;
        let online_w = to_wide_null(DISM_ONLINE_IMAGE);
        let mut session_id = 0u32;
        let hr = unsafe {
            (self.open_session)(
                online_w.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                &mut session_id,
            )
        };
        if hr < 0 {
            return Err(CoreError::DismError {
                hresult: hr as u32,
                message: "DismOpenSession(DISM_ONLINE_IMAGE) failed".to_string(),
            });
        }
        Ok(DismSession {
            api: self,
            id: session_id,
        })
    }
}

impl Drop for DismApi {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.shutdown)();
            if !self.module.is_invalid() {
                let _ = FreeLibrary(self.module);
            }
        }
    }
}

struct DismSession<'a> {
    api: &'a DismApi,
    id: u32,
}

impl Drop for DismSession<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.api.close_session)(self.id);
        }
    }
}

/// Lazy `dismapi.dll` backend. Does not load `dismapi.dll` until a fallback call is actually needed.
pub struct NativeDismBackend;

impl NativeDismBackend {
    pub fn new() -> Self {
        Self
    }
}

impl Default for NativeDismBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl DismBackend for NativeDismBackend {
    fn find_provisioned_name(&self, family_name: &str) -> Result<Option<String>, CoreError> {
        let api = DismApi::load()?;
        let session = api.open_online_session()?;

        let mut pkg_ptr: *mut DismAppxPackage = std::ptr::null_mut();
        let mut count = 0u32;
        let hr = unsafe { (api.get_provisioned)(session.id, &mut pkg_ptr, &mut count) };
        if hr < 0 {
            return Err(CoreError::DismError {
                hresult: hr as u32,
                message: "DismGetProvisionedAppxPackages failed".to_string(),
            });
        }

        let target_prefix = family_name
            .split('_')
            .next()
            .unwrap_or(family_name)
            .to_ascii_lowercase();
        let target_pub = family_name
            .split('_')
            .nth(1)
            .map(|s| s.to_ascii_lowercase());

        let mut found = None;
        if !pkg_ptr.is_null() && count > 0 {
            unsafe {
                let slice = std::slice::from_raw_parts(pkg_ptr, count as usize);
                for pkg in slice {
                    let pkg_name = ptr_to_string(pkg.package_name);
                    let display_name = ptr_to_string(pkg.display_name);
                    let pub_id = ptr_to_string(pkg.publisher_id);

                    let name_matches = display_name.eq_ignore_ascii_case(&target_prefix)
                        || pkg_name
                            .to_ascii_lowercase()
                            .starts_with(&format!("{target_prefix}_"));
                    let pub_matches = target_pub
                        .as_deref()
                        .map(|tp| pub_id.eq_ignore_ascii_case(tp))
                        .unwrap_or(true);

                    if name_matches && pub_matches {
                        found = Some(pkg_name);
                        break;
                    }
                }
                let _ = (api.delete)(pkg_ptr as *mut c_void);
            }
        }

        Ok(found)
    }

    fn remove_provisioned_package(&self, package_name: &str) -> Result<(), CoreError> {
        let api = DismApi::load()?;
        let session = api.open_online_session()?;
        let pkg_w = to_wide_null(package_name);
        let hr = unsafe { (api.remove_provisioned)(session.id, pkg_w.as_ptr()) };
        if hr < 0 {
            Err(CoreError::DismError {
                hresult: hr as u32,
                message: format!("DismRemoveProvisionedAppxPackage({package_name}) failed"),
            })
        } else {
            Ok(())
        }
    }
}

unsafe fn ptr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while *ptr.add(len) != 0 {
        len += 1;
    }
    let slice = std::slice::from_raw_parts(ptr, len);
    String::from_utf16_lossy(slice)
}
