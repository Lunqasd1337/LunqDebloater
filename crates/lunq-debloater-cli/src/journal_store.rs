use std::fs;
use std::path::{Path, PathBuf};

use lunq_debloater_core::{CoreError, RemovalJournal};

/// Returns `%LOCALAPPDATA%\LunqDebloater\journals` (or `./lunq-journals` fallback).
pub fn default_journals_dir() -> PathBuf {
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        PathBuf::from(local_app_data)
            .join("LunqDebloater")
            .join("journals")
    } else {
        PathBuf::from("lunq-journals")
    }
}

pub fn default_journal_path(timestamp_unix: u64) -> PathBuf {
    default_journals_dir().join(format!("journal-{timestamp_unix}.json"))
}

pub fn save_journal(
    journal: &RemovalJournal,
    custom_path: Option<&Path>,
) -> Result<PathBuf, CoreError> {
    let target = match custom_path {
        Some(path) => path.to_path_buf(),
        None => default_journal_path(journal.created_at_unix),
    };
    if let Some(parent) = target.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    journal.save_to_file(&target)?;
    Ok(target)
}

/// Lists `*.json` journal files inside `dir`, sorted newest-first by filename.
pub fn list_journals_in(dir: &Path) -> Result<Vec<PathBuf>, std::io::Error> {
    if !dir.exists() {
        return Ok(Vec::new());
    }

    let mut files = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.eq_ignore_ascii_case("json"))
                .unwrap_or(false)
        {
            files.push(path);
        }
    }

    files.sort_by(|a, b| b.file_name().cmp(&a.file_name()));
    Ok(files)
}

pub fn latest_journal_in(dir: &Path) -> Result<Option<PathBuf>, std::io::Error> {
    Ok(list_journals_in(dir)?.into_iter().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_lists_and_finds_latest_journal() {
        let temp_dir = std::env::temp_dir().join(format!(
            "lunq_cli_journal_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&temp_dir);

        let mut j1 = RemovalJournal::new(26300);
        j1.created_at_unix = 1000;
        let mut j2 = RemovalJournal::new(26300);
        j2.created_at_unix = 2000;

        let p1 = temp_dir.join("journal-1000.json");
        let p2 = temp_dir.join("journal-2000.json");

        save_journal(&j1, Some(&p1)).unwrap();
        save_journal(&j2, Some(&p2)).unwrap();

        let listed = list_journals_in(&temp_dir).unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0], p2);
        assert_eq!(listed[1], p1);
        assert_eq!(latest_journal_in(&temp_dir).unwrap(), Some(p2));

        let _ = fs::remove_dir_all(&temp_dir);
    }
}
