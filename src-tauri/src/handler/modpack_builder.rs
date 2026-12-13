use serde::{Deserialize, Serialize};
use std::fs;
use tauri::Emitter;

mod export;
mod storage;
mod validate;

use self::export::{
    curseforge_export_json, modrinth_export_json, normalized_export_path, write_json_zip,
};
use self::storage::{ensure_dir, instance_file_path, modpack_root_dir_from_config, replace_file};
use self::validate::validate_project;
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SideRequirement {
    TriState(String),
    Bool(bool),
}
impl SideRequirement {
    pub fn from_tri(s: impl Into<String>) -> Self {
        let v = s.into();
        let normalized = match v.to_ascii_lowercase().as_str() {
            "required" | "必须" => "required",
            "optional" | "可选" => "optional",
            _ => "unsupported",
        }
        .to_string();
        Self::TriState(normalized)
    }
    pub fn from_bool(b: bool) -> Self {
        Self::Bool(b)
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModrinthFileEnv {
    #[serde(default = "default_required")]
    pub client: String,
    #[serde(default = "default_required")]
    pub server: String,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModrinthFileEntry {
    pub path: String,
    pub hashes: ModrinthHashes,
    #[serde(default = "default_env")]
    pub env: ModrinthFileEnv,
    pub downloads: Vec<String>,
    #[serde(rename = "fileSize")]
    pub file_size: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing)]
    pub client: Option<String>,
    #[serde(default, skip_serializing)]
    pub server: Option<String>,
}
fn default_env() -> ModrinthFileEnv {
    ModrinthFileEnv {
        client: "required".to_string(),
        server: "required".to_string(),
    }
}
fn default_required() -> String {
    "required".to_string()
}
fn default_format_version() -> i32 {
    1
}
fn default_game() -> String {
    "minecraft".to_string()
}
fn default_pack_version() -> String {
    "1.0.0".to_string()
}
fn normalize_modrinth_file_entry(entry: &mut ModrinthFileEntry) {
    if entry.client.is_some() || entry.server.is_some() {
        let migrated_client = entry.client.clone().unwrap_or_else(default_required);
        let migrated_server = entry.server.clone().unwrap_or_else(default_required);
        entry.env = ModrinthFileEnv {
            client: migrated_client,
            server: migrated_server,
        };
        entry.client = None;
        entry.server = None;
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModrinthHashes {
    pub sha1: String,
    pub sha512: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModrinthDependencies {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minecraft: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "fabric-loader"
    )]
    pub fabric_loader: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forge: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        alias = "neoforge-loader",
        alias = "neo-forge"
    )]
    pub neoforge: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        rename = "quilt-loader"
    )]
    pub quilt_loader: Option<String>,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CurseforgeFileEntry {
    #[serde(rename = "projectID")]
    pub project_id: i64,
    #[serde(rename = "fileID")]
    pub file_id: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default = "default_true")]
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
}

