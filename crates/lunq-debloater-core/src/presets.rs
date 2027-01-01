use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::model::{PackageInfo, RemovalMode};

/// Serializable package removal preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preset {
    pub id: String,
    pub name: String,
    pub description: String,
    pub mode: RemovalMode,
    pub family_name_patterns: Vec<String>,
    pub exclude_patterns: Vec<String>,
    /// Also uninstall Microsoft OneDrive (`OneDriveSetup.exe /uninstall`) when applying this preset.
    #[serde(default)]
    pub remove_onedrive: bool,
}

impl Preset {
    /// Returns the `full_name`s of packages matching `family_name_patterns`
    /// and not excluded by `exclude_patterns`.
    pub fn match_packages(&self, packages: &[PackageInfo]) -> Vec<String> {
        packages
            .iter()
            .filter(|pkg| {
                let included = self.family_name_patterns.iter().any(|pat| {
                    wildcard_match(pat, &pkg.raw.family_name) || wildcard_match(pat, &pkg.raw.name)
                });
                let excluded = self.exclude_patterns.iter().any(|pat| {
                    wildcard_match(pat, &pkg.raw.family_name) || wildcard_match(pat, &pkg.raw.name)
                });
                included && !excluded
            })
            .map(|pkg| pkg.raw.full_name.clone())
            .collect()
    }

    pub fn to_json(&self) -> Result<String, CoreError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn from_json(json: &str) -> Result<Self, CoreError> {
        Ok(serde_json::from_str(json)?)
    }
}

/// Built-in presets shipped with `LunqDebloater`.
pub fn builtin_presets() -> Vec<Preset> {
    let lunqtweaks = Preset {
        id: "LUNQTWEAKS".to_string(),
        name: "LUNQTWEAKS".to_string(),
        description: "Removes 25 consumer/telemetry UWP apps (Widgets, WebExperience, Teams, Copilot, Bing, Outlook, Paint, YourPhone, etc.) and Microsoft OneDrive, while preserving Store, Xbox, Gaming Services, and video codecs.".to_string(),
        mode: RemovalMode::Safe,
        family_name_patterns: vec![
            "Clipchamp.Clipchamp*",
            "MSTeams*",
            "Microsoft.BingNews*",
            "Microsoft.BingSearch*",
            "Microsoft.BingWeather*",
            "Microsoft.Edge.GameAssist*",
            "Microsoft.GetHelp*",
            "Microsoft.MicrosoftOfficeHub*",
            "Microsoft.MicrosoftSolitaireCollection*",
            "Microsoft.MicrosoftStickyNotes*",
            "Microsoft.OutlookForWindows*",
            "Microsoft.Paint*",
            "Microsoft.PowerAutomateDesktop*",
            "Microsoft.StartExperiencesApp*",
            "Microsoft.Todos*",
            "Microsoft.WidgetsPlatformRuntime*",
            "Microsoft.Windows.DevHome*",
            "Microsoft.WindowsAlarms*",
            "Microsoft.WindowsCamera*",
            "Microsoft.WindowsFeedbackHub*",
            "Microsoft.WindowsSoundRecorder*",
            "Microsoft.YourPhone*",
            "MicrosoftCorporationII.QuickAssist*",
            "MicrosoftWindows.Client.WebExperience*",
            "MicrosoftWindows.CrossDevice*",
        ]
        .into_iter()
        .map(String::from)
        .collect(),
        exclude_patterns: vec![
            "*Xbox*".to_string(),
            "Microsoft.GamingApp*".to_string(),
            "Microsoft.GamingServices*".to_string(),
            "Microsoft.WindowsStore*".to_string(),
            "Microsoft.StorePurchaseApp*".to_string(),
            "Microsoft.VP9VideoExtensions*".to_string(),
            "Microsoft.HEVCVideoExtension*".to_string(),
            "Microsoft.AV1VideoExtension*".to_string(),
        ],
        remove_onedrive: true,
    };

    vec![lunqtweaks]
}

