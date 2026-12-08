pub mod resource_checker;
mod instance_detection;

use base64::Engine;
use serde::Serialize;
use std::path::Path;
use instance_detection::build_instance_data;

/// Minecraft 实例中需要存在的标准子目录
///
/// 每次打开文件检索页面对应实例时都会检查这些目录是否存在，不存在则创建。
const STANDARD_INSTANCE_SUBDIRS: &[&str] = &[
    "mods",
    "resourcepacks",
    "shaderpacks",
    "saves",
    "datapacks",
    "config",
];

/// 确保指定实例目录下存在所有 Minecraft 标准子目录
///
/// 调用频率：在文件检索页面点开对应实例时检查一次即可。
pub fn ensure_instance_dirs(instance_dir: &Path) -> Result<(), String> {
    for sub in STANDARD_INSTANCE_SUBDIRS {
        let sub_path = instance_dir.join(sub);
        if !sub_path.exists() {
            std::fs::create_dir_all(&sub_path)
                .map_err(|e| format!("创建目录 {} 失败: {}", sub_path.display(), e))?;
        }
    }
    Ok(())
}

/// 前端调用命令：确保指定实例目录具备完整的标准子目录结构
#[tauri::command]
pub async fn vm_ensure_instance_dirs(instance_dir: String) -> Result<(), String> {
    let path = Path::new(&instance_dir);
    if !path.exists() {
        std::fs::create_dir_all(path)
            .map_err(|e| format!("创建实例目录 {} 失败: {}", path.display(), e))?;
    }
    ensure_instance_dirs(path)
}

// ── 返回结构体 ───────────────────────────────────────────────

/// 单个实例的元数据
#[derive(Debug, Serialize)]
pub struct InstanceData {
    /// 实例名称（即 instance 目录下的文件夹名，当前约定同时也是 MC 版本号）
    pub name: String,
    /// Minecraft 版本号
    pub minecraft_version: String,
    /// 加载器类型（从 versions/<name>/<name>.json 的 mainClass 推断）
    pub loader: String,
    /// mods/ 目录中的文件数量
    pub mods_count: usize,
}

/// 单个材质包/光影包的信息
#[derive(Debug, Serialize)]
pub struct ResourcePackInfo {
    /// 文件夹名
    pub name: String,
    /// pack.png 的绝对路径（若不存在则为空字符串）
    pub icon_path: String,
    /// 基于 pack_format 的 MC 版本范围描述
    pub mc_version_range: String,
}

/// level.dat 解析结果
#[derive(Debug, Serialize)]
pub struct LevelDatInfo {
    pub seed: String,
    pub keep_inventory: bool,
    pub mob_griefing: bool,
    pub do_fire_tick: bool,
    pub allow_commands: bool,
}

/// 目录条目信息
#[derive(Debug, Serialize)]
pub struct DirEntry {
    /// 文件或目录名（不含父路径）
    pub name: String,
    /// 文件完整路径
    pub path: String,
    /// 是否为目录
    pub is_dir: bool,
    /// 文件扩展名（小写，不含点；目录为空字符串）
    pub extension: String,
    /// 文件大小（字节），目录为 0
    pub size: u64,
    /// 修改时间（RFC3339 格式）
    pub modified: String,
}

// ── Tauri 命令 ────────────────────────────────────────────────

/// 扫描 instances 目录，返回所有实例的结构化信息
///
/// - `instances_path`: instances 目录的绝对路径（如 `<minecraft_path>/instance`）
#[tauri::command]
pub async fn vm_scan_instances(instances_path: String) -> Result<Vec<InstanceData>, String> {
    let path = Path::new(&instances_path);

    // minecraft_path 是 instances_path 的父目录（用于查找 versions/）
    let minecraft_path = path
        .parent()
        .ok_or_else(|| format!("无法获取父目录: {}", instances_path))?;

    if !path.exists() || !path.is_dir() {
        return Ok(vec![]);
    }

    let entries = std::fs::read_dir(path).map_err(|e| format!("读取实例目录失败: {}", e))?;

    let mut result = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            // 跳过 HMCL 特有的目录，避免误判
            if let Some(dir_name) = p.file_name().and_then(|n| n.to_str()) {
                // 明确跳过 HMCL 相关目录
                if dir_name == ".hmcl" || dir_name == "hmcl" {
                    continue;
                }
            }
            
            if let Some(data) = build_instance_data(&p, minecraft_path) {
                result.push(data);
            }
        }
    }

    Ok(result)
}

