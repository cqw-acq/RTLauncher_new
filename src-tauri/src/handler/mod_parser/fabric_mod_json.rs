use super::{is_platform_dep, simplify_version_range, ModDependency, ModInfo};
use serde_json::{self, Value as JsonValue};
pub(super) fn parse_fabric_mod_json(content: &str, file_name: &str) -> Result<ModInfo, String> {
    let json: JsonValue =
        serde_json::from_str(content).map_err(|e| format!("解析 JSON 失败: {}", e))?;
    let mod_id = json
        .get("id")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| file_name.to_lowercase().replace(".jar", ""));
    let name = json
        .get("name")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| mod_id.clone());
    let version = json
        .get("version")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "unknown".to_string());
    let description = json
        .get("description")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let mut authors: Vec<String> = Vec::new();
    if let Some(author_str) = json.get("authors").and_then(|v| v.as_str()) {
        authors.push(author_str.to_string());
    } else if let Some(arr) = json.get("authors").and_then(|v| v.as_array()) {
        for a in arr {
            if let Some(s) = a.as_str() {
                authors.push(s.to_string());
            } else if let Some(obj) = a.as_object() {
                if let Some(s) = obj.get("name").and_then(|v| v.as_str()) {
                    authors.push(s.to_string());
                }
            }
        }
    }
    let license = json
        .get("license")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    let icon = json
        .get("icon")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    let contact = json.get("contact").and_then(|v| v.as_object());
    let homepage = json
        .get("homepage")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            contact
                .and_then(|c| c.get("homepage"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty())
        });
    let source = json
        .get("sources")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            contact
                .and_then(|c| c.get("sources"))
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty())
        });
    let issues = contact
        .and_then(|c| c.get("issues"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    let mod_loader = json
        .get("environment")
        .and_then(|v| v.as_str())
        .map(|s| {
            let env = match s {
                "client" => "客户端",
                "server" => "服务端",
                _ => "任意",
            };
            format!("Fabric ({})", env)
        })
        .or_else(|| Some("Fabric".to_string()));
    let mut dependencies: Vec<ModDependency> = Vec::new();
    let mut optional_dependencies: Vec<ModDependency> = Vec::new();
    if let Some(dep_obj) = json.get("depends").and_then(|v| v.as_object()) {
        for (dep_mod_id, version_val) in dep_obj {
            if is_platform_dep(dep_mod_id) {
                continue;
            }
            let version_range = version_val
                .as_str()
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty() && s != "*")
                .map(|s| simplify_version_range(&s));
            dependencies.push(ModDependency {
                mod_id: dep_mod_id.clone(),
                version_range,
                mandatory: true,
                ordering: None,
                side: None,
            });
        }
    }
    if let Some(rec_obj) = json.get("recommends").and_then(|v| v.as_object()) {
        for (dep_mod_id, version_val) in rec_obj {
            if is_platform_dep(dep_mod_id) {
                continue;
            }
            let version_range = version_val
                .as_str()
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty() && s != "*")
                .map(|s| simplify_version_range(&s));
            optional_dependencies.push(ModDependency {
                mod_id: dep_mod_id.clone(),
                version_range,
                mandatory: false,
                ordering: None,
                side: None,
            });
        }
    }
    if let Some(rec_obj) = json.get("suggests").and_then(|v| v.as_object()) {
        for (dep_mod_id, version_val) in rec_obj {
            if is_platform_dep(dep_mod_id) {
                continue;
            }
            let version_range = version_val
                .as_str()
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty() && s != "*")
                .map(|s| simplify_version_range(&s));
            optional_dependencies.push(ModDependency {
                mod_id: dep_mod_id.clone(),
                version_range,
                mandatory: false,
                ordering: None,
                side: None,
            });
        }
    }
    Ok(ModInfo {
        file_name: file_name.to_string(),
        mod_id,
        name,
        version,
        description,
        authors,
        license,
        icon,
        source,
        homepage,
        issues,
        minecraft_version: None,
        mod_loader,
        dependencies,
        optional_dependencies,
        incompatible_dependencies: Vec::new(),
    })
}
