use std::io::{self, Write};
use std::path::{Path, PathBuf};

use comfy_table::modifiers::UTF8_ROUND_CORNERS;
use comfy_table::presets::UTF8_FULL;
use comfy_table::{Cell, Color, ContentArrangement, Table};
use lunq_debloater_core::{
    AntiResurrectionReport, EnvironmentCheck, ExecutionReport, OneDrivePlan, OneDriveReport,
    OneDriveStatus, PackageExecutionOutcome, PackageInfo, Preset, RemovalPlan, RestoreOutcome,
    RestorePointStatus, RiskLevel,
};
use serde::Serialize;

use crate::cli::OutputFormat;

/// Prints pretty JSON strictly to `stdout`.
pub fn print_json<T: Serialize + ?Sized>(value: &T) {
    match serde_json::to_string_pretty(value) {
        Ok(json) => {
            let mut out = io::stdout().lock();
            let _ = writeln!(out, "{json}");
        }
        Err(err) => eprintln!("Failed to serialize JSON output: {err}"),
    }
}

/// Prints a structured error either as JSON to `stdout` (in JSON mode) or plain text to `stderr`.
pub fn print_error(message: &str, code: u8, format: OutputFormat) {
    match format {
        OutputFormat::Json => {
            #[derive(Serialize)]
            struct JsonErr<'a> {
                error: &'a str,
                exit_code: u8,
            }
            print_json(&JsonErr {
                error: message,
                exit_code: code,
            });
        }
        OutputFormat::Table => eprintln!("Error: {message}"),
    }
}

pub fn print_preflight(env: &EnvironmentCheck, format: OutputFormat) {
    if format == OutputFormat::Json {
        print_json(env);
        return;
    }

    let mut table = new_table();
    table.set_header(vec!["Check", "Value"]);
    table.add_row(vec!["Windows Build", &env.windows_build.to_string()]);
    table.add_row(vec!["Windows Edition", &env.windows_edition]);
    table.add_row(vec![
        Cell::new("Elevated (Admin)"),
        bool_cell(env.is_elevated),
    ]);
    table.add_row(vec![
        Cell::new("TrustedInstaller Ready"),
        bool_cell(env.can_impersonate_trusted_installer),
    ]);
    table.add_row(vec![
        Cell::new("AppXSvc Running"),
        bool_cell(env.appxsvc_running),
    ]);
    table.add_row(vec![
        Cell::new("StateRepository Running"),
        bool_cell(env.state_repository_running),
    ]);
    table.add_row(vec![
        Cell::new("26H2 Store Removal Policy"),
        bool_cell(env.supports_store_removal_policy),
    ]);
    println!("{table}");
}

pub fn print_packages(packages: &[PackageInfo], show_sizes: bool, format: OutputFormat) {
    if format == OutputFormat::Json {
        print_json(packages);
        return;
    }

    if packages.is_empty() {
        println!("No matching packages found.");
        return;
    }

    let mut table = new_table();
    let mut headers = vec!["Name", "Family Name", "Version", "Arch", "Prov", "Risk"];
    if show_sizes {
        headers.push("Size");
    }
    table.set_header(headers);

    for pkg in packages {
        let mut row = vec![
            Cell::new(pkg.best_display_name()),
            Cell::new(&pkg.raw.family_name),
            Cell::new(&pkg.raw.version),
            Cell::new(&pkg.raw.architecture),
            Cell::new(if pkg.raw.is_provisioned { "yes" } else { "no" }),
            risk_cell(pkg.risk_level),
        ];
        if show_sizes {
            let size_str = pkg
                .disk_size_bytes
                .map(format_bytes)
                .unwrap_or_else(|| "-".to_string());
            row.push(Cell::new(size_str));
        }
        table.add_row(row);
    }

    println!("{table}");
    println!("Total: {} package(s)", packages.len());
}

pub fn print_presets(presets: &[Preset], format: OutputFormat) {
    if format == OutputFormat::Json {
        print_json(presets);
        return;
    }

    let mut table = new_table();
    table.set_header(vec![
        "ID",
        "Name",
        "Mode",
        "Patterns",
        "OneDrive",
        "Description",
    ]);
    for preset in presets {
        table.add_row(vec![
            Cell::new(&preset.id),
            Cell::new(&preset.name),
            Cell::new(format!("{:?}", preset.mode)),
            Cell::new(preset.family_name_patterns.len().to_string()),
            bool_cell(preset.remove_onedrive),
            Cell::new(&preset.description),
        ]);
    }
    println!("{table}");
}