/// Case-insensitive wildcard matcher supporting `*` and `?`.
pub fn wildcard_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.to_ascii_lowercase().chars().collect();
    let t: Vec<char> = text.to_ascii_lowercase().chars().collect();

    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star_idx: Option<usize> = None;
    let mut match_idx = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(si) = star_idx {
            pi = si + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }

    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }

    pi == p.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::CRITICAL_PACKAGE_PREFIXES;
    use crate::model::{RawPackageInfo, RiskLevel, SignatureKind};

    fn dummy_pkg(name: &str, family: &str) -> PackageInfo {
        PackageInfo {
            raw: RawPackageInfo {
                full_name: format!("{name}_1.0.0.0_x64__8wekyb3d8bbwe"),
                family_name: family.to_string(),
                name: name.to_string(),
                publisher: "CN=Microsoft Corporation".to_string(),
                display_name: name.to_string(),
                version: "1.0.0.0".to_string(),
                architecture: "X64".to_string(),
                signature_kind: SignatureKind::Store,
                is_framework: false,
                is_bundle: false,
                is_resource_package: false,
                is_optional: false,
                is_provisioned: true,
                provisioned_package_name: None,
                installed_path: None,
                logo_uri: None,
                dependencies: vec![],
            },
            localized_name: None,
            icon_path: None,
            disk_size_bytes: None,
            risk_level: RiskLevel::Removable,
            risk_reason: String::new(),
            reverse_dependents: vec![],
        }
    }

    #[test]
    fn wildcard_match_handles_stars_questions_and_case() {
        assert!(wildcard_match(
            "Microsoft.Bing*",
            "microsoft.bingnews_8wekyb3d8bbwe"
        ));
        assert!(wildcard_match(
            "*Xbox*",
            "Microsoft.XboxGamingOverlay_8wekyb3d8bbwe"
        ));
        assert!(wildcard_match("App.?1", "app.v1"));
        assert!(!wildcard_match("App.?1", "app.v12"));
        assert!(wildcard_match("**", ""));
        assert!(!wildcard_match(
            "Microsoft.ZuneMusic*",
            "Microsoft.WindowsStore"
        ));
    }

    #[test]
    fn builtin_presets_stay_safe_and_preserve_protected_packages() {
        let presets = builtin_presets();
        assert_eq!(presets.len(), 1);
        assert_eq!(presets[0].id, "LUNQTWEAKS");
        assert_eq!(presets[0].name, "LUNQTWEAKS");
        assert_eq!(presets[0].family_name_patterns.len(), 25);
        assert!(presets[0].remove_onedrive);

        let protected = vec![
            dummy_pkg(
                "Microsoft.WindowsStore",
                "Microsoft.WindowsStore_8wekyb3d8bbwe",
            ),
            dummy_pkg(
                "Microsoft.StorePurchaseApp",
                "Microsoft.StorePurchaseApp_8wekyb3d8bbwe",
            ),
            dummy_pkg("Microsoft.XboxApp", "Microsoft.XboxApp_8wekyb3d8bbwe"),
            dummy_pkg(
                "Microsoft.GamingServices",
                "Microsoft.GamingServices_8wekyb3d8bbwe",
            ),
            dummy_pkg(
                "Microsoft.HEVCVideoExtension",
                "Microsoft.HEVCVideoExtension_8wekyb3d8bbwe",
            ),
            dummy_pkg(
                "Microsoft.AV1VideoExtension",
                "Microsoft.AV1VideoExtension_8wekyb3d8bbwe",
            ),
        ];

        let critical_pkgs: Vec<PackageInfo> = CRITICAL_PACKAGE_PREFIXES
            .iter()
            .map(|p| dummy_pkg(p, &format!("{p}_cw5n1h2txyewy")))
            .collect();

        for preset in &presets {
            assert_eq!(preset.mode, RemovalMode::Safe);
            assert!(
                preset.match_packages(&protected).is_empty(),
                "preset '{}' unexpectedly matched protected package",
                preset.id
            );
            assert!(
                preset.match_packages(&critical_pkgs).is_empty(),
                "preset '{}' unexpectedly matched critical OS package",
                preset.id
            );
        }

        let target_samples = vec![
            dummy_pkg(
                "MicrosoftWindows.Client.WebExperience",
                "MicrosoftWindows.Client.WebExperience_cw5n1h2txyewy",
            ),
            dummy_pkg(
                "Microsoft.WidgetsPlatformRuntime",
                "Microsoft.WidgetsPlatformRuntime_8wekyb3d8bbwe",
            ),
            dummy_pkg("MSTeams", "MSTeams_8wekyb3d8bbwe"),
        ];
        assert_eq!(presets[0].match_packages(&target_samples).len(), 3);
    }

    #[test]
    fn preset_json_roundtrip_preserves_fields() {
        let original = builtin_presets().remove(0);
        let json = original.to_json().expect("serialize preset");
        let parsed = Preset::from_json(&json).expect("deserialize preset");
        assert_eq!(original, parsed);

        // Legacy JSON without `remove_onedrive` must default to false.
        let legacy = r#"{
            "id": "custom",
            "name": "Custom",
            "description": "Legacy",
            "mode": "Safe",
            "family_name_patterns": ["Microsoft.BingNews*"],
            "exclude_patterns": []
        }"#;
        let parsed_legacy = Preset::from_json(legacy).expect("deserialize legacy preset");
        assert!(!parsed_legacy.remove_onedrive);
    }
}
