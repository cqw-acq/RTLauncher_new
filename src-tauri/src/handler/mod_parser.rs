use serde::{Deserialize, Serialize};
use std::fs;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use zip::ZipArchive;
mod fabric_mod_json;
mod mcmod_info;
mod mods_toml;
mod toml_parser;
use fabric_mod_json::parse_fabric_mod_json;
use mcmod_info::parse_mcmod_info;
use mods_toml::parse_mods_toml;
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModDependency {
    pub mod_id: String,
    pub version_range: Option<String>,
    pub mandatory: bool,
    pub ordering: Option<String>,
    pub side: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModInfo {
    pub file_name: String,
    pub mod_id: String,
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub authors: Vec<String>,
    pub license: Option<String>,
    pub icon: Option<String>,
    pub source: Option<String>,
    pub homepage: Option<String>,
    pub issues: Option<String>,
    pub minecraft_version: Option<String>,
    pub mod_loader: Option<String>,
    pub dependencies: Vec<ModDependency>,
    pub optional_dependencies: Vec<ModDependency>,
    pub incompatible_dependencies: Vec<ModDependency>,
}
fn is_platform_dep(mod_id: &str) -> bool {
    matches!(
        mod_id.to_ascii_lowercase().as_str(),
        "minecraft"
            | "forge"
            | "neoforge"
            | "fabricloader"
            | "fabric"
            | "fabric-api"
            | "quilt_loader"
            | "java"
            | "liteloader"
    )
}
fn simplify_version_range(ver: &str) -> String {
    let trimmed = ver.trim();
    if trimmed.is_empty() || trimmed == "*" {
        return trimmed.to_string();
    }
    if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(')')) {
        if inner.ends_with(',') {
            let start = inner.trim_end_matches(',').trim();
            if !start.is_empty() {
                return format!(">={}", start);
            }
        }
    }
    if let Some(inner) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        if !inner.contains(',') {
            let exact = inner.trim();
            if !exact.is_empty() {
                return exact.to_string();
            }
        }
    }
    if trimmed.starts_with('[') && (trimmed.ends_with(']') || trimmed.ends_with(')')) {
        let inner = &trimmed[1..trimmed.len() - 1];
        let parts: Vec<&str> = inner.split(',').collect();
        if parts.len() == 2 {
            let start = parts[0].trim();
            let end = parts[1].trim();
            if !start.is_empty() && !end.is_empty() {
                return format!("{}-{}", start, end);
            }
        }
    }
    if let Some(inner) = trimmed.strip_prefix("(,").and_then(|s| s.strip_suffix(']')) {
        let end = inner.trim();
        if !end.is_empty() {
            return format!("<={}", end);
        }
    }
    if let Some(inner) = trimmed.strip_prefix("(,").and_then(|s| s.strip_suffix(')')) {
        let end = inner.trim();
        if !end.is_empty() {
            return format!("<{}", end);
        }
    }
    if let Some(inner) = trimmed.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
        if inner.ends_with(',') {
            let start = inner.trim_end_matches(',').trim();
            if !start.is_empty() {
                return format!(">{}", start);
            }
        }
    }
    trimmed.to_string()
}
fn read_jar_entry(
    archive: &mut ZipArchive<&mut BufReader<fs::File>>,
    name: &str,
) -> Option<String> {
    let mut entry = archive.by_name(name).ok()?;
    let mut content = String::new();
    entry.read_to_string(&mut content).ok()?;
    Some(content)
}
pub fn parse_mod_file(path: &Path) -> Result<ModInfo, String> {
    let file = fs::File::open(path).map_err(|e| format!("打开文件失败: {}", e))?;
    let mut reader = BufReader::new(file);
    let mut archive = ZipArchive::new(&mut reader).map_err(|e| format!("解析 ZIP 失败: {}", e))?;
    let file_name = path
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_else(|| path.to_string_lossy().to_string());
    let mut mods_toml: Option<(String, String)> = None;
    let mut fabric_json: Option<String> = None;
    let mut mcmod_info: Option<String> = None;
    for i in 0..archive.len() {
        let entry = match archive.by_index(i) {
            Ok(e) => e,
            Err(_) => continue,
        };
        let entry_name = entry.name().to_string();
        let lower = entry_name.to_ascii_lowercase();
        if lower == "meta-inf/mods.toml"
            || lower == "meta-inf/neoforge.mods.toml"
            || lower == "meta-inf/forge.mods.toml"
        {
            let tag = if lower == "meta-inf/neoforge.mods.toml" {
                "NeoForge (neoforge.mods.toml)"
            } else if lower == "meta-inf/forge.mods.toml" {
                "Forge (forge.mods.toml)"
            } else {
                "Forge (mods.toml)"
            };
            drop(entry);
            if let Some(content) = read_jar_entry(&mut archive, &entry_name) {
                mods_toml = Some((tag.to_string(), content));
            }
        } else if lower == "fabric.mod.json" {
            drop(entry);
            fabric_json = read_jar_entry(&mut archive, &entry_name);
        } else if lower == "mcmod.info" {
            drop(entry);
            mcmod_info = read_jar_entry(&mut archive, &entry_name);
        }
    }
    let info = if let Some((_, content)) = mods_toml {
        parse_mods_toml(&content, &file_name)
    } else if let Some(content) = fabric_json {
        parse_fabric_mod_json(&content, &file_name)
    } else if let Some(content) = mcmod_info {
        parse_mcmod_info(&content, &file_name)
    } else {
        let display_name = file_name.trim_end_matches(".jar").to_string();
        Ok(ModInfo {
            file_name: file_name.clone(),
            mod_id: display_name
                .to_lowercase()
                .replace(|c: char| !c.is_alphanumeric(), "_"),
            name: display_name,
            version: "unknown".to_string(),
            description: None,
            authors: Vec::new(),
            license: None,
            icon: None,
            source: None,
            homepage: None,
            issues: None,
            minecraft_version: None,
            mod_loader: None,
            dependencies: Vec::new(),
            optional_dependencies: Vec::new(),
            incompatible_dependencies: Vec::new(),
        })
    }?;
    Ok(info)
}
pub fn parse_mods_batch(paths: Vec<String>) -> Vec<(String, Option<ModInfo>)> {
    use rayon::prelude::*;
    let results: Vec<(String, Option<ModInfo>)> = paths
        .par_iter()
        .map(|path_str| {
            let path_buf: PathBuf = PathBuf::from(path_str);
            let result = parse_mod_file(&path_buf);
            match result {
                Ok(info) => (path_str.clone(), Some(info)),
                Err(_) => (path_str.clone(), None),
            }
        })
        .collect();
    results
}
pub fn parse_mods_in_directory(dir_path: &str) -> Vec<ModInfo> {
    let mut jar_files: Vec<String> = Vec::new();
    if let Ok(entries) = fs::read_dir(dir_path) {
        for entry in entries.flatten() {
            if let Ok(file_type) = entry.file_type() {
                if file_type.is_file() {
                    let path = entry.path();
                    if path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_lowercase() == "jar")
                        .unwrap_or(false)
                    {
                        if let Some(path_str) = path.to_str() {
                            jar_files.push(path_str.to_string());
                        }
                    }
                }
            }
        }
    }
    let results = parse_mods_batch(jar_files);
    results.into_iter().filter_map(|(_, info)| info).collect()
}
#[tauri::command]
pub fn parse_mod(path: String) -> Result<ModInfo, String> {
    parse_mod_file(Path::new(&path))
}
#[tauri::command]
pub fn parse_mods(files: Vec<String>) -> Vec<(String, Option<ModInfo>)> {
    parse_mods_batch(files)
}
#[tauri::command]
pub fn parse_mods_in_dir(dir_path: String) -> Vec<ModInfo> {
    parse_mods_in_directory(&dir_path)
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IncompatibleModEntry {
    pub mod_id: String,
    pub version_range: Option<String>,
    pub source_mod: String,
}
#[tauri::command]
pub fn save_incompatible_mods(game_folder: String, infos: Vec<ModInfo>) -> Result<String, String> {
    let mut entries: Vec<IncompatibleModEntry> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    for info in infos {
        for dep in info.incompatible_dependencies {
            if !seen.contains(&dep.mod_id) {
                seen.insert(dep.mod_id.clone());
                entries.push(IncompatibleModEntry {
                    mod_id: dep.mod_id,
                    version_range: dep.version_range,
                    source_mod: info.mod_id.clone(),
                });
            }
        }
    }
    let json_str =
        serde_json::to_string_pretty(&entries).map_err(|e| format!("序列化失败: {}", e))?;
    let file_path = PathBuf::from(format!(
        "versions{}{}{}incompatible_mods.json",
        std::path::MAIN_SEPARATOR,
        game_folder,
        std::path::MAIN_SEPARATOR
    ));
    if let Some(parent) = file_path.parent() {
        if !parent.exists() {
            if let Err(e) = fs::create_dir_all(parent) {
                return Err(format!("创建目录失败: {}", e));
            }
        }
    }
    fs::write(&file_path, json_str).map_err(|e| format!("写入文件失败: {}", e))?;
    Ok(format!(
        "已保存 {} 个不兼容模组到 {}",
        entries.len(),
        file_path.display()
    ))
}