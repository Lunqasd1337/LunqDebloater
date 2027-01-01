use serde::{Deserialize, Serialize};

use crate::backend::RegistryBackend;
use crate::error::CoreError;
use crate::model::{EnvironmentCheck, RegistryRoot};

pub const STORE_REMOVAL_POLICY_KEY: &str =
    r"SOFTWARE\Policies\Microsoft\Windows\Appx\RemoveDefaultMicrosoftStorePackages";
pub const CLOUD_CONTENT_POLICY_KEY: &str = r"SOFTWARE\Policies\Microsoft\Windows\CloudContent";
pub const CONTENT_DELIVERY_KEY: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\ContentDeliveryManager";

/// All 6 `ContentDeliveryManager` DWORD values disabled by `W11_26H2_DISABLE_PREINST_APPS.reg`.
pub const CONTENT_DELIVERY_VALUES: &[&str] = &[
    "ContentDeliveryAllowed",
    "FeatureManagementEnabled",
    "OemPreInstalledAppsEnabled",
    "PreInstalledAppsEnabled",
    "SilentInstalledAppsEnabled",
    "SoftLandingEnabled",
];

/// Both `CloudContent` policy DWORD values set to `1` (disabled) per `CloudContent.admx`.
pub const CLOUD_CONTENT_VALUES: &[&str] = &[
    "DisableWindowsConsumerFeatures",
    "DisableCloudOptimizedContent",
];

/// Built-in Package Family Names exposed as individual `<PFN>\RemovePackage` booleans
/// in Windows 11 Build 26300 `C:\Windows\PolicyDefinitions\AppxPackageManager.admx`.
pub const ADMX_KNOWN_STORE_PFNS: &[&str] = &[
    "Microsoft.WindowsFeedbackHub_8wekyb3d8bbwe",
    "Microsoft.MicrosoftOfficeHub_8wekyb3d8bbwe",
    "Clipchamp.Clipchamp_yxz26nhyzhsrt",
    "Microsoft.Copilot_8wekyb3d8bbwe",
    "Microsoft.BingNews_8wekyb3d8bbwe",
    "Microsoft.Windows.Photos_8wekyb3d8bbwe",
    "Microsoft.MicrosoftSolitaireCollection_8wekyb3d8bbwe",
    "Microsoft.MicrosoftStickyNotes_8wekyb3d8bbwe",
    "MSTeams_8wekyb3d8bbwe",
    "Microsoft.Todos_8wekyb3d8bbwe",
    "Microsoft.BingWeather_8wekyb3d8bbwe",
    "Microsoft.OutlookForWindows_8wekyb3d8bbwe",
    "Microsoft.Paint_8wekyb3d8bbwe",
    "MicrosoftCorporationII.QuickAssist_8wekyb3d8bbwe",
    "Microsoft.ScreenSketch_8wekyb3d8bbwe",
    "Microsoft.WindowsCalculator_8wekyb3d8bbwe",
    "Microsoft.WindowsCamera_8wekyb3d8bbwe",
    "Microsoft.ZuneMusic_8wekyb3d8bbwe",
    "Microsoft.WindowsNotepad_8wekyb3d8bbwe",
    "Microsoft.WindowsSoundRecorder_8wekyb3d8bbwe",
    "Microsoft.WindowsTerminal_8wekyb3d8bbwe",
    "Microsoft.GamingApp_8wekyb3d8bbwe",
    "Microsoft.XboxIdentityProvider_8wekyb3d8bbwe",
    "Microsoft.XboxSpeechToTextOverlay_8wekyb3d8bbwe",
    "Microsoft.Xbox.TCUI_8wekyb3d8bbwe",
];

/// Opt-in configuration for preventing Windows from silently reinstalling consumer apps.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AntiResurrectionConfig {
    /// Applies Windows 11 24H2–26H2 Enterprise/Education `RemoveDefaultMicrosoftStorePackages` policy
    /// using the exact ADMX schema (`Enabled = 1`, `<PFN>\RemovePackage = 1`, `DynamicRemovalList` `REG_MULTI_SZ`).
    pub apply_enterprise_store_policy: bool,
    /// Disables all 6 `HKCU\...\ContentDeliveryManager` preinstall/content delivery DWORDs (`0`).
    pub disable_silent_installed_apps: bool,
    /// Sets `HKLM\...\CloudContent\{DisableWindowsConsumerFeatures, DisableCloudOptimizedContent} = 1`.
    pub disable_consumer_features: bool,
    /// Also writes the 6 `ContentDeliveryManager` DWORDs (`0`) into `C:\Users\Default\NTUSER.DAT`.
    #[serde(default)]
    pub apply_to_default_user: bool,
}

/// Exact pre-apply snapshot of a modified `REG_DWORD` value for lossless revert.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegistryDwordBackup {
    pub root: RegistryRoot,
    pub subkey: String,
    pub value_name: String,
    pub previous: Option<u32>,
    #[serde(default)]
    pub in_default_user_hive: bool,
}

/// Record of registry changes applied by `apply_anti_resurrection`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AntiResurrectionReport {
    pub enterprise_policy_applied: bool,
    pub enterprise_policy_skipped_reason: Option<String>,
    /// Known ADMX PFNs written as `<STORE_REMOVAL_POLICY_KEY>\<PFN>\RemovePackage = DWORD(1)`.
    #[serde(default)]
    pub enterprise_policy_static_pfns: Vec<String>,
    /// Custom PFNs written into `<STORE_REMOVAL_POLICY_KEY>\DynamicRemovalList` (`REG_MULTI_SZ`).
    #[serde(default)]
    pub enterprise_policy_dynamic_pfns: Vec<String>,
    pub consumer_features_disabled: bool,
    pub silent_installed_apps_disabled: bool,
    #[serde(default)]
    pub default_user_applied: bool,
    /// Exact previous values captured before writing, enabling lossless `revert_anti_resurrection`.
    #[serde(default)]
    pub dword_backups: Vec<RegistryDwordBackup>,
}

/// Applies opt-in anti-resurrection registry tweaks explicitly requested by the caller.
pub fn apply_anti_resurrection(
    family_names: &[String],
    config: &AntiResurrectionConfig,
    env: &EnvironmentCheck,
    registry: &dyn RegistryBackend,
) -> Result<AntiResurrectionReport, CoreError> {
    let mut report = AntiResurrectionReport::default();

    if config.apply_enterprise_store_policy {
        if env.supports_store_removal_policy {
            registry.write_dword(RegistryRoot::Hklm, STORE_REMOVAL_POLICY_KEY, "Enabled", 1)?;

            let mut seen = Vec::<String>::new();
            let mut dynamic_pfns = Vec::<String>::new();

            for raw_pfn in family_names {
                let pfn = raw_pfn.trim();
                if pfn.is_empty() || seen.iter().any(|s| s.eq_ignore_ascii_case(pfn)) {
                    continue;
                }
                seen.push(pfn.to_string());

                if let Some(canonical) = ADMX_KNOWN_STORE_PFNS
                    .iter()
                    .copied()
                    .find(|known| known.eq_ignore_ascii_case(pfn))
                {
                    let app_key = format!(r"{STORE_REMOVAL_POLICY_KEY}\{canonical}");
                    registry.write_dword(RegistryRoot::Hklm, &app_key, "RemovePackage", 1)?;
                    report
                        .enterprise_policy_static_pfns
                        .push(canonical.to_string());
                } else {
                    dynamic_pfns.push(pfn.to_string());
                }
            }

            if !dynamic_pfns.is_empty() {
                registry.write_multi_sz(
                    RegistryRoot::Hklm,
                    STORE_REMOVAL_POLICY_KEY,
                    "DynamicRemovalList",
                    &dynamic_pfns,
                )?;
                report.enterprise_policy_dynamic_pfns = dynamic_pfns;
            }

            report.enterprise_policy_applied = true;
        } else {
            report.enterprise_policy_skipped_reason = Some(format!(
                "Edition '{}' (build {}) does not support RemoveDefaultMicrosoftStorePackages policy",
                env.windows_edition, env.windows_build
            ));
        }
    }

    if config.disable_consumer_features {
        for &value in CLOUD_CONTENT_VALUES {
            let previous = registry.read_dword(RegistryRoot::Hklm, CLOUD_CONTENT_POLICY_KEY, value)?;
            registry.write_dword(RegistryRoot::Hklm, CLOUD_CONTENT_POLICY_KEY, value, 1)?;
            report.dword_backups.push(RegistryDwordBackup {
                root: RegistryRoot::Hklm,
                subkey: CLOUD_CONTENT_POLICY_KEY.to_string(),
                value_name: value.to_string(),
                previous,
                in_default_user_hive: false,
            });
        }
        report.consumer_features_disabled = true;
    }

    if config.disable_silent_installed_apps {
        for &value in CONTENT_DELIVERY_VALUES {
            let previous = registry.read_dword(RegistryRoot::Hkcu, CONTENT_DELIVERY_KEY, value)?;
            registry.write_dword(RegistryRoot::Hkcu, CONTENT_DELIVERY_KEY, value, 0)?;
            report.dword_backups.push(RegistryDwordBackup {
                root: RegistryRoot::Hkcu,
                subkey: CONTENT_DELIVERY_KEY.to_string(),
                value_name: value.to_string(),
                previous,
                in_default_user_hive: false,
            });
        }
        report.silent_installed_apps_disabled = true;

        if config.apply_to_default_user {
            let mut default_backups = Vec::new();
            registry.with_default_user_hive(&mut |prefix| {
                let mounted_subkey = format!(r"{prefix}\{CONTENT_DELIVERY_KEY}");
                for &value in CONTENT_DELIVERY_VALUES {
                    let previous =
                        registry.read_dword(RegistryRoot::Hklm, &mounted_subkey, value)?;
                    registry.write_dword(RegistryRoot::Hklm, &mounted_subkey, value, 0)?;
                    default_backups.push(RegistryDwordBackup {
                        root: RegistryRoot::Hklm,
                        subkey: CONTENT_DELIVERY_KEY.to_string(),
                        value_name: value.to_string(),
                        previous,
                        in_default_user_hive: true,
                    });
                }
                Ok(())
            })?;
            report.dword_backups.extend(default_backups);
            report.default_user_applied = true;
        }
    }

    Ok(report)
}

