use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use inquire::{Confirm, MultiSelect};
use lunq_debloater_core::presets::wildcard_match;
use lunq_debloater_core::{
    builtin_presets, AntiResurrectionConfig, DefaultGuardPolicy, GuardPolicy,
    PackageExecutionOutcome, PackageInfo, Preset, RemovalMode, ScanOptions, UwpEngine,
};

use crate::cli::{OutputFormat, RemoveArgs};
use crate::exit_codes::{exit_code_for_error, exit_code_for_report, CliExit};
use crate::journal_store::save_journal;
use crate::output::{print_error, print_execution_report, print_plan};
use crate::progress::ProgressReporter;

/// Wrapper passed directly to `inquire::MultiSelect` so identical display names
/// (e.g. X64 vs X86 framework variants) always map back to their exact `full_name`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectablePackage {
    pub full_name: String,
    pub label: String,
}

impl fmt::Display for SelectablePackage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

/// Filters, sorts (regular apps first, frameworks last), and formats packages for `--interactive`.
pub fn build_selectable_packages(
    packages: &[PackageInfo],
    policy: &dyn GuardPolicy,
    mode: RemovalMode,
) -> Vec<SelectablePackage> {
    let mut allowed: Vec<&PackageInfo> = packages
        .iter()
        .filter(|pkg| policy.allow_in_mode(pkg.risk_level, mode).is_ok())
        .collect();

    allowed.sort_by(|a, b| {
        a.raw
            .is_framework
            .cmp(&b.raw.is_framework)
            .then_with(|| {
                a.best_display_name()
                    .to_ascii_lowercase()
                    .cmp(&b.best_display_name().to_ascii_lowercase())
            })
            .then_with(|| a.raw.full_name.cmp(&b.raw.full_name))
    });

    allowed
        .into_iter()
        .map(|p| {
            let fw_tag = if p.raw.is_framework {
                " [Framework]"
            } else {
                ""
            };
            SelectablePackage {
                full_name: p.raw.full_name.clone(),
                label: format!(
                    "{} ({}) [{} | {}]{fw_tag} [{:?}]",
                    p.best_display_name(),
                    p.raw.family_name,
                    p.raw.architecture,
                    p.raw.version,
                    p.risk_level
                ),
            }
        })
        .collect()
}