fn default_true() -> bool {
    true
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "format")]
pub enum ModpackInstance {
    #[serde(rename = "modrinth")]
    Modrinth {
        #[serde(rename = "formatVersion")]
        #[serde(default = "default_format_version")]
        format_version: i32,
        #[serde(default = "default_game")]
        game: String,
        #[serde(rename = "versionId")]
        #[serde(default)]
        version_id: String,
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        summary: Option<String>,
        #[serde(default)]
        files: Vec<ModrinthFileEntry>,
        #[serde(default)]
        dependencies: ModrinthDependencies,
        #[serde(default)]
        created_at: i64,
        #[serde(default)]
        updated_at: i64,
        #[serde(default)]
        loader: String,
        #[serde(default)]
        loader_version: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        author: Option<String>,
        #[serde(default)]
        optifine: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        optifine_version: Option<String>,
        #[serde(default)]
        cross_loader: bool,
        #[serde(default, skip_serializing)]
        game_version: Option<String>,
    },
    #[serde(rename = "curseforge")]
    Curseforge {
        name: String,
        #[serde(default = "default_pack_version")]
        version: String,
        #[serde(default)]
        author: String,
        created_at: i64,
        updated_at: i64,
        game_version: String,
        #[serde(default)]
        loader: String,
        #[serde(default)]
        loader_version: String,
        #[serde(default)]
        optifine: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        optifine_version: Option<String>,
        #[serde(default)]
        cross_loader: bool,
        files: Vec<CurseforgeFileEntry>,
    },
}
impl ModpackInstance {
    pub fn name(&self) -> &str {
        match self {
            Self::Modrinth { name, .. } => name,
            Self::Curseforge { name, .. } => name,
        }
    }
    pub fn format_tag(&self) -> &'static str {
        match self {
            Self::Modrinth { .. } => "modrinth",
            Self::Curseforge { .. } => "curseforge",
        }
    }
    pub fn file_count(&self) -> usize {
        match self {
            Self::Modrinth { files, .. } => files.len(),
            Self::Curseforge { files, .. } => files.len(),
        }
    }
    pub fn game_version(&self) -> String {
        match self {
            Self::Modrinth {
                version_id,
                dependencies,
                game_version,
                ..
            } => {
                dependencies
                    .minecraft
                    .clone()
                    .or_else(|| game_version.clone())
                    // 兼容旧工程：旧版曾把 MC 版本写入 versionId。
                    .unwrap_or_else(|| version_id.clone())
            }
            Self::Curseforge { game_version, .. } => game_version.clone(),
        }
    }
    pub fn loader(&self) -> &str {
        match self {
            Self::Modrinth { loader, .. } => loader,
            Self::Curseforge { loader, .. } => loader,
        }
    }
    pub fn loader_version(&self) -> &str {
        match self {
            Self::Modrinth { loader_version, .. } => loader_version,
            Self::Curseforge { loader_version, .. } => loader_version,
        }
    }
    pub fn pack_version(&self) -> &str {
        match self {
            Self::Modrinth { version_id, .. } => version_id,
            Self::Curseforge { version, .. } => version,
        }
    }
    pub fn optifine(&self) -> (bool, Option<&str>) {
        match self {
            Self::Modrinth {
                optifine,
                optifine_version,
                ..
            } => (*optifine, optifine_version.as_deref()),
            Self::Curseforge {
                optifine,
                optifine_version,
                ..
            } => (*optifine, optifine_version.as_deref()),
        }
    }
    pub fn cross_loader(&self) -> bool {
        match self {
            Self::Modrinth { cross_loader, .. } => *cross_loader,
            Self::Curseforge { cross_loader, .. } => *cross_loader,
        }
    }
    pub fn updated_at(&self) -> i64 {
        match self {
            Self::Modrinth { updated_at, .. } => *updated_at,
            Self::Curseforge { updated_at, .. } => *updated_at,
        }
    }
    pub fn normalize(&mut self) {
        if let Self::Modrinth {
            version_id,
            dependencies,
            game_version,
            files,
            loader,
            loader_version,
            ..
        } = self
        {
            if version_id.is_empty() {
                *version_id = default_pack_version();
            }
            if dependencies.minecraft.is_none() {
                dependencies.minecraft = game_version.clone();
            }
            for f in files.iter_mut() {
                normalize_modrinth_file_entry(f);
            }
            if loader_version.is_empty() {
                *loader_version = match loader.as_str() {
                    "forge" => dependencies.forge.clone(),
                    "neoforge" => dependencies.neoforge.clone(),
                    "fabric" => dependencies.fabric_loader.clone(),
                    "quilt" => dependencies.quilt_loader.clone(),
                    _ => None,
                }
                .unwrap_or_default();
            }
        }
    }
    fn created_at(&self) -> i64 {
        match self {
            Self::Modrinth { created_at, .. } => *created_at,
            Self::Curseforge { created_at, .. } => *created_at,
        }
    }
    fn set_created_at(&mut self, value: i64) {
        match self {
            Self::Modrinth { created_at, .. } => *created_at = value,
            Self::Curseforge { created_at, .. } => *created_at = value,
        }
    }
    fn touch(&mut self) {
        let now = now_secs();
        match self {
            Self::Modrinth {
                updated_at,
                created_at,
                ..
            } => {
                if *created_at == 0 {
                    *created_at = now;
                }
                *updated_at = now;
            }
            Self::Curseforge {
                updated_at,
                created_at,
                ..
            } => {
                if *created_at == 0 {
                    *created_at = now;
                }
                *updated_at = now;
            }
        }
    }
}
fn now_secs() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
#[tauri::command]
pub fn get_modpack_dir(minecraft_path: Option<String>) -> Result<String, String> {
    let dir = modpack_root_dir_from_config(&minecraft_path.unwrap_or_default());
    ensure_dir(&dir)?;
    Ok(dir.to_string_lossy().to_string())
}
#[tauri::command]
pub fn save_modpack_instance(
    app: tauri::AppHandle,
    mut instance: ModpackInstance,
    minecraft_path: Option<String>,
) -> Result<(), String> {
    let name = instance.name().trim().to_string();
    if name.is_empty() {
        return Err("整合包名称不能为空".to_string());
    }
    let root = modpack_root_dir_from_config(&minecraft_path.unwrap_or_default());
    ensure_dir(&root)?;
    let file = instance_file_path(&root, &name);
    instance.normalize();
    if instance.created_at() == 0 && file.exists() {
        if let Ok(text) = fs::read_to_string(&file) {
            if let Ok(existing) = serde_json::from_str::<ModpackInstance>(&text) {
                if existing.created_at() > 0 {
                    instance.set_created_at(existing.created_at());
                }
            }
        }
    }
    validate_project(&instance, false)?;
    instance.touch();
    let tmp = file.with_extension("json.tmp");
    let text = serde_json::to_string_pretty(&instance).map_err(|e| e.to_string())?;
    fs::write(&tmp, text).map_err(|e| format!("写入文件失败: {}", e))?;
    replace_file(&tmp, &file)?;
    let _ = app.emit("modpack-instance-updated", &name);
    Ok(())
}

