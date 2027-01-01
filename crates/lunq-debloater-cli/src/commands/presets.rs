use std::fs;

use lunq_debloater_core::builtin_presets;

use crate::cli::{OutputFormat, PresetAction};
use crate::exit_codes::CliExit;
use crate::output::{print_error, print_preset_detail, print_presets};

pub fn run(action: &PresetAction, format: OutputFormat) -> CliExit {
    let presets = builtin_presets();

    match action {
        PresetAction::List => {
            print_presets(&presets, format);
            CliExit::Ok
        }
        PresetAction::Show { id } => {
            let Some(preset) = presets.iter().find(|p| p.id.eq_ignore_ascii_case(id)) else {
                print_error(
                    &format!("Preset '{id}' not found"),
                    CliExit::Error as u8,
                    format,
                );
                return CliExit::Error;
            };
            print_preset_detail(preset, format);
            CliExit::Ok
        }
        PresetAction::Export { id, output } => {
            let Some(preset) = presets.iter().find(|p| p.id.eq_ignore_ascii_case(id)) else {
                print_error(
                    &format!("Preset '{id}' not found"),
                    CliExit::Error as u8,
                    format,
                );
                return CliExit::Error;
            };
            let json = match preset.to_json() {
                Ok(j) => j,
                Err(err) => {
                    print_error(&err.to_string(), CliExit::Error as u8, format);
                    return CliExit::Error;
                }
            };
            if let Some(parent) = output.parent() {
                if !parent.as_os_str().is_empty() {
                    if let Err(err) = fs::create_dir_all(parent) {
                        print_error(&err.to_string(), CliExit::Error as u8, format);
                        return CliExit::Error;
                    }
                }
            }
            if let Err(err) = fs::write(output, json) {
                print_error(&err.to_string(), CliExit::Error as u8, format);
                return CliExit::Error;
            }
            if format == OutputFormat::Table {
                println!("Exported preset '{}' to {}", preset.id, output.display());
            } else {
                crate::output::print_json(preset);
            }
            CliExit::Ok
        }
    }
}
