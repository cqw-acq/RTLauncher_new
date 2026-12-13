use super::types::ThemeManifest;
use super::validate::{parse_theme_manifest, verify_integrity};
use super::{archive_error, ThemeStoreError};
use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek};
use std::path::Component;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy)]
pub struct ArchiveLimits {
    pub max_files: usize,
    pub max_file_size: u64,
    pub max_total_size: u64,
}

impl Default for ArchiveLimits {
    fn default() -> Self {
        Self {
            max_files: 1_024,
            max_file_size: 16 * 1024 * 1024,
            max_total_size: 64 * 1024 * 1024,
        }
    }
}

#[derive(Debug)]
pub struct InspectedThemeArchive {
    pub manifest: ThemeManifest,
    pub file_count: usize,
    pub total_uncompressed_size: u64,
}

pub fn validate_archive_entry(name: &str) -> Result<PathBuf, ThemeStoreError> {
    if name.is_empty()
        || name.starts_with('/')
        || name.starts_with('\\')
        || name.contains('\\')
        || name.contains("//")
        || name.as_bytes().get(1) == Some(&b':')
    {
        return Err(archive_error(
            "THEME_ARCHIVE_PATH_INVALID",
            format!("Archive entry has an unsafe path: {name}"),
        ));
    }

    let normalized = name.trim_end_matches('/');
    if normalized.is_empty() {
        return Err(archive_error(
            "THEME_ARCHIVE_PATH_INVALID",
            "Archive entry path is empty.",
        ));
    }
    let path = PathBuf::from(normalized);
    if !path
        .components()
        .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err(archive_error(
            "THEME_ARCHIVE_PATH_INVALID",
            format!("Archive entry leaves the install directory: {name}"),
        ));
    }
    Ok(path)
}

pub fn inspect_theme_archive<R: Read + Seek>(
    reader: R,
    limits: ArchiveLimits,
) -> Result<InspectedThemeArchive, ThemeStoreError> {
    let mut archive = zip::ZipArchive::new(reader).map_err(|error| {
        archive_error(
            "THEME_ARCHIVE_INVALID",
            format!("Cannot open Theme archive: {error}"),
        )
    })?;
    let mut seen = HashSet::new();
    let mut files = HashMap::<String, Vec<u8>>::new();
    let mut file_count = 0usize;
    let mut total_uncompressed_size = 0u64;

    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|error| {
            archive_error(
                "THEME_ARCHIVE_INVALID",
                format!("Cannot read Theme archive entry: {error}"),
            )
        })?;
        let path = validate_archive_entry(entry.name())?;
        let normalized = path.to_string_lossy().replace('\\', "/");
        if !seen.insert(normalized.clone()) {
            return Err(archive_error(
                "THEME_ARCHIVE_DUPLICATE_FILE",
                format!("Archive entry is duplicated: {normalized}"),
            ));
        }
        if entry.is_dir() {
            continue;
        }

        let declared_size = entry.size();
        file_count += 1;
        if file_count > limits.max_files || declared_size > limits.max_file_size {
            return Err(archive_error(
                "THEME_ARCHIVE_LIMIT_EXCEEDED",
                format!("Archive entry exceeds a package limit: {normalized}"),
            ));
        }
        total_uncompressed_size = total_uncompressed_size
            .checked_add(declared_size)
            .ok_or_else(|| {
                archive_error("THEME_ARCHIVE_LIMIT_EXCEEDED", "Archive size overflowed.")
            })?;
        if total_uncompressed_size > limits.max_total_size {
            return Err(archive_error(
                "THEME_ARCHIVE_LIMIT_EXCEEDED",
                "Archive total size exceeds the package limit.",
            ));
        }

        let mut content = Vec::with_capacity(declared_size as usize);
        entry
            .by_ref()
            .take(declared_size.saturating_add(1))
            .read_to_end(&mut content)
            .map_err(|error| {
                archive_error(
                    "THEME_ARCHIVE_INVALID",
                    format!("Cannot read {normalized}: {error}"),
                )
            })?;
        if content.len() as u64 != declared_size {
            return Err(archive_error(
                "THEME_ARCHIVE_INVALID",
                format!("Archive entry size changed while reading: {normalized}"),
            ));
        }
        files.insert(normalized, content);
    }

    let manifest_bytes = files.get("manifest.json").ok_or_else(|| {
        archive_error(
            "THEME_MANIFEST_MISSING",
            "Theme archive does not contain manifest.json.",
        )
    })?;
    let manifest = parse_theme_manifest(manifest_bytes, true)?;
    verify_integrity(&manifest, &files)?;

    Ok(InspectedThemeArchive {
        manifest,
        file_count,
        total_uncompressed_size,
    })
}
