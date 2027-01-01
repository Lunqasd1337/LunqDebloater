use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use inquire::{Confirm, Select};
use lunq_debloater_core::{builtin_presets, EnvironmentCheck, Preset, UwpEngine};

use crate::cli::{
    AntiResurrectionAction, CliInUsePolicy, CliRemovalMode, CliRiskFilter, OneDriveAction,
    OutputFormat, RemoveArgs, RestoreArgs, ScanArgs,
};
use crate::commands;
use crate::exit_codes::CliExit;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuAction {
    RemoveInteractive,
    RemovePreset,
    OneDrive,
    Scan,
    OneDriveStatus,
    Preflight,
    Restore,
    AntiResurrection,
    Exit,
}

impl fmt::Display for MenuAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::RemoveInteractive => "Remove packages (interactive checklist)",
            Self::RemovePreset => "Remove using built-in preset (LUNQTWEAKS)",
            Self::OneDrive => "Remove Microsoft OneDrive (OneDriveSetup.exe /uninstall)",
            Self::Scan => "Scan installed & provisioned packages",
            Self::OneDriveStatus => "Scan Microsoft OneDrive status",
            Self::Preflight => "System preflight check",
            Self::Restore => "Journals & soft restore",
            Self::AntiResurrection => "Apply anti-resurrection policies",
            Self::Exit => "Exit",
        };
        f.write_str(label)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModeChoice {
    Safe,
    Expert,
}

impl fmt::Display for ModeChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Safe => f.write_str("Safe (recommended — removable user/store apps only)"),
            Self::Expert => f.write_str("Expert (also allows SystemNonRemovable via EndOfLife)"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InUseChoice {
    Defer,
    Terminate,
}

impl fmt::Display for InUseChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Defer => f.write_str("Defer until reboot if app is running (safe default)"),
            Self::Terminate => f.write_str(
                "Terminate running app processes first (needed for Widgets / background apps)",
            ),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScanChoice {
    Removable,
    All,
    Provisioned,
    System,
    Framework,
    Critical,
}

impl fmt::Display for ScanChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::Removable => "Removable packages only",
            Self::All => "All packages",
            Self::Provisioned => "Provisioned packages only",
            Self::System => "System (NonRemovable) packages",
            Self::Framework => "Framework (InUse) packages",
            Self::Critical => "Critical (blocked) packages",
        };
        f.write_str(label)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RestoreChoice {
    List,
    Latest,
    Back,
}

impl fmt::Display for RestoreChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::List => "List saved removal journals",
            Self::Latest => "Restore from latest journal",
            Self::Back => "Back to main menu",
        };
        f.write_str(label)
    }
}

#[derive(Debug, Clone)]
struct PresetChoice {
    id: String,
    label: String,
}

impl fmt::Display for PresetChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label)
    }
}

fn format_banner(version: &str, env: &EnvironmentCheck) -> String {
    let role = if env.is_elevated {
        "Administrator"
    } else {
        "Standard User (read-only)"
    };
    format!(
        "LunqDebloater v{version} | Windows Build {} ({}) | {role}",
        env.windows_build, env.windows_edition
    )
}

fn build_preset_choices(presets: &[Preset]) -> Vec<PresetChoice> {
    presets
        .iter()
        .map(|p| PresetChoice {
            id: p.id.clone(),
            label: format!("{} — {} ({})", p.id, p.name, p.description),
        })
        .collect()
}

pub fn run(engine: &UwpEngine, quiet: bool, cancel: Arc<AtomicBool>) -> CliExit {
    let env = engine.preflight();
    println!("\n{}", format_banner(env!("CARGO_PKG_VERSION"), &env));
    if !env.is_elevated {
        eprintln!(
            "Note: running without Administrator privileges. Re-run as Administrator to remove packages or apply policies."
        );
    }
    println!();

    let actions = vec![
        MenuAction::RemoveInteractive,
        MenuAction::RemovePreset,
        MenuAction::OneDrive,
        MenuAction::Scan,
        MenuAction::OneDriveStatus,
        MenuAction::Preflight,
        MenuAction::Restore,
        MenuAction::AntiResurrection,
        MenuAction::Exit,
    ];

    loop {
        cancel.store(false, Ordering::SeqCst);

        let choice = match Select::new("Select an action:", actions.clone()).prompt() {
            Ok(action) => action,
            Err(_) => return CliExit::Ok,
        };

        println!();
        match choice {
            MenuAction::RemoveInteractive => {
                run_interactive_remove(engine, env.is_elevated, quiet, Arc::clone(&cancel));
            }
            MenuAction::RemovePreset => {
                run_preset_remove(engine, env.is_elevated, quiet, Arc::clone(&cancel));
            }
            MenuAction::OneDrive => {
                run_onedrive(engine, env.is_elevated, Arc::clone(&cancel));
            }
            MenuAction::Scan => run_scan(engine),
            MenuAction::OneDriveStatus => {
                let _ = commands::onedrive::run(
                    engine,
                    &OneDriveAction::Status,
                    OutputFormat::Table,
                    Arc::clone(&cancel),
                );
            }
            MenuAction::Preflight => {
                let _ = commands::preflight::run(engine, OutputFormat::Table);
            }
            MenuAction::Restore => run_restore(engine),
            MenuAction::AntiResurrection => run_anti_resurrection(engine),
            MenuAction::Exit => return CliExit::Ok,
        }
        println!();
    }
}

