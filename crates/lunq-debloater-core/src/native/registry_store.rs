use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::ERROR_NO_MORE_ITEMS;
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegEnumKeyExW, RegLoadKeyW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, RegUnLoadKeyW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, KEY_WRITE, REG_DWORD, REG_MULTI_SZ, REG_OPTION_NON_VOLATILE,
    REG_SZ,
};

use crate::backend::RegistryBackend;
use crate::error::CoreError;
use crate::model::RegistryRoot;
use crate::native::privilege::enable_privilege;
use crate::native::{from_wide_null, to_wide_null};

const DEFAULT_USER_MOUNT_KEY: &str = "LunqDebloaterDefaultUser";

pub const DEPROVISIONED_ROOT: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\Deprovisioned";
pub const END_OF_LIFE_ROOT: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\EndOfLife";
const PROFILE_LIST_ROOT: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList";

struct HKeyGuard(HKEY);

impl Drop for HKeyGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { RegCloseKey(self.0) };
        }
    }
}

pub struct NativeRegistryBackend;

impl NativeRegistryBackend {
    pub fn new() -> Self {
        Self
    }
}

impl Default for NativeRegistryBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl RegistryBackend for NativeRegistryBackend {
    fn list_user_sids(&self) -> Result<Vec<String>, CoreError> {
        let mut sids = vec!["S-1-5-18".to_string()];
        let subkey_w = to_wide_null(PROFILE_LIST_ROOT);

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
                return Ok(sids);
            }
            let _guard = HKeyGuard(hkey);