pub fn run(
    engine: &UwpEngine,
    args: &RemoveArgs,
    format: OutputFormat,
    quiet: bool,
    cancel: Arc<AtomicBool>,
) -> CliExit {
    if args.interactive && format == OutputFormat::Json {
        print_error(
            "--interactive cannot be used with --format json",
            CliExit::Error as u8,
            format,
        );
        return CliExit::Error;
    }

    // Check elevation before spending user time in interactive checklists.
    if args.interactive && !args.dry_run && !engine.preflight().is_elevated {
        print_error(
            "Administrator privileges are required to remove packages for all users. Re-run from an elevated terminal (or pass --dry-run).",
            CliExit::ElevationRequired as u8,
            format,
        );
        return CliExit::ElevationRequired;
    }

    let mode: RemovalMode = args.mode.into();
    let in_use_policy = args.in_use.into();
    let policy = DefaultGuardPolicy::default()
        .allow_store_removal(args.allow_store)
        .with_extra_critical(args.extra_critical.clone());

    let packages = match engine.scan(
        &ScanOptions {
            resolve_localized_names: true,
            ..Default::default()
        },
        &policy,
    ) {
        Ok(list) => list,
        Err(err) => {
            let code = exit_code_for_error(&err);
            print_error(&err.to_string(), code as u8, format);
            return code;
        }
    };

    let mut target_full_names = Vec::new();

    if let Some(preset_ref) = args.preset.as_deref() {
        let preset = match load_preset(preset_ref) {
            Ok(p) => p,
            Err(msg) => {
                print_error(&msg, CliExit::Error as u8, format);
                return CliExit::Error;
            }
        };
        target_full_names.extend(preset.match_packages(&packages));
    }

    if !args.targets.is_empty() {
        target_full_names.extend(resolve_target_patterns(&packages, &args.targets));
    }

    let mut apply_anti_resurrection = args.anti_resurrection;
    let mut apply_default_user = args.default_user;

    if args.interactive {
        let selectable = build_selectable_packages(&packages, &policy, mode);
        if selectable.is_empty() {
            eprintln!("No packages are removable in {mode:?} mode.");
            return CliExit::AllBlocked;
        }

        let chosen = match MultiSelect::new("Select packages to remove:", selectable).prompt() {
            Ok(list) => list,
            Err(_) => return CliExit::Cancelled,
        };
        if chosen.is_empty() {
            eprintln!("No packages selected.");
            return CliExit::Cancelled;
        }

        for item in chosen {
            target_full_names.push(item.full_name);
        }

        if !apply_anti_resurrection {
            match Confirm::new(
                "Also enable anti-resurrection (26H2 Store policy + CloudContent + 6 CDM keys)?",
            )
            .with_default(false)
            .prompt()
            {
                Ok(true) => {
                    apply_anti_resurrection = true;
                    match Confirm::new(
                        r"Also apply 6 CDM keys to C:\Users\Default\NTUSER.DAT for new users?",
                    )
                    .with_default(false)
                    .prompt()
                    {
                        Ok(val) => apply_default_user = val,
                        Err(_) => return CliExit::Cancelled,
                    }
                }
                Ok(false) => {}
                Err(_) => return CliExit::Cancelled,
            }
        }
    }

    if target_full_names.is_empty() {
        print_error(
            "No target packages specified or matched. Use positional targets, --preset, or --interactive.",
            CliExit::Error as u8,
            format,
        );
        return CliExit::Error;
    }

    let plan = match engine.build_plan(
        &packages,
        &target_full_names,
        mode,
        in_use_policy,
        !args.no_restore_point,
        &policy,
    ) {
        Ok(p) => p,
        Err(err) => {
            let code = exit_code_for_error(&err);
            print_error(&err.to_string(), code as u8, format);
            return code;
        }
    };

    if args.dry_run {
        print_plan(&plan, format);
        if format == OutputFormat::Table && apply_anti_resurrection {
            println!(
                "Post-removal: anti-resurrection enabled (Enterprise 26H2 policy + CloudContent + 6 CDM keys; default_user={apply_default_user})"
            );
        }
        return if plan.items.is_empty() && !plan.blocked.is_empty() {
            CliExit::AllBlocked
        } else {
            CliExit::Ok
        };
    }

    if format == OutputFormat::Table {
        print_plan(&plan, format);
        if apply_anti_resurrection {
            println!(
                "Post-removal: anti-resurrection enabled (Enterprise 26H2 policy + CloudContent + 6 CDM keys; default_user={apply_default_user})"
            );
        }
    }

    if plan.items.is_empty() {
        if format == OutputFormat::Json {
            print_plan(&plan, format);
        }
        return CliExit::AllBlocked;
    }

    if !engine.preflight().is_elevated {
        print_error(
            "Administrator privileges are required to remove packages for all users. Re-run from an elevated terminal.",
            CliExit::ElevationRequired as u8,
            format,
        );
        return CliExit::ElevationRequired;
    }

    if !args.yes {
        if format == OutputFormat::Json {
            print_error(
                "Pass --yes when executing removals with --format json",
                CliExit::Error as u8,
                format,
            );
            return CliExit::Error;
        }

        let prompt = format!("Proceed with removing {} package(s)?", plan.items.len());
        match Confirm::new(&prompt).with_default(false).prompt() {
            Ok(true) => {}
            Ok(false) | Err(_) => {
                eprintln!("Aborted by user.");
                return CliExit::Cancelled;
            }
        }
    }

    let reporter = ProgressReporter::new(format, quiet);
    let mut report = match engine.execute(&plan, |ev| reporter.handle_event(ev), cancel.as_ref()) {
        Ok(r) => {
            reporter.finish();
            r
        }
        Err(err) => {
            reporter.finish();
            let code = exit_code_for_error(&err);
            print_error(&err.to_string(), code as u8, format);
            return code;
        }
    };

    if apply_anti_resurrection {
        let mut removed_pfns = Vec::<String>::new();
        for res in &report.results {
            if matches!(
                res.outcome,
                PackageExecutionOutcome::Removed | PackageExecutionOutcome::DeferredUntilReboot
            ) && !removed_pfns
                .iter()
                .any(|p| p.eq_ignore_ascii_case(&res.family_name))
            {
                removed_pfns.push(res.family_name.clone());
            }
        }

        let ar_config = AntiResurrectionConfig {
            apply_enterprise_store_policy: !removed_pfns.is_empty(),
            disable_silent_installed_apps: true,
            disable_consumer_features: true,
            apply_to_default_user: apply_default_user,
        };

        match engine.apply_anti_resurrection(&removed_pfns, &ar_config) {
            Ok(ar_report) => {
                report.journal.anti_resurrection = Some(ar_report);
            }
            Err(err) => {
                eprintln!("Warning: failed to apply anti-resurrection policies: {err}");
            }
        }
    }

    let journal_path = if args.no_journal {
        None
    } else {
        match save_journal(&report.journal, args.journal.as_deref()) {
            Ok(path) => Some(path),
            Err(err) => {
                eprintln!("Warning: failed to save journal: {err}");
                None
            }
        }
    };

    print_execution_report(&report, journal_path.as_deref(), format);
    exit_code_for_report(&report)
}