/// 扫描指定根目录下的 resourcepacks/ 文件夹，返回所有材质包信息
///
/// - `root_path`: 包含 `resourcepacks/` 子目录的根路径
#[tauri::command]
pub async fn vm_find_resource_packs(root_path: String) -> Result<Vec<ResourcePackInfo>, String> {
    let packs = resource_checker::find_resource_packs(&root_path);
    let result = packs
        .into_iter()
        .map(|(name, icon_path, mc_version_range)| ResourcePackInfo {
            name,
            icon_path,
            mc_version_range,
        })
        .collect();
    Ok(result)
}

/// 解析世界目录下的 level.dat，返回种子和游戏规则
///
/// - `world_folder_path`: 包含 `level.dat` 的世界文件夹绝对路径
#[tauri::command]
pub async fn vm_parse_level_dat(world_folder_path: String) -> Result<LevelDatInfo, String> {
    let raw = resource_checker::parse_level_dat(&world_folder_path)
        .ok_or_else(|| format!("无法解析 level.dat: {}", world_folder_path))?;

    // 原始格式：[seed, keepInventory, mobGriefing, doFireTick, allowCommands]
    let parse_bool = |s: &str| s.to_lowercase() == "true";

    Ok(LevelDatInfo {
        seed: raw.get(0).cloned().unwrap_or_default(),
        keep_inventory: raw.get(1).map(|s| parse_bool(s)).unwrap_or(false),
        mob_griefing: raw.get(2).map(|s| parse_bool(s)).unwrap_or(false),
        do_fire_tick: raw.get(3).map(|s| parse_bool(s)).unwrap_or(false),
        allow_commands: raw.get(4).map(|s| parse_bool(s)).unwrap_or(false),
    })
}

/// 修改世界目录中 level.dat 的游戏规则
///
/// - `world_folder_path`: 包含 `level.dat` 的世界文件夹绝对路径
/// - `param_name`: 规则名（keepInventory / mobGriefing / doFireTick / allowCommands）
/// - `new_value`: 新值（字符串，如 `"true"` / `"false"`）
#[tauri::command]
pub async fn vm_modify_game_rule(
    world_folder_path: String,
    param_name: String,
    new_value: String,
) -> Result<(), String> {
    resource_checker::modify_nbt_param_str(&world_folder_path, &param_name, &new_value)
}

/// 列出指定目录的直接子条目（一层，不递归）
///
/// - `dir_path`: 要列出的目录绝对路径
/// - `extensions_filter`: 允许通过的文件扩展名列表（小写，不含点），为空时返回所有文件和目录
#[tauri::command]
pub async fn vm_list_dir(
    dir_path: String,
    extensions_filter: Vec<String>,
) -> Result<Vec<DirEntry>, String> {
    let path = Path::new(&dir_path);
    if !path.exists() || !path.is_dir() {
        return Ok(vec![]);
    }

    let entries = std::fs::read_dir(path).map_err(|e| format!("读取目录失败: {}", e))?;

    let mut result = Vec::new();
    for entry in entries.flatten() {
        let p = entry.path();
        let name = p
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        if name.starts_with('.') {
            continue; // 跳过隐藏文件
        }
        let is_dir = p.is_dir();
        let extension = if is_dir {
            String::new()
        } else {
            p.extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_lowercase()
        };
        // 过滤扩展名
        if !extensions_filter.is_empty() && !is_dir {
            if !extensions_filter.iter().any(|f| f == &extension) {
                continue;
            }
        }
        let size = if is_dir {
            0
        } else {
            std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0)
        };
        
        let full_path = p.to_string_lossy().to_string();
        
        let modified = match std::fs::metadata(&p).and_then(|m| m.modified()) {
            Ok(t) => {
                if let Ok(duration) = t.duration_since(std::time::UNIX_EPOCH) {
                    format!("{}", duration.as_secs())
                } else {
                    String::new()
                }
            }
            Err(_) => String::new(),
        };
        
        result.push(DirEntry {
            name,
            path: full_path,
            is_dir,
            extension,
            size,
            modified,
        });
    }

    // 目录在前，文件在后；同类按名称排序
    result.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
    Ok(result)
}