pub fn print_preset_detail(preset: &Preset, format: OutputFormat) {
    if format == OutputFormat::Json {
        print_json(preset);
        return;
    }

    println!("Preset  : {} ({})", preset.name, preset.id);
    println!("Mode    : {:?}", preset.mode);
    println!(
        "OneDrive: {}",
        if preset.remove_onedrive {
            "yes (OneDriveSetup.exe /uninstall)"
        } else {
            "no"
        }
    );
    println!("Desc    : {}", preset.description);
    println!("\nInclude patterns:");
    for pat in &preset.family_name_patterns {
        println!("  + {pat}");
    }
    if !preset.exclude_patterns.is_empty() {
        println!("\nExclude patterns:");
        for pat in &preset.exclude_patterns {
            println!("  - {pat}");
        }
    }
}

pub fn print_plan(plan: &RemovalPlan, format: OutputFormat) {
    if format == OutputFormat::Json {
        print_json(plan);
        return;
    }

    println!(
        "Removal Plan | mode={:?} | in_use={:?} | restore_point={}",
        plan.mode, plan.in_use_policy, plan.create_restore_point
    );

    if !plan.items.is_empty() {
        let mut table = new_table();
        table.set_header(vec!["Order", "Name", "Family Name", "Risk", "Actions"]);
        for (idx, item) in plan.items.iter().enumerate() {
            let actions_summary = item
                .actions
                .iter()
                .map(|a| match a {
                    lunq_debloater_core::PlanAction::DeprovisionWinRt { .. } => "Deprovision",
                    lunq_debloater_core::PlanAction::FallbackDismDeprovision { .. } => "DISM?",
                    lunq_debloater_core::PlanAction::MarkAppxAllUserStore { .. } => "EndOfLife(TI)",
                    lunq_debloater_core::PlanAction::TerminatePackageProcesses { .. } => {
                        "KillProcs"
                    }
                    lunq_debloater_core::PlanAction::RemovePackageAllUsers { .. } => {
                        "RemoveAllUsers"
                    }
                })
                .collect::<Vec<_>>()
                .join(" -> ");
            table.add_row(vec![
                Cell::new((idx + 1).to_string()),
                Cell::new(&item.display_name),
                Cell::new(&item.family_name),
                risk_cell(item.risk_level),
                Cell::new(actions_summary),
            ]);
        }
        println!("{table}");
    } else {
        println!("Planned removals: 0");
    }

    if !plan.blocked.is_empty() {
        println!("\nBlocked packages ({}):", plan.blocked.len());
        let mut blocked_table = new_table();
        blocked_table.set_header(vec!["Package", "Reason"]);
        for blk in &plan.blocked {
            blocked_table.add_row(vec![
                Cell::new(&blk.family_name).fg(Color::Red),
                Cell::new(&blk.reason),
            ]);
        }
        println!("{blocked_table}");
    }
}

