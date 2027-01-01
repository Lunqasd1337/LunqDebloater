use std::fs;
use std::path::{Path, PathBuf};

use windows::core::PCWSTR;
use windows::Win32::UI::Shell::SHLoadIndirectString;

use crate::backend::MetadataBackend;
use crate::model::RawPackageInfo;
use crate::native::{from_wide_null, to_wide_null};

pub struct NativeMetadataBackend;

impl NativeMetadataBackend {
    pub fn new() -> Self {
        Self
    }
}

impl Default for NativeMetadataBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl MetadataBackend for NativeMetadataBackend {
    fn resolve_localized_name(&self, raw: &RawPackageInfo) -> Option<String> {
        let display = raw.display_name.trim();
        if display.is_empty() {
            return None;
        }
        if !display.starts_with("ms-resource:") {
            return Some(display.to_string());
        }

        // Convert `ms-resource:Foo` -> `@{FullName?ms-resource://Name/Resources/Foo}`
        let resource_ref = if display.starts_with("ms-resource://") {
            format!("@{{{}?{display}}}", raw.full_name)
        } else {
            let key = display.trim_start_matches("ms-resource:");
            let normalized = if key.contains('/') {
                format!("ms-resource://{}/{key}", raw.name)
            } else {
                format!("ms-resource://{}/Resources/{key}", raw.name)
            };
            format!("@{{{}?{normalized}}}", raw.full_name)
        };

        load_indirect_string(&resource_ref)
    }

    fn resolve_icon_path(&self, raw: &RawPackageInfo) -> Option<String> {
        let install_dir = Path::new(raw.installed_path.as_deref()?);

        // First try the WinRT Logo URI if it points to a local file.
        if let Some(logo) = raw.logo_uri.as_deref() {
            if let Some(path) = try_resolve_asset_path(install_dir, logo) {
                return Some(path.to_string_lossy().into_owned());
            }
        }

        // Fallback: parse common logo attributes from AppxManifest.xml.
        let manifest_path = install_dir.join("AppxManifest.xml");
        let xml = fs::read_to_string(manifest_path).ok()?;
        for candidate in extract_manifest_logo_candidates(&xml) {
            if let Some(path) = try_resolve_asset_path(install_dir, &candidate) {
                return Some(path.to_string_lossy().into_owned());
            }
        }

        None
    }

    fn calculate_disk_size(&self, installed_path: &str) -> Option<u64> {
        let root = Path::new(installed_path);
        if !root.exists() {
            return None;
        }
        Some(dir_size_recursive(root))
    }
}

fn load_indirect_string(source: &str) -> Option<String> {
    let source_w = to_wide_null(source);
    let mut out = vec![0u16; 512];
    let hr = unsafe { SHLoadIndirectString(PCWSTR(source_w.as_ptr()), &mut out, None) };
    if hr.is_ok() {
        let s = from_wide_null(&out);
        (!s.is_empty()).then_some(s)
    } else {
        None
    }
}

fn extract_manifest_logo_candidates(xml: &str) -> Vec<String> {
    let mut candidates = Vec::new();
    for attr in ["Square44x44Logo=\"", "Square150x150Logo=\"", "Logo=\""] {
        if let Some(start) = xml.find(attr) {
            let rest = &xml[start + attr.len()..];
            if let Some(end) = rest.find('"') {
                let value = rest[..end].trim();
                if !value.is_empty() {
                    candidates.push(value.to_string());
                }
            }
        }
    }
    if let (Some(start), Some(end)) = (xml.find("<Logo>"), xml.find("</Logo>")) {
        if end > start + 6 {
            let value = xml[start + 6..end].trim();
            if !value.is_empty() {
                candidates.push(value.to_string());
            }
        }
    }
    candidates
}

fn try_resolve_asset_path(install_dir: &Path, raw_ref: &str) -> Option<PathBuf> {
    let cleaned = raw_ref
        .strip_prefix("file:///")
        .or_else(|| raw_ref.strip_prefix("file://"))
        .unwrap_or(raw_ref)
        .replace('/', "\\");

    let candidate = if Path::new(&cleaned).is_absolute() {
        PathBuf::from(&cleaned)
    } else {
        install_dir.join(&cleaned)
    };

    if candidate.is_file() {
        return Some(candidate);
    }

    let parent = candidate.parent()?;
    let stem = candidate.file_stem()?.to_string_lossy();
    let ext = candidate
        .extension()
        .map(|e| e.to_string_lossy().into_owned())
        .unwrap_or_else(|| "png".to_string());

    for suffix in [
        ".targetsize-48",
        ".targetsize-32",
        ".targetsize-24",
        ".scale-200",
        ".scale-150",
        ".scale-125",
        ".scale-100",
    ] {
        let variant = parent.join(format!("{stem}{suffix}.{ext}"));
        if variant.is_file() {
            return Some(variant);
        }
    }

    None
}

fn dir_size_recursive(path: &Path) -> u64 {
    let mut total = 0u64;
    let Ok(entries) = fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_file() {
            total = total.saturating_add(meta.len());
        } else if meta.is_dir() {
            total = total.saturating_add(dir_size_recursive(&entry.path()));
        }
    }
    total
}