/// 删除实例目录中的指定文件
///
/// - `dir_path`: 文件所在的目录绝对路径
/// - `file_name`: 要删除的文件名
#[tauri::command]
pub async fn vm_delete_file(dir_path: String, file_name: String) -> Result<(), String> {
    let dir = Path::new(&dir_path);
    let file_path = dir.join(&file_name);
    if !file_path.exists() {
        return Err(format!("文件不存在: {}", file_path.display()));
    }
    if file_path.is_dir() {
        std::fs::remove_dir_all(&file_path).map_err(|e| format!("删除目录失败: {}", e))?;
    } else {
        std::fs::remove_file(&file_path).map_err(|e| format!("删除文件失败: {}", e))?;
    }
    Ok(())
}

/// 重命名实例目录中的文件
///
/// - `dir_path`: 文件所在的目录绝对路径
/// - `old_name`: 原文件名
/// - `new_name`: 新文件名
#[tauri::command]
pub async fn vm_rename_file(
    dir_path: String,
    old_name: String,
    new_name: String,
) -> Result<(), String> {
    let dir = Path::new(&dir_path);
    let old_path = dir.join(&old_name);
    let new_path = dir.join(&new_name);
    if !old_path.exists() {
        return Err(format!("源文件不存在: {}", old_path.display()));
    }
    if new_path.exists() {
        return Err(format!("目标文件已存在: {}", new_path.display()));
    }
    std::fs::rename(&old_path, &new_path).map_err(|e| format!("重命名失败: {}", e))?;
    Ok(())
}

/// 将 Base64 编码的内容写入指定目录的文件
///
/// - `dir_path`: 目标目录绝对路径
/// - `file_name`: 要创建的文件名
/// - `content_base64`: Base64 编码的文件内容
#[tauri::command]
pub async fn vm_write_file_base64(
    dir_path: String,
    file_name: String,
    content_base64: String,
) -> Result<(), String> {
    let dir = Path::new(&dir_path);
    
    // 确保目录存在
    if !dir.exists() {
        std::fs::create_dir_all(dir).map_err(|e| format!("创建目录失败: {}", e))?;
    }
    
    let file_path = dir.join(&file_name);
    
    // 解码 Base64
    let content = base64::engine::general_purpose::STANDARD
        .decode(&content_base64)
        .map_err(|e| format!("Base64 解码失败: {}", e))?;
    
    // 写入文件
    std::fs::write(&file_path, content).map_err(|e| format!("写入文件失败: {}", e))?;
    
    Ok(())
}

/// 从 cache 中删除文件（彻底删除，不再移入实例）
///
/// - `kind`: 资源类型（mod, resourcepack, world, shaderpack, datapack, schematic, screenshot）
/// - `mc_version`: Minecraft 版本号
/// - `mod_loader`: 仅 kind = mod 时需要
/// - `file_name`: 要删除的文件名
#[tauri::command]
pub async fn vm_delete_cached_file(
    kind: String,
    mc_version: String,
    mod_loader: Option<String>,
    file_name: String,
) -> Result<(), String> {
    use crate::handler::cache_paths::{
        get_cache_dir_for_version, get_mod_cache_dir, parse_mod_loader, parse_resource_kind,
        CacheResourceKind,
    };

    let resource_kind = parse_resource_kind(&kind)?;

    let cache_dir = if resource_kind == CacheResourceKind::Mod {
        let loader_str = mod_loader.as_ref().map(|s| s.as_str()).unwrap_or("forge");
        let loader = parse_mod_loader(loader_str)?;
        get_mod_cache_dir(&mc_version, loader)?
    } else {
        get_cache_dir_for_version(resource_kind, &mc_version)?
    };

    let file_path = cache_dir.join(&file_name);
    if !file_path.exists() {
        return Err(format!("文件不存在: {}", file_path.display()));
    }
    if file_path.is_dir() {
        std::fs::remove_dir_all(&file_path).map_err(|e| format!("删除目录失败: {}", e))?;
    } else {
        std::fs::remove_file(&file_path).map_err(|e| format!("删除文件失败: {}", e))?;
    }
    Ok(())
}
