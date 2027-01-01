use std::path::PathBuf;

use clap::{Parser, Subcommand, ValueEnum};
use lunq_debloater_core::{InUsePolicy, RemovalMode, RiskLevel};

#[derive(Parser, Debug)]
#[command(
    name = "lunq-debloater",
    author,
    version,
    about = "Native Windows 11 26H2 UWP/MSIX debloater CLI (by Lunqasd1337)",
    long_about = "Inspect, plan, remove, and restore Windows 11 UWP/MSIX packages using native WinRT/DISM/Registry APIs."
)]
pub struct Cli {
    /// Output format for structured command data written to stdout.
    #[arg(long, value_enum, default_value_t = OutputFormat::Table, global = true)]
    pub format: OutputFormat,

    /// Increase log verbosity written to stderr (-v for info, -vv for debug).
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    pub verbose: u8,

    /// Suppress progress bars on stderr.
    #[arg(short, long, global = true)]
    pub quiet: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
pub enum OutputFormat {
    Table,
    Json,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
pub enum CliRiskFilter {
    Removable,
    System,
    Framework,
    Critical,
}

impl CliRiskFilter {
    pub fn matches(self, risk: RiskLevel) -> bool {
        matches!(
            (self, risk),
            (CliRiskFilter::Removable, RiskLevel::Removable)
                | (CliRiskFilter::System, RiskLevel::SystemNonRemovable)
                | (CliRiskFilter::Framework, RiskLevel::FrameworkInUse)
                | (CliRiskFilter::Critical, RiskLevel::Critical)
        )
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
pub enum CliRemovalMode {
    Safe,
    Expert,
}

impl From<CliRemovalMode> for RemovalMode {
    fn from(value: CliRemovalMode) -> Self {
        match value {
            CliRemovalMode::Safe => RemovalMode::Safe,
            CliRemovalMode::Expert => RemovalMode::Expert,
        }
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, ValueEnum)]
pub enum CliInUsePolicy {
    Defer,
    Terminate,
}

impl From<CliInUsePolicy> for InUsePolicy {
    fn from(value: CliInUsePolicy) -> Self {
        match value {
            CliInUsePolicy::Defer => InUsePolicy::DeferUntilReboot,
            CliInUsePolicy::Terminate => InUsePolicy::TerminateRunning,
        }
    }
}

#[derive(Subcommand, Debug)]
pub enum Commands {
    /// Inspect OS build, elevation status, servicing services, and policy support.
    Preflight,

    /// Enumerate installed and provisioned UWP/MSIX packages.
    Scan(ScanArgs),

    /// Browse and export built-in removal presets.
    Presets {
        #[command(subcommand)]
        action: PresetAction,
    },

    /// Build a removal plan (Dry-Run) and optionally remove matching packages.
    Remove(RemoveArgs),

    /// List removal journals or perform a soft native restore.
    Restore(RestoreArgs),

    /// Opt-in policies preventing Windows from silently reinstalling consumer apps.
    AntiResurrection {
        #[command(subcommand)]
        action: AntiResurrectionAction,
    },

    /// Inspect, uninstall (`OneDriveSetup.exe /uninstall`), or restore Microsoft OneDrive.
    #[command(name = "onedrive")]
    OneDrive {
        #[command(subcommand)]
        action: OneDriveAction,
    },
}

#[derive(clap::Args, Debug)]
pub struct ScanArgs {
    /// Filter packages by guard risk classification.
    #[arg(long, value_enum)]
    pub risk: Option<CliRiskFilter>,

    /// Show only provisioned packages.
    #[arg(long)]
    pub provisioned: bool,

    /// Case-insensitive substring filter on display name, family name, or full name.
    #[arg(long)]
    pub search: Option<String>,

    /// Resolve localized `ms-resource:` display names via SHLoadIndirectString.
    #[arg(long)]
    pub localize: bool,

    /// Resolve PNG icon paths from AppxManifest.xml.
    #[arg(long)]
    pub icons: bool,

    /// Calculate on-disk package directory sizes.
    #[arg(long)]
    pub sizes: bool,
}

#[derive(Subcommand, Debug)]
pub enum PresetAction {
    /// List available built-in presets.
    List,

    /// Show detailed rules for a built-in preset.
    Show {
        /// Preset identifier (e.g. `safe_bloat`, `gaming_clean`).
        id: String,
    },

    /// Export a built-in preset as JSON to a file.
    Export {
        /// Preset identifier.
        id: String,
        /// Destination JSON path.
        output: PathBuf,
    },
}

#[derive(clap::Args, Debug)]
pub struct RemoveArgs {
    /// Package FullName, FamilyName (PFN), or wildcard patterns (e.g. `*Clipchamp*`).
    pub targets: Vec<String>,

    /// Built-in preset ID (`safe_bloat`, `gaming_clean`) or path to a JSON preset file.
    #[arg(long)]
    pub preset: Option<String>,

    /// Interactively select packages using a terminal checklist.
    #[arg(short, long)]
    pub interactive: bool,

    /// Removal mode: `safe` (default) or `expert` (allows SystemNonRemovable via EndOfLife).
    #[arg(long, value_enum, default_value_t = CliRemovalMode::Safe)]
    pub mode: CliRemovalMode,

    /// Policy when target app processes are running (`defer` or `terminate`).
    #[arg(long, value_enum, default_value_t = CliInUsePolicy::Defer)]
    pub in_use: CliInUsePolicy,

    /// Only build and print the removal plan without modifying the system.
    #[arg(long)]
    pub dry_run: bool,

    /// Skip interactive confirmation prompt before removing packages.
    #[arg(short = 'y', long)]
    pub yes: bool,

    /// Do not create a Windows System Restore Point before removing packages.
    #[arg(long)]
    pub no_restore_point: bool,

    /// Allow Microsoft Store packages to be considered by GuardPolicy.
    #[arg(long)]
    pub allow_store: bool,

    /// Extra package name/family prefixes to treat as Critical (blocked).
    #[arg(long = "extra-critical")]
    pub extra_critical: Vec<String>,

    /// Custom output path for the saved removal journal JSON.
    #[arg(long, conflicts_with = "no_journal")]
    pub journal: Option<PathBuf>,

    /// Do not write a removal journal file after execution.
    #[arg(long)]
    pub no_journal: bool,

    /// After removal, also apply anti-resurrection policies (26H2 Store removal policy for removed PFNs, CloudContent, and 6 ContentDeliveryManager keys) and embed the revert snapshot in the journal.
    #[arg(long)]
    pub anti_resurrection: bool,

    /// With --anti-resurrection, also write the 6 ContentDeliveryManager keys into C:\Users\Default\NTUSER.DAT for new users.
    #[arg(long, requires = "anti_resurrection")]
    pub default_user: bool,
}

#[derive(clap::Args, Debug)]
pub struct RestoreArgs {
    /// Restore from a specific journal JSON file.
    #[arg(long, conflicts_with_all = ["latest", "list"])]
    pub journal: Option<PathBuf>,

    /// Restore from the most recent saved journal in `%LOCALAPPDATA%\LunqDebloater\journals`.
    #[arg(long, conflicts_with = "list")]
    pub latest: bool,

    /// List saved removal journals.
    #[arg(long)]
    pub list: bool,
}

#[derive(Subcommand, Debug)]
pub enum AntiResurrectionAction {
    /// Apply opt-in anti-resurrection registry policies.
    Apply {
        /// Package Family Names (PFNs) to add to the Enterprise/Education 26H2 removal policy.
        #[arg(long = "enterprise-policy")]
        enterprise_policy: Vec<String>,

        /// Skip disabling HKCU ContentDeliveryManager silent/OEM pre-installed apps.
        #[arg(long)]
        no_silent_apps: bool,

        /// Skip setting HKLM CloudContent DisableWindowsConsumerFeatures and DisableCloudOptimizedContent to 1.
        #[arg(long)]
        no_consumer_features: bool,

        /// Also write the 6 ContentDeliveryManager keys into C:\Users\Default\NTUSER.DAT for new users.
        #[arg(long)]
        default_user: bool,

        /// Save the resulting JSON report (used later by `anti-resurrection revert`).
        #[arg(long)]
        report: Option<PathBuf>,
    },

    /// Revert tweaks recorded in an anti-resurrection JSON report.
    Revert {
        /// Path to the JSON report previously written by `apply --report`.
        #[arg(long)]
        report: PathBuf,
    },
}

#[derive(Subcommand, Debug)]
pub enum OneDriveAction {
    /// Inspect OneDrive installation status, setup binary path, running PIDs, and policy state.
    Status,

    /// Uninstall OneDrive via `System32\OneDriveSetup.exe /uninstall` and optionally apply policies.
    Remove {
        /// Print the OneDrive removal plan without modifying the system.
        #[arg(long)]
        dry_run: bool,

        /// Skip interactive confirmation prompt before uninstalling.
        #[arg(short = 'y', long)]
        yes: bool,

        /// Do not create a Windows System Restore Point before uninstalling.
        #[arg(long)]
        no_restore_point: bool,

        /// Also set `HKLM\SOFTWARE\Policies\Microsoft\Windows\OneDrive\DisableFileSyncNGSC = 1`.
        #[arg(long)]
        disable_policy: bool,

        /// Also remove `OneDriveSetup` autostart from `C:\Users\Default\NTUSER.DAT\...\Run` for new users.
        #[arg(long)]
        default_user: bool,

        /// Force running `OneDriveSetup.exe /uninstall` even if OneDrive is not detected as installed.
        #[arg(long)]
        force: bool,

        /// Save the resulting JSON report (used later by `onedrive restore --report`).
        #[arg(long)]
        report: Option<PathBuf>,
    },

    /// Revert OneDrive policy changes from a report and optionally re-run `OneDriveSetup.exe`.
    Restore {
        /// Path to the JSON report previously written by `onedrive remove --report`.
        #[arg(long)]
        report: Option<PathBuf>,

        /// Also launch `OneDriveSetup.exe` to reinstall Microsoft OneDrive.
        #[arg(long)]
        reinstall: bool,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_remove_dry_run_with_preset_and_json_format() {
        let cli = Cli::try_parse_from([
            "lunq-debloater",
            "--format",
            "json",
            "-vv",
            "remove",
            "--preset",
            "gaming_clean",
            "--dry-run",
            "--extra-critical",
            "Microsoft.MicrosoftEdge.Stable",
        ])
        .unwrap();

        assert_eq!(cli.format, OutputFormat::Json);
        assert_eq!(cli.verbose, 2);
        match cli.command {
            Some(Commands::Remove(args)) => {
                assert_eq!(args.preset.as_deref(), Some("gaming_clean"));
                assert!(args.dry_run);
                assert_eq!(args.mode, CliRemovalMode::Safe);
                assert_eq!(args.extra_critical, vec!["Microsoft.MicrosoftEdge.Stable"]);
            }
            other => panic!("Unexpected command: {other:?}"),
        }
    }

    #[test]
    fn parses_no_subcommand_for_interactive_menu() {
        let cli = Cli::try_parse_from(["lunq-debloater"]).unwrap();
        assert!(cli.command.is_none());
        assert_eq!(cli.format, OutputFormat::Table);
    }

    #[test]
    fn rejects_conflicting_journal_flags() {
        let res = Cli::try_parse_from([
            "lunq-debloater",
            "remove",
            "*Clipchamp*",
            "--journal",
            "out.json",
            "--no-journal",
        ]);
        assert!(res.is_err());
    }

    #[test]
    fn parses_anti_resurrection_default_user_flag() {
        let cli = Cli::try_parse_from([
            "lunq-debloater",
            "anti-resurrection",
            "apply",
            "--default-user",
            "--enterprise-policy",
            "Clipchamp.Clipchamp_yxz26nhyzhsrt",
        ])
        .unwrap();

        match cli.command {
            Some(Commands::AntiResurrection {
                action:
                    AntiResurrectionAction::Apply {
                        enterprise_policy,
                        default_user,
                        ..
                    },
            }) => {
                assert!(default_user);
                assert_eq!(enterprise_policy, vec!["Clipchamp.Clipchamp_yxz26nhyzhsrt"]);
            }
            other => panic!("Unexpected command: {other:?}"),
        }
    }

    #[test]
    fn parses_remove_with_anti_resurrection_and_default_user() {
        let cli = Cli::try_parse_from([
            "lunq-debloater",
            "remove",
            "--preset",
            "gaming_clean",
            "--anti-resurrection",
            "--default-user",
            "--dry-run",
        ])
        .unwrap();

        match cli.command {
            Some(Commands::Remove(args)) => {
                assert!(args.anti_resurrection);
                assert!(args.default_user);
                assert!(args.dry_run);
            }
            other => panic!("Unexpected command: {other:?}"),
        }
    }

    #[test]
    fn rejects_remove_default_user_without_anti_resurrection() {
        let res =
            Cli::try_parse_from(["lunq-debloater", "remove", "*Clipchamp*", "--default-user"]);
        assert!(res.is_err());
    }

    #[test]
    fn parses_onedrive_remove_and_restore_flags() {
        let cli = Cli::try_parse_from([
            "lunq-debloater",
            "onedrive",
            "remove",
            "--dry-run",
            "--disable-policy",
            "--default-user",
            "--force",
            "--report",
            "od.json",
        ])
        .unwrap();

        match cli.command {
            Some(Commands::OneDrive {
                action:
                    OneDriveAction::Remove {
                        dry_run,
                        disable_policy,
                        default_user,
                        force,
                        report,
                        ..
                    },
            }) => {
                assert!(dry_run);
                assert!(disable_policy);
                assert!(default_user);
                assert!(force);
                assert_eq!(report, Some(PathBuf::from("od.json")));
            }
            other => panic!("Unexpected command: {other:?}"),
        }

        let restore_cli = Cli::try_parse_from([
            "lunq-debloater",
            "onedrive",
            "restore",
            "--report",
            "od.json",
            "--reinstall",
        ])
        .unwrap();

        match restore_cli.command {
            Some(Commands::OneDrive {
                action: OneDriveAction::Restore { report, reinstall },
            }) => {
                assert_eq!(report, Some(PathBuf::from("od.json")));
                assert!(reinstall);
            }
            other => panic!("Unexpected command: {other:?}"),
        }
    }
}
