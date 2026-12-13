use super::archive::validate_archive_entry;
use super::types::{ThemeManifest, THEME_SCHEMA_VERSION};
use super::{archive_error, ThemeStoreError};
use regex::Regex;
use semver::{Version, VersionReq};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::OnceLock;

pub fn parse_theme_manifest(
    content: &[u8],
    require_integrity: bool,
) -> Result<ThemeManifest, ThemeStoreError> {
    let manifest: ThemeManifest = serde_json::from_slice(content).map_err(|error| {
        archive_error(
            "THEME_MANIFEST_INVALID",
            format!("Cannot parse manifest.json: {error}"),
        )
    })?;
    validate_manifest(&manifest, require_integrity)?;
    Ok(manifest)
}

fn validate_manifest(
    manifest: &ThemeManifest,
    require_integrity: bool,
) -> Result<(), ThemeStoreError> {
    let schema_major = manifest
        .schema_version
        .split('.')
        .next()
        .and_then(|value| value.parse::<u64>().ok());
    let supported_major = THEME_SCHEMA_VERSION
        .split('.')
        .next()
        .and_then(|value| value.parse::<u64>().ok());
    if schema_major.is_none() || schema_major != supported_major {
        return Err(archive_error(
            "THEME_SCHEMA_INCOMPATIBLE",
            format!("Unsupported Theme schema: {}", manifest.schema_version),
        ));
    }

    static THEME_ID: OnceLock<Regex> = OnceLock::new();
    let id_pattern = THEME_ID.get_or_init(|| {
        Regex::new(r"^[a-z0-9]+(?:[.-][a-z0-9]+)+$").expect("Theme ID regular expression is valid")
    });
    if manifest.id.starts_with("builtin.") || !id_pattern.is_match(&manifest.id) {
        return Err(archive_error(
            "THEME_MANIFEST_INVALID",
            "Theme ID must be a lowercase reverse-domain ID and cannot use builtin.*.",
        ));
    }
    if manifest.name.trim().is_empty()
        || manifest.author.name.trim().is_empty()
        || Version::parse(&manifest.version).is_err()
    {
        return Err(archive_error(
            "THEME_MANIFEST_INVALID",
            "Theme name, author, or SemVer version is invalid.",
        ));
    }
    if !is_version_requirement(&manifest.engines.rtlauncher)
        || !is_version_requirement(&manifest.engines.theme_api)
    {
        return Err(archive_error(
            "THEME_MANIFEST_INVALID",
            "Theme engine requirements are invalid.",
        ));
    }
    validate_package_path(&manifest.entry.script, "entry.script")?;
    if let Some(style) = &manifest.entry.style {
        validate_package_path(style, "entry.style")?;
    }
    if let Some(icon) = &manifest.icon {
        validate_package_path(icon, "icon")?;
    }
    for preview in &manifest.previews {
        validate_package_path(preview, "previews")?;
    }
    if manifest.supports.color_schemes.is_empty()
        || manifest
            .supports
            .color_schemes
            .iter()
            .any(|scheme| scheme != "light" && scheme != "dark")
    {
        return Err(archive_error(
            "THEME_MANIFEST_INVALID",
            "Theme color schemes must contain light or dark.",
        ));
    }
    match &manifest.integrity {
        Some(integrity) if integrity.algorithm == "sha256" && !integrity.files.is_empty() => {}
        None if !require_integrity => {}
        _ => {
            return Err(archive_error(
                "THEME_MANIFEST_INVALID",
                "Theme integrity must contain SHA-256 hashes.",
            ));
        }
    }
    Ok(())
}

fn validate_package_path(path: &str, field: &str) -> Result<(), ThemeStoreError> {
    validate_archive_entry(path).map(|_| ()).map_err(|_| {
        archive_error(
            "THEME_MANIFEST_INVALID",
            format!("{field} is not a safe package path."),
        )
    })
}

fn is_version_requirement(value: &str) -> bool {
    if value.trim().is_empty() {
        return false;
    }
    let normalized = value.split_whitespace().collect::<Vec<_>>().join(", ");
    VersionReq::parse(&normalized).is_ok()
}

pub(super) fn verify_integrity(
    manifest: &ThemeManifest,
    files: &HashMap<String, Vec<u8>>,
) -> Result<(), ThemeStoreError> {
    let integrity = manifest.integrity.as_ref().ok_or_else(|| {
        archive_error(
            "THEME_MANIFEST_INVALID",
            "Theme archive does not contain integrity hashes.",
        )
    })?;
    for (path, expected) in &integrity.files {
        validate_package_path(path, "integrity.files")?;
        let content = files.get(path).ok_or_else(|| {
            archive_error(
                "THEME_INTEGRITY_FAILED",
                format!("Integrity file is missing: {path}"),
            )
        })?;
        let expected = expected.strip_prefix("sha256-").unwrap_or(expected);
        if expected.len() != 64 || !expected.bytes().all(|value| value.is_ascii_hexdigit()) {
            return Err(archive_error(
                "THEME_MANIFEST_INVALID",
                format!("Integrity hash is invalid: {path}"),
            ));
        }
        let actual = hex::encode(Sha256::digest(content));
        if !actual.eq_ignore_ascii_case(expected) {
            return Err(archive_error(
                "THEME_INTEGRITY_FAILED",
                format!("Integrity check failed: {path}"),
            ));
        }
    }

    if !manifest
        .integrity
        .as_ref()
        .is_some_and(|integrity| integrity.files.contains_key(&manifest.entry.script))
        || manifest
            .entry
            .style
            .as_ref()
            .is_some_and(|style| !integrity.files.contains_key(style))
    {
        return Err(archive_error(
            "THEME_INTEGRITY_FAILED",
            "Theme entry files must have integrity hashes.",
        ));
    }
    Ok(())
}
