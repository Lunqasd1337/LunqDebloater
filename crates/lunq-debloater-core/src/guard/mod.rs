pub mod dep_graph;
pub mod rules_26h2;

pub use dep_graph::DependencyGraph;
pub use rules_26h2::{CRITICAL_PACKAGE_PREFIXES, STORE_PACKAGE_PREFIXES};

use crate::model::{RawPackageInfo, RemovalMode, RiskLevel, SignatureKind};

/// Policy governing package risk classification and mode allowance.
pub trait GuardPolicy: Send + Sync {
    fn classify(&self, pkg: &RawPackageInfo, graph: &DependencyGraph) -> (RiskLevel, String);
    fn allow_in_mode(&self, risk: RiskLevel, mode: RemovalMode) -> Result<(), String>;
}

/// Default Windows 11 26H2 guard policy.
#[derive(Debug, Clone, Default)]
pub struct DefaultGuardPolicy {
    pub extra_critical_prefixes: Vec<String>,
    pub allow_store_removal: bool,
}

impl DefaultGuardPolicy {
    pub fn with_extra_critical<I, S>(mut self, prefixes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.extra_critical_prefixes
            .extend(prefixes.into_iter().map(Into::into));
        self
    }

    pub fn allow_store_removal(mut self, allow: bool) -> Self {
        self.allow_store_removal = allow;
        self
    }

    fn matches_prefix(pkg: &RawPackageInfo, prefix: &str) -> bool {
        let lower_prefix = prefix.to_ascii_lowercase();
        pkg.name.to_ascii_lowercase().starts_with(&lower_prefix)
            || pkg
                .family_name
                .to_ascii_lowercase()
                .starts_with(&lower_prefix)
    }
}

impl GuardPolicy for DefaultGuardPolicy {
    fn classify(&self, pkg: &RawPackageInfo, graph: &DependencyGraph) -> (RiskLevel, String) {
        if let Some(prefix) = CRITICAL_PACKAGE_PREFIXES
            .iter()
            .copied()
            .find(|p| Self::matches_prefix(pkg, p))
        {
            return (
                RiskLevel::Critical,
                format!("Matches built-in critical Windows 11 26H2 rule '{prefix}'"),
            );
        }

        if let Some(prefix) = self
            .extra_critical_prefixes
            .iter()
            .find(|p| Self::matches_prefix(pkg, p))
        {
            return (
                RiskLevel::Critical,
                format!("Matches custom critical guard rule '{prefix}'"),
            );
        }

        if !self.allow_store_removal {
            if let Some(prefix) = STORE_PACKAGE_PREFIXES
                .iter()
                .copied()
                .find(|p| Self::matches_prefix(pkg, p))
            {
                return (
                    RiskLevel::Critical,
                    format!(
                        "Microsoft Store component '{prefix}' is protected unless allow_store_removal is enabled"
                    ),
                );
            }
        }

        if pkg.is_framework {
            let dependents = graph.dependents_of(&pkg.full_name);
            if !dependents.is_empty() {
                return (
                    RiskLevel::FrameworkInUse,
                    format!("Framework still referenced by {} package(s)", dependents.len()),
                );
            }
        }

        let in_system_apps = pkg
            .installed_path
            .as_deref()
            .map(|path| path.to_ascii_lowercase().contains("\\windows\\systemapps\\"))
            .unwrap_or(false);

        if pkg.signature_kind == SignatureKind::System || in_system_apps {
            let reason = if pkg.signature_kind == SignatureKind::System {
                "Signed as System package (requires Expert mode)"
            } else {
                "Installed under Windows\\SystemApps (requires Expert mode)"
            };
            return (RiskLevel::SystemNonRemovable, reason.to_string());
        }

        (
            RiskLevel::Removable,
            "Standard removable Store/AppX package".to_string(),
        )
    }

    fn allow_in_mode(&self, risk: RiskLevel, mode: RemovalMode) -> Result<(), String> {
        match (risk, mode) {
            (RiskLevel::Critical, _) => {
                Err("Blocked by GuardPolicy: critical OS component".to_string())
            }
            (RiskLevel::SystemNonRemovable, RemovalMode::Safe) => Err(
                "System/NonRemovable package requires RemovalMode::Expert".to_string(),
            ),
            (RiskLevel::SystemNonRemovable, RemovalMode::Expert) => Ok(()),
            (RiskLevel::FrameworkInUse, _) => Ok(()), // Checked precisely against remaining dependents in Planner.
            (RiskLevel::Removable, _) => Ok(()),
        }
    }
}
