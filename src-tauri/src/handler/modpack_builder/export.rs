use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use zip::write::FileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::storage::{ensure_dir, replace_file};
use super::validate::validate_loader_version;
use super::ModpackInstance;

fn curseforge_loader_id(loader: &str, version: &str) -> Result<String, String> {
    validate_loader_version(loader, version)?;
    let prefix = format!("{}-", loader.to_ascii_lowercase());
    if version.to_ascii_lowercase().starts_with(&prefix) {
        Ok(version.to_string())
    } else {
        Ok(format!("{}-{}", loader.to_ascii_lowercase(), version))
    }
}

pub(super) fn normalized_export_path(
    output_path: &str,
    extension: &str,
) -> Result<PathBuf, String> {
    let mut path = PathBuf::from(output_path.trim());
    if path.as_os_str().is_empty() {
        return Err("导出路径不能为空".to_string());
    }
    if path
        .extension()
        .and_then(|value| value.to_str())
        .map_or(true, |value| !value.eq_ignore_ascii_case(extension))
    {
        path.set_extension(extension);
    }
    if let Some(parent) = path.parent() {
        ensure_dir(parent)?;
    }
    Ok(path)
}

pub(super) fn write_json_zip(
    output: &Path,
    metadata_name: &str,
    metadata: &serde_json::Value,
    add_overrides_dir: bool,
) -> Result<(), String> {
    let tmp = output.with_extension(format!(
        "{}.tmp",
        output
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("zip")
    ));
    let file = fs::File::create(&tmp).map_err(|e| format!("创建导出文件失败: {}", e))?;
    let mut zip = ZipWriter::new(file);
    let options = FileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);
    zip.start_file(metadata_name, options)
        .map_err(|e| format!("创建 ZIP 元数据失败: {}", e))?;
    let json = serde_json::to_vec_pretty(metadata).map_err(|e| e.to_string())?;
    zip.write_all(&json)
        .map_err(|e| format!("写入 ZIP 元数据失败: {}", e))?;
    if add_overrides_dir {
        zip.add_directory(
            "overrides/",
            FileOptions::default()
                .compression_method(CompressionMethod::Stored)
                .unix_permissions(0o755),
        )
        .map_err(|e| format!("创建 overrides 目录失败: {}", e))?;
    }
    zip.finish().map_err(|e| format!("完成 ZIP 失败: {}", e))?;
    replace_file(&tmp, output)?;
    Ok(())
}

pub(super) fn modrinth_export_json(
    instance: &ModpackInstance,
) -> Result<serde_json::Value, String> {
    let ModpackInstance::Modrinth {
        format_version,
        game,
        version_id,
        name,
        summary,
        files,
        dependencies,
        ..
    } = instance
    else {
        return Err("工程类型不是 Modrinth".to_string());
    };
    let clean_files: Vec<serde_json::Value> = files
        .iter()
        .map(|file| {
            serde_json::json!({
                "path": file.path,
                "hashes": file.hashes,
                "env": file.env,
                "downloads": file.downloads,
                "fileSize": file.file_size,
            })
        })
        .collect();
    let mut index = serde_json::json!({
        "formatVersion": format_version,
        "game": game,
        "versionId": version_id,
        "name": name,
        "files": clean_files,
        "dependencies": dependencies,
    });
    if let Some(summary) = summary.as_ref().filter(|value| !value.trim().is_empty()) {
        index["summary"] = serde_json::Value::String(summary.clone());
    }
    Ok(index)
}

pub(super) fn curseforge_export_json(
    instance: &ModpackInstance,
) -> Result<serde_json::Value, String> {
    let ModpackInstance::Curseforge {
        name,
        version,
        author,
        game_version,
        loader,
        loader_version,
        files,
        ..
    } = instance
    else {
        return Err("工程类型不是 CurseForge".to_string());
    };
    let loader_id = curseforge_loader_id(loader, loader_version)?;
    let manifest_files: Vec<serde_json::Value> = files
        .iter()
        .map(|file| {
            serde_json::json!({
                "projectID": file.project_id,
                "fileID": file.file_id,
                "required": file.required,
            })
        })
        .collect();
    Ok(serde_json::json!({
        "minecraft": {
            "version": game_version,
            "modLoaders": [{
                "id": loader_id,
                "primary": true,
            }],
        },
        "manifestType": "minecraftModpack",
        "manifestVersion": 1,
        "name": name,
        "version": version,
        "author": author,
        "files": manifest_files,
        "overrides": "overrides",
    }))
}
