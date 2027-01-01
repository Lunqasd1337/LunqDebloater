use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::anti_resurrection::AntiResurrectionReport;
use crate::error::CoreError;
use crate::model::PackageExecutionOutcome;

pub const JOURNAL_VERSION: u32 = 1;

/// Single package operation recorded for auditing and soft restore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalEntry {
    pub timestamp_unix: u64,
    pub full_name: String,
    pub family_name: String,
    pub display_name: String,
    pub manifest_path: Option<String>,
    pub created_registry_keys: Vec<String>,
    pub used_expert_mode: bool,
    pub outcome: PackageExecutionOutcome,
}

/// Serializable audit log of removals performed in an execution run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemovalJournal {
    pub version: u32,
    pub created_at_unix: u64,
    pub windows_build: u32,
    pub entries: Vec<JournalEntry>,
    /// Optional anti-resurrection report applied during the same `remove` run,
    /// enabling automatic lossless revert when restoring from this journal.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anti_resurrection: Option<AntiResurrectionReport>,
}

impl RemovalJournal {
    pub fn new(windows_build: u32) -> Self {
        Self {
            version: JOURNAL_VERSION,
            created_at_unix: current_unix_timestamp(),
            windows_build,
            entries: Vec::new(),
            anti_resurrection: None,
        }
    }

    pub fn push(&mut self, entry: JournalEntry) {
        self.entries.push(entry);
    }

    pub fn to_json(&self) -> Result<String, CoreError> {
        Ok(serde_json::to_string_pretty(self)?)
    }

    pub fn from_json(json: &str) -> Result<Self, CoreError> {
        Ok(serde_json::from_str(json)?)
    }

    pub fn save_to_file(&self, path: &Path) -> Result<(), CoreError> {
        let json = self.to_json()?;
        std::fs::write(path, json)?;
        Ok(())
    }

    pub fn load_from_file(path: &Path) -> Result<Self, CoreError> {
        let content = std::fs::read_to_string(path)?;
        Self::from_json(&content)
    }
}

pub fn current_unix_timestamp() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