            let mut index = 0u32;
            loop {
                let mut name_buf = vec![0u16; 256];
                let mut name_len = name_buf.len() as u32;
                let status = RegEnumKeyExW(
                    hkey,
                    index,
                    PWSTR(name_buf.as_mut_ptr()),
                    &mut name_len,
                    None,
                    PWSTR::null(),
                    None,
                    None,
                );
                if status == ERROR_NO_MORE_ITEMS {
                    break;
                }
                if status.is_ok() {
                    let sid = from_wide_null(&name_buf[..name_len as usize]);
                    if sid.starts_with("S-1-5-21-") && !sids.contains(&sid) {
                        sids.push(sid);
                    }
                }
                index += 1;
            }
        }

        Ok(sids)
    }

    fn mark_deprovisioned(&self, family_name: &str) -> Result<String, CoreError> {
        let path = format!(r"{DEPROVISIONED_ROOT}\{family_name}");
        create_key(HKEY_LOCAL_MACHINE, &path)?;
        Ok(path)
    }

    fn mark_end_of_life(&self, sid: &str, full_name: &str) -> Result<String, CoreError> {
        let path = format!(r"{END_OF_LIFE_ROOT}\{sid}\{full_name}");
        create_key(HKEY_LOCAL_MACHINE, &path)?;
        Ok(path)
    }

    fn delete_key_tree(&self, hklm_subkey: &str) -> Result<(), CoreError> {
        let subkey_w = to_wide_null(hklm_subkey);
        let status = unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, PCWSTR(subkey_w.as_ptr())) };
        // Ignore FILE_NOT_FOUND (2) so restore stays idempotent.
        if status.is_ok() || status.0 == 2 {
            Ok(())
        } else {
            Err(CoreError::RegistryError {
                path: hklm_subkey.to_string(),
                message: format!("RegDeleteTreeW failed with Win32 code {}", status.0),
            })
        }
    }

    fn read_dword(
        &self,
        root: RegistryRoot,
        subkey: &str,
        value_name: &str,
    ) -> Result<Option<u32>, CoreError> {
        let hive = to_hkey(root);
        let subkey_w = to_wide_null(subkey);
        let value_w = to_wide_null(value_name);
        unsafe {
            let mut hkey = HKEY::default();
            let open = RegOpenKeyExW(hive, PCWSTR(subkey_w.as_ptr()), 0, KEY_READ, &mut hkey);
            if open.0 == 2 || open.0 == 3 {
                return Ok(None);
            }
            if open.is_err() {
                return Err(CoreError::RegistryError {
                    path: subkey.to_string(),
                    message: format!("RegOpenKeyExW failed with Win32 code {}", open.0),
                });
            }
            let _guard = HKeyGuard(hkey);

            let mut data_type = REG_DWORD;
            let mut data = 0u32;
            let mut byte_len = std::mem::size_of::<u32>() as u32;
            let status = RegQueryValueExW(
                hkey,
                PCWSTR(value_w.as_ptr()),
                None,
                Some(&mut data_type),
                Some(&mut data as *mut u32 as *mut u8),
                Some(&mut byte_len),
            );
            if status.0 == 2 || status.0 == 3 {
                return Ok(None);
            }
            if status.is_err() {
                return Err(CoreError::RegistryError {
                    path: format!(r"{subkey}\{value_name}"),
                    message: format!("RegQueryValueExW(DWORD) failed with Win32 code {}", status.0),
                });
            }
            if data_type != REG_DWORD || byte_len != std::mem::size_of::<u32>() as u32 {
                return Ok(None);
            }
            Ok(Some(data))
        }
    }

    fn write_dword(
        &self,
        root: RegistryRoot,
        subkey: &str,
        value_name: &str,
        data: u32,
    ) -> Result<(), CoreError> {
        let hive = to_hkey(root);
        let key = create_key(hive, subkey)?;
        let value_w = to_wide_null(value_name);
        let bytes = data.to_le_bytes();
        let status = unsafe {
            RegSetValueExW(
                key.0,
                PCWSTR(value_w.as_ptr()),
                0,
                REG_DWORD,
                Some(&bytes),
            )
        };
        if status.is_ok() {
            Ok(())
        } else {
            Err(CoreError::RegistryError {
                path: format!(r"{subkey}\{value_name}"),
                message: format!("RegSetValueExW(DWORD) failed with Win32 code {}", status.0),
            })
        }
    }

    fn write_string(
        &self,
        root: RegistryRoot,
        subkey: &str,
        value_name: &str,
        data: &str,
    ) -> Result<(), CoreError> {
        let hive = to_hkey(root);
        let key = create_key(hive, subkey)?;
        let value_w = to_wide_null(value_name);
        let data_w = to_wide_null(data);
        let byte_slice =
            unsafe { std::slice::from_raw_parts(data_w.as_ptr() as *const u8, data_w.len() * 2) };
        let status = unsafe {
            RegSetValueExW(
                key.0,
                PCWSTR(value_w.as_ptr()),
                0,
                REG_SZ,
                Some(byte_slice),
            )
        };
        if status.is_ok() {
            Ok(())
        } else {
            Err(CoreError::RegistryError {
                path: format!(r"{subkey}\{value_name}"),
                message: format!("RegSetValueExW(SZ) failed with Win32 code {}", status.0),
            })
        }
    }

    fn write_multi_sz(
        &self,
        root: RegistryRoot,
        subkey: &str,
        value_name: &str,
        items: &[String],
    ) -> Result<(), CoreError> {
        let hive = to_hkey(root);
        let key = create_key(hive, subkey)?;
        let value_w = to_wide_null(value_name);

        let mut wide: Vec<u16> = Vec::new();
        if items.is_empty() {
            wide.extend_from_slice(&[0, 0]);
        } else {
            for item in items {
                wide.extend_from_slice(&to_wide_null(item));
            }
            wide.push(0);
        }

        let byte_slice =
            unsafe { std::slice::from_raw_parts(wide.as_ptr() as *const u8, wide.len() * 2) };
        let status = unsafe {
            RegSetValueExW(
                key.0,
                PCWSTR(value_w.as_ptr()),
                0,
                REG_MULTI_SZ,
                Some(byte_slice),
            )
        };
        if status.is_ok() {
            Ok(())
        } else {
            Err(CoreError::RegistryError {
                path: format!(r"{subkey}\{value_name}"),
                message: format!(
                    "RegSetValueExW(MULTI_SZ) failed with Win32 code {}",
                    status.0
                ),
            })
        }
    }

    fn delete_value(
        &self,
        root: RegistryRoot,
        subkey: &str,
        value_name: &str,
    ) -> Result<(), CoreError> {
        let hive = to_hkey(root);
        let subkey_w = to_wide_null(subkey);
        let value_w = to_wide_null(value_name);
        unsafe {
            let mut hkey = HKEY::default();
            let open = RegOpenKeyExW(hive, PCWSTR(subkey_w.as_ptr()), 0, KEY_WRITE, &mut hkey);
            if open.0 == 2 {
                return Ok(());
            }
            if open.is_err() {
                return Err(CoreError::RegistryError {
                    path: subkey.to_string(),
                    message: format!("RegOpenKeyExW failed with Win32 code {}", open.0),
                });
            }
            let _guard = HKeyGuard(hkey);
            let del = RegDeleteValueW(hkey, PCWSTR(value_w.as_ptr()));
            if del.is_ok() || del.0 == 2 {
                Ok(())
            } else {
                Err(CoreError::RegistryError {
                    path: format!(r"{subkey}\{value_name}"),
                    message: format!("RegDeleteValueW failed with Win32 code {}", del.0),
                })
            }
        }
    }

    fn with_default_user_hive(
        &self,
        f: &mut dyn FnMut(&str) -> Result<(), CoreError>,
    ) -> Result<(), CoreError> {
        let system_drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_string());
        let hive_path = format!(r"{system_drive}\Users\Default\NTUSER.DAT");

        enable_privilege("SeBackupPrivilege").map_err(|msg| CoreError::RegistryError {
            path: hive_path.clone(),
            message: format!("SeBackupPrivilege required: {msg}"),
        })?;
        enable_privilege("SeRestorePrivilege").map_err(|msg| CoreError::RegistryError {
            path: hive_path.clone(),
            message: format!("SeRestorePrivilege required: {msg}"),
        })?;

        let mount_w = to_wide_null(DEFAULT_USER_MOUNT_KEY);
        let hive_w = to_wide_null(&hive_path);

        let load_status = unsafe {
            RegLoadKeyW(
                HKEY_LOCAL_MACHINE,
                PCWSTR(mount_w.as_ptr()),
                PCWSTR(hive_w.as_ptr()),
            )
        };
        if load_status.is_err() {
            return Err(CoreError::RegistryError {
                path: hive_path,
                message: format!("RegLoadKeyW failed with Win32 code {}", load_status.0),
            });
        }

        struct LoadedHiveGuard(Vec<u16>);
        impl Drop for LoadedHiveGuard {
            fn drop(&mut self) {
                let _ = unsafe { RegUnLoadKeyW(HKEY_LOCAL_MACHINE, PCWSTR(self.0.as_ptr())) };
            }
        }

        let _hive_guard = LoadedHiveGuard(mount_w);
        f(DEFAULT_USER_MOUNT_KEY)
    }
}

fn to_hkey(root: RegistryRoot) -> HKEY {
    match root {
        RegistryRoot::Hklm => HKEY_LOCAL_MACHINE,
        RegistryRoot::Hkcu => HKEY_CURRENT_USER,
    }
}

fn create_key(hive: HKEY, subkey: &str) -> Result<HKeyGuard, CoreError> {
    let subkey_w = to_wide_null(subkey);
    let mut hkey = HKEY::default();
    let status = unsafe {
        RegCreateKeyExW(
            hive,
            PCWSTR(subkey_w.as_ptr()),
            0,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE | KEY_READ,
            None,
            &mut hkey,
            None,
        )
    };
    if status.is_ok() {
        Ok(HKeyGuard(hkey))
    } else {
        Err(CoreError::RegistryError {
            path: subkey.to_string(),
            message: format!("RegCreateKeyExW failed with Win32 code {}", status.0),
        })
    }
}
