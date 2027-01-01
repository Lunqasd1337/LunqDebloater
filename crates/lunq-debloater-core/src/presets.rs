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

/// Built-in conservative presets for Windows 11 26H2.
pub fn builtin_presets() -> Vec<Preset> {
    let common_bloat: Vec<String> = vec![
        "Clipchamp.Clipchamp*",
        "Microsoft.MicrosoftSolitaireCollection*",
        "Microsoft.BingNews*",
        "Microsoft.BingWeather*",
        "Microsoft.Microsoft3DViewer*",
        "Microsoft.MixedReality.Portal*",
        "Microsoft.SkypeApp*",
        "Microsoft.Todos*",
        "Microsoft.PowerAutomateDesktop*",
        "Microsoft.ZuneMusic*",
        "Microsoft.ZuneVideo*",
        "Microsoft.People*",
        "Microsoft.WindowsFeedbackHub*",
        "Microsoft.GetHelp*",
        "Microsoft.Getstarted*",
    ]
    .into_iter()
    .map(String::from)
    .collect();

    let safe_bloat = Preset {
        id: "safe_bloat".to_string(),
        name: "Safe Consumer Bloat".to_string(),
        description: "Removes common pre-installed consumer apps without touching Xbox, Store, or system packages.".to_string(),
        mode: RemovalMode::Safe,
        family_name_patterns: common_bloat.clone(),
        exclude_patterns: vec![
            "Microsoft.WindowsStore*".to_string(),
            "Microsoft.StorePurchaseApp*".to_string(),
        ],
    };

    let gaming_clean = Preset {
        id: "gaming_clean".to_string(),
        name: "Gaming Clean".to_string(),
        description: "Removes consumer bloat while preserving Xbox, Gaming Services, Store, and video codec extensions.".to_string(),
        mode: RemovalMode::Safe,
        family_name_patterns: common_bloat,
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
    };

    vec![safe_bloat, gaming_clean]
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
