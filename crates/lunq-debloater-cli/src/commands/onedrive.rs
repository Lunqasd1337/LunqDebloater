use std::fs;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use inquire::Confirm;
use lunq_debloater_core::{OneDriveRemovalOptions, OneDriveReport, UwpEngine};

use crate::cli::{OneDriveAction, OutputFormat};
use crate::exit_codes::{exit_code_for_error, CliExit};
use crate::output::{
    print_error, print_json, print_onedrive_plan, print_onedrive_report, print_onedrive_status,
};

pub fn run(
    engine: &UwpEngine,
    action: &OneDriveAction,
    format: OutputFormat,
    cancel: Arc<AtomicBool>,
) -> CliExit {
    match action {
        OneDriveAction::Status => {
            let status = engine.onedrive_status();
            print_onedrive_status(&status, format);
            CliExit::Ok
        }
        OneDriveAction::Remove {
            dry_run,
            yes,
            no_restore_point,
            disable_policy,
            default_user,
            force,
            report,
        } => {
            let options = OneDriveRemovalOptions {
                create_restore_point: !*no_restore_point,
                disable_policy: *disable_policy,
                clean_default_user_run: *default_user,
                force_uninstall: *force,
            };

            let plan = engine.plan_onedrive_removal(&options);
            if *dry_run {
                print_onedrive_plan(&plan, format);
                return CliExit::Ok;
            }

            if plan.actions.is_empty() {
                if format == OutputFormat::Json {
                    print_onedrive_plan(&plan, format);
                } else {
                    println!(
                        "Microsoft OneDrive is already uninstalled — nothing to do. (Use --disable-policy, --default-user, or --force if needed.)"
                    );
                }
                return CliExit::Ok;
            }

            if format == OutputFormat::Table {
                print_onedrive_plan(&plan, format);
            }

            if !engine.preflight().is_elevated {
                print_error(
                    "Administrator privileges are required to uninstall OneDrive and modify system policies. Re-run from an elevated terminal (or pass --dry-run).",
                    CliExit::ElevationRequired as u8,
                    format,
                );
                return CliExit::ElevationRequired;
            }

            let will_uninstall =
                (plan.status.installed || !plan.status.running_pids.is_empty() || *force)
                    && plan.status.setup_exe_path.is_some();

            if !*yes {
                if format == OutputFormat::Json {
                    print_error(
                        "Pass --yes when executing OneDrive removal with --format json",
                        CliExit::Error as u8,
                        format,
                    );
                    return CliExit::Error;
                }

                let prompt = if will_uninstall {
                    "Proceed with removing Microsoft OneDrive?"
                } else {
                    "Proceed with applying OneDrive policy changes?"
                };

                match Confirm::new(prompt).with_default(false).prompt() {
                    Ok(true) => {}
                    Ok(false) | Err(_) => {
                        eprintln!("Aborted by user.");
                        return CliExit::Cancelled;
                    }
                }
            }

            if format == OutputFormat::Table {
                if will_uninstall {
                    eprintln!("Uninstalling Microsoft OneDrive (this may take a moment)...");
                } else {
                    eprintln!("Applying OneDrive policy changes...");
                }
            }

            let result = match engine.remove_onedrive(&options, cancel.as_ref()) {
                Ok(r) => r,
                Err(err) => {
                    let code = exit_code_for_error(&err);
                    print_error(&err.to_string(), code as u8, format);
                    return code;
                }
            };

            let mut saved_path = None;
            if let Some(path) = report {
                match serde_json::to_string_pretty(&result) {
                    Ok(json) => {
                        if let Err(err) = fs::write(path, json) {
                            eprintln!(
                                "Warning: failed to write report '{}': {err}",
                                path.display()
                            );
                        } else {
                            saved_path = Some(path.as_path());
                        }
                    }
                    Err(err) => {
                        eprintln!("Warning: failed to serialize OneDrive report: {err}");
                    }
                }
            }

            print_onedrive_report(&result, saved_path, format);
            CliExit::Ok
        }
        OneDriveAction::Restore { report, reinstall } => {
            if report.is_none() && !*reinstall {
                print_error(
                    "Specify --report <path> to revert saved OneDrive policies and/or --reinstall to launch OneDriveSetup.exe.",
                    CliExit::Error as u8,
                    format,
                );
                return CliExit::Error;
            }

            let mut parsed_report: Option<OneDriveReport> = None;
            if let Some(path) = report {
                let content = match fs::read_to_string(path) {
                    Ok(c) => c,
                    Err(err) => {
                        print_error(&err.to_string(), CliExit::Error as u8, format);
                        return CliExit::Error;
                    }
                };
                let parsed: OneDriveReport = match serde_json::from_str(&content) {
                    Ok(p) => p,
                    Err(err) => {
                        print_error(&err.to_string(), CliExit::Error as u8, format);
                        return CliExit::Error;
                    }
                };

                if (parsed.policy_disabled || !parsed.dword_backups.is_empty())
                    && !engine.preflight().is_elevated
                {
                    print_error(
                        "Administrator privileges are required to revert HKLM OneDrive policies.",
                        CliExit::ElevationRequired as u8,
                        format,
                    );
                    return CliExit::ElevationRequired;
                }

                if let Err(err) = engine.revert_onedrive_policies(&parsed) {
                    let code = exit_code_for_error(&err);
                    print_error(&err.to_string(), code as u8, format);
                    return code;
                }
                parsed_report = Some(parsed);
            }

            let mut reinstalled_exe: Option<String> = None;
            if *reinstall {
                match engine.reinstall_onedrive(cancel.as_ref()) {
                    Ok((exe, _code)) => reinstalled_exe = Some(exe),
                    Err(err) => {
                        let code = exit_code_for_error(&err);
                        print_error(&err.to_string(), code as u8, format);
                        return code;
                    }
                }
            }

            if format == OutputFormat::Json {
                #[derive(serde::Serialize)]
                struct JsonRestore {
                    policies_reverted: bool,
                    reinstalled_via: Option<String>,
                }
                print_json(&JsonRestore {
                    policies_reverted: parsed_report.is_some(),
                    reinstalled_via: reinstalled_exe,
                });
            } else {
                if let Some(path) = report {
                    println!("Reverted OneDrive policies from {}", path.display());
                }
                if let Some(exe) = reinstalled_exe {
                    println!("Reinstalled Microsoft OneDrive via {exe}");
                } else if let Some(hint) = parsed_report.and_then(|r| r.reinstall_hint) {
                    println!("To reinstall OneDrive later, run: {hint}");
                }
            }

            CliExit::Ok
        }
    }
}