fn run_interactive_remove(
    engine: &UwpEngine,
    is_elevated: bool,
    quiet: bool,
    cancel: Arc<AtomicBool>,
) {
    if !is_elevated {
        eprintln!(
            "Administrator privileges are required to remove packages. Re-run LunqDebloater as Administrator (or use `lunq-debloater remove --dry-run` for preview)."
        );
        return;
    }

    let mode_choice = match Select::new(
        "Select removal mode:",
        vec![ModeChoice::Safe, ModeChoice::Expert],
    )
    .prompt()
    {
        Ok(m) => m,
        Err(_) => return,
    };

    let in_use_choice = match Select::new(
        "If a selected package is currently running:",
        vec![InUseChoice::Defer, InUseChoice::Terminate],
    )
    .prompt()
    {
        Ok(choice) => choice,
        Err(_) => return,
    };

    let args = RemoveArgs {
        targets: Vec::new(),
        preset: None,
        interactive: true,
        mode: match mode_choice {
            ModeChoice::Safe => CliRemovalMode::Safe,
            ModeChoice::Expert => CliRemovalMode::Expert,
        },
        in_use: match in_use_choice {
            InUseChoice::Defer => CliInUsePolicy::Defer,
            InUseChoice::Terminate => CliInUsePolicy::Terminate,
        },
        dry_run: false,
        yes: false,
        no_restore_point: false,
        allow_store: false,
        extra_critical: Vec::new(),
        journal: None,
        no_journal: false,
        anti_resurrection: false,
        default_user: false,
    };

    let _ = commands::remove::run(engine, &args, OutputFormat::Table, quiet, cancel);
}

fn run_preset_remove(engine: &UwpEngine, is_elevated: bool, quiet: bool, cancel: Arc<AtomicBool>) {
    if !is_elevated {
        eprintln!(
            "Administrator privileges are required to remove packages. Re-run LunqDebloater as Administrator (or use `lunq-debloater remove --dry-run` for preview)."
        );
        return;
    }

    let choices = build_preset_choices(&builtin_presets());
    let selected = match Select::new("Select a built-in preset:", choices).prompt() {
        Ok(c) => c,
        Err(_) => return,
    };

    let in_use_choice = match Select::new(
        "If a selected package is currently running:",
        vec![InUseChoice::Terminate, InUseChoice::Defer],
    )
    .prompt()
    {
        Ok(choice) => choice,
        Err(_) => return,
    };

    let (anti_resurrection, default_user) = match Confirm::new(
        "Also enable anti-resurrection (26H2 Store policy + CloudContent + 6 CDM keys)?",
    )
    .with_default(false)
    .prompt()
    {
        Ok(true) => {
            let du = match Confirm::new(
                r"Also apply 6 CDM keys to C:\Users\Default\NTUSER.DAT for new users?",
            )
            .with_default(false)
            .prompt()
            {
                Ok(v) => v,
                Err(_) => return,
            };
            (true, du)
        }
        Ok(false) => (false, false),
        Err(_) => return,
    };

    let args = RemoveArgs {
        targets: Vec::new(),
        preset: Some(selected.id),
        interactive: false,
        mode: CliRemovalMode::Safe,
        in_use: match in_use_choice {
            InUseChoice::Defer => CliInUsePolicy::Defer,
            InUseChoice::Terminate => CliInUsePolicy::Terminate,
        },
        dry_run: false,
        yes: false,
        no_restore_point: false,
        allow_store: false,
        extra_critical: Vec::new(),
        journal: None,
        no_journal: false,
        anti_resurrection,
        default_user,
    };

    let _ = commands::remove::run(engine, &args, OutputFormat::Table, quiet, cancel);
}