pub fn print_execution_report(
    report: &ExecutionReport,
    journal_path: Option<&Path>,
    format: OutputFormat,
) {
    if format == OutputFormat::Json {
        #[derive(Serialize)]
        struct JsonExecutionOutput<'a> {
            report: &'a ExecutionReport,
            journal_path: Option<&'a Path>,
        }
        print_json(&JsonExecutionOutput {
            report,
            journal_path,
        });
        return;
    }

    let rp_text = match &report.restore_point {
        RestorePointStatus::Created { sequence_number } => {
            format!("Created (seq #{sequence_number})")
        }
        RestorePointStatus::DisabledBySystem => "Disabled by system".to_string(),
        RestorePointStatus::Skipped => "Skipped".to_string(),
        RestorePointStatus::Failed(err) => format!("Failed ({err})"),
    };
    println!("Restore Point: {rp_text}");

    let mut table = new_table();
    table.set_header(vec!["Name", "Status", "Details"]);
    for res in &report.results {
        let (status_cell, details) = match &res.outcome {
            PackageExecutionOutcome::Removed => {
                let mut tags = Vec::new();
                if res.dism_fallback_used {
                    tags.push("DISM");
                }
                if res.end_of_life_applied {
                    tags.push("EndOfLife");
                }
                if !res.terminated_pids.is_empty() {
                    tags.push("ProcsStopped");
                }
                (Cell::new("Removed").fg(Color::Green), tags.join(", "))
            }
            PackageExecutionOutcome::DeferredUntilReboot => (
                Cell::new("Deferred").fg(Color::Yellow),
                "In use (0x80073D02); deferred until reboot (or retry with --in-use terminate)"
                    .to_string(),
            ),
            PackageExecutionOutcome::Skipped(reason) => {
                (Cell::new("Skipped").fg(Color::Cyan), reason.clone())
            }
            PackageExecutionOutcome::Failed {
                error,
                hresult,
                activity_id,
                ..
            } => {
                let mut parts = vec![error.clone()];
                if let Some(hr) = hresult {
                    parts.push(format!("0x{hr:08X}"));
                }
                if let Some(aid) = activity_id {
                    parts.push(format!("ActivityId={aid}"));
                }
                (Cell::new("Failed").fg(Color::Red), parts.join(" | "))
            }
        };
        table.add_row(vec![
            Cell::new(&res.display_name),
            status_cell,
            Cell::new(details),
        ]);
    }
    println!("{table}");

    if let Some(ar) = &report.journal.anti_resurrection {
        println!("\nAnti-Resurrection Applied:");
        print_anti_resurrection_report(ar, OutputFormat::Table);
    }

    if let Some(path) = journal_path {
        println!("Journal saved: {}", path.display());
    }
}

pub fn print_journal_list(paths: &[PathBuf], format: OutputFormat) {
    if format == OutputFormat::Json {
        let strings: Vec<String> = paths.iter().map(|p| p.display().to_string()).collect();
        print_json(&strings);
        return;
    }

    if paths.is_empty() {
        println!("No saved journals found.");
        return;
    }

    let mut table = new_table();
    table.set_header(vec!["#", "Journal Path"]);
    for (idx, path) in paths.iter().enumerate() {
        table.add_row(vec![(idx + 1).to_string(), path.display().to_string()]);
    }
    println!("{table}");
}

pub fn print_restore_outcomes(outcomes: &[(String, RestoreOutcome)], format: OutputFormat) {
    if format == OutputFormat::Json {
        #[derive(Serialize)]
        struct Entry<'a> {
            full_name: &'a str,
            outcome: &'a RestoreOutcome,
        }
        let entries: Vec<Entry<'_>> = outcomes
            .iter()
            .map(|(full_name, outcome)| Entry { full_name, outcome })
            .collect();
        print_json(&entries);
        return;
    }

    let mut table = new_table();
    table.set_header(vec!["Package", "Status", "Next Step"]);
    for (full_name, outcome) in outcomes {
        let (status, next) = match outcome {
            RestoreOutcome::Reregistered { .. } => (
                Cell::new("Reregistered").fg(Color::Green),
                "Manifest re-registered".to_string(),
            ),
            RestoreOutcome::NeedsRedownload {
                store_uri,
                winget_hint,
                ..
            } => (
                Cell::new("NeedsRedownload").fg(Color::Yellow),
                format!("{winget_hint}\n{store_uri}"),
            ),
            RestoreOutcome::Failed(err) => (Cell::new("Failed").fg(Color::Red), err.clone()),
        };
        table.add_row(vec![Cell::new(full_name), status, Cell::new(next)]);
    }
    println!("{table}");
}

