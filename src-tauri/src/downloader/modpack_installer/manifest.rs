//! Modrinth / CurseForge 整合包清单解析。
use super::{ModpackExternalFile, ModpackFormat, ModpackLoaderType, ParsedModpack};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use zip::ZipArchive;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ModrinthIndexEnv {
    #[serde(default = "default_required_side")]
    pub client: String,
    #[serde(default = "default_required_side")]
    pub server: String,
}
fn default_required_side() -> String {
    "required".to_string()
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ModrinthIndexFile {
    pub path: String,
    pub hashes: HashMap<String, String>,
    #[serde(default)]
    pub env: Option<ModrinthIndexEnv>,
    #[serde(default)]
    pub downloads: Vec<String>,
    #[serde(default)]
    pub fileSize: Option<u64>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct ModrinthIndexDependencies {
    #[serde(default)]
    pub minecraft: Option<String>,
    #[serde(default, rename = "fabric-loader")]
    pub fabric_loader: Option<String>,
    #[serde(default)]
    pub forge: Option<String>,
    #[serde(default, rename = "neoforge-loader")]
    pub neoforge_loader: Option<String>,
    #[serde(default)]
    pub neoforge: Option<String>,
    #[serde(default, rename = "neo-forge")]
    pub neo_forge: Option<String>,
    #[serde(default, rename = "quilt-loader")]
    pub quilt_loader: Option<String>,
    #[serde(default)]
    pub liteloader: Option<String>,
    #[serde(default)]
    pub optifine: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ModrinthIndex {
    #[serde(default)]
    pub formatVersion: i32,
    #[serde(default)]
    pub game: String,
    #[serde(default)]
    pub versionId: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub summary: Option<String>,
    #[serde(default)]
    pub files: Vec<ModrinthIndexFile>,
    #[serde(default)]
    pub dependencies: ModrinthIndexDependencies,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CurseForgeManifestFile {
    #[serde(default)]
    pub projectID: i64,
    #[serde(default)]
    pub fileID: i64,
    #[serde(default)]
    pub required: bool,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CurseForgeManifestMinecraft {
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub modLoaders: Vec<CurseForgeModLoader>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct CurseForgeModLoader {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub primary: bool,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CurseForgeManifest {
    #[serde(default)]
    pub minecraft: CurseForgeManifestMinecraft,
    #[serde(default)]
    pub manifestType: String,
    #[serde(default)]
    pub manifestVersion: i32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub files: Vec<CurseForgeManifestFile>,
    #[serde(default)]
    pub overrides: String,
}
pub fn detect_modpack_format(path: &Path) -> ModpackFormat {
    let file = match fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return ModpackFormat::Unknown,
    };
    let mut zip = match ZipArchive::new(file) {
        Ok(z) => z,
        Err(_) => return ModpackFormat::Unknown,
    };
    for i in 0..zip.len() {
        if let Ok(entry) = zip.by_index(i) {
            let name = entry.name();
            if name == "modrinth.index.json" {
                return ModpackFormat::Modrinth;
            }
            if name == "manifest.json" {
                return ModpackFormat::CurseForge;
            }
        }
    }
    ModpackFormat::Unknown
}
pub fn parse_modpack_from_zip(path: &Path) -> Result<ParsedModpack> {
    let format = detect_modpack_format(path);
    match format {
        ModpackFormat::Modrinth => parse_modrinth_zip(path),
        ModpackFormat::CurseForge => parse_curseforge_zip(path),
        ModpackFormat::Unknown => bail!("无法识别的整合包格式"),
    }
}
fn parse_modrinth_zip(path: &Path) -> Result<ParsedModpack> {
    let file = fs::File::open(path).with_context(|| format!("打开文件失败: {:?}", path))?;
    let mut zip = ZipArchive::new(file).context("解析 ZIP 失败")?;
    let mut index_content = String::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).context("读取 ZIP 条目失败")?;
        if entry.name() == "modrinth.index.json" {
            use std::io::Read;
            entry
                .read_to_string(&mut index_content)
                .context("读取 index 失败")?;
            break;
        }
    }
    if index_content.is_empty() {
        bail!("未找到 modrinth.index.json");
    }
    let index: ModrinthIndex =
        serde_json::from_str(&index_content).context("解析 modrinth.index.json 失败")?;
    let mc_version = index
        .dependencies
        .minecraft
        .clone()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| index.versionId.clone());
    if mc_version.is_empty() {
        bail!("无法确定整合包的 Minecraft 版本");
    }
    let (loader_type, loader_version) = detect_modrinth_loader(&index.dependencies, &mc_version);
    let mut external_files = Vec::new();
    for f in &index.files {
        let client_side = f
            .env
            .as_ref()
            .map(|e| e.client.as_str())
            .unwrap_or("required");
        if client_side == "unsupported" {
            continue;
        }
        if f.downloads.is_empty() {
            continue;
        }
        let path_raw = f.path.trim();
        if path_raw.is_empty()
            || path_raw.starts_with('/')
            || path_raw.starts_with('\\')
            || path_raw.contains("..")
        {
            continue;
        }
        let sha1 = f.hashes.get("sha1").cloned();
        external_files.push(ModpackExternalFile {
            relative_path: f.path.clone(),
            urls: f.downloads.clone(),
            sha1,
            size: f.fileSize,
            project_id: None,
            file_id: None,
        });
    }
    let mut extracted_files = Vec::new();
    for i in 0..zip.len() {
        let mut entry = match zip.by_index(i) {
            Ok(e) => e,
            Err(_) => continue,
        };
        let name = entry.name().to_string();
        if name == "modrinth.index.json" {
            continue;
        }
        if name.ends_with('/') {
            continue;
        }
        let relative = if let Some(rest) = name.strip_prefix("overrides/") {
            rest.to_string()
        } else if let Some(rest) = name.strip_prefix("client-overrides/") {
            rest.to_string()
        } else {
            continue;
        };
        if relative.is_empty()
            || relative.contains("..")
            || relative.starts_with('/')
            || relative.starts_with('\\')
        {
            continue;
        }
        let mut buf = Vec::new();
        use std::io::Read;
        if entry.read_to_end(&mut buf).is_err() {
            continue;
        }
        extracted_files.push((PathBuf::from(relative), buf));
    }
    Ok(ParsedModpack {
        name: if !index.name.is_empty() {
            index.name
        } else {
            path.file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "modpack".to_string())
        },
        mc_version,
        loader_type,
        loader_version,
        external_files,
        extracted_files,
    })
}
fn detect_modrinth_loader(
    deps: &ModrinthIndexDependencies,
    mc_version: &str,
) -> (ModpackLoaderType, Option<String>) {
    if let Some(v) = &deps.forge {
        if !v.is_empty() {
            let normalized = if v.contains('-') {
                v.clone()
            } else {
                format!("{}-{}", mc_version, v)
            };
            return (ModpackLoaderType::Forge, Some(normalized));
        }
    }
    let neoforge_ver = deps
        .neoforge_loader
        .as_ref()
        .or(deps.neoforge.as_ref())
        .or(deps.neo_forge.as_ref())
        .filter(|v| !v.is_empty())
        .cloned();
    if let Some(v) = neoforge_ver {
        let normalized = if v.contains('-') && v.starts_with(mc_version) {
            v
        } else {
            format!("{}-{}", mc_version, v)
        };
        return (ModpackLoaderType::Neoforge, Some(normalized));
    }
    if let Some(v) = &deps.fabric_loader {
        if !v.is_empty() {
            return (ModpackLoaderType::Fabric, Some(v.clone()));
        }
    }
    if let Some(v) = &deps.quilt_loader {
        if !v.is_empty() {
            return (ModpackLoaderType::Quilt, Some(v.clone()));
        }
    }
    if let Some(v) = &deps.liteloader {
        if !v.is_empty() {
            return (ModpackLoaderType::LiteLoader, Some(v.clone()));
        }
    }
    if let Some(v) = &deps.optifine {
        if !v.is_empty() {
            return (ModpackLoaderType::Optifine, Some(v.clone()));
        }
    }
    (ModpackLoaderType::Vanilla, None)
}
fn parse_curseforge_zip(path: &Path) -> Result<ParsedModpack> {
    let file = fs::File::open(path).with_context(|| format!("打开文件失败: {:?}", path))?;
    let mut zip = ZipArchive::new(file).context("解析 ZIP 失败")?;
    let mut manifest_content = String::new();
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).context("读取 ZIP 条目失败")?;
        if entry.name() == "manifest.json" {
            use std::io::Read;
            entry
                .read_to_string(&mut manifest_content)
                .context("读取 manifest 失败")?;
            break;
        }
    }
    if manifest_content.is_empty() {
        bail!("未找到 manifest.json");
    }
    let manifest: CurseForgeManifest =
        serde_json::from_str(&manifest_content).context("解析 manifest.json 失败")?;
    let mc_version = if !manifest.minecraft.version.is_empty() {
        manifest.minecraft.version.clone()
    } else {
        bail!("无法确定 CurseForge 整合包的 Minecraft 版本");
    };
    let (loader_type, loader_version) =
        parse_curseforge_loaders(&manifest.minecraft.modLoaders, &mc_version);
    let mut external_files = Vec::new();
    for cf in &manifest.files {
        if !cf.required {
            continue;
        }
        if cf.fileID <= 0 || cf.projectID <= 0 {
            continue;
        }
        let first4 = cf.fileID / 1000;
        let last3 = cf.fileID % 1000;
        let pid = cf.projectID as u64;
        let fid = cf.fileID as u64;
        let cdn_url = format!("https://edge.forgecdn.net/files/{}/{:03}/", first4, last3);
        let files_cf_url = format!(
            "https://files-cf.curseforge.com/file/curseforge-files/{}/{:03}/",
            first4, last3
        );
        let www_redirect_url = format!(
            "https://www.curseforge.com/minecraft/mc-mods/{}/download/{}/file",
            pid, fid
        );
        let api_redirect_url = format!(
            "https://api.curseforge.com/v1/mods/{}/files/{}/download",
            pid, fid
        );
        external_files.push(ModpackExternalFile {
            relative_path: String::new(),
            urls: vec![www_redirect_url, files_cf_url, cdn_url, api_redirect_url],
            sha1: None,
            size: None,
            project_id: Some(pid),
            file_id: Some(fid),
        });
    }
    let overrides_prefix = if !manifest.overrides.is_empty() {
        manifest.overrides.clone()
    } else {
        "overrides".to_string()
    };
    let mut extracted_files = Vec::new();
    for i in 0..zip.len() {
        let mut entry = match zip.by_index(i) {
            Ok(e) => e,
            Err(_) => continue,
        };
        let name = entry.name().to_string();
        if name == "manifest.json" {
            continue;
        }
        if name.ends_with('/') {
            continue;
        }
        let relative = if let Some(rest) = name.strip_prefix(&format!("{}/", overrides_prefix)) {
            rest.to_string()
        } else {
            continue;
        };
        if relative.is_empty()
            || relative.contains("..")
            || relative.starts_with('/')
            || relative.starts_with('\\')
        {
            continue;
        }
        let mut buf = Vec::new();
        use std::io::Read;
        if entry.read_to_end(&mut buf).is_err() {
            continue;
        }
        extracted_files.push((PathBuf::from(relative), buf));
    }
    Ok(ParsedModpack {
        name: if !manifest.name.is_empty() {
            manifest.name
        } else {
            path.file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_else(|| "modpack".to_string())
        },
        mc_version,
        loader_type,
        loader_version,
        external_files,
        extracted_files,
    })
}
fn parse_curseforge_loaders(
    loaders: &[CurseForgeModLoader],
    _mc_version: &str,
) -> (ModpackLoaderType, Option<String>) {
    for loader in loaders {
        let id = &loader.id;
        if id.starts_with("forge") {
            let ver = id.strip_prefix("forge-").unwrap_or(id);
            return (ModpackLoaderType::Forge, Some(ver.to_string()));
        }
        if id.starts_with("neoforge") {
            let ver = id.strip_prefix("neoforge-").unwrap_or(id);
            return (ModpackLoaderType::Neoforge, Some(ver.to_string()));
        }
        if id.starts_with("fabric") {
            let ver = id.strip_prefix("fabric-").unwrap_or(id);
            return (ModpackLoaderType::Fabric, Some(ver.to_string()));
        }
        if id.starts_with("quilt") {
            let ver = id.strip_prefix("quilt-").unwrap_or(id);
            return (ModpackLoaderType::Quilt, Some(ver.to_string()));
        }
        if id.starts_with("liteloader") {
            let ver = id.strip_prefix("liteloader-").unwrap_or(id);
            return (ModpackLoaderType::LiteLoader, Some(ver.to_string()));
        }
    }
    (ModpackLoaderType::Vanilla, None)
}
