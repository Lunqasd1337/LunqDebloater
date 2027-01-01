use std::fs;

use lunq_debloater_core::{AntiResurrectionConfig, AntiResurrectionReport, UwpEngine};

use crate::cli::{AntiResurrectionAction, OutputFormat};
use crate::exit_codes::{exit_code_for_error, CliExit};
use crate::output::{print_anti_resurrection_report, print_error};

pub fn run(engine: &UwpEngine, action: &AntiResurrectionAction, format: OutputFormat) -> CliExit {
    match action {
        AntiResurrectionAction::Apply {
            enterprise_policy,
            no_silent_apps,
            no_consumer_features,
            default_user,
            report,
        } => {
            let needs_hklm =
                !enterprise_policy.is_empty() || !no_consumer_features || *default_user;
            if needs_hklm && !engine.preflight().is_elevated {
                print_error(
                    "Administrator privileges are required to write HKLM policy keys or Default User hive.",
                    CliExit::ElevationRequired as u8,
                    format,
                );
                return CliExit::ElevationRequired;
            }

            let config = AntiResurrectionConfig {
                apply_enterprise_store_policy: !enterprise_policy.is_empty(),
                disable_silent_installed_apps: !no_silent_apps,
                disable_consumer_features: !no_consumer_features,
                apply_to_default_user: *default_user,
            };

            let result = match engine.apply_anti_resurrection(enterprise_policy, &config) {
                Ok(r) => r,
                Err(err) => {
                    let code = exit_code_for_error(&err);
                    print_error(&err.to_string(), code as u8, format);
                    return code;
                }
            };

            if let Some(path) = report {
                if let Ok(json) = serde_json::to_string_pretty(&result) {
                    if let Err(err) = fs::write(path, json) {
                        eprintln!(
                            "Warning: failed to write report '{}': {err}",
                            path.display()
                        );
                    }
                }
            }

            print_anti_resurrection_report(&result, format);
            CliExit::Ok
        }
        AntiResurrectionAction::Revert { report } => {
            let content = match fs::read_to_string(report) {
                Ok(c) => c,
                Err(err) => {
                    print_error(&err.to_string(), CliExit::Error as u8, format);
                    return CliExit::Error;
                }
            };
            let parsed: AntiResurrectionReport = match serde_json::from_str(&content) {
                Ok(p) => p,
                Err(err) => {
                    print_error(&err.to_string(), CliExit::Error as u8, format);
                    return CliExit::Error;
                }
            };

            let needs_hklm = parsed.enterprise_policy_applied
                || parsed.consumer_features_disabled
                || parsed.default_user_applied;
            if needs_hklm && !engine.preflight().is_elevated {
                print_error(
                    "Administrator privileges are required to revert HKLM policy keys or Default User hive.",
                    CliExit::ElevationRequired as u8,
                    format,
                );
                return CliExit::ElevationRequired;
            }

            if let Err(err) = engine.revert_anti_resurrection(&parsed) {
                let code = exit_code_for_error(&err);
                print_error(&err.to_string(), code as u8, format);
                return code;
            }

            if format == OutputFormat::Table {
                println!(
                    "Reverted anti-resurrection tweaks from {}",
                    report.display()
                );
            } else {
                crate::output::print_json(&parsed);
            }
            CliExit::Ok
        }
    }
}