fn load_preset(preset_ref: &str) -> Result<Preset, String> {
    if let Some(builtin) = builtin_presets()
        .into_iter()
        .find(|p| p.id.eq_ignore_ascii_case(preset_ref))
    {
        return Ok(builtin);
    }

    let path = Path::new(preset_ref);
    if path.is_file() {
        let content = fs::read_to_string(path)
            .map_err(|e| format!("Failed to read preset file '{}': {e}", path.display()))?;
        return Preset::from_json(&content)
            .map_err(|e| format!("Failed to parse preset JSON '{}': {e}", path.display()));
    }

    Err(format!(
        "Unknown preset '{preset_ref}'. Use `lunq-debloater presets list` or provide a JSON file path."
    ))
}

/// Resolves exact names, family names (PFNs), or wildcard patterns against `packages`.
/// Non-wildcard patterns that match nothing are forwarded verbatim so `build_plan`
/// reports them cleanly as blocked ("Package not found").
pub fn resolve_target_patterns(packages: &[PackageInfo], patterns: &[String]) -> Vec<String> {
    let mut resolved = Vec::new();
    for raw_pat in patterns {
        let pat = raw_pat.trim();
        if pat.is_empty() {
            continue;
        }
        let is_wildcard = pat.contains('*') || pat.contains('?');
        let mut matched_any = false;
        for pkg in packages {
            let hit = if is_wildcard {
                wildcard_match(pat, &pkg.raw.full_name)
                    || wildcard_match(pat, &pkg.raw.family_name)
                    || wildcard_match(pat, &pkg.raw.name)
            } else {
                pkg.raw.full_name.eq_ignore_ascii_case(pat)
                    || pkg.raw.family_name.eq_ignore_ascii_case(pat)
                    || pkg.raw.name.eq_ignore_ascii_case(pat)
            };
            if hit {
                resolved.push(pkg.raw.full_name.clone());
                matched_any = true;
            }
        }
        if !matched_any && !is_wildcard {
            resolved.push(pat.to_string());
        }
    }
    resolved
}

#[cfg(test)]
mod tests {
    use super::*;
    use lunq_debloater_core::{RawPackageInfo, RiskLevel, SignatureKind};

