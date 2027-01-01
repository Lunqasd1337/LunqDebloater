use std::collections::{HashMap, HashSet};

use crate::guard::{DependencyGraph, GuardPolicy};
use crate::model::{
    BlockedPackage, InUsePolicy, PackageInfo, PlanAction, PlannedPackage, RawPackageInfo,
    RemovalMode, RemovalPlan, RiskLevel,
};

/// Builds a dry-run removal plan with guard checks, dependency validation,
/// and deterministic topological removal order.
#[allow(clippy::too_many_arguments)]
pub fn build_plan(
    packages: &[PackageInfo],
    target_full_names: &[String],
    mode: RemovalMode,
    in_use_policy: InUsePolicy,
    create_restore_point: bool,
    policy: &dyn GuardPolicy,
    user_sids: &[String],
) -> RemovalPlan {
    let by_full_name: HashMap<&str, &PackageInfo> = packages
        .iter()
        .map(|p| (p.raw.full_name.as_str(), p))
        .collect();

    let all_raw: Vec<RawPackageInfo> = packages.iter().map(|p| p.raw.clone()).collect();
    let graph = DependencyGraph::from_packages(&all_raw);

    let mut blocked = Vec::new();
    let mut candidate_set: HashSet<String> = HashSet::new();
    let mut deduped_targets = Vec::new();

    for target in target_full_names {
        if !candidate_set.insert(target.clone()) {
            continue;
        }
        deduped_targets.push(target.clone());
    }

    // Track accepted targets; iteratively remove any framework that still has
    // dependents outside the accepted set (handles cascading dependency blocks).
    let mut accepted_set: HashSet<String> = HashSet::new();
    let mut pending_candidates: Vec<&PackageInfo> = Vec::new();

    for target in &deduped_targets {
        let Some(pkg) = by_full_name.get(target.as_str()).copied() else {
            blocked.push(BlockedPackage {
                full_name: target.clone(),
                family_name: target.clone(),
                reason: "Package not found in current scan results".to_string(),
            });
            continue;
        };

        let (risk, risk_reason) = policy.classify(&pkg.raw, &graph);
        if let Err(mode_reason) = policy.allow_in_mode(risk, mode) {
            blocked.push(BlockedPackage {
                full_name: pkg.raw.full_name.clone(),
                family_name: pkg.raw.family_name.clone(),
                reason: format!("{mode_reason} ({risk_reason})"),
            });
            continue;
        }

        accepted_set.insert(pkg.raw.full_name.clone());
        pending_candidates.push(pkg);
    }

    // Fixed-point check: block frameworks with remaining dependents outside accepted_set.
    loop {
        let mut newly_blocked: Vec<(String, String, Vec<String>)> = Vec::new();
        for pkg in &pending_candidates {
            if !accepted_set.contains(&pkg.raw.full_name) {
                continue;
            }
            if pkg.raw.is_framework {
                let remaining = graph.remaining_dependents(&pkg.raw.full_name, &accepted_set);
                if !remaining.is_empty() {
                    newly_blocked.push((
                        pkg.raw.full_name.clone(),
                        pkg.raw.family_name.clone(),
                        remaining,
                    ));
                }
            }
        }

        if newly_blocked.is_empty() {
            break;
        }

        for (full_name, family_name, remaining) in newly_blocked {
            accepted_set.remove(&full_name);
            blocked.push(BlockedPackage {
                full_name,
                family_name,
                reason: format!(
                    "Dependency conflict: framework still required by unselected package(s): {}",
                    remaining.join(", ")
                ),
            });
        }
    }

    let accepted_raw: Vec<RawPackageInfo> = pending_candidates
        .iter()
        .filter(|p| accepted_set.contains(&p.raw.full_name))
        .map(|p| p.raw.clone())
        .collect();

    let ordered_names = graph.topological_removal_order(&accepted_raw);
    let mut items = Vec::with_capacity(ordered_names.len());

    for full_name in ordered_names {
        let pkg = by_full_name[full_name.as_str()];
        let (risk_level, _) = policy.classify(&pkg.raw, &graph);
        let mut actions = Vec::new();
        let mut warnings = Vec::new();

        if pkg.raw.is_provisioned {
            actions.push(PlanAction::DeprovisionWinRt {
                family_name: pkg.raw.family_name.clone(),
            });
            if let Some(prov_name) = &pkg.raw.provisioned_package_name {
                actions.push(PlanAction::FallbackDismDeprovision {
                    provisioned_name: prov_name.clone(),
                });
            }
        }

        if mode == RemovalMode::Expert && risk_level == RiskLevel::SystemNonRemovable {
            warnings.push(
                "Expert mode: will write AppxAllUserStore\\Deprovisioned and EndOfLife keys under TrustedInstaller before calling WinRT removal."
                    .to_string(),
            );
            actions.push(PlanAction::MarkAppxAllUserStore {
                family_name: pkg.raw.family_name.clone(),
                full_name: pkg.raw.full_name.clone(),
                user_sids: user_sids.to_vec(),
            });
        }

        if in_use_policy == InUsePolicy::TerminateRunning {
            if let Some(path) = &pkg.raw.installed_path {
                actions.push(PlanAction::TerminatePackageProcesses {
                    installed_path: path.clone(),
                });
            }
        }

        actions.push(PlanAction::RemovePackageAllUsers {
            full_name: pkg.raw.full_name.clone(),
            defer_if_in_use: in_use_policy == InUsePolicy::DeferUntilReboot,
        });

        items.push(PlannedPackage {
            full_name: pkg.raw.full_name.clone(),
            family_name: pkg.raw.family_name.clone(),
            display_name: pkg.best_display_name().to_string(),
            installed_path: pkg.raw.installed_path.clone(),
            risk_level,
            actions,
            warnings,
        });
    }

    RemovalPlan {
        mode,
        in_use_policy,
        create_restore_point,
        items,
        blocked,
    }
}