pub fn print_anti_resurrection_report(report: &AntiResurrectionReport, format: OutputFormat) {
    if format == OutputFormat::Json {
        print_json(report);
        return;
    }

    let mut table = new_table();
    table.set_header(vec!["Tweak", "Status", "Details"]);
    table.add_row(vec![
        Cell::new("Enterprise Store Policy"),
        bool_cell(report.enterprise_policy_applied),
        Cell::new(
            report
                .enterprise_policy_skipped_reason
                .clone()
                .unwrap_or_else(|| {
                    format!(
                        "{} static RemovePackage + {} DynamicRemovalList",
                        report.enterprise_policy_static_pfns.len(),
                        report.enterprise_policy_dynamic_pfns.len()
                    )
                }),
        ),
    ]);
    table.add_row(vec![
        Cell::new("CloudContent Policies"),
        bool_cell(report.consumer_features_disabled),
        Cell::new("DisableWindowsConsumerFeatures=1, DisableCloudOptimizedContent=1"),
    ]);
    table.add_row(vec![
        Cell::new("ContentDeliveryManager (HKCU)"),
        bool_cell(report.silent_installed_apps_disabled),
        Cell::new("6 preinstall/content DWORDs = 0"),
    ]);
    table.add_row(vec![
        Cell::new("Default User Hive"),
        bool_cell(report.default_user_applied),
        Cell::new(r"C:\Users\Default\NTUSER.DAT"),
    ]);
    table.add_row(vec![
        Cell::new("Revert Snapshot"),
        Cell::new(format!("{} value(s)", report.dword_backups.len())),
        Cell::new("Exact pre-apply DWORD backup"),
    ]);
    println!("{table}");
}

pub fn print_onedrive_status(status: &OneDriveStatus, format: OutputFormat) {
    if format == OutputFormat::Json {
        print_json(status);
        return;
    }

    let mut table = new_table();
    table.set_header(vec!["Property", "Value"]);
    table.add_row(vec![Cell::new("Installed"), bool_cell(status.installed)]);
    table.add_row(vec![
        Cell::new("Setup Binary"),
        Cell::new(
            status
                .setup_exe_path
                .as_deref()
                .unwrap_or("Not found (System32 / SysWOW64)"),
        ),
    ]);
    table.add_row(vec![
        Cell::new("Install Paths"),
        Cell::new(if status.install_paths.is_empty() {
            "-".to_string()
        } else {
            status.install_paths.join("\n")
        }),
    ]);
    table.add_row(vec![
        Cell::new("Running PIDs"),
        Cell::new(if status.running_pids.is_empty() {
            "none".to_string()
        } else {
            status
                .running_pids
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        }),
    ]);
    table.add_row(vec![
        Cell::new("DisableFileSyncNGSC Policy"),
        bool_cell(status.policy_disabled),
    ]);
    println!("{table}");
}

pub fn print_onedrive_plan(plan: &OneDrivePlan, format: OutputFormat) {
    if format == OutputFormat::Json {
        print_json(plan);
        return;
    }

    println!(
        "OneDrive Removal Plan | restore_point={} | disable_policy={} | default_user={}",
        plan.options.create_restore_point,
        plan.options.disable_policy,
        plan.options.clean_default_user_run
    );

    if !plan.actions.is_empty() {
        let mut table = new_table();
        table.set_header(vec!["Step", "Action"]);
        for (idx, action) in plan.actions.iter().enumerate() {
            table.add_row(vec![Cell::new((idx + 1).to_string()), Cell::new(action)]);
        }
        println!("{table}");
    } else {
        println!("Planned actions: 0");
    }

    for warning in &plan.warnings {
        println!("Note: {warning}");
    }
}

