use super::ModInfo;
use serde_json::{self, Value as JsonValue};
pub(super) fn parse_mcmod_info(content: &str, file_name: &str) -> Result<ModInfo, String> {
    let json: JsonValue =
        serde_json::from_str(content).map_err(|e| format!("解析 JSON 失败: {}", e))?;
    let mods = json
        .as_array()
        .or_else(|| json.get("modList").and_then(|v| v.as_array()))
        .ok_or_else(|| "mcmod.info 格式不正确".to_string())?;
    let mod_entry = mods
        .first()
        .and_then(|v| v.as_object())
        .ok_or_else(|| "mcmod.info 无有效条目".to_string())?;
    let mod_id = mod_entry
        .get("modid")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| file_name.to_lowercase().replace(".jar", ""));
    let name = mod_entry
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| mod_id.clone());
    let version = mod_entry
        .get("version")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let description = mod_entry
        .get("description")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let mut authors: Vec<String> = Vec::new();
    if let Some(arr) = mod_entry.get("authorList").and_then(|v| v.as_array()) {
        for a in arr {
            if let Some(s) = a.as_str() {
                authors.push(s.to_string());
            }
        }
    } else if let Some(arr) = mod_entry.get("authors").and_then(|v| v.as_array()) {
        for a in arr {
            if let Some(s) = a.as_str() {
                authors.push(s.to_string());
            }
        }
    } else if let Some(s) = mod_entry.get("authors").and_then(|v| v.as_str()) {
        authors.push(s.to_string());
    } else if let Some(s) = mod_entry.get("author").and_then(|v| v.as_str()) {
        authors.push(s.to_string());
    }
    let mc_version = mod_entry
        .get("mcversion")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    let url = mod_entry
        .get("url")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    let icon = mod_entry
        .get("logoFile")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    Ok(ModInfo {
        file_name: file_name.to_string(),
        mod_id,
        name,
        version,
        description,
        authors,
        license: None,
        icon,
        source: None,
        homepage: url,
        issues: None,
        minecraft_version: mc_version,
        mod_loader: Some("Forge (旧版)".to_string()),
        dependencies: Vec::new(),
        optional_dependencies: Vec::new(),
        incompatible_dependencies: Vec::new(),
    })
}