fn run_onedrive(engine: &UwpEngine, is_elevated: bool, cancel: Arc<AtomicBool>) {
    let status = engine.onedrive_status();
    crate::output::print_onedrive_status(&status, OutputFormat::Table);
    println!();

    if !is_elevated {
        eprintln!(
            "Administrator privileges are required to uninstall OneDrive. Re-run LunqDebloater as Administrator (or use `lunq-debloater onedrive remove --dry-run` for preview)."
        );
        return;
    }

    let already_removed = !status.installed && status.running_pids.is_empty();
    if already_removed {
        println!("Microsoft OneDrive is already uninstalled.");
        match Confirm::new(
            "OneDrive is not installed. Configure OneDrive policies (DisableFileSyncNGSC / Default User) anyway?",
        )
        .with_default(false)
        .prompt()
        {
            Ok(true) => {}
            Ok(false) | Err(_) => return,
        }
    }

    let disable_policy = match Confirm::new(
        r"Disable OneDrive via Group Policy (HKLM\...\OneDrive\DisableFileSyncNGSC = 1)?",
    )
    .with_default(false)
    .prompt()
    {
        Ok(v) => v,
        Err(_) => return,
    };

    let default_user = match Confirm::new(
        r"Remove OneDriveSetup autostart from C:\Users\Default\NTUSER.DAT for new users?",
    )
    .with_default(false)
    .prompt()
    {
        Ok(v) => v,
        Err(_) => return,
    };

    if already_removed && !disable_policy && !default_user {
        println!("No actions selected.");
        return;
    }

    let action = OneDriveAction::Remove {
        dry_run: false,
        yes: false,
        no_restore_point: false,
        disable_policy,
        default_user,
        force: false,
        report: None,
    };
    let _ = commands::onedrive::run(engine, &action, OutputFormat::Table, cancel);
}

fn run_scan(engine: &UwpEngine) {
    let filter = match Select::new(
        "Select packages to display:",
        vec![
            ScanChoice::Removable,
            ScanChoice::All,
            ScanChoice::Provisioned,
            ScanChoice::System,
            ScanChoice::Framework,
            ScanChoice::Critical,
        ],
    )
    .prompt()
    {
        Ok(f) => f,
        Err(_) => return,
    };

    let args = ScanArgs {
        risk: match filter {
            ScanChoice::Removable => Some(CliRiskFilter::Removable),
            ScanChoice::System => Some(CliRiskFilter::System),
            ScanChoice::Framework => Some(CliRiskFilter::Framework),
            ScanChoice::Critical => Some(CliRiskFilter::Critical),
            ScanChoice::All | ScanChoice::Provisioned => None,
        },
        provisioned: filter == ScanChoice::Provisioned,
        search: None,
        localize: true,
        icons: false,
        sizes: false,
    };

    let _ = commands::scan::run(engine, &args, OutputFormat::Table);
}

fn run_restore(engine: &UwpEngine) {
    let choice = match Select::new(
        "Restore action:",
        vec![
            RestoreChoice::List,
            RestoreChoice::Latest,
            RestoreChoice::Back,
        ],
    )
    .prompt()
    {
        Ok(c) => c,
        Err(_) => return,
    };

    match choice {
        RestoreChoice::List => {
            let args = RestoreArgs {
                journal: None,
                latest: false,
                list: true,
            };
            let _ = commands::restore::run(engine, &args, OutputFormat::Table);
        }
        RestoreChoice::Latest => {
            if let Ok(true) =
                Confirm::new("Restore packages from the latest saved removal journal?")
                    .with_default(false)
                    .prompt()
            {
                let args = RestoreArgs {
                    journal: None,
                    latest: true,
                    list: false,
                };
                let _ = commands::restore::run(engine, &args, OutputFormat::Table);
            }
        }
        RestoreChoice::Back => {}
    }
}

fn run_anti_resurrection(engine: &UwpEngine) {
    match Confirm::new(
        "Apply anti-resurrection policies (HKLM CloudContent + 6 HKCU ContentDeliveryManager keys)?",
    )
    .with_default(false)
    .prompt()
    {
        Ok(true) => {}
        Ok(false) | Err(_) => return,
    }

    let default_user =
        match Confirm::new(r"Also apply 6 CDM keys to C:\Users\Default\NTUSER.DAT for new users?")
            .with_default(false)
            .prompt()
        {
            Ok(v) => v,
            Err(_) => return,
        };

    let action = AntiResurrectionAction::Apply {
        enterprise_policy: Vec::new(),
        no_silent_apps: false,
        no_consumer_features: false,
        default_user,
        report: None,
    };
    let _ = commands::anti_resurrection::run(engine, &action, OutputFormat::Table);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_banner_for_elevated_and_standard_users() {
        let mut info = EnvironmentCheck {
            is_elevated: true,
            can_impersonate_trusted_installer: true,
            windows_build: 26300,
            windows_edition: "Enterprise".to_string(),
            supports_store_removal_policy: true,
            appxsvc_running: true,
            state_repository_running: true,
            trusted_installer_available: true,
        };

        let elevated_banner = format_banner("0.4.0", &info);
        assert!(elevated_banner.contains("v0.4.0"));
        assert!(elevated_banner.contains("26300"));
        assert!(elevated_banner.contains("Enterprise"));
        assert!(elevated_banner.contains("Administrator"));

        info.is_elevated = false;
        let standard_banner = format_banner("0.4.0", &info);
        assert!(standard_banner.contains("Standard User"));
    }

    #[test]
    fn builds_preset_choices_from_builtin_presets() {
        let presets = builtin_presets();
        let choices = build_preset_choices(&presets);
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].id, "LUNQTWEAKS");
    }
}