pub fn print_onedrive_report(
    report: &OneDriveReport,
    report_path: Option<&Path>,
    format: OutputFormat,
) {
    if format == OutputFormat::Json {
        #[derive(Serialize)]
        struct JsonOneDriveOutput<'a> {
            report: &'a OneDriveReport,
            report_path: Option<&'a Path>,
        }
        print_json(&JsonOneDriveOutput {
            report,
            report_path,
        });
        return;
    }

    let rp_text = match &report.restore_point {
        RestorePointStatus::Created { sequence_number } => {
            format!("Created (seq #{sequence_number})")
        }
        RestorePointStatus::DisabledBySystem => "Disabled by system".to_string(),
        RestorePointStatus::Skipped => "Skipped".to_string(),
        RestorePointStatus::Failed(err) => format!("Failed ({err})"),
    };
    println!("Restore Point: {rp_text}");

    let mut table = new_table();
    table.set_header(vec!["Step", "Status", "Details"]);
    let uninstall_status = if report.uninstalled {
        Cell::new("yes").fg(Color::Green)
    } else if report.uninstall_exit_code.is_none() {
        Cell::new("skipped").fg(Color::Cyan)
    } else {
        Cell::new("no").fg(Color::Yellow)
    };
    table.add_row(vec![
        Cell::new("OneDrive Uninstall"),
        uninstall_status,
        Cell::new(match (&report.setup_exe_path, report.uninstall_exit_code) {
            (Some(exe), Some(code)) => format!("{exe} /uninstall (exit {code})"),
            (Some(_), None) => "Skipped (already uninstalled)".to_string(),
            (None, _) => "OneDriveSetup.exe not found".to_string(),
        }),
    ]);
    table.add_row(vec![
        Cell::new("Stopped Processes"),
        Cell::new(report.terminated_pids.len().to_string()),
        Cell::new(if report.terminated_pids.is_empty() {
            "none running".to_string()
        } else {
            report
                .terminated_pids
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        }),
    ]);
    table.add_row(vec![
        Cell::new("DisableFileSyncNGSC Policy"),
        bool_cell(report.policy_disabled),
        Cell::new(r"HKLM\SOFTWARE\Policies\Microsoft\Windows\OneDrive"),
    ]);
    table.add_row(vec![
        Cell::new("Default User Run Key"),
        bool_cell(report.default_user_cleaned),
        Cell::new(r"C:\Users\Default\NTUSER.DAT\...\Run\OneDriveSetup"),
    ]);
    println!("{table}");

    if let Some(hint) = &report.reinstall_hint {
        println!("Reinstall hint: {hint}");
    }
    if let Some(path) = report_path {
        println!("Report saved: {}", path.display());
    }
}

fn new_table() -> Table {
    let mut table = Table::new();
    table
        .load_preset(UTF8_FULL)
        .apply_modifier(UTF8_ROUND_CORNERS)
        .set_content_arrangement(ContentArrangement::Dynamic);
    table
}

fn bool_cell(val: bool) -> Cell {
    if val {
        Cell::new("yes").fg(Color::Green)
    } else {
        Cell::new("no").fg(Color::Yellow)
    }
}

fn risk_cell(risk: RiskLevel) -> Cell {
    match risk {
        RiskLevel::Removable => Cell::new("Removable").fg(Color::Green),
        RiskLevel::SystemNonRemovable => Cell::new("System (Expert)").fg(Color::Yellow),
        RiskLevel::FrameworkInUse => Cell::new("FrameworkInUse").fg(Color::Cyan),
        RiskLevel::Critical => Cell::new("Critical").fg(Color::Red),
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    let b = bytes as f64;
    if b >= GB {
        format!("{:.2} GiB", b / GB)
    } else if b >= MB {
        format!("{:.1} MiB", b / MB)
    } else if b >= KB {
        format!("{:.1} KiB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lunq_debloater_core::builtin_presets;

    #[test]
    fn format_bytes_scales_across_units() {
        assert_eq!(format_bytes(0), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024), "1.0 KiB");
        assert_eq!(format_bytes(1024 * 1024), "1.0 MiB");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.00 GiB");
    }

    #[test]
    fn presets_and_preflight_serialize_to_valid_json() {
        let presets = builtin_presets();
        let presets_json = serde_json::to_string_pretty(&presets).expect("serialize presets");
        let parsed: serde_json::Value =
            serde_json::from_str(&presets_json).expect("valid preset JSON");
        assert!(parsed.is_array());
        assert_eq!(parsed.as_array().unwrap().len(), 1);
        assert_eq!(parsed[0]["id"], "LUNQTWEAKS");
        assert_eq!(parsed[0]["remove_onedrive"], true);

        let env = EnvironmentCheck {
            is_elevated: false,
            windows_build: 26300,
            windows_edition: "Enterprise".to_string(),
            appxsvc_running: true,
            state_repository_running: true,
            trusted_installer_available: true,
            can_impersonate_trusted_installer: false,
            supports_store_removal_policy: true,
        };
        let env_json = serde_json::to_string(&env).expect("serialize preflight");
        let env_val: serde_json::Value =
            serde_json::from_str(&env_json).expect("valid preflight JSON");
        assert_eq!(env_val["windows_build"], 26300);
        assert_eq!(env_val["windows_edition"], "Enterprise");
        assert_eq!(env_val["supports_store_removal_policy"], true);
    }
}