#[tauri::command]
pub fn export_modpack_instance(
    name: String,
    output_path: String,
    minecraft_path: Option<String>,
) -> Result<String, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("名称不能为空".to_string());
    }
    let root = modpack_root_dir_from_config(&minecraft_path.unwrap_or_default());
    let project_path = instance_file_path(&root, trimmed);
    let text =
        fs::read_to_string(&project_path).map_err(|e| format!("读取整合包工程失败: {}", e))?;
    let mut instance: ModpackInstance =
        serde_json::from_str(&text).map_err(|e| format!("解析整合包工程失败: {}", e))?;
    instance.normalize();
    validate_project(&instance, true)?;

    let output = match &instance {
        ModpackInstance::Modrinth { .. } => {
            let output = normalized_export_path(&output_path, "mrpack")?;
            let index = modrinth_export_json(&instance)?;
            write_json_zip(&output, "modrinth.index.json", &index, false)?;
            output
        }
        ModpackInstance::Curseforge { .. } => {
            let output = normalized_export_path(&output_path, "zip")?;
            let manifest = curseforge_export_json(&instance)?;
            write_json_zip(&output, "manifest.json", &manifest, true)?;
            output
        }
    };

    Ok(output.to_string_lossy().to_string())
}
#[tauri::command]
pub fn list_modpack_instances(minecraft_path: Option<String>) -> Result<Vec<ListEntry>, String> {
    let root = modpack_root_dir_from_config(&minecraft_path.unwrap_or_default());
    if !root.exists() {
        return Ok(Vec::new());
    }
    let mut entries = Vec::new();
    let read_dir = fs::read_dir(&root).map_err(|e| e.to_string())?;
    for item in read_dir.flatten() {
        let path = item.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(_) => continue,
        };
        let parsed: serde_json::Result<ModpackInstance> = serde_json::from_str(&text);
        match parsed {
            Ok(mut inst) => {
                inst.normalize();
                entries.push(ListEntry {
                    name: inst.name().to_string(),
                    format: inst.format_tag().to_string(),
                    file_count: inst.file_count(),
                    updated_at: inst.updated_at(),
                    game_version: inst.game_version(),
                    loader: inst.loader().to_string(),
                    optifine: inst.optifine().0,
                    cross_loader: inst.cross_loader(),
                })
            }
            Err(_) => continue,
        }
    }
    entries.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
    Ok(entries)
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListEntry {
    pub name: String,
    pub format: String,
    pub file_count: usize,
    pub updated_at: i64,
    pub game_version: String,
    #[serde(default)]
    pub loader: String,
    #[serde(default)]
    pub optifine: bool,
    #[serde(default)]
    pub cross_loader: bool,
}
#[tauri::command]
pub fn load_modpack_instance(
    name: String,
    minecraft_path: Option<String>,
) -> Result<ModpackInstance, String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("名称不能为空".to_string());
    }
    let root = modpack_root_dir_from_config(&minecraft_path.unwrap_or_default());
    let file = instance_file_path(&root, trimmed);
    if !file.exists() {
        return Err(format!("整合包不存在: {}", trimmed));
    }
    let text = fs::read_to_string(&file).map_err(|e| e.to_string())?;
    let mut inst: ModpackInstance = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    inst.normalize();
    Ok(inst)
}
#[tauri::command]
pub fn delete_modpack_instance(name: String, minecraft_path: Option<String>) -> Result<(), String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err("名称不能为空".to_string());
    }
    let root = modpack_root_dir_from_config(&minecraft_path.unwrap_or_default());
    let file = instance_file_path(&root, trimmed);
    if !file.exists() {
        return Err(format!("整合包不存在: {}", trimmed));
    }
    fs::remove_file(&file).map_err(|e| e.to_string())
}
#[tauri::command]
pub fn rename_modpack_instance(
    old_name: String,
    new_name: String,
    minecraft_path: Option<String>,
) -> Result<(), String> {
    let old_trim = old_name.trim();
    let new_trim = new_name.trim();
    if old_trim.is_empty() || new_trim.is_empty() {
        return Err("名称不能为空".to_string());
    }
    let root = modpack_root_dir_from_config(&minecraft_path.unwrap_or_default());
    let old_path = instance_file_path(&root, old_trim);
    let new_path = instance_file_path(&root, new_trim);
    if !old_path.exists() {
        return Err(format!("原整合包不存在: {}", old_trim));
    }
    if new_path.exists() && new_path != old_path {
        return Err(format!("同名整合包已存在: {}", new_trim));
    }
    let text = fs::read_to_string(&old_path).map_err(|e| e.to_string())?;
    let mut inst: ModpackInstance = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    match &mut inst {
        ModpackInstance::Modrinth { name, .. } => *name = new_trim.to_string(),
        ModpackInstance::Curseforge { name, .. } => *name = new_trim.to_string(),
    }
    inst.touch();
    let text = serde_json::to_string_pretty(&inst).map_err(|e| e.to_string())?;
    let tmp = new_path.with_extension("json.tmp");
    fs::write(&tmp, text).map_err(|e| e.to_string())?;
    replace_file(&tmp, &new_path)?;
    if new_path != old_path {
        let _ = fs::remove_file(&old_path);
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    fn modrinth_project() -> ModpackInstance {
        ModpackInstance::Modrinth {
            format_version: 1,
            game: "minecraft".to_string(),
            version_id: "1.0.0".to_string(),
            name: "Test Pack".to_string(),
            summary: Some("Summary".to_string()),
            files: vec![ModrinthFileEntry {
                path: "mods/example.jar".to_string(),
                hashes: ModrinthHashes {
                    sha1: "a".repeat(40),
                    sha512: "b".repeat(128),
                    sha256: None,
                },
                env: default_env(),
                downloads: vec!["https://cdn.modrinth.com/data/test/example.jar".to_string()],
                file_size: 42,
                display_name: Some("UI only".to_string()),
                client: None,
                server: None,
            }],
            dependencies: ModrinthDependencies {
                minecraft: Some("1.21.1".to_string()),
                neoforge: Some("21.1.200".to_string()),
                ..Default::default()
            },
            created_at: 1,
            updated_at: 1,
            loader: "neoforge".to_string(),
            loader_version: "21.1.200".to_string(),
            author: Some("Author".to_string()),
            optifine: false,
            optifine_version: None,
            cross_loader: false,
            game_version: None,
        }
    }

    fn curseforge_project() -> ModpackInstance {
        ModpackInstance::Curseforge {
            name: "Test Pack".to_string(),
            version: "2.0.0".to_string(),
            author: "Author".to_string(),
            created_at: 1,
            updated_at: 1,
            game_version: "1.20.1".to_string(),
            loader: "fabric".to_string(),
            loader_version: "0.16.10".to_string(),
            optifine: false,
            optifine_version: None,
            cross_loader: false,
            files: vec![CurseforgeFileEntry {
                project_id: 123,
                file_id: 456,
                display_name: Some("UI only".to_string()),
                required: true,
                category: Some("mod".to_string()),
            }],
        }
    }

    #[test]
    fn modrinth_export_contains_only_standard_fields() {
        let project = modrinth_project();
        validate_project(&project, true).unwrap();
        let json = modrinth_export_json(&project).unwrap();
        assert_eq!(json["versionId"], "1.0.0");
        assert_eq!(json["dependencies"]["minecraft"], "1.21.1");
        assert_eq!(json["dependencies"]["neoforge"], "21.1.200");
        assert!(json["dependencies"].get("neoforge-loader").is_none());
        assert!(json.get("format").is_none());
        assert!(json.get("loader").is_none());
        assert!(json["files"][0].get("display_name").is_none());
    }

    #[test]
    fn curseforge_export_matches_manifest_shape() {
        let project = curseforge_project();
        validate_project(&project, true).unwrap();
        let json = curseforge_export_json(&project).unwrap();
        assert_eq!(json["manifestType"], "minecraftModpack");
        assert_eq!(json["manifestVersion"], 1);
        assert_eq!(json["minecraft"]["version"], "1.20.1");
        assert_eq!(json["minecraft"]["modLoaders"][0]["id"], "fabric-0.16.10");
        assert_eq!(json["files"][0]["projectID"], 123);
        assert!(json.get("format").is_none());
        assert!(json["files"][0].get("display_name").is_none());
    }

    #[test]
    fn validation_rejects_latest_and_unsafe_paths() {
        let mut project = modrinth_project();
        if let ModpackInstance::Modrinth {
            loader_version,
            dependencies,
            ..
        } = &mut project
        {
            *loader_version = "latest".to_string();
            dependencies.neoforge = Some("latest".to_string());
        }
        assert!(validate_project(&project, true).is_err());

        let mut project = modrinth_project();
        if let ModpackInstance::Modrinth { files, .. } = &mut project {
            files[0].path = "../outside.jar".to_string();
        }
        assert!(validate_project(&project, true).is_err());
    }

    #[test]
    fn datapacks_are_valid_pack_resources() {
        let mut modrinth = modrinth_project();
        if let ModpackInstance::Modrinth { files, .. } = &mut modrinth {
            files[0].path = "datapacks/example.zip".to_string();
        }
        validate_project(&modrinth, true).unwrap();

        let mut curseforge = curseforge_project();
        if let ModpackInstance::Curseforge { files, .. } = &mut curseforge {
            files[0].category = Some("datapack".to_string());
        }
        validate_project(&curseforge, true).unwrap();
    }

    #[test]
    fn modpacks_keep_the_original_file_entry_logic() {
        let mut modrinth = modrinth_project();
        if let ModpackInstance::Modrinth { files, .. } = &mut modrinth {
            files[0].path = "example.mrpack".to_string();
            files[0].downloads =
                vec!["https://cdn.modrinth.com/data/test/example.mrpack".to_string()];
        }
        validate_project(&modrinth, true).unwrap();
        let modrinth_json = modrinth_export_json(&modrinth).unwrap();
        assert_eq!(modrinth_json["files"][0]["path"], "example.mrpack");

        let mut curseforge = curseforge_project();
        if let ModpackInstance::Curseforge { files, .. } = &mut curseforge {
            files[0].category = Some("modpack".to_string());
        }
        validate_project(&curseforge, true).unwrap();
        let curseforge_json = curseforge_export_json(&curseforge).unwrap();
        assert_eq!(curseforge_json["files"][0]["projectID"], 123);
        assert_eq!(curseforge_json["files"][0]["fileID"], 456);
    }

    #[test]
    fn zip_writer_places_metadata_at_archive_root() {
        let unique = format!(
            "rtlauncher-modpack-test-{}-{}.mrpack",
            std::process::id(),
            now_secs()
        );
        let output = std::env::temp_dir().join(unique);
        let metadata = modrinth_export_json(&modrinth_project()).unwrap();
        write_json_zip(&output, "modrinth.index.json", &metadata, false).unwrap();

        {
            let file = fs::File::open(&output).unwrap();
            let mut archive = zip::ZipArchive::new(file).unwrap();
            assert!(archive.by_name("modrinth.index.json").is_ok());
        }
        let _ = fs::remove_file(output);
    }
}
