use std::process::ExitCode;

use lunq_debloater_core::{CoreError, ExecutionReport, PackageExecutionOutcome};

/// Semantic exit codes exposed by `lunq-debloater.exe`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CliExit {
    Ok = 0,
    Error = 1,
    PartialFailure = 2,
    ElevationRequired = 3,
    AllBlocked = 4,
    Cancelled = 130,
}

impl From<CliExit> for ExitCode {
    fn from(code: CliExit) -> Self {
        ExitCode::from(code as u8)
    }
}

pub fn exit_code_for_error(err: &CoreError) -> CliExit {
    match err {
        CoreError::ElevationRequired { .. } => CliExit::ElevationRequired,
        CoreError::Cancelled => CliExit::Cancelled,
        CoreError::CriticalPackageBlocked { .. } | CoreError::DependencyConflict { .. } => {
            CliExit::AllBlocked
        }
        _ => CliExit::Error,
    }
}

pub fn exit_code_for_report(report: &ExecutionReport) -> CliExit {
    let any_failed = report
        .results
        .iter()
        .any(|r| matches!(r.outcome, PackageExecutionOutcome::Failed { .. }));
    if any_failed {
        CliExit::PartialFailure
    } else {
        CliExit::Ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lunq_debloater_core::{PackageExecutionResult, RemovalJournal, RestorePointStatus};

    #[test]
    fn maps_core_errors_to_semantic_exit_codes() {
        assert_eq!(
            exit_code_for_error(&CoreError::ElevationRequired {
                action: "remove".to_string()
            }),
            CliExit::ElevationRequired
        );
        assert_eq!(
            exit_code_for_error(&CoreError::Cancelled),
            CliExit::Cancelled
        );
        assert_eq!(
            exit_code_for_error(&CoreError::CriticalPackageBlocked {
                family_name: "pkg".to_string(),
                reason: "critical".to_string(),
            }),
            CliExit::AllBlocked
        );
        assert_eq!(
            exit_code_for_error(&CoreError::PackageNotFound("x".to_string())),
            CliExit::Error
        );
    }

    #[test]
    fn maps_execution_report_partial_failure() {
        let ok_report = ExecutionReport {
            restore_point: RestorePointStatus::Skipped,
            results: vec![PackageExecutionResult {
                full_name: "a".to_string(),
                family_name: "a".to_string(),
                display_name: "A".to_string(),
                outcome: PackageExecutionOutcome::Removed,
                dism_fallback_used: false,
                end_of_life_applied: false,
                terminated_pids: vec![],
                created_registry_keys: vec![],
            }],
            journal: RemovalJournal::new(26300),
        };
        assert_eq!(exit_code_for_report(&ok_report), CliExit::Ok);

        let mut partial = ok_report;
        partial.results.push(PackageExecutionResult {
            full_name: "b".to_string(),
            family_name: "b".to_string(),
            display_name: "B".to_string(),
            outcome: PackageExecutionOutcome::Failed {
                error: "boom".to_string(),
                hresult: Some(0x80073CFA),
                activity_id: None,
                event_log: vec![],
            },
            dism_fallback_used: false,
            end_of_life_applied: false,
            terminated_pids: vec![],
            created_registry_keys: vec![],
        });
        assert_eq!(exit_code_for_report(&partial), CliExit::PartialFailure);
    }
}
