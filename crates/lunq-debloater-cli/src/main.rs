mod cli;
mod commands;
mod exit_codes;
mod journal_store;
mod output;
mod progress;

use std::io::{self, IsTerminal};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use clap::{CommandFactory, Parser};
use lunq_debloater_core::UwpEngine;
use tracing_subscriber::EnvFilter;

use crate::cli::{Cli, Commands, OutputFormat};
use crate::exit_codes::{exit_code_for_error, CliExit};
use crate::output::print_error;

fn main() -> ExitCode {
    let args = Cli::parse();
    init_tracing(args.verbose);

    if args.command.is_none() {
        if args.format == OutputFormat::Json {
            print_error(
                "No subcommand provided. Interactive menu is unavailable with --format json.",
                CliExit::Error as u8,
                args.format,
            );
            return ExitCode::from(CliExit::Error);
        }
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            let _ = Cli::command().print_help();
            println!();
            return ExitCode::from(CliExit::Error);
        }
    }

    let cancel = Arc::new(AtomicBool::new(false));
    install_ctrlc_handler(Arc::clone(&cancel));

    let engine = match UwpEngine::new() {
        Ok(e) => e,
        Err(err) => {
            let code = exit_code_for_error(&err);
            print_error(&err.to_string(), code as u8, args.format);
            return ExitCode::from(code);
        }
    };

    let exit = match &args.command {
        None => commands::menu::run(&engine, args.quiet, cancel),
        Some(Commands::Preflight) => commands::preflight::run(&engine, args.format),
        Some(Commands::Scan(scan_args)) => commands::scan::run(&engine, scan_args, args.format),
        Some(Commands::Presets { action }) => commands::presets::run(action, args.format),
        Some(Commands::Remove(remove_args)) => {
            commands::remove::run(&engine, remove_args, args.format, args.quiet, cancel)
        }
        Some(Commands::Restore(restore_args)) => {
            commands::restore::run(&engine, restore_args, args.format)
        }
        Some(Commands::AntiResurrection { action }) => {
            commands::anti_resurrection::run(&engine, action, args.format)
        }
        Some(Commands::OneDrive { action }) => {
            commands::onedrive::run(&engine, action, args.format, cancel)
        }
    };

    ExitCode::from(exit)
}

fn init_tracing(verbosity: u8) {
    let level = match verbosity {
        0 => "warn",
        1 => "info",
        _ => "debug",
    };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(level));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(io::stderr)
        .try_init();
}

fn install_ctrlc_handler(cancel: Arc<AtomicBool>) {
    let _ = ctrlc::set_handler(move || {
        if cancel.swap(true, Ordering::SeqCst) {
            eprintln!("\nForce exiting.");
            std::process::exit(CliExit::Cancelled as i32);
        }
        eprintln!("\nCancellation requested... press Ctrl+C again to force quit.");
    });
}
