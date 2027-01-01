use indicatif::{ProgressBar, ProgressDrawTarget, ProgressStyle};
use lunq_debloater_core::ProgressEvent;

use crate::cli::OutputFormat;

/// Renders `ProgressEvent` updates strictly to `stderr` so `stdout` stays clean.
pub struct ProgressReporter {
    bar: Option<ProgressBar>,
}

impl ProgressReporter {
    pub fn new(format: OutputFormat, quiet: bool) -> Self {
        if quiet || format != OutputFormat::Table {
            return Self { bar: None };
        }

        let bar = ProgressBar::with_draw_target(Some(100), ProgressDrawTarget::stderr());
        if let Ok(style) =
            ProgressStyle::with_template("[{elapsed_precise}] [{bar:28.cyan/blue}] {pos:>3}% {msg}")
        {
            bar.set_style(style.progress_chars("=>-"));
        }
        Self { bar: Some(bar) }
    }

    pub fn handle_event(&self, event: ProgressEvent) {
        if let Some(bar) = &self.bar {
            bar.set_position(u64::from(event.percent.min(100)));
            bar.set_message(format!("[{:?}] {}", event.stage, event.message));
        }
    }

    pub fn finish(&self) {
        if let Some(bar) = &self.bar {
            bar.finish_and_clear();
        }
    }
}

impl Drop for ProgressReporter {
    fn drop(&mut self) {
        self.finish();
    }
}
