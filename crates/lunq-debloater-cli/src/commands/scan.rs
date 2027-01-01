use lunq_debloater_core::{DefaultGuardPolicy, ScanOptions, UwpEngine};

use crate::cli::{OutputFormat, ScanArgs};
use crate::exit_codes::{exit_code_for_error, CliExit};
use crate::output::{print_error, print_packages};

pub fn run(engine: &UwpEngine, args: &ScanArgs, format: OutputFormat) -> CliExit {
    let options = ScanOptions {
        resolve_localized_names: args.localize,
        resolve_icon_paths: args.icons,
        calculate_disk_size: args.sizes,
    };
    let policy = DefaultGuardPolicy::default();

    let packages = match engine.scan(&options, &policy) {
        Ok(list) => list,
        Err(err) => {
            let code = exit_code_for_error(&err);
            print_error(&err.to_string(), code as u8, format);
            return code;
        }
    };

    let search_lower = args.search.as_deref().map(str::to_ascii_lowercase);
    let filtered: Vec<_> = packages
        .into_iter()
        .filter(|pkg| {
            if let Some(risk_filter) = args.risk {
                if !risk_filter.matches(pkg.risk_level) {
                    return false;
                }
            }
            if args.provisioned && !pkg.raw.is_provisioned {
                return false;
            }
            if let Some(needle) = search_lower.as_deref() {
                let matched = pkg
                    .best_display_name()
                    .to_ascii_lowercase()
                    .contains(needle)
                    || pkg.raw.family_name.to_ascii_lowercase().contains(needle)
                    || pkg.raw.full_name.to_ascii_lowercase().contains(needle);
                if !matched {
                    return false;
                }
            }
            true
        })
        .collect();

    print_packages(&filtered, args.sizes, format);
    CliExit::Ok
}
