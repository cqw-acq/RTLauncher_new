use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn modpack_root_dir_from_config(minecraft_path: &str) -> PathBuf {
    let base = if minecraft_path.is_empty() {
        default_minecraft_path()
    } else {
        minecraft_path.to_string()
    };
    PathBuf::from(&base).join("modpack")
}
fn default_minecraft_path() -> String {
    #[cfg(target_os = "windows")]
    {
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| std::path::PathBuf::from("."));
        exe_dir.join("minecraft").to_string_lossy().to_string()
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
        format!("{}/Library/Application Support/RTLauncher/version", home)
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "./minecraft".to_string()
    }
}
pub(super) fn instance_file_path(root: &Path, name: &str) -> PathBuf {
    let safe = sanitize_filename::basic(name);
    root.join(format!("{}.json", safe))
}
mod sanitize_filename {
    pub fn basic(name: &str) -> String {
        let mut out = String::with_capacity(name.len());
        for ch in name.chars() {
            if matches!(
                ch,
                '\\' | '/' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' | '\n' | '\r' | '\t'
            ) {
                out.push('_');
            } else {
                out.push(ch);
            }
        }
        let trimmed = out.trim().trim_matches('.');
        if trimmed.is_empty() {
            "unnamed".to_string()
        } else {
            trimmed.to_string()
        }
    }
}
pub(super) fn ensure_dir(dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("创建目录失败: {}", e))
}
pub(super) fn replace_file(tmp: &Path, target: &Path) -> Result<(), String> {
    if !target.exists() {
        return fs::rename(tmp, target).map_err(|e| format!("重命名文件失败: {}", e));
    }
    let backup = target.with_extension(format!(
        "{}.bak",
        target
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("file")
    ));
    if backup.exists() {
        fs::remove_file(&backup).map_err(|e| format!("清理旧备份失败: {}", e))?;
    }
    fs::rename(target, &backup).map_err(|e| format!("备份旧文件失败: {}", e))?;
    if let Err(error) = fs::rename(tmp, target) {
        let _ = fs::rename(&backup, target);
        return Err(format!("替换文件失败: {}", error));
    }
    let _ = fs::remove_file(backup);
    Ok(())
}
