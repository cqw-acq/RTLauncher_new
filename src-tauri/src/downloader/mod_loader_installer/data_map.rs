use super::paths::{maven_to_path, normalize_path};
use super::InstallProfile;
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

fn resolve_data_value(
    raw: &str,
    libraries_dir: &Path,
    installer_path: &Path,
    mc_dir: &Path,
) -> Result<String> {
    if raw.starts_with('[') && raw.ends_with(']') {
        return Ok(raw[1..raw.len() - 1].to_string());
    }
    if raw.starts_with('/') {
        let internal = raw.trim_start_matches('/');
        let file = File::open(installer_path)
            .with_context(|| format!("无法重新打开 {} 抽取资源", installer_path.display()))?;
        let mut zip = ZipArchive::new(file)
            .with_context(|| format!("解析 {} 抽取资源失败", installer_path.display()))?;
        let mut found_idx: Option<usize> = None;
        for i in 0..zip.len() {
            let entry = zip.by_index(i).ok();
            if let Some(e) = entry {
                let name = e.name().to_string();
                if name == internal || name.ends_with(internal) {
                    found_idx = Some(i);
                    break;
                }
            }
        }
        if let Some(idx) = found_idx {
            let mut entry = zip.by_index(idx).with_context(|| {
                format!(
                    "在安装器 {} 中抽取 {} 失败",
                    installer_path.display(),
                    internal
                )
            })?;
            let temp_dir = mc_dir.join("temp_installer_resources");
            fs::create_dir_all(&temp_dir).ok();
            let safe_name = internal.replace('/', "_");
            let out_path = temp_dir.join(&safe_name);
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes)?;
            fs::write(&out_path, bytes)
                .with_context(|| format!("写入临时资源 {} 失败", out_path.display()))?;
            return Ok(normalize_path(&out_path.to_string_lossy()));
        }
        return Ok(format!(
            "{}!/{}",
            normalize_path(&installer_path.to_string_lossy()),
            internal
        ));
    }
    if raw.contains(':') {
        let rel = maven_to_path(raw);
        let full = libraries_dir.join(&rel);
        return Ok(normalize_path(&full.to_string_lossy()));
    }
    Ok(normalize_path(raw))
}
pub fn build_data_map(
    profile: &InstallProfile,
    libraries_dir: &Path,
    installer_path: &Path,
    mc_dir: &Path,
) -> Result<HashMap<String, String>> {
    let mut map: HashMap<String, String> = HashMap::new();
    map.insert("SIDE".to_string(), "client".to_string());
    map.insert(
        "INSTALLER".to_string(),
        normalize_path(&installer_path.to_string_lossy()),
    );
    for (key, entry) in &profile.data {
        let raw = entry
            .client
            .clone()
            .or_else(|| entry.server.clone())
            .unwrap_or_default();
        let resolved = resolve_data_value(&raw, libraries_dir, installer_path, mc_dir)
            .unwrap_or_else(|_| raw.clone());
        map.insert(key.clone(), resolved);
    }
    Ok(map)
}
pub fn substitute(text: &str, data: &HashMap<String, String>) -> String {
    let mut out = text.to_string();
    let mut keys: Vec<&String> = data.keys().collect();
    keys.sort_by(|a, b| b.len().cmp(&a.len()));
    for k in keys {
        let placeholder = format!("{{{}}}", k);
        if let Some(v) = data.get(k) {
            out = out.replace(&placeholder, v);
        }
    }
    out
}
