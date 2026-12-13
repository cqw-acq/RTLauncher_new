use super::ThemeStoreError;

mod archive;
mod types;
mod validate;

pub use archive::{inspect_theme_archive, validate_archive_entry, ArchiveLimits};
pub use types::ThemeManifest;
pub use validate::parse_theme_manifest;

fn archive_error(code: &str, message: impl Into<String>) -> ThemeStoreError {
    ThemeStoreError::new(code, message)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};
    use sha2::{Digest, Sha256};
    use std::io::{Cursor, Read, Seek, SeekFrom, Write};
    use std::path::PathBuf;
    use std::sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    };
    use zip::write::FileOptions;
    use zip::{CompressionMethod, ZipWriter};

    fn sha256(value: &[u8]) -> String {
        format!("sha256-{}", hex::encode(Sha256::digest(value)))
    }

    fn valid_manifest(script: &[u8]) -> Value {
        json!({
            "schemaVersion": "1.0",
            "id": "com.example.nebula",
            "name": "Nebula",
            "version": "1.2.0",
            "author": { "name": "Example" },
            "engines": {
                "rtlauncher": ">=0.2.0 <1.0.0",
                "themeApi": "^1.0.0"
            },
            "entry": { "script": "dist/theme.js", "style": "dist/theme.css" },
            "supports": { "colorSchemes": ["light", "dark"] },
            "integrity": {
                "algorithm": "sha256",
                "files": {
                    "dist/theme.js": sha256(script),
                    "dist/theme.css": sha256(b"body{}")
                }
            }
        })
    }

    fn archive(entries: Vec<(String, Vec<u8>)>) -> Cursor<Vec<u8>> {
        let mut output = Cursor::new(Vec::new());
        {
            let mut writer = ZipWriter::new(&mut output);
            let options = FileOptions::default().compression_method(CompressionMethod::Stored);
            for (name, content) in entries {
                writer.start_file(name, options).expect("start ZIP entry");
                writer.write_all(&content).expect("write ZIP entry");
            }
            writer.finish().expect("finish ZIP");
        }
        output.set_position(0);
        output
    }

    fn valid_archive() -> Cursor<Vec<u8>> {
        let script = b"globalThis.theme = true;";
        let manifest = serde_json::to_vec(&valid_manifest(script)).expect("serialize manifest");
        archive(vec![
            ("manifest.json".into(), manifest),
            ("dist/theme.js".into(), script.to_vec()),
            ("dist/theme.css".into(), b"body{}".to_vec()),
        ])
    }

    struct CountingReader {
        inner: Cursor<Vec<u8>>,
        bytes_read: Arc<AtomicU64>,
    }

    impl Read for CountingReader {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let count = self.inner.read(buffer)?;
            self.bytes_read.fetch_add(count as u64, Ordering::Relaxed);
            Ok(count)
        }
    }

    impl Seek for CountingReader {
        fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
            self.inner.seek(position)
        }
    }

    fn set_central_declared_size(archive: &mut [u8], name: &str, size: u32) {
        let mut offset = 0;
        while offset + 46 <= archive.len() {
            if &archive[offset..offset + 4] != b"PK\x01\x02" {
                offset += 1;
                continue;
            }
            let name_length = u16::from_le_bytes([archive[offset + 28], archive[offset + 29]]) as usize;
            let extra_length = u16::from_le_bytes([archive[offset + 30], archive[offset + 31]]) as usize;
            let comment_length = u16::from_le_bytes([archive[offset + 32], archive[offset + 33]]) as usize;
            let name_start = offset + 46;
            let name_end = name_start + name_length;
            if name_end <= archive.len() && &archive[name_start..name_end] == name.as_bytes() {
                archive[offset + 24..offset + 28].copy_from_slice(&size.to_le_bytes());
                return;
            }
            offset = name_end + extra_length + comment_length;
        }
        panic!("central ZIP entry not found: {name}");
    }

    #[test]
    fn archive_paths_stay_inside_the_install_directory() {
        for path in ["manifest.json", "dist/theme.js", "assets/icon.png"] {
            assert_eq!(validate_archive_entry(path).unwrap(), PathBuf::from(path));
        }
        for path in [
            "",
            "/theme.js",
            "../theme.js",
            "dist/../theme.js",
            "dist\\theme.js",
            "C:/theme.js",
            "dist//theme.js",
        ] {
            let error = validate_archive_entry(path).unwrap_err();
            assert_eq!(error.code, "THEME_ARCHIVE_PATH_INVALID", "path: {path}");
        }
    }

    #[test]
    fn valid_archive_returns_manifest_and_size_summary() {
        let inspected = inspect_theme_archive(valid_archive(), ArchiveLimits::default()).unwrap();

        assert_eq!(inspected.manifest.id, "com.example.nebula");
        assert_eq!(inspected.manifest.version, "1.2.0");
        assert_eq!(inspected.file_count, 3);
        assert!(inspected.total_uncompressed_size > 20);
    }

    #[test]
    fn manifest_preserves_requested_unsafe_commands() {
        let mut value = valid_manifest(b"theme");
        value["permissions"] = json!({
            "unsafeCommands": ["get_system_info"]
        });

        let manifest = parse_theme_manifest(
            &serde_json::to_vec(&value).expect("serialize manifest"),
            true,
        )
        .expect("parse manifest");
        let serialized = serde_json::to_value(manifest).expect("serialize parsed manifest");

        assert_eq!(
            serialized["permissions"]["unsafeCommands"],
            json!(["get_system_info"])
        );
    }

    #[test]
    fn archive_rejects_unsafe_and_duplicate_entries() {
        let unsafe_archive = archive(vec![("../theme.js".into(), b"x".to_vec())]);
        assert_eq!(
            inspect_theme_archive(unsafe_archive, ArchiveLimits::default())
                .unwrap_err()
                .code,
            "THEME_ARCHIVE_PATH_INVALID"
        );

        let duplicate_archive = archive(vec![
            ("manifest.json".into(), b"{}".to_vec()),
            ("manifest.json".into(), b"{}".to_vec()),
        ]);
        assert_eq!(
            inspect_theme_archive(duplicate_archive, ArchiveLimits::default())
                .unwrap_err()
                .code,
            "THEME_ARCHIVE_DUPLICATE_FILE"
        );
    }

    #[test]
    fn archive_enforces_file_count_and_size_limits() {
        let too_many = inspect_theme_archive(
            valid_archive(),
            ArchiveLimits {
                max_files: 2,
                ..ArchiveLimits::default()
            },
        )
        .unwrap_err();
        assert_eq!(too_many.code, "THEME_ARCHIVE_LIMIT_EXCEEDED");

        let too_large = inspect_theme_archive(
            valid_archive(),
            ArchiveLimits {
                max_file_size: 8,
                ..ArchiveLimits::default()
            },
        )
        .unwrap_err();
        assert_eq!(too_large.code, "THEME_ARCHIVE_LIMIT_EXCEEDED");
    }

    #[test]
    fn archive_stops_after_a_declared_size_mismatch() {
        let script = vec![b'x'; 512 * 1024];
        let manifest = serde_json::to_vec(&valid_manifest(&script)).expect("serialize manifest");
        let mut bytes = archive(vec![
            ("manifest.json".into(), manifest),
            ("dist/theme.js".into(), script),
            ("dist/theme.css".into(), b"body{}".to_vec()),
        ])
        .into_inner();
        set_central_declared_size(&mut bytes, "dist/theme.js", 1);
        let bytes_read = Arc::new(AtomicU64::new(0));
        let reader = CountingReader {
            inner: Cursor::new(bytes),
            bytes_read: Arc::clone(&bytes_read),
        };

        let error = inspect_theme_archive(reader, ArchiveLimits::default()).unwrap_err();

        assert_eq!(error.code, "THEME_ARCHIVE_INVALID");
        assert!(
            bytes_read.load(Ordering::Relaxed) < 128 * 1024,
            "the archive reader consumed the oversized entry"
        );
    }

    #[test]
    fn archive_rejects_invalid_manifest_fields() {
        let script = b"theme";
        for (field, value) in [
            ("id", json!("Nebula")),
            ("id", json!("builtin.default")),
            ("version", json!("latest")),
            ("schemaVersion", json!("2.0")),
        ] {
            let mut manifest = valid_manifest(script);
            manifest[field] = value;
            let archive = archive(vec![
                (
                    "manifest.json".into(),
                    serde_json::to_vec(&manifest).expect("serialize manifest"),
                ),
                ("dist/theme.js".into(), script.to_vec()),
                ("dist/theme.css".into(), b"body{}".to_vec()),
            ]);

            let error = inspect_theme_archive(archive, ArchiveLimits::default()).unwrap_err();
            assert!(
                ["THEME_MANIFEST_INVALID", "THEME_SCHEMA_INCOMPATIBLE"]
                    .contains(&error.code.as_str()),
                "field: {field}, error: {error}"
            );
        }
    }

    #[test]
    fn archive_rejects_missing_or_mismatched_integrity_files() {
        let script = b"tampered";
        let manifest =
            serde_json::to_vec(&valid_manifest(b"expected")).expect("serialize manifest");
        let mismatched = archive(vec![
            ("manifest.json".into(), manifest),
            ("dist/theme.js".into(), script.to_vec()),
            ("dist/theme.css".into(), b"body{}".to_vec()),
        ]);

        assert_eq!(
            inspect_theme_archive(mismatched, ArchiveLimits::default())
                .unwrap_err()
                .code,
            "THEME_INTEGRITY_FAILED"
        );
    }
}
