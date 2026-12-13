use super::toml_parser::parse_toml;
use super::{is_platform_dep, simplify_version_range, ModDependency, ModInfo};
use serde_json::{self, Value as JsonValue};
pub(super) fn parse_mods_toml(content: &str, file_name: &str) -> Result<ModInfo, String> {
    let parsed = parse_toml(content);
    let mods = parsed
        .get("mods")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "mods.toml: 找不到 [[mods]]".to_string())?;
    let mod_entry = mods
        .first()
        .and_then(|v| v.as_object())
        .ok_or_else(|| "mods.toml: [[mods]] 无有效条目".to_string())?;
    let mod_id = mod_entry
        .get("modId")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| file_name.to_lowercase().replace(".jar", ""));
    let name = mod_entry
        .get("displayName")
        .or_else(|| mod_entry.get("name"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| mod_id.clone());
    let version = mod_entry
        .get("version")
        .and_then(|v| v.as_str())
        .map(|s| {
            if s.starts_with("${") && s.ends_with("}") {
                file_name.trim_end_matches(".jar").to_string()
            } else {
                simplify_version_range(s)
            }
        })
        .unwrap_or_else(|| "unknown".to_string());
    let description = mod_entry
        .get("description")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let mut authors: Vec<String> = Vec::new();
    if let Some(author_str) = mod_entry
        .get("authors")
        .or_else(|| mod_entry.get("author"))
        .and_then(|v| v.as_str())
    {
        for part in author_str.split(|c: char| c == ',' || c == ';') {
            let trimmed = part.trim();
            if !trimmed.is_empty() {
                authors.push(trimmed.to_string());
            }
        }
    }
    let license = parsed
        .get("license")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| {
            mod_entry
                .get("license")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty())
        });
    let icon = mod_entry
        .get("logoFile")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    let homepage = mod_entry
        .get("displayURL")
        .or_else(|| mod_entry.get("homepageURL"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    let issues = mod_entry
        .get("issueTrackerURL")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty());
    let mod_loader = parsed.get("modLoader").and_then(|v| v.as_str()).map(|s| {
        let loader_name = if s == "javafml" { "Forge/NeoForge" } else { s };
        match parsed.get("loaderVersion").and_then(|v| v.as_str()) {
            Some(lv) => format!("{} ({})", loader_name, simplify_version_range(lv)),
            None => loader_name.to_string(),
        }
    });
    let dep_key = format!("dependencies.{}", mod_id);
    let mut dependencies: Vec<ModDependency> = Vec::new();
    let mut optional_dependencies: Vec<ModDependency> = Vec::new();
    let mut incompatible_dependencies: Vec<ModDependency> = Vec::new();
    let mut push_dep = |dep: (String, ModDependency)| {
        let (kind, d) = dep;
        match kind.as_str() {
            "required" => dependencies.push(d),
            "incompatible" => incompatible_dependencies.push(d),
            _ => optional_dependencies.push(d),
        }
    };
    let mut found_deps = false;
    if let Some(dep_arr) = parsed.get(&dep_key).and_then(|v| v.as_array()) {
        found_deps = true;
        for dep in dep_arr {
            if let Some(dep_obj) = dep.as_object() {
                if let Some(d) = parse_toml_dep(dep_obj) {
                    push_dep(d);
                }
            }
        }
    }
    if !found_deps {
        for (key, value) in parsed.iter() {
            if key.starts_with("dependencies.") && key != &dep_key {
                if let Some(arr) = value.as_array() {
                    for dep in arr {
                        if let Some(dep_obj) = dep.as_object() {
                            if let Some(d) = parse_toml_dep(dep_obj) {
                                push_dep(d);
                            }
                        }
                    }
                }
            }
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
        source: None,
        homepage,
        issues,
        minecraft_version: None,
        mod_loader,
        dependencies,
        optional_dependencies,
        incompatible_dependencies,
    })
}
fn parse_toml_dep(obj: &serde_json::Map<String, JsonValue>) -> Option<(String, ModDependency)> {
    let dep_mod_id = obj
        .get("modId")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_default();
    if dep_mod_id.is_empty() || is_platform_dep(&dep_mod_id) {
        return None;
    }
    let (kind, mandatory) = if let Some(type_str) = obj.get("type").and_then(|v| v.as_str()) {
        match type_str {
            "required" => ("required".to_string(), true),
            "optional" => ("optional".to_string(), false),
            "incompatible" => ("incompatible".to_string(), false),
            _ => ("optional".to_string(), false),
        }
    } else {
        let m = obj
            .get("mandatory")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let k = if m {
            "required".to_string()
        } else {
            "optional".to_string()
        };
        (k, m)
    };
    let version_range = obj
        .get("versionRange")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .filter(|s| !s.is_empty() && s != "*")
        .map(|s| simplify_version_range(&s));
    let ordering = obj
        .get("ordering")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let side = obj
        .get("side")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    Some((
        kind,
        ModDependency {
            mod_id: dep_mod_id,
            version_range,
            mandatory,
            ordering,
            side,
        },
    ))
}