/// Reverts tweaks recorded in an `AntiResurrectionReport`, restoring exact previous DWORD
/// values when `dword_backups` is present.
pub fn revert_anti_resurrection(
    report: &AntiResurrectionReport,
    registry: &dyn RegistryBackend,
) -> Result<(), CoreError> {
    if report.enterprise_policy_applied {
        registry.delete_key_tree(STORE_REMOVAL_POLICY_KEY)?;
    }

    if !report.dword_backups.is_empty() {
        let mut default_entries = Vec::new();
        for backup in &report.dword_backups {
            if backup.in_default_user_hive {
                default_entries.push(backup);
                continue;
            }
            match backup.previous {
                Some(prev) => registry.write_dword(
                    backup.root,
                    &backup.subkey,
                    &backup.value_name,
                    prev,
                )?,
                None => {
                    registry.delete_value(backup.root, &backup.subkey, &backup.value_name)?
                }
            }
        }

        if !default_entries.is_empty() {
            registry.with_default_user_hive(&mut |prefix| {
                for backup in &default_entries {
                    let mounted_subkey = format!(r"{prefix}\{}", backup.subkey);
                    match backup.previous {
                        Some(prev) => registry.write_dword(
                            RegistryRoot::Hklm,
                            &mounted_subkey,
                            &backup.value_name,
                            prev,
                        )?,
                        None => registry.delete_value(
                            RegistryRoot::Hklm,
                            &mounted_subkey,
                            &backup.value_name,
                        )?,
                    }
                }
                Ok(())
            })?;
        }
        return Ok(());
    }

    // Legacy fallback for reports generated before snapshot backups were added.
    if report.consumer_features_disabled {
        for &value in CLOUD_CONTENT_VALUES {
            registry.delete_value(RegistryRoot::Hklm, CLOUD_CONTENT_POLICY_KEY, value)?;
        }
    }
    if report.silent_installed_apps_disabled {
        for &value in CONTENT_DELIVERY_VALUES {
            registry.write_dword(RegistryRoot::Hkcu, CONTENT_DELIVERY_KEY, value, 1)?;
        }
    }
    Ok(())
}