    fn sample_info(name: &str, pub_hash: &str) -> PackageInfo {
        let full_name = format!("{name}_1.0.0.0_x64__{pub_hash}");
        let family_name = format!("{name}_{pub_hash}");
        PackageInfo {
            raw: RawPackageInfo {
                full_name,
                family_name,
                name: name.to_string(),
                publisher: "CN=Test".to_string(),
                display_name: name.to_string(),
                version: "1.0.0.0".to_string(),
                architecture: "X64".to_string(),
                signature_kind: SignatureKind::Store,
                is_framework: false,
                is_bundle: false,
                is_resource_package: false,
                is_optional: false,
                is_provisioned: false,
                provisioned_package_name: None,
                installed_path: None,
                logo_uri: None,
                dependencies: vec![],
            },
            localized_name: None,
            icon_path: None,
            disk_size_bytes: None,
            risk_level: RiskLevel::Removable,
            risk_reason: "test".to_string(),
            reverse_dependents: vec![],
        }
    }

    #[test]
    fn resolves_wildcards_and_exact_targets() {
        let pkgs = vec![
            sample_info("Clipchamp.Clipchamp", "yxz26nhyzhsrt"),
            sample_info("Microsoft.BingNews", "8wekyb3d8bbwe"),
        ];

        let res = resolve_target_patterns(
            &pkgs,
            &[
                "*clipchamp*".to_string(),
                "Microsoft.BingNews_8wekyb3d8bbwe".to_string(),
                "NonExistent.App".to_string(),
            ],
        );

        assert_eq!(
            res,
            vec![
                "Clipchamp.Clipchamp_1.0.0.0_x64__yxz26nhyzhsrt",
                "Microsoft.BingNews_1.0.0.0_x64__8wekyb3d8bbwe",
                "NonExistent.App",
            ]
        );
    }

    #[test]
    fn selectable_packages_distinguish_arch_and_sort_apps_before_frameworks() {
        let mut fw_x64 = sample_info("Microsoft.DirectXRuntime", "8wekyb3d8bbwe");
        fw_x64.raw.is_framework = true;
        fw_x64.raw.architecture = "X64".to_string();
        fw_x64.raw.full_name = "Microsoft.DirectXRuntime_9.29.0.0_x64__8wekyb3d8bbwe".to_string();
        fw_x64.raw.version = "9.29.0.0".to_string();

        let mut fw_x86 = sample_info("Microsoft.DirectXRuntime", "8wekyb3d8bbwe");
        fw_x86.raw.is_framework = true;
        fw_x86.raw.architecture = "X86".to_string();
        fw_x86.raw.full_name = "Microsoft.DirectXRuntime_9.29.0.0_x86__8wekyb3d8bbwe".to_string();
        fw_x86.raw.version = "9.29.0.0".to_string();

        let app = sample_info("Clipchamp.Clipchamp", "yxz26nhyzhsrt");

        let mut critical =
            sample_info("Microsoft.Windows.StartMenuExperienceHost", "cw5n1h2txyewy");
        critical.risk_level = RiskLevel::Critical;

        let mut sys = sample_info("Microsoft.SomeInbox", "cw5n1h2txyewy");
        sys.risk_level = RiskLevel::SystemNonRemovable;

        let policy = DefaultGuardPolicy::default();
        let items = build_selectable_packages(
            &[fw_x86, critical, sys, fw_x64, app.clone()],
            &policy,
            RemovalMode::Safe,
        );

        assert_eq!(items.len(), 3);
        assert_eq!(items[0].full_name, app.raw.full_name);
        assert!(!items[0].label.contains("[Framework]"));

        assert_eq!(
            items[1].full_name,
            "Microsoft.DirectXRuntime_9.29.0.0_x64__8wekyb3d8bbwe"
        );
        assert!(items[1].label.contains("[X64 | 9.29.0.0] [Framework]"));

        assert_eq!(
            items[2].full_name,
            "Microsoft.DirectXRuntime_9.29.0.0_x86__8wekyb3d8bbwe"
        );
        assert!(items[2].label.contains("[X86 | 9.29.0.0] [Framework]"));
    }
}
