use lunq_debloater_core::{RemovalJournal, RestoreOutcome, UwpEngine};

use crate::cli::{OutputFormat, RestoreArgs};
use crate::exit_codes::CliExit;
use crate::journal_store::{default_journals_dir, latest_journal_in, list_journals_in};
use crate::output::{print_error, print_journal_list, print_restore_outcomes};

pub fn run(engine: &UwpEngine, args: &RestoreArgs, format: OutputFormat) -> CliExit {
    if args.list {
        match list_journals_in(&default_journals_dir()) {
            Ok(files) => {
                print_journal_list(&files, format);
                return CliExit::Ok;
            }
            Err(err) => {
                print_error(&err.to_string(), CliExit::Error as u8, format);
                return CliExit::Error;
            }
        }
    }

    let journal_path = if let Some(path) = args.journal.clone() {
        path
    } else if args.latest {
        match latest_journal_in(&default_journals_dir()) {
            Ok(Some(path)) => path,
            Ok(None) => {
                print_error(
                    "No saved journals found in %LOCALAPPDATA%\\LunqDebloater\\journals",
                    CliExit::Error as u8,
                    format,
                );
                return CliExit::Error;
            }
            Err(err) => {
                print_error(&err.to_string(), CliExit::Error as u8, format);
                return CliExit::Error;
            }
        }
    } else {
        print_error(
            "Specify --latest, --journal <path>, or --list",
            CliExit::Error as u8,
            format,
        );
        return CliExit::Error;
    };

    let journal = match RemovalJournal::load_from_file(&journal_path) {
        Ok(j) => j,
        Err(err) => {
            print_error(
                &format!("Failed to load journal '{}': {err}", journal_path.display()),
                CliExit::Error as u8,
                format,
            );
            return CliExit::Error;
        }
    };

    if !engine.preflight().is_elevated {
        print_error(
            "Administrator privileges are required to restore packages and clean AppxAllUserStore keys.",
            CliExit::ElevationRequired as u8,
            format,
        );
        return CliExit::ElevationRequired;
    }

    let outcomes = engine.restore_journal(&journal);
    print_restore_outcomes(&outcomes, format);

    let any_failed = outcomes
        .iter()
        .any(|(_, o)| matches!(o, RestoreOutcome::Failed(_)));
    if any_failed {
        CliExit::PartialFailure
    } else {
        CliExit::Ok
    }
}
