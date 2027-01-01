use lunq_debloater_core::UwpEngine;

use crate::cli::OutputFormat;
use crate::exit_codes::CliExit;
use crate::output::print_preflight;

pub fn run(engine: &UwpEngine, format: OutputFormat) -> CliExit {
    let env = engine.preflight();
    print_preflight(&env, format);
    CliExit::Ok
}
