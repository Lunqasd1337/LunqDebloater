use std::path::Path;
use std::sync::Arc;

use tracing::warn;

use crate::backend::BackendSet;
use crate::journal::{JournalEntry, RemovalJournal};
use crate::model::RestoreOutcome;

/// Subkey prefix used by Windows to track deprovisioned AppX packages.
pub const DEPROVISIONED_KEY_PREFIX: &str =
    r"SOFTWARE\Microsoft\Windows\CurrentVersion\Appx\AppxAllUserStore\Deprovisioned";

/// Attempts a soft native restore for a single `JournalEntry`.
pub fn restore_entry(entry: &JournalEntry, backends: &BackendSet) -> RestoreOutcome {
    let mut keys_to_remove = entry.created_registry_keys.clone();
    let deprov_key = format!(r"{DEPROVISIONED_KEY_PREFIX}\{}", entry.family_name);
    if !keys_to_remove
        .iter()
        .any(|k| k.eq_ignore_ascii_case(&deprov_key))
    {
        keys_to_remove.push(deprov_key);
    }

    if entry.used_expert_mode {
        let registry = Arc::clone(&backends.registry);
        let keys = keys_to_remove.clone();
        let ti_res = backends.privileges.run_as_trusted_installer(&mut || {
            for key in &keys {
                let _ = registry.delete_key_tree(key);
            }
            Ok(())
        });
        if let Err(err) = ti_res {
            warn!(
                package = %entry.full_name,
                error = %err,
                "TrustedInstaller unavailable during restore; trying standard Admin deletion"
            );
            for key in &keys_to_remove {
                let _ = backends.registry.delete_key_tree(key);
            }
        }
    } else {
        for key in &keys_to_remove {
            if let Err(err) = backends.registry.delete_key_tree(key) {
                // Retry once via TrustedInstaller if direct delete failed.
                let registry = Arc::clone(&backends.registry);
                let key_clone = key.clone();
                let _ = backends
                    .privileges
                    .run_as_trusted_installer(&mut || registry.delete_key_tree(&key_clone));
                warn!(key = %key, error = %err, "Retried registry cleanup via TrustedInstaller");
            }
        }
    }

    if let Some(manifest_path) = entry.manifest_path.as_deref() {
        if Path::new(manifest_path).exists() {
            match backends
                .packages
                .register_package_by_manifest(manifest_path)
            {
                Ok(out) if out.success => {
                    return RestoreOutcome::Reregistered {
                        full_name: entry.full_name.clone(),
                    };
                }
                Ok(out) => {
                    warn!(
                        package = %entry.full_name,
                        hresult = format!("0x{:08X}", out.effective_hresult()),
                        error = %out.error_text,
                        "Manifest re-registration failed; falling back to redownload hint"
                    );
                }
                Err(err) => {
                    warn!(
                        package = %entry.full_name,
                        error = %err,
                        "Manifest re-registration error; falling back to redownload hint"
                    );
                }
            }
        }
    }

    RestoreOutcome::NeedsRedownload {
        family_name: entry.family_name.clone(),
        store_uri: format!("ms-windows-store://pdp/?PFN={}", entry.family_name),
        winget_hint: format!("winget install --id {} --source msstore", entry.family_name),
    }
}

/// Restores all entries recorded in a `RemovalJournal`.
/// If the journal contains an embedded `anti_resurrection` report, it is reverted first
/// so policy blocks are cleared before attempting package re-registration/reinstall.
pub fn restore_journal(
    journal: &RemovalJournal,
    backends: &BackendSet,
) -> Vec<(String, RestoreOutcome)> {
    if let Some(ar_report) = &journal.anti_resurrection {
        if let Err(err) = crate::anti_resurrection::revert_anti_resurrection(
            ar_report,
            backends.registry.as_ref(),
        ) {
            warn!(
                error = %err,
                "Failed to revert embedded anti-resurrection policies during restore"
            );
        }
    }

    journal
        .entries
        .iter()
        .map(|entry| (entry.full_name.clone(), restore_entry(entry, backends)))
        .collect()
}
