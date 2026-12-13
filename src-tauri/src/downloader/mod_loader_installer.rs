use anyhow::{anyhow, Context, Result};
use serde::Deserialize;
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use zip::ZipArchive;

mod data_map;
mod download;
mod libraries;
mod minecraft_client;
mod paths;
mod processors;
mod version_files;

// 拆分后保持 `mod_loader_installer::xxx` 原有路径。该模块目前在 crate 内没有调用方
// （downloader/mod.rs 已对它 allow(dead_code)），这些 re-export 只为保持对外路径。
#[allow(unused_imports)]
pub use self::{
    data_map::{build_data_map, substitute},
    libraries::{
        collect_library_plan, download_libraries, download_libraries_async, LibraryDownloadPlan,
    },
    minecraft_client::{ensure_minecraft_client_jar_async, ensure_minecraft_client_mappings_async},
    paths::maven_to_path,
    processors::run_processors_async,
    version_files::write_version_json,
};

#[derive(Debug, Deserialize, Clone)]
pub struct ProfileLibrary {
    pub name: String,
    #[serde(default)]
    pub downloads: Option<ProfileDownloads>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub checksums: Option<Vec<String>>,
    #[serde(default)]
    pub clientreq: Option<bool>,
    #[serde(default)]
    pub serverreq: Option<bool>,
}
#[derive(Debug, Deserialize, Clone, Default)]
pub struct ProfileDownloads {
    #[serde(default)]
    pub artifact: Option<ProfileArtifact>,
}
#[derive(Debug, Deserialize, Clone)]
pub struct ProfileArtifact {
    pub path: String,
    pub url: String,
    #[serde(default)]
    pub sha1: Option<String>,
    #[serde(default)]
    pub size: Option<u64>,
}
#[derive(Debug, Deserialize, Clone)]
pub struct Processor {
    #[serde(default)]
    pub jar: Option<String>,
    #[serde(default)]
    pub classpath: Vec<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub sides: Option<Vec<String>>,
    #[serde(default)]
    pub outputs: Option<HashMap<String, Value>>,
}
#[derive(Debug, Deserialize, Clone)]
pub struct DataEntry {
    #[serde(default)]
    pub client: Option<String>,
    #[serde(default)]
    pub server: Option<String>,
    #[serde(rename = "type")]
    #[serde(default)]
    pub type_: Option<String>,
}
#[derive(Debug, Deserialize, Clone)]
pub struct InstallProfile {
    #[serde(default)]
    pub spec: Option<i32>,
    #[serde(default)]
    pub profile: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub minecraft: Option<String>,
    #[serde(default)]
    pub libraries: Vec<ProfileLibrary>,
    #[serde(default)]
    pub processors: Vec<Processor>,
    #[serde(default)]
    pub data: HashMap<String, DataEntry>,
    #[serde(default)]
    pub install: Option<Value>,
    #[serde(default)]
    pub versionInfo: Option<Value>,
}
pub struct InstallerContents {
    pub profile: InstallProfile,
    pub version_json: Value,
    pub installer_jar_path: PathBuf,
}
impl InstallerContents {
    pub fn parse(installer_jar_path: &Path) -> Result<Self> {
        let file = File::open(installer_jar_path).with_context(|| {
            format!("Failed to open installer {}", installer_jar_path.display())
        })?;
        let mut zip = ZipArchive::new(file).context("Failed to parse installer zip structure ")?;
        let mut profile_text = String::new();
        let mut version_text = String::new();
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).context("Failed to read zip entry ")?;
            let name = entry.name().to_string();
            if name.ends_with("install_profile.json ") && profile_text.is_empty() {
                entry.read_to_string(&mut profile_text)?;
            } else if name.ends_with("version.json ") && version_text.is_empty() {
                entry.read_to_string(&mut version_text)?;
            }
        }
        if profile_text.is_empty() {
            return Err(anyhow!(
                "install_profile.json not found in installer, this may not be a valid Forge/NeoForge installer "
            ));
        }
        if version_text.is_empty() {
            return Err(anyhow!(
                "version.json not found in installer, this may not be a valid Forge/NeoForge installer "
            ));
        }
        let profile: InstallProfile =
            serde_json::from_str(&profile_text).context("Failed to parse install_profile.json ")?;
        let version_json: Value =
            serde_json::from_str(&version_text).context("Failed to parse version.json ")?;
        Ok(InstallerContents {
            profile,
            version_json,
            installer_jar_path: installer_jar_path.to_path_buf(),
        })
    }
}
#[allow(dead_code)]
fn _unused_cursor(_: Cursor<Vec<u8>>) {}