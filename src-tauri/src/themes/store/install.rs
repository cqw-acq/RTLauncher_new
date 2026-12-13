use super::{store_io, ThemePackage, ThemeStore};
use crate::themes::manifest::{
    inspect_theme_archive, parse_theme_manifest, validate_archive_entry, ArchiveLimits,
};
use crate::themes::ThemeStoreError;
use std::fs;
use std::io::{Read, Seek};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

static STAGING_SEQUENCE: AtomicU64 = AtomicU64::new(0);

impl ThemeStore {
    pub fn install_archive(
        &mut self,
        archive_path: &Path,
    ) -> Result<ThemePackage, ThemeStoreError> {
        let mut file = fs::File::open(archive_path).map_err(store_io)?;
        let inspected = inspect_theme_archive(&mut file, ArchiveLimits::default())?;
        let manifest = inspected.manifest;
        let target = self
            .root
            .join("packages")
            .join(&manifest.id)
            .join(&manifest.version);
        if target.exists() {
            return Err(ThemeStoreError::new(
                "THEME_ALREADY_INSTALLED",
                format!(
                    "Theme {} {} is already installed.",
                    manifest.id, manifest.version
                ),
            ));
        }

        let sequence = STAGING_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let staging = self.root.join(".staging").join(format!(
            "{}-{}-{}-{sequence}",
            manifest.id,
            manifest.version,
            std::process::id()
        ));
        fs::create_dir(&staging).map_err(store_io)?;
        let extraction = file
            .rewind()
            .map_err(store_io)
            .and_then(|()| extract_archive(&mut file, &staging));
        if let Err(error) = extraction {
            let _ = fs::remove_dir_all(&staging);
            return Err(error);
        }

        let parent = target.parent().ok_or_else(|| {
            ThemeStoreError::new("THEME_STORE_IO", "Theme install path has no parent.")
        })?;
        fs::create_dir_all(parent).map_err(store_io)?;
        if let Err(error) = fs::rename(&staging, &target) {
            let _ = fs::remove_dir_all(&staging);
            return Err(store_io(error));
        }

        let package = ThemePackage {
            manifest,
            development: false,
            location: relative_location(&self.root, &target)?,
        };
        self.state.packages.push(package.clone());
        if let Err(error) = self.save() {
            self.state.packages.pop();
            let _ = fs::remove_dir_all(&target);
            return Err(error);
        }
        Ok(package)
    }

    pub fn register_dev_directory(
        &mut self,
        directory: &Path,
    ) -> Result<ThemePackage, ThemeStoreError> {
        let canonical = fs::canonicalize(directory).map_err(store_io)?;
        if !canonical.is_dir() {
            return Err(ThemeStoreError::new(
                "THEME_DEV_DIRECTORY_INVALID",
                "Development Theme path is not a directory.",
            ));
        }
        let manifest = parse_theme_manifest(
            &fs::read(canonical.join("manifest.json")).map_err(store_io)?,
            false,
        )?;
        verify_dev_entry(&canonical, &manifest.entry.script)?;
        if let Some(style) = &manifest.entry.style {
            verify_dev_entry(&canonical, style)?;
        }
        let package = ThemePackage {
            manifest,
            development: true,
            location: canonical.to_string_lossy().into_owned(),
        };
        self.state
            .packages
            .retain(|current| !(current.development && current.manifest.id == package.manifest.id));
        self.state.packages.push(package.clone());
        self.save()?;
        Ok(package)
    }
}

fn relative_location(root: &Path, target: &Path) -> Result<String, ThemeStoreError> {
    target
        .strip_prefix(root)
        .map(|path| path.to_string_lossy().replace('\\', "/"))
        .map_err(|_| ThemeStoreError::new("THEME_STORE_IO", "Theme path leaves the store."))
}

fn verify_dev_entry(root: &Path, path: &str) -> Result<(), ThemeStoreError> {
    let relative = validate_archive_entry(path).map_err(|_| {
        ThemeStoreError::new("THEME_PATH_INVALID", "Development entry path is not safe.")
    })?;
    let entry = fs::canonicalize(root.join(relative)).map_err(store_io)?;
    if !entry.starts_with(root) || !entry.is_file() {
        return Err(ThemeStoreError::new(
            "THEME_PATH_INVALID",
            "Development entry leaves the Theme directory.",
        ));
    }
    Ok(())
}

fn extract_archive<R: Read + Seek>(reader: R, target: &Path) -> Result<(), ThemeStoreError> {
    let mut archive = zip::ZipArchive::new(reader).map_err(|error| {
        ThemeStoreError::new(
            "THEME_ARCHIVE_INVALID",
            format!("Cannot open Theme archive: {error}"),
        )
    })?;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|error| {
            ThemeStoreError::new(
                "THEME_ARCHIVE_INVALID",
                format!("Cannot read Theme archive entry: {error}"),
            )
        })?;
        if entry
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err(ThemeStoreError::new(
                "THEME_ARCHIVE_PATH_INVALID",
                "Theme archives cannot contain symbolic links.",
            ));
        }
        let relative = validate_archive_entry(entry.name())?;
        let output = target.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(output).map_err(store_io)?;
            continue;
        }
        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent).map_err(store_io)?;
        }
        let mut file = fs::File::create(output).map_err(store_io)?;
        std::io::copy(&mut entry, &mut file).map_err(store_io)?;
    }
    Ok(())
}
