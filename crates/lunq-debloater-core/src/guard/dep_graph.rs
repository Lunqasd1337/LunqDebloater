use std::collections::{BTreeSet, HashMap, HashSet};

use crate::model::RawPackageInfo;

/// Forward and reverse dependency graph built from WinRT `Package::Dependencies()`.
#[derive(Debug, Clone, Default)]
pub struct DependencyGraph {
    /// Maps `package_full_name` -> dependencies (`full_name`s).
    forward: HashMap<String, Vec<String>>,
    /// Maps `dependency_full_name` -> dependents (`full_name`s).
    reverse: HashMap<String, Vec<String>>,
}

impl DependencyGraph {
    pub fn from_packages(packages: &[RawPackageInfo]) -> Self {
        let mut forward: HashMap<String, Vec<String>> = HashMap::new();
        let mut reverse: HashMap<String, Vec<String>> = HashMap::new();

        for pkg in packages {
            let mut deps = pkg.dependencies.clone();
            deps.sort();
            deps.dedup();
            for dep in &deps {
                reverse
                    .entry(dep.clone())
                    .or_default()
                    .push(pkg.full_name.clone());
            }
            forward.insert(pkg.full_name.clone(), deps);
        }

        for dependents in reverse.values_mut() {
            dependents.sort();
            dependents.dedup();
        }

        Self { forward, reverse }
    }

    /// Returns all known packages that depend on `full_name`.
    pub fn dependents_of(&self, full_name: &str) -> &[String] {
        self.reverse
            .get(full_name)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Returns dependents of `target_full_name` that are NOT in `selected_set`.
    pub fn remaining_dependents(
        &self,
        target_full_name: &str,
        selected_set: &HashSet<String>,
    ) -> Vec<String> {
        self.dependents_of(target_full_name)
            .iter()
            .filter(|dep| !selected_set.contains(*dep))
            .cloned()
            .collect()
    }

    /// Computes a deterministic removal order using Kahn's algorithm:
    /// dependent apps are ALWAYS emitted before the frameworks/dependencies they rely on.
    pub fn topological_removal_order(&self, selected: &[RawPackageInfo]) -> Vec<String> {
        let selected_set: HashSet<String> = selected.iter().map(|p| p.full_name.clone()).collect();
        let mut in_degree: HashMap<String, usize> = HashMap::new();

        // Edge direction for removal: dependent -> dependency.
        // So dependency's in-degree equals the count of selected dependents.
        for pkg in selected {
            let count = self
                .dependents_of(&pkg.full_name)
                .iter()
                .filter(|d| selected_set.contains(*d))
                .count();
            in_degree.insert(pkg.full_name.clone(), count);
        }

        let mut ready: BTreeSet<String> = in_degree
            .iter()
            .filter_map(|(k, &deg)| if deg == 0 { Some(k.clone()) } else { None })
            .collect();

        let mut order = Vec::with_capacity(selected.len());
        while let Some(current) = ready.pop_first() {
            order.push(current.clone());
            if let Some(deps) = self.forward.get(&current) {
                for dep in deps {
                    if let Some(deg) = in_degree.get_mut(dep) {
                        *deg = deg.saturating_sub(1);
                        if *deg == 0 {
                            ready.insert(dep.clone());
                        }
                    }
                }
            }
        }

        // In the unlikely event of a cycle, append any remaining nodes deterministically.
        if order.len() < selected.len() {
            let mut leftover: Vec<String> = selected
                .iter()
                .map(|p| p.full_name.clone())
                .filter(|name| !order.contains(name))
                .collect();
            leftover.sort();
            order.extend(leftover);
        }

        order
    }
}
