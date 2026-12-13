use std::collections::HashSet;
use url::Url;

use super::ModpackInstance;

fn validate_relative_path(path: &str) -> Result<(), String> {
    if path.is_empty()
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.contains('\\')
        || path
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        || path
            .split('/')
            .next()
            .is_some_and(|part| part.contains(':'))
    {
        return Err(format!("文件目标路径不安全: {}", path));
    }
    Ok(())
}

fn validate_hash(value: &str, expected_len: usize, name: &str) -> Result<(), String> {
    if value.len() != expected_len || !value.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(format!("{} 哈希格式错误", name));
    }
    Ok(())
}

fn validate_modrinth_download(url: &str) -> Result<(), String> {
    let parsed = Url::parse(url).map_err(|e| format!("下载地址格式错误: {}", e))?;
    if parsed.scheme() != "https" {
        return Err("Modrinth 文件下载地址必须使用 HTTPS".to_string());
    }
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    const ALLOWED: &[&str] = &[
        "cdn.modrinth.com",
        "github.com",
        "raw.githubusercontent.com",
        "gitlab.com",
    ];
    if !ALLOWED.contains(&host.as_str()) {
        return Err(format!("Modrinth 文件下载域名不在允许列表中: {}", host));
    }
    Ok(())
}

pub(super) fn validate_loader_version(loader: &str, version: &str) -> Result<(), String> {
    if loader.trim().is_empty() {
        return Err("请选择模组加载器".to_string());
    }
    if version.trim().is_empty() || version.eq_ignore_ascii_case("latest") {
        return Err(format!("{} 必须使用具体加载器版本", loader));
    }
    Ok(())
}

pub(super) fn validate_project(instance: &ModpackInstance, for_export: bool) -> Result<(), String> {
    if instance.name().trim().is_empty() {
        return Err("整合包名称不能为空".to_string());
    }
    if instance.pack_version().trim().is_empty() {
        return Err("整合包版本不能为空".to_string());
    }
    validate_loader_version(instance.loader(), instance.loader_version())?;

    if for_export && instance.cross_loader() {
        return Err("标准整合包只能声明一个加载器".to_string());
    }
    if for_export && instance.optifine().0 {
        return Err("OptiFine 文件尚未加入标准清单".to_string());
    }

    match instance {
        ModpackInstance::Modrinth {
            format_version,
            game,
            version_id,
            files,
            dependencies,
            loader,
            ..
        } => {
            if *format_version != 1 || game != "minecraft" {
                return Err("Modrinth 工程的 formatVersion/game 不符合 mrpack v1".to_string());
            }
            if version_id.trim().is_empty() {
                return Err("Modrinth versionId 不能为空".to_string());
            }
            if dependencies
                .minecraft
                .as_deref()
                .unwrap_or_default()
                .is_empty()
            {
                return Err("Modrinth dependencies.minecraft 不能为空".to_string());
            }
            let declared_loader_version = match loader.as_str() {
                "forge" => dependencies.forge.as_deref(),
                "neoforge" => dependencies.neoforge.as_deref(),
                "fabric" => dependencies.fabric_loader.as_deref(),
                "quilt" => dependencies.quilt_loader.as_deref(),
                _ => None,
            }
            .unwrap_or_default();
            if declared_loader_version != instance.loader_version() {
                return Err("加载器版本与 Modrinth dependencies 不一致".to_string());
            }
            if for_export && files.is_empty() {
                return Err("整合包至少需要一个文件".to_string());
            }
            let mut paths = HashSet::new();
            for file in files {
                validate_relative_path(&file.path)?;
                if !paths.insert(file.path.to_ascii_lowercase()) {
                    return Err(format!("存在重复目标路径: {}", file.path));
                }
                validate_hash(&file.hashes.sha1, 40, "SHA-1")?;
                validate_hash(&file.hashes.sha512, 128, "SHA-512")?;
                if file.file_size == 0 {
                    return Err(format!("文件大小必须大于零: {}", file.path));
                }
                if file.downloads.is_empty() {
                    return Err(format!("文件缺少下载地址: {}", file.path));
                }
                for download in &file.downloads {
                    validate_modrinth_download(download)?;
                }
                for side in [&file.env.client, &file.env.server] {
                    if !matches!(side.as_str(), "required" | "optional" | "unsupported") {
                        return Err(format!("文件环境标记错误: {}", file.path));
                    }
                }
            }
        }
        ModpackInstance::Curseforge { author, files, .. } => {
            if author.trim().is_empty() {
                return Err("CurseForge 整合包作者不能为空".to_string());
            }
            if for_export && files.is_empty() {
                return Err("整合包至少需要一个文件".to_string());
            }
            let mut projects = HashSet::new();
            for file in files {
                if file.project_id <= 0 || file.file_id <= 0 {
                    return Err("CurseForge projectID/fileID 必须大于零".to_string());
                }
                if !projects.insert(file.project_id) {
                    return Err(format!("CurseForge 项目重复: {}", file.project_id));
                }
            }
        }
    }
    Ok(())
}
