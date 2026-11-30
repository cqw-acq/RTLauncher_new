use crate::handler::mod_links::{self, InstalledMatch, InstalledModIndex, ModCandidateIdentity};
use crate::handler::mod_parser::ModInfo;
use crate::handler::mod_parser::parse_mods_in_dir;
use crate::http_client::{get_with_retry, modrinth_client, curseforge_client, global_semaphore, shared_client, RetryConfig};
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use futures::future::join_all;
use zip::write::FileOptions;
use zip::ZipWriter;
use zip::CompressionMethod;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModDependencyIssue {
    pub mod_id: String,
    pub mod_name: String,
    pub issue_type: String,
    pub required_by: Vec<String>,
    pub version: Option<String>,
    pub recommended_version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModDependenciesAnalysis {
    pub total_mods: usize,
    pub missing_dependencies: Vec<ModDependencyIssue>,
    pub version_mismatches: Vec<ModDependencyIssue>,
    pub incompatible_mods: Vec<ModDependencyIssue>,
    /// Required dependencies deep analysis could not check: Modrinth versions
    /// whose project could not be looked up. `mod_id` holds the version id.
    #[serde(default)]
    pub unchecked_dependencies: Vec<ModDependencyIssue>,
    pub all_resolved: bool,
}

pub fn analyze_mod_dependencies(instance_dir: &Path) -> ModDependenciesAnalysis {
    let mods_dir = instance_dir.join("mods");
    
    if !mods_dir.exists() {
        return ModDependenciesAnalysis {
            total_mods: 0,
            missing_dependencies: vec![],
            version_mismatches: vec![],
            incompatible_mods: vec![],
            unchecked_dependencies: vec![],
            all_resolved: true,
        };
    }

    let mods = parse_mods_in_dir(mods_dir.to_string_lossy().to_string());
    let total_mods = mods.len();

    let mut missing_dependencies = Vec::new();
    let mut version_mismatches = Vec::new();
    let mut incompatible_mods = Vec::new();

    let mod_map: std::collections::HashMap<String, &ModInfo> = mods.iter()
        .map(|m| (m.mod_id.clone(), m))
        .collect();

    for mod_info in &mods {
        for dep in &mod_info.dependencies {
            if dep.mandatory {
                if let Some(dep_mod) = mod_map.get(&dep.mod_id) {
                    if let Some(ref version_range) = dep.version_range {
                        if !check_version_match(&dep_mod.version, version_range) {
                            version_mismatches.push(ModDependencyIssue {
                                mod_id: dep.mod_id.clone(),
                                mod_name: dep_mod.name.clone(),
                                issue_type: "version_mismatch".to_string(),
                                required_by: vec![mod_info.mod_id.clone()],
                                version: Some(dep_mod.version.clone()),
                                recommended_version: Some(version_range.clone()),
                            });
                        }
                    }
                } else {
                    missing_dependencies.push(ModDependencyIssue {
                        mod_id: dep.mod_id.clone(),
                        mod_name: dep.mod_id.clone(),
                        issue_type: "missing".to_string(),
                        required_by: vec![mod_info.mod_id.clone()],
                        version: None,
                        recommended_version: dep.version_range.clone(),
                    });
                }
            }
        }

        for dep in &mod_info.incompatible_dependencies {
            if let Some(dep_mod) = mod_map.get(&dep.mod_id) {
                incompatible_mods.push(ModDependencyIssue {
                    mod_id: dep.mod_id.clone(),
                    mod_name: dep_mod.name.clone(),
                    issue_type: "incompatible".to_string(),
                    required_by: vec![mod_info.mod_id.clone()],
                    version: Some(dep_mod.version.clone()),
                    recommended_version: None,
                });
            }
        }
    }

    let all_resolved = missing_dependencies.is_empty() 
        && version_mismatches.is_empty() 
        && incompatible_mods.is_empty();

    ModDependenciesAnalysis {
        total_mods,
        missing_dependencies,
        version_mismatches,
        incompatible_mods,
        unchecked_dependencies: Vec::new(),
        all_resolved,
    }
}

fn check_version_match(version: &str, range: &str) -> bool {
    if range.is_empty() || range == "*" {
        return true;
    }

    if range.starts_with(">=") {
        let required = &range[2..];
        return version >= required;
    }

    if range.starts_with(">") {
        let required = &range[1..];
        return version > required;
    }

    if range.starts_with("<=") {
        let required = &range[2..];
        return version <= required;
    }

    if range.starts_with("<") {
        let required = &range[1..];
        return version < required;
    }

    if range.starts_with("=") {
        let required = &range[1..];
        return version == required;
    }

    if range.contains('-') {
        let parts: Vec<&str> = range.split('-').collect();
        if parts.len() == 2 {
            let (start, end) = (parts[0], parts[1]);
            return version >= start && version <= end;
        }
    }

    version == range
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemInfo {
    pub os: String,
    pub os_version: String,
    pub arch: String,
    pub cpu_model: String,
    pub cpu_cores: usize,
    pub total_memory_mb: u64,
    pub available_memory_mb: u64,
    pub java_version: String,
    pub java_path: String,
}

pub fn collect_system_info() -> SystemInfo {
    let os = std::env::consts::OS.to_string();
    let arch = std::env::consts::ARCH.to_string();
    
    let os_version = match os.as_str() {
        "windows" => {
            std::process::Command::new("cmd")
                .args(["/c", "ver"])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_else(|_| "Unknown".to_string())
        },
        "linux" => {
            std::process::Command::new("cat")
                .arg("/etc/os-release")
                .output()
                .map(|o| {
                    let output = String::from_utf8_lossy(&o.stdout);
                    output.lines()
                        .find(|line| line.starts_with("PRETTY_NAME"))
                        .and_then(|line| line.split('=').nth(1))
                        .map(|s| s.trim().trim_matches('"').to_string())
                        .unwrap_or_else(|| "Unknown".to_string())
                })
                .unwrap_or_else(|_| "Unknown".to_string())
        },
        "macos" => {
            std::process::Command::new("sw_vers")
                .arg("-productVersion")
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_else(|_| "Unknown".to_string())
        },
        _ => "Unknown".to_string(),
    };

    let cpu_model = match os.as_str() {
        "windows" => {
            std::process::Command::new("cmd")
                .args(["/c", "wmic cpu get name"])
                .output()
                .map(|o| {
                    let output = String::from_utf8_lossy(&o.stdout);
                    output.lines().nth(1).unwrap_or("Unknown").trim().to_string()
                })
                .unwrap_or_else(|_| "Unknown".to_string())
        },
        "linux" => {
            std::process::Command::new("cat")
                .arg("/proc/cpuinfo")
                .output()
                .map(|o| {
                    let output = String::from_utf8_lossy(&o.stdout);
                    output.lines()
                        .find(|line| line.starts_with("model name"))
                        .and_then(|line| line.split(':').nth(1))
                        .map(|s| s.trim().to_string())
                        .unwrap_or_else(|| "Unknown".to_string())
                })
                .unwrap_or_else(|_| "Unknown".to_string())
        },
        "macos" => {
            std::process::Command::new("sysctl")
                .args(["-n", "machdep.cpu.brand_string"])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_else(|_| "Unknown".to_string())
        },
        _ => "Unknown".to_string(),
    };

    let cpu_cores = std::thread::available_parallelism()
        .map(|p| p.get())
        .unwrap_or(1);

    let (total_mem, available_mem) = get_memory_info();

    SystemInfo {
        os,
        os_version,
        arch,
        cpu_model,
        cpu_cores,
        total_memory_mb: total_mem / (1024 * 1024),
        available_memory_mb: available_mem / (1024 * 1024),
        java_version: "".to_string(),
        java_path: "".to_string(),
    }
}

fn get_memory_info() -> (u64, u64) {
    #[cfg(target_os = "windows")]
    {
        use std::process::Command;
        let output = Command::new("cmd")
            .args(["/c", "wmic OS get FreePhysicalMemory,TotalVisibleMemorySize /Value"])
            .output();

        if let Ok(output) = output {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let mut total = 0u64;
            let mut free = 0u64;

            for line in stdout.lines() {
                if line.starts_with("TotalVisibleMemorySize=") {
                    if let Some(val) = line.split('=').nth(1) {
                        total = val.trim().parse().unwrap_or(0) * 1024;
                    }
                }
                if line.starts_with("FreePhysicalMemory=") {
                    if let Some(val) = line.split('=').nth(1) {
                        free = val.trim().parse().unwrap_or(0) * 1024;
                    }
                }
            }
            return (total, free);
        }
    }

    #[cfg(target_os = "linux")]
    {
        use std::process::Command;
        let output = Command::new("cat")
            .arg("/proc/meminfo")
            .output();

        if let Ok(output) = output {
            let stdout = String::from_utf8_lossy(&output.stdout);
            let mut total = 0u64;
            let mut available = 0u64;

            for line in stdout.lines() {
                if line.starts_with("MemTotal:") {
                    if let Some(val) = line.split_whitespace().nth(1) {
                        total = val.parse().unwrap_or(0) * 1024; // Convert KB to bytes
                    }
                }
                if line.starts_with("MemAvailable:") {
                    if let Some(val) = line.split_whitespace().nth(1) {
                        available = val.parse().unwrap_or(0) * 1024; // Convert KB to bytes
                    }
                }
            }
            // If MemAvailable is not available, calculate it from MemFree + Buffers + Cached
            if available == 0 {
                let mut mem_free = 0u64;
                let mut buffers = 0u64;
                let mut cached = 0u64;

                for line in stdout.lines() {
                    if line.starts_with("MemFree:") {
                        if let Some(val) = line.split_whitespace().nth(1) {
                            mem_free = val.parse().unwrap_or(0) * 1024;
                        }
                    }
                    if line.starts_with("Buffers:") {
                        if let Some(val) = line.split_whitespace().nth(1) {
                            buffers = val.parse().unwrap_or(0) * 1024;
                        }
                    }
                    if line.starts_with("Cached:") {
                        if let Some(val) = line.split_whitespace().nth(1) {
                            cached = val.parse().unwrap_or(0) * 1024;
                        }
                    }
                }
                available = mem_free + buffers + cached;
            }
            return (total, available);
        }
    }

    #[cfg(target_os = "macos")]
    {
        use std::process::Command;
        let output = Command::new("sysctl")
            .args(["-n", "hw.memsize"])
            .output();

        if let Ok(output) = output {
            let stdout = String::from_utf8_lossy(&output.stdout);
            if let Ok(total) = stdout.trim().parse::<u64>() {
                // For macOS, we'll use total as available since getting available memory is complex
                return (total, total);
            }
        }
    }

    (0, 0)
}

#[tauri::command]
pub async fn get_mod_dependencies_analysis(instance_dir: String) -> Result<ModDependenciesAnalysis, String> {
    let path = Path::new(&instance_dir);
    Ok(analyze_mod_dependencies(path))
}

#[tauri::command]
pub async fn get_system_info() -> Result<SystemInfo, String> {
    Ok(collect_system_info())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModSearchResult {
    pub source: String,
    pub mod_id: String,
    pub slug: String,
    pub title: String,
    pub download_url: Option<String>,
    pub file_name: Option<String>,
    pub mc_versions: Vec<String>,
    pub loaders: Vec<String>,
    pub version_number: Option<String>,
    /// Modrinth project id or CurseForge mod id of the selected file.
    #[serde(default)]
    pub project_id: Option<String>,
    /// SHA-1 of the selected file, used to recognise an identical installed jar.
    #[serde(default)]
    pub file_sha1: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DependencyDownloadResult {
    pub mod_id: String,
    pub source: String,
    pub success: bool,
    pub message: String,
    pub file_path: Option<String>,
}

/// Search hit for `query`: an exact slug or title match beats relevance order.
fn pick_search_hit<'a>(
    hits: &'a [serde_json::Value],
    query: &str,
    slug_key: &str,
    title_key: &str,
) -> Option<&'a serde_json::Value> {
    let wanted = mod_links::normalize_mod_key(query);
    hits.iter()
        .find(|hit| {
            [slug_key, title_key].iter().any(|key| {
                hit.get(*key)
                    .and_then(|value| value.as_str())
                    .map(|value| !wanted.is_empty() && mod_links::normalize_mod_key(value) == wanted)
                    .unwrap_or(false)
            })
        })
        .or_else(|| hits.first())
}

fn json_strings(value: &serde_json::Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(|values| values.as_array())
        .map(|values| values.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
        .unwrap_or_default()
}

fn modrinth_search_url(query: &str, mc_version: &str, loader: &str) -> String {
    let mut facets = Vec::new();
    // Values inside one facet array are OR-ed: a Quilt instance also finds
    // Fabric-only projects.
    let loaders: Vec<String> = mod_links::accepted_mod_loaders(loader)
        .into_iter()
        .map(|loader| format!("categories:{}", loader))
        .collect();
    if !loaders.is_empty() {
        facets.push(serde_json::json!(loaders));
    }
    facets.push(serde_json::json!([format!("versions:{}", mc_version)]));
    facets.push(serde_json::json!(["project_type:mod"]));
    format!(
        "https://api.modrinth.com/v2/search?query={}&facets={}&limit=5",
        urlencoding::encode(query),
        urlencoding::encode(&serde_json::Value::Array(facets).to_string())
    )
}

/// The Modrinth project best matching `query`, as (slug, title).
async fn search_modrinth_project(query: &str, mc_version: &str, loader: &str) -> Option<(String, String)> {
    let client = modrinth_client().await;
    let response = get_with_retry(
        &client,
        &modrinth_search_url(query, mc_version, loader),
        Some(RetryConfig {
            max_retries: 2,
            initial_delay_ms: 500,
            max_delay_ms: 2000,
        }),
    ).await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let json: serde_json::Value = response.json().await.ok()?;
    let hits = json.get("hits")?.as_array()?;
    let hit = pick_search_hit(hits, query, "slug", "title")?;
    let slug = hit.get("slug")?.as_str()?.to_string();
    let title = hit.get("title").and_then(|t| t.as_str()).unwrap_or(&slug).to_string();
    Some((slug, title))
}

/// The version of a Modrinth project (id or slug; `None` when only the pinned
/// version is known) to install on this instance:
/// the pinned version when it fits, else by exact Minecraft version and loader,
/// release before beta before alpha. Same rule as the download page.
async fn modrinth_candidate(
    project: Option<&str>,
    pinned_version: Option<&str>,
    identity: Option<(String, String)>,
    query: &str,
    mc_version: &str,
    loader: &str,
) -> Option<(ModSearchResult, serde_json::Value)> {
    let client = modrinth_client().await;
    let version = mod_links::resolve_modrinth_dependency_version(
        &client,
        project,
        pinned_version,
        mc_version,
        loader,
    )
    .await
    .ok()??;
    let file = mod_links::primary_modrinth_file(&version)?;
    let download_url = file.get("url")?.as_str()?.to_string();
    let file_name = file.get("filename")?.as_str()?.to_string();
    let project_id = version
        .get("project_id")
        .and_then(|id| id.as_str())
        .or(project)?
        .to_string();
    let (slug, title) = match identity {
        Some(identity) => identity,
        None => mod_links::get_modrinth_project_identity(&client, &project_id).await,
    };
    let result = ModSearchResult {
        source: "modrinth".to_string(),
        mod_id: query.to_string(),
        slug,
        title,
        download_url: Some(download_url),
        file_name: Some(file_name),
        mc_versions: json_strings(&version, "game_versions"),
        loaders: json_strings(&version, "loaders"),
        version_number: version.get("version_number").and_then(|v| v.as_str()).map(str::to_owned),
        project_id: Some(project_id),
        file_sha1: mod_links::modrinth_runtime_sha1(&version).into_iter().collect(),
    };
    Some((result, version))
}

async fn search_modrinth(query: &str, mc_version: &str, loader: &str) -> Option<ModSearchResult> {
    let (slug, title) = search_modrinth_project(query, mc_version, loader).await?;
    let project = slug.clone();
    modrinth_candidate(Some(&project), None, Some((slug, title)), query, mc_version, loader)
        .await
        .map(|(result, _)| result)
}

/// `modLoaderType` for the CurseForge search. Quilt is left unfiltered: Quilt
/// instances also accept Fabric-only files, and the file is picked locally by
/// `select_curseforge_compatible_file`.
fn curseforge_loader_type(loader: &str) -> &'static str {
    match mod_links::canonical_mod_loader(loader) {
        Some("forge") => "1",
        Some("liteloader") => "3",
        Some("fabric") => "4",
        Some("neoforge") => "6",
        _ => "",
    }
}

/// CurseForge projects for `query` as (id, slug, name): an exact slug or name
/// match first, then the top search hits.
async fn search_curseforge_projects(query: &str, mc_version: &str, loader: &str) -> Vec<(i64, String, String)> {
    let client = curseforge_client().await;
    let semaphore = global_semaphore().await;
    let url = format!(
        "https://api.curseforge.com/v1/mods/search?gameId=432&classId=6&searchFilter={}&gameVersion={}&modLoaderType={}&pageSize=5",
        urlencoding::encode(query),
        urlencoding::encode(mc_version),
        curseforge_loader_type(loader)
    );

    let Ok(_permit) = semaphore.acquire().await else {
        return Vec::new();
    };
    let response = match get_with_retry(
        &client,
        &url,
        Some(RetryConfig {
            max_retries: 2,
            initial_delay_ms: 600,
            max_delay_ms: 3000,
        }),
    ).await {
        Ok(response) if response.status().is_success() => response,
        _ => return Vec::new(),
    };
    let Ok(json) = response.json::<serde_json::Value>().await else {
        return Vec::new();
    };
    let data = json.get("data").and_then(|d| d.as_array()).cloned().unwrap_or_default();

    let mut ordered: Vec<&serde_json::Value> = pick_search_hit(&data, query, "slug", "name").into_iter().collect();
    for item in data.iter().take(3) {
        if !ordered.iter().any(|picked| std::ptr::eq(*picked, item)) {
            ordered.push(item);
        }
    }
    ordered
        .into_iter()
        .filter_map(|item| {
            Some((
                item.get("id")?.as_i64()?,
                item.get("slug")?.as_str()?.to_string(),
                item.get("name").and_then(|n| n.as_str()).unwrap_or("").to_string(),
            ))
        })
        .collect()
}

/// The CurseForge file of `mod_id` to install on this instance: exact Minecraft
/// version and loader, release before beta before alpha.
async fn curseforge_candidate(
    mod_id: i64,
    identity: Option<(String, String)>,
    query: &str,
    mc_version: &str,
    loader: &str,
) -> Option<(ModSearchResult, serde_json::Value)> {
    let client = curseforge_client().await;
    let files = mod_links::get_curseforge_files(&client, mod_id, Some(mc_version)).await.ok()?;
    // Only files the author lets third-party launchers download directly.
    let distributable: Vec<serde_json::Value> = files
        .into_iter()
        .filter(|file| {
            file.get("downloadUrl")
                .and_then(|url| url.as_str())
                .map(|url| !url.is_empty())
                .unwrap_or(false)
        })
        .collect();
    let file = mod_links::select_curseforge_compatible_file(&distributable, mc_version, loader)?;
    let download_url = file.get("downloadUrl")?.as_str()?.to_string();
    let file_name = file.get("fileName")?.as_str()?.to_string();
    let (slug, title) = match identity {
        Some(identity) => identity,
        None => mod_links::get_curseforge_project_identity(&client, mod_id).await,
    };
    let result = ModSearchResult {
        source: "curseforge".to_string(),
        mod_id: query.to_string(),
        slug,
        title,
        download_url: Some(download_url),
        file_name: Some(file_name),
        mc_versions: json_strings(&file, "gameVersions"),
        loaders: vec![loader.to_string()],
        version_number: file.get("displayName").and_then(|v| v.as_str()).map(str::to_owned),
        project_id: Some(mod_id.to_string()),
        file_sha1: mod_links::curseforge_file_sha1s(&file),
    };
    Some((result, file))
}

async fn search_curseforge(query: &str, mc_version: &str, loader: &str) -> Option<ModSearchResult> {
    for (mod_id, slug, name) in search_curseforge_projects(query, mc_version, loader).await {
        let title = if name.is_empty() { slug.clone() } else { name };
        if let Some((result, _)) = curseforge_candidate(mod_id, Some((slug, title)), query, mc_version, loader).await {
            return Some(result);
        }
    }
    None
}

async fn search_mod_both_sources(query: &str, mc_version: &str, loader: &str) -> (Option<ModSearchResult>, Option<ModSearchResult>) {
    let modrinth_fut = search_modrinth(query, mc_version, loader);
    let curseforge_fut = search_curseforge(query, mc_version, loader);
    
    let (modrinth_result, curseforge_result) = tokio::join!(modrinth_fut, curseforge_fut);
    
    (modrinth_result, curseforge_result)
}

async fn download_file(url: &str, dest_path: &Path) -> Result<(), String> {
    let client = shared_client().await;
    let response = get_with_retry(
        &client,
        url,
        Some(RetryConfig {
            max_retries: 3,
            initial_delay_ms: 1000,
            max_delay_ms: 5000,
        }),
    )
    .await
    .map_err(|e| format!("下载失败: {}", e))?;

    if !response.status().is_success() {
        return Err(format!("下载返回错误状态: {}", response.status()));
    }

    let bytes = response.bytes().await.map_err(|e| format!("读取内容失败: {}", e))?;

    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {}", e))?;
    }

    std::fs::write(dest_path, bytes).map_err(|e| format!("写入文件失败: {}", e))?;
    
    Ok(())
}

#[tauri::command]
pub async fn search_missing_dependency(
    mod_id: String,
    mc_version: String,
    loader: String,
) -> Result<serde_json::Value, String> {
    let (modrinth_result, curseforge_result) = search_mod_both_sources(&mod_id, &mc_version, &loader).await;

    Ok(serde_json::json!({
        "mod_id": mod_id,
        "modrinth": modrinth_result,
        "curseforge": curseforge_result,
    }))
}

#[tauri::command]
pub fn check_mod_installed(instance_dir: String, mod_id: String) -> Result<bool, String> {
    let mods_dir = Path::new(&instance_dir).join("mods");
    if !mods_dir.exists() {
        return Ok(false);
    }
    Ok(find_installed_mod_id(&InstalledModIndex::scan(&mods_dir), &mod_id).is_some())
}

/// The installed mod that declares (or `provides`) exactly `mod_id`. A similar
/// name may be another mod.
fn find_installed_mod_id(index: &InstalledModIndex, mod_id: &str) -> Option<InstalledMatch> {
    index.find_exact(&ModCandidateIdentity {
        names: vec![mod_id.to_string()],
        ..Default::default()
    })
}

enum InstallOutcome {
    Installed { path: String, file_name: String },
    AlreadyInstalled(InstalledMatch),
    Failed(String),
}

fn candidate_identity(result: &ModSearchResult) -> ModCandidateIdentity {
    ModCandidateIdentity {
        modrinth_project_id: if result.source == "modrinth" { result.project_id.clone() } else { None },
        names: vec![result.slug.clone()],
        sha1: result.file_sha1.clone(),
    }
}

fn already_installed_result(mod_id: &str, title: &str, reason: &str) -> DependencyDownloadResult {
    DependencyDownloadResult {
        mod_id: mod_id.to_string(),
        source: "local".to_string(),
        success: true,
        message: format!("模组已存在，无需下载: {}（{}）", title, reason),
        file_path: None,
    }
}

/// A download in progress. Its name is unique to this attempt, so concurrent
/// installs of the same file never touch each other's download, and it does not
/// end in `.jar`, so the game never loads it. Removed when dropped.
struct TempDownload {
    path: PathBuf,
}

impl TempDownload {
    fn new(mods_dir: &Path, file_name: &str) -> Self {
        static NEXT_ATTEMPT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let attempt = NEXT_ATTEMPT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self {
            path: mods_dir.join(format!(".{}.{}-{}.rtl-part", file_name, std::process::id(), attempt)),
        }
    }
}

impl Drop for TempDownload {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Mod ids and SHA-1 of a downloaded file. An error page saved as a jar is
/// rejected; a valid jar may declare no mod id.
fn inspect_downloaded_jar(path: &Path) -> Result<(Vec<String>, String), String> {
    let file = std::fs::File::open(path).map_err(|e| format!("打开下载文件失败: {}", e))?;
    zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|e| format!("下载内容不是有效的 jar: {}", e))?;
    let sha1 = mod_links::file_sha1(path).ok_or_else(|| "计算下载文件哈希失败".to_string())?;
    Ok((mod_links::jar_mod_ids(path), sha1))
}

/// Serializes "check for duplicates, then publish" per mods directory.
fn mods_dir_lock(mods_dir: &Path) -> Arc<tokio::sync::Mutex<()>> {
    type Locks = std::sync::Mutex<std::collections::HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>;
    static LOCKS: std::sync::OnceLock<Locks> = std::sync::OnceLock::new();
    let key = std::fs::canonicalize(mods_dir).unwrap_or_else(|_| mods_dir.to_path_buf());
    let mut locks = LOCKS
        .get_or_init(Locks::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    Arc::clone(locks.entry(key).or_default())
}

type MoveFile = fn(&Path, &Path) -> std::io::Result<()>;

/// Ways to give a file its final name without replacing an existing one, best
/// first. Each works on a complete file in the same directory, so the target
/// never holds part of a jar. File systems without hard links (FAT, exFAT, some
/// network shares) use the second one.
const MOVES_WITHOUT_OVERWRITE: [MoveFile; 3] = [hard_link_file, rename_exclusive, rename_if_absent];

/// Moves the finished download `temp` to `target`, never replacing an existing
/// file. `temp` may still exist afterwards.
fn publish_without_overwrite(temp: &Path, target: &Path, moves: &[MoveFile]) -> std::io::Result<()> {
    sync_file(temp)?;
    let mut last_error = std::io::Error::from(std::io::ErrorKind::Unsupported);
    for move_file in moves {
        match move_file(temp, target) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => return Err(error),
            Err(error) => last_error = error,
        }
    }
    Err(last_error)
}

/// Flushes a file to disk. Some network file systems cannot; that is no reason
/// to refuse the file.
fn sync_file(path: &Path) -> std::io::Result<()> {
    // Windows needs write access for this.
    let result = std::fs::OpenOptions::new().write(true).open(path)?.sync_all();
    #[cfg(unix)]
    if let Err(error) = &result {
        let unsupported = [libc::ENOTSUP, libc::ENOSYS, libc::EINVAL, libc::ENOTTY];
        if error.raw_os_error().map(|code| unsupported.contains(&code)).unwrap_or(false) {
            return Ok(());
        }
    }
    result
}

fn hard_link_file(temp: &Path, target: &Path) -> std::io::Result<()> {
    std::fs::hard_link(temp, target)
}

/// Renames without replacing, atomically.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn rename_exclusive(temp: &Path, target: &Path) -> std::io::Result<()> {
    use std::os::unix::ffi::OsStrExt;

    let from = std::ffi::CString::new(temp.as_os_str().as_bytes())?;
    let to = std::ffi::CString::new(target.as_os_str().as_bytes())?;
    #[cfg(target_os = "macos")]
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), libc::RENAME_EXCL) } as i64;
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::syscall(
            libc::SYS_renameat2,
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            libc::RENAME_NOREPLACE,
        )
    } as i64;
    if result == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

/// Renames without replacing, atomically (`std::fs::rename` would replace).
#[cfg(windows)]
fn rename_exclusive(temp: &Path, target: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;

    extern "system" {
        fn MoveFileExW(existing: *const u16, new: *const u16, flags: u32) -> i32;
    }
    // MOVEFILE_WRITE_THROUGH, without MOVEFILE_REPLACE_EXISTING.
    const FLAGS: u32 = 0x8;
    let wide = |path: &Path| -> Vec<u16> { path.as_os_str().encode_wide().chain(std::iter::once(0)).collect() };
    if unsafe { MoveFileExW(wide(temp).as_ptr(), wide(target).as_ptr(), FLAGS) } != 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn rename_exclusive(_temp: &Path, _target: &Path) -> std::io::Result<()> {
    Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
}

/// Last resort where the file system offers nothing atomic: a file another
/// program creates between the check and the rename would be replaced. Other
/// installs of this launcher wait for the directory's lock.
fn rename_if_absent(temp: &Path, target: &Path) -> std::io::Result<()> {
    if target.symlink_metadata().is_ok() {
        return Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists));
    }
    std::fs::rename(temp, target)
}

/// Whether the file at `path` is the mod `downloaded`, judged by its content.
fn same_mod_at(path: &Path, downloaded: &ModCandidateIdentity) -> Option<InstalledMatch> {
    let mut existing = InstalledModIndex::default();
    existing.add_jar("", mod_links::file_sha1(path).as_deref(), &mod_links::jar_mod_ids(path));
    existing.find_exact(downloaded)
}

/// Installs `result` into `mods_dir` unless the same mod is already there.
///
/// The file is downloaded under a temporary name and the mod ids it declares
/// are compared with the installed ones, exactly: a similar name or an equal
/// file name is no proof. That also catches a mod that is installed under another
/// slug or was downloaded from the other platform. The final check and the
/// publication happen under the directory's lock, against what is on disk by
/// then: another install may have finished since `index` was loaded.
async fn install_mod_candidate(
    mods_dir: &Path,
    index: &mut InstalledModIndex,
    result: &ModSearchResult,
) -> InstallOutcome {
    let identity = candidate_identity(result);
    if let Some(found) = index.find_exact(&identity) {
        return InstallOutcome::AlreadyInstalled(found);
    }
    let Some(url) = result.download_url.as_deref() else {
        return InstallOutcome::Failed("缺少下载地址".to_string());
    };
    let Some(file_name) = result
        .file_name
        .as_deref()
        .and_then(|name| Path::new(name).file_name())
        .and_then(|name| name.to_str())
        .map(str::to_owned)
    else {
        return InstallOutcome::Failed("缺少有效的文件名".to_string());
    };
    let temp = TempDownload::new(mods_dir, &file_name);
    if let Err(error) = download_file(url, &temp.path).await {
        return InstallOutcome::Failed(error);
    }

    let inspect_path = temp.path.clone();
    let inspected = tokio::task::spawn_blocking(move || inspect_downloaded_jar(&inspect_path)).await;
    let (mod_ids, sha1) = match inspected {
        Ok(Ok(inspected)) => inspected,
        Ok(Err(error)) => return InstallOutcome::Failed(error),
        Err(error) => return InstallOutcome::Failed(format!("检查下载文件失败: {}", error)),
    };
    let downloaded = ModCandidateIdentity {
        modrinth_project_id: identity.modrinth_project_id.clone(),
        names: mod_ids.clone(),
        sha1: vec![sha1.clone()],
    };

    let lock = mods_dir_lock(mods_dir);
    let _guard = lock.lock().await;
    let scan_dir = mods_dir.to_path_buf();
    let known = index.file_names();
    match tokio::task::spawn_blocking(move || InstalledModIndex::scan_jars(&scan_dir, &known)).await {
        Ok(appeared) => index.merge(appeared),
        Err(error) => return InstallOutcome::Failed(format!("检查已安装模组失败: {}", error)),
    }
    if let Some(found) = index.find_exact(&downloaded).or_else(|| index.find_exact(&identity)) {
        return InstallOutcome::AlreadyInstalled(found);
    }
    let final_path = mods_dir.join(&file_name);
    match publish_without_overwrite(&temp.path, &final_path, &MOVES_WITHOUT_OVERWRITE) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            return match same_mod_at(&final_path, &downloaded) {
                Some(found) => InstallOutcome::AlreadyInstalled(found),
                None => InstallOutcome::Failed(format!("同名文件已存在但不是这个模组: {}", file_name)),
            };
        }
        Err(error) => return InstallOutcome::Failed(format!("保存文件失败: {}", error)),
    }
    let mut installed = identity;
    installed.names.extend(mod_ids);
    installed.sha1.push(sha1);
    index.record_file(&installed, &file_name);
    InstallOutcome::Installed {
        path: final_path.to_string_lossy().to_string(),
        file_name,
    }
}

#[tauri::command]
pub async fn auto_download_missing_dependency(
    instance_dir: String,
    mod_id: String,
    mc_version: String,
    loader: String,
) -> Result<DependencyDownloadResult, String> {
    let mods_dir = Path::new(&instance_dir).join("mods");
    std::fs::create_dir_all(&mods_dir).map_err(|e| format!("创建mods目录失败: {}", e))?;

    // 先只看本地文件（mod id / provides），命中就不发起网络请求
    let scan_dir = mods_dir.clone();
    let mut index = tokio::task::spawn_blocking(move || InstalledModIndex::scan(&scan_dir))
        .await
        .map_err(|e| format!("扫描mods目录失败: {}", e))?;
    if let Some(found) = find_installed_mod_id(&index, &mod_id) {
        return Ok(already_installed_result(&mod_id, &mod_id, &found.reason));
    }
    // 再补上 Modrinth 项目信息
    let client = modrinth_client().await;
    mod_links::enrich_installed_index_with_modrinth(&client, &mut index).await;
    if let Some(found) = find_installed_mod_id(&index, &mod_id) {
        return Ok(already_installed_result(&mod_id, &mod_id, &found.reason));
    }

    let (modrinth_result, curseforge_result) = search_mod_both_sources(&mod_id, &mc_version, &loader).await;
    let found_any = modrinth_result.is_some() || curseforge_result.is_some();

    for search_result in [modrinth_result, curseforge_result].into_iter().flatten() {
        match install_mod_candidate(&mods_dir, &mut index, &search_result).await {
            InstallOutcome::Installed { path, file_name } => {
                return Ok(DependencyDownloadResult {
                    mod_id: mod_id.clone(),
                    source: search_result.source.clone(),
                    success: true,
                    message: format!("成功从 {} 下载: {}", search_result.source, file_name),
                    file_path: Some(path),
                });
            }
            InstallOutcome::AlreadyInstalled(found) => {
                return Ok(already_installed_result(&mod_id, &search_result.title, &found.reason));
            }
            InstallOutcome::Failed(error) => {
                eprintln!("从 {} 下载 {} 失败: {}", search_result.source, mod_id, error);
            }
        }
    }

    if !found_any {
        return Ok(DependencyDownloadResult {
            mod_id: mod_id.clone(),
            source: "none".to_string(),
            success: false,
            message: format!("在 Modrinth 和 CurseForge 上都未找到模组 '{}'", mod_id),
            file_path: None,
        });
    }

    Ok(DependencyDownloadResult {
        mod_id: mod_id.clone(),
        source: "both_failed".to_string(),
        success: false,
        message: format!("模组 '{}' 找到但下载失败，请检查网络", mod_id),
        file_path: None,
    })
}

#[tauri::command]
pub async fn auto_download_all_missing_dependencies(
    instance_dir: String,
    mc_version: String,
    loader: String,
    missing_deps: Vec<String>,
) -> Result<Vec<DependencyDownloadResult>, String> {
    let mut results = Vec::new();

    let sem = Arc::new(tokio::sync::Semaphore::new(2));
    let mut tasks = Vec::new();

    let instance_dir_arc = Arc::new(instance_dir);
    let mc_version_arc = Arc::new(mc_version);
    let loader_arc = Arc::new(loader);

    for dep_mod_id in missing_deps {
        let permit = sem.clone().acquire_owned().await.map_err(|e| e.to_string())?;
        let instance_dir_clone = Arc::clone(&instance_dir_arc);
        let mc_version_clone = Arc::clone(&mc_version_arc);
        let loader_clone = Arc::clone(&loader_arc);
        let mod_id_clone = dep_mod_id.clone();

        let task = tokio::spawn(async move {
            let _permit = permit;
            let result = auto_download_missing_dependency(
                instance_dir_clone.to_string(),
                mod_id_clone,
                mc_version_clone.to_string(),
                loader_clone.to_string(),
            ).await.unwrap_or_else(|e| DependencyDownloadResult {
                mod_id: dep_mod_id,
                source: "error".to_string(),
                success: false,
                message: e,
                file_path: None,
            });
            result
        });

        tasks.push(task);
    }

    let task_results = join_all(tasks).await;
    for task_result in task_results {
        match task_result {
            Ok(result) => results.push(result),
            Err(e) => results.push(DependencyDownloadResult {
                mod_id: "unknown".to_string(),
                source: "error".to_string(),
                success: false,
                message: format!("任务执行失败: {}", e),
                file_path: None,
            }),
        }
    }

    Ok(results)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiDependency {
    pub mod_id: String,
    pub slug: Option<String>,
    pub dependency_type: String,
    pub version_range: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modrinth_project_id: Option<String>,
    /// Version the dependency is pinned to on Modrinth.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modrinth_version_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curseforge_mod_id: Option<i64>,
}

impl ApiDependency {
    /// Known by a Modrinth version id alone, because its project could not be
    /// looked up. It cannot be compared with installed mods.
    fn is_version_only(&self) -> bool {
        self.modrinth_project_id.is_none() && self.modrinth_version_id.is_some()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModWithDeps {
    pub search_result: ModSearchResult,
    pub dependencies: Vec<ApiDependency>,
}

async fn modrinth_version_project(client: &reqwest::Client, api_base: &str, version_id: &str) -> Option<String> {
    let url = format!("{}/v2/version/{}", api_base, urlencoding::encode(version_id));
    let response = get_with_retry(
        client,
        &url,
        Some(RetryConfig { max_retries: 1, initial_delay_ms: 300, max_delay_ms: 1000 }),
    ).await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let json: serde_json::Value = response.json().await.ok()?;
    json.get("project_id")?.as_str().map(str::to_owned)
}

async fn modrinth_project_slugs(
    client: &reqwest::Client,
    api_base: &str,
    project_ids: &[String],
) -> std::collections::HashMap<String, String> {
    let mut slugs = std::collections::HashMap::new();
    if project_ids.is_empty() {
        return slugs;
    }
    let url = format!(
        "{}/v2/projects?ids={}",
        api_base,
        urlencoding::encode(&serde_json::json!(project_ids).to_string())
    );
    let Ok(response) = get_with_retry(
        client,
        &url,
        Some(RetryConfig { max_retries: 1, initial_delay_ms: 300, max_delay_ms: 1000 }),
    ).await else {
        return slugs;
    };
    if let Ok(projects) = response.json::<serde_json::Value>().await {
        for project in projects.as_array().into_iter().flatten() {
            if let (Some(id), Some(slug)) = (
                project.get("id").and_then(|v| v.as_str()),
                project.get("slug").and_then(|v| v.as_str()),
            ) {
                slugs.insert(id.to_string(), slug.to_string());
            }
        }
    }
    slugs
}

/// Dependencies a Modrinth version lists, as `ApiDependency` without a slug.
/// Version-only references still lack their project id.
fn modrinth_dependency_refs(version: &serde_json::Value) -> Vec<ApiDependency> {
    let text = |dep: &serde_json::Value, key: &str| dep.get(key).and_then(|v| v.as_str()).map(str::to_owned);
    version
        .get("dependencies")
        .and_then(|d| d.as_array())
        .into_iter()
        .flatten()
        .map(|dep| ApiDependency {
            mod_id: String::new(),
            slug: None,
            dependency_type: text(dep, "dependency_type").unwrap_or_else(|| "required".to_string()),
            version_range: text(dep, "version_range"),
            modrinth_project_id: text(dep, "project_id"),
            modrinth_version_id: text(dep, "version_id"),
            curseforge_mod_id: None,
        })
        .filter(|dep| matches!(dep.dependency_type.as_str(), "required" | "optional" | "incompatible"))
        .collect()
}

/// Dependencies declared by a Modrinth version, with their project ids and the
/// versions they are pinned to. A required dependency whose project cannot be
/// looked up is kept by its version alone; see `ApiDependency::is_version_only`.
async fn fetch_modrinth_version_dependencies(version: &serde_json::Value) -> Vec<ApiDependency> {
    let client = modrinth_client().await;
    fetch_modrinth_version_dependencies_at(&client, "https://api.modrinth.com", version).await
}

async fn fetch_modrinth_version_dependencies_at(
    client: &reqwest::Client,
    api_base: &str,
    version: &serde_json::Value,
) -> Vec<ApiDependency> {
    let mut dependencies = Vec::new();
    for mut dep in modrinth_dependency_refs(version) {
        if dep.modrinth_project_id.is_none() {
            // Version-only references: find the project the version belongs to.
            if let Some(version_id) = dep.modrinth_version_id.as_deref() {
                dep.modrinth_project_id = modrinth_version_project(client, api_base, version_id).await;
            }
        }
        if dep.modrinth_project_id.is_some() || (dep.is_version_only() && dep.dependency_type == "required") {
            dependencies.push(dep);
        } else {
            eprintln!("[ModDeps] 无法确定 Modrinth 依赖所属项目: {:?}", dep);
        }
    }

    let project_ids: Vec<String> = dependencies.iter().filter_map(|dep| dep.modrinth_project_id.clone()).collect();
    let slugs = modrinth_project_slugs(client, api_base, &project_ids).await;
    for dep in &mut dependencies {
        dep.slug = dep.modrinth_project_id.as_ref().and_then(|id| slugs.get(id).cloned());
        dep.mod_id = dep
            .slug
            .clone()
            .or_else(|| dep.modrinth_project_id.clone())
            .or_else(|| dep.modrinth_version_id.clone())
            .unwrap_or_default();
    }
    dependencies
}

/// CurseForge `FileRelationType`: 1 embedded library, 2 optional, 3 required,
/// 4 tool, 5 incompatible, 6 include.
fn curseforge_relation_kind(relation_type: u64) -> Option<&'static str> {
    match relation_type {
        3 => Some("required"),
        2 => Some("optional"),
        5 => Some("incompatible"),
        _ => None,
    }
}

/// Dependencies declared by a CurseForge file, with their mod ids.
async fn fetch_curseforge_mod_dependencies(file: &serde_json::Value) -> Vec<ApiDependency> {
    let client = curseforge_client().await;
    let mut deps = Vec::new();

    for dep in file.get("dependencies").and_then(|d| d.as_array()).into_iter().flatten() {
        let Some(dep_type) = dep
            .get("relationType")
            .and_then(|r| r.as_u64())
            .and_then(curseforge_relation_kind)
        else {
            continue;
        };
        let Some(dep_mod_id) = dep.get("modId").and_then(|m| m.as_i64()) else {
            continue;
        };
        let fallback = dep_mod_id.to_string();
        let (slug, name) = mod_links::get_curseforge_project_identity(&client, dep_mod_id).await;
        let slug = (slug != fallback).then_some(slug);
        let name = (name != fallback).then_some(name);
        deps.push(ApiDependency {
            mod_id: slug.clone().or(name).unwrap_or_else(|| format!("curseforge_{}", dep_mod_id)),
            slug,
            dependency_type: dep_type.to_string(),
            version_range: None,
            modrinth_project_id: None,
            modrinth_version_id: None,
            curseforge_mod_id: Some(dep_mod_id),
        });
    }

    deps
}

async fn modrinth_with_deps(
    project: Option<&str>,
    pinned_version: Option<&str>,
    identity: Option<(String, String)>,
    query: &str,
    mc_version: &str,
    loader: &str,
) -> Option<ModWithDeps> {
    let (search_result, version) = modrinth_candidate(project, pinned_version, identity, query, mc_version, loader).await?;
    let dependencies = fetch_modrinth_version_dependencies(&version).await;
    Some(ModWithDeps { search_result, dependencies })
}

async fn search_modrinth_with_deps(query: &str, mc_version: &str, loader: &str) -> Option<ModWithDeps> {
    let (slug, title) = search_modrinth_project(query, mc_version, loader).await?;
    let project = slug.clone();
    modrinth_with_deps(Some(&project), None, Some((slug, title)), query, mc_version, loader).await
}

async fn curseforge_with_deps(
    mod_id: i64,
    identity: Option<(String, String)>,
    query: &str,
    mc_version: &str,
    loader: &str,
) -> Option<ModWithDeps> {
    let (search_result, file) = curseforge_candidate(mod_id, identity, query, mc_version, loader).await?;
    let dependencies = fetch_curseforge_mod_dependencies(&file).await;
    Some(ModWithDeps { search_result, dependencies })
}

async fn search_curseforge_with_deps(query: &str, mc_version: &str, loader: &str) -> Option<ModWithDeps> {
    for (mod_id, slug, name) in search_curseforge_projects(query, mc_version, loader).await {
        let title = if name.is_empty() { slug.clone() } else { name };
        if let Some(found) = curseforge_with_deps(mod_id, Some((slug, title)), query, mc_version, loader).await {
            return Some(found);
        }
    }
    None
}

/// A mod to install while completing dependencies.
#[derive(Debug, Clone)]
struct DependencyTarget {
    /// Mod id or project slug: shown in results and used for name search.
    query: String,
    modrinth_project_id: Option<String>,
    /// Version the dependency is pinned to on Modrinth.
    modrinth_version_id: Option<String>,
    curseforge_mod_id: Option<i64>,
    depth: usize,
}

impl DependencyTarget {
    fn root(query: String) -> Self {
        Self { query, modrinth_project_id: None, modrinth_version_id: None, curseforge_mod_id: None, depth: 0 }
    }

    fn required_by(dependency: &ApiDependency, depth: usize) -> Self {
        Self {
            query: dependency.slug.clone().unwrap_or_else(|| dependency.mod_id.clone()),
            modrinth_project_id: dependency.modrinth_project_id.clone(),
            modrinth_version_id: dependency.modrinth_version_id.clone(),
            curseforge_mod_id: dependency.curseforge_mod_id,
            depth,
        }
    }

    /// Keys known before the target is resolved.
    fn keys(&self) -> Vec<String> {
        let mut keys = Vec::new();
        if let Some(project_id) = &self.modrinth_project_id {
            keys.push(format!("modrinth:{}", project_id));
        }
        if let Some(mod_id) = self.curseforge_mod_id {
            keys.push(format!("curseforge:{}", mod_id));
        }
        if let (true, Some(version_id)) = (keys.is_empty(), &self.modrinth_version_id) {
            keys.push(format!("modrinth-version:{}", version_id));
        }
        if keys.is_empty() {
            keys.push(name_key(&self.query));
        }
        keys
    }

    /// What an installed mod must match to count as this target. A query that is
    /// only an id (a version or project id) is not a mod id, so it is not
    /// compared with the ids installed jars declare.
    fn identity(&self) -> ModCandidateIdentity {
        ModCandidateIdentity {
            modrinth_project_id: self.modrinth_project_id.clone(),
            names: if self.query_is_id() { Vec::new() } else { vec![self.query.clone()] },
            ..Default::default()
        }
    }

    /// The target to search by name once the candidate its own platform gave
    /// for it, with the slug `learned`, failed to install. A target known by id
    /// only is searched under that slug; without one it is not searched at all.
    fn searched_as(&self, learned: Option<&str>) -> Self {
        match learned.map(str::trim) {
            Some(slug) if self.query_is_id() && !slug.is_empty() => Self { query: slug.to_string(), ..self.clone() },
            _ => self.clone(),
        }
    }

    /// Whether the query is only an id, i.e. the project slug is unknown.
    fn query_is_id(&self) -> bool {
        let query = Some(self.query.as_str());
        self.modrinth_project_id.as_deref() == query
            || self.modrinth_version_id.as_deref() == query
            || self.curseforge_mod_id.map(|id| id.to_string()).as_deref() == query
            || self.curseforge_mod_id.map(|id| format!("curseforge_{}", id)).as_deref() == query
    }

    /// Whether the project (or at least a version of it) is known, so that it can
    /// be fetched without a name search.
    fn has_project(&self) -> bool {
        self.modrinth_project_id.is_some() || self.modrinth_version_id.is_some() || self.curseforge_mod_id.is_some()
    }

    /// Platforms worth a name search, as (Modrinth, CurseForge). Without a
    /// reliable name there are none, and one whose file just failed to install is
    /// not asked again.
    fn searchable_platforms(&self, failed_sources: &[String]) -> (bool, bool) {
        if self.has_project() && self.query_is_id() {
            return (false, false);
        }
        let failed = |source: &str| failed_sources.iter().any(|failed| failed == source);
        (!failed("modrinth"), !failed("curseforge"))
    }
}

fn name_key(name: &str) -> String {
    format!("name:{}", name.trim().to_ascii_lowercase())
}

/// Keys of a resolved candidate: its project on its platform and its slug, so a
/// mod reached through another platform or reference is handled once.
fn candidate_keys(result: &ModSearchResult) -> Vec<String> {
    let mut keys = Vec::new();
    if let Some(project_id) = &result.project_id {
        keys.push(format!("{}:{}", result.source, project_id));
    }
    if !result.slug.trim().is_empty() {
        keys.push(name_key(&result.slug));
    }
    keys
}

/// How to look for candidates of a target.
#[derive(Debug, Clone, PartialEq)]
enum CandidateLookup {
    /// Its known project, fetched from its platform.
    Direct,
    /// By name on the platforms other than those whose file failed to install.
    Search { failed_sources: Vec<String> },
}

/// Candidates for a target, best first. A name search for a target with a known
/// project only accepts the same slug.
async fn lookup_dependency_candidates(
    target: &DependencyTarget,
    lookup: CandidateLookup,
    mc_version: &str,
    loader: &str,
) -> Vec<ModWithDeps> {
    let failed_sources = match lookup {
        CandidateLookup::Direct => {
            let direct = if let Some(mod_id) = target.curseforge_mod_id {
                curseforge_with_deps(mod_id, None, &target.query, mc_version, loader).await
            } else if target.has_project() {
                modrinth_with_deps(
                    target.modrinth_project_id.as_deref(),
                    target.modrinth_version_id.as_deref(),
                    None,
                    &target.query,
                    mc_version,
                    loader,
                )
                .await
            } else {
                None
            };
            return direct.into_iter().collect();
        }
        CandidateLookup::Search { failed_sources } => failed_sources,
    };

    let (on_modrinth, on_curseforge) = target.searchable_platforms(&failed_sources);
    let (modrinth, curseforge) = tokio::join!(
        async {
            match on_modrinth {
                true => search_modrinth_with_deps(&target.query, mc_version, loader).await,
                false => None,
            }
        },
        async {
            match on_curseforge {
                true => search_curseforge_with_deps(&target.query, mc_version, loader).await,
                false => None,
            }
        }
    );
    let wanted = mod_links::normalize_mod_key(&target.query);
    modrinth
        .into_iter()
        .chain(curseforge)
        .filter(|candidate| {
            !target.has_project() || mod_links::normalize_mod_key(&candidate.search_result.slug) == wanted
        })
        .collect()
}

/// Installs `root` and completes its required dependencies, breadth first.
///
/// * `satisfied` holds the keys of mods that were installed or are confirmed to
///   be installed. Dependencies are only followed from such mods, so checking it
///   terminates cycles; a candidate whose download failed is not in it, and the
///   same mod from the other platform is still tried. That platform is only
///   searched when the known project could not be installed; a dependency
///   known by id only is searched under the slug its own platform gave.
/// * A mod that is already installed is not downloaded again, but the
///   dependencies of its installed version are completed: an earlier run may
///   have failed to download one of them. An installed file Modrinth does not
///   know is left alone.
/// * When a limit leaves required dependencies unchecked, the last result of
///   `root` says so.
///
/// `candidates` lists the candidates of a target, best first;
/// `installed_dependencies` lists what an installed Modrinth version depends on.
async fn install_dependency_tree<R, RFut, D, DFut>(
    mods_dir: &Path,
    index: &mut InstalledModIndex,
    root: String,
    candidates: R,
    installed_dependencies: D,
) -> Vec<DependencyDownloadResult>
where
    R: Fn(DependencyTarget, CandidateLookup) -> RFut,
    RFut: std::future::Future<Output = Vec<ModWithDeps>>,
    D: Fn(serde_json::Value) -> DFut,
    DFut: std::future::Future<Output = Vec<ApiDependency>>,
{
    const MAX_DEPTH: usize = 5;
    const MAX_TARGETS: usize = 32;

    let mut results = Vec::new();
    let mut satisfied: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<DependencyTarget> = VecDeque::from([DependencyTarget::root(root.clone())]);
    let mut processed = 0;
    let mut unchecked: Vec<String> = Vec::new();

    while let Some(target) = queue.pop_front() {
        let target_keys = target.keys();
        if target_keys.iter().any(|key| satisfied.contains(key)) {
            continue;
        }
        if target.depth > MAX_DEPTH || processed >= MAX_TARGETS {
            if index.find_exact(&target.identity()).is_none() && !unchecked.contains(&target.query) {
                unchecked.push(target.query.clone());
            }
            continue;
        }
        processed += 1;

        // What the mod that now satisfies the target depends on.
        let mut dependencies: Vec<ApiDependency> = Vec::new();
        let mut installed: Option<InstalledMatch> = None;
        let mut handled = false;
        let mut last_error: Option<String> = None;

        if let Some(found) = index.find_exact(&target.identity()) {
            results.push(already_installed_result(&target.query, &target.query, &found.reason));
            installed = Some(found);
            handled = true;
        }
        let mut failed_sources: Vec<String> = Vec::new();
        // The slug of the target's own project, learned from a direct candidate.
        let mut learned_slug: Option<String> = None;
        for by_name in [false, true] {
            if handled {
                break;
            }
            let (lookup_target, lookup) = match by_name {
                false => (target.clone(), CandidateLookup::Direct),
                true => (
                    target.searched_as(learned_slug.as_deref()),
                    CandidateLookup::Search { failed_sources: failed_sources.clone() },
                ),
            };
            for candidate in candidates(lookup_target, lookup).await {
                let keys = candidate_keys(&candidate.search_result);
                // The same project reached through another reference or platform.
                if keys.iter().any(|key| satisfied.contains(key)) {
                    handled = true;
                    break;
                }
                // Only now is the slug of a dependency referenced by id known.
                if target.depth > 0 && blocks_auto_install(&candidate.search_result.slug) {
                    handled = true;
                    break;
                }
                let source_name = candidate.search_result.source.clone();
                match install_mod_candidate(mods_dir, index, &candidate.search_result).await {
                    InstallOutcome::Installed { path, file_name } => {
                        results.push(DependencyDownloadResult {
                            mod_id: target.query.clone(),
                            source: source_name.clone(),
                            success: true,
                            message: format!("从 {} 下载成功: {}", source_name, file_name),
                            file_path: Some(path),
                        });
                        satisfied.extend(keys);
                        dependencies = candidate.dependencies;
                        handled = true;
                        break;
                    }
                    InstallOutcome::AlreadyInstalled(found) => {
                        results.push(already_installed_result(
                            &target.query,
                            &candidate.search_result.title,
                            &found.reason,
                        ));
                        satisfied.extend(keys);
                        installed = Some(found);
                        handled = true;
                        break;
                    }
                    InstallOutcome::Failed(error) => {
                        eprintln!("从 {} 下载 {} 失败: {}", source_name, target.query, error);
                        last_error = Some(error);
                        if !by_name && learned_slug.is_none() {
                            learned_slug = Some(candidate.search_result.slug.clone());
                        }
                        failed_sources.push(source_name);
                    }
                }
            }
        }

        if !handled {
            let detail = last_error.map(|error| format!("：{}", error)).unwrap_or_default();
            results.push(DependencyDownloadResult {
                mod_id: target.query.clone(),
                source: "not_found".to_string(),
                success: false,
                message: format!("模组 '{}' 在双平台均未找到或下载失败{}", target.query, detail),
                file_path: None,
            });
            continue;
        }
        satisfied.extend(target_keys);
        for version in installed.map(|found| found.modrinth_versions).unwrap_or_default() {
            // A root known by name only: a cycle leads back to it by project.
            if let Some(project_id) = version.get("project_id").and_then(|id| id.as_str()) {
                satisfied.insert(format!("modrinth:{}", project_id));
            }
            dependencies.extend(installed_dependencies(version).await);
        }
        for dep in &dependencies {
            if dep.dependency_type == "required" && !blocks_auto_install(&dep.mod_id) {
                queue.push_back(DependencyTarget::required_by(dep, target.depth + 1));
            }
        }
    }

    if !unchecked.is_empty() {
        results.push(DependencyDownloadResult {
            mod_id: root,
            source: "limit".to_string(),
            success: false,
            message: format!(
                "前置没有检查完：超过 {} 层或 {} 个，还有 {} 个未检查（{}）",
                MAX_DEPTH,
                MAX_TARGETS,
                unchecked.len(),
                unchecked.join(", ")
            ),
            file_path: None,
        });
    }
    results
}

#[tauri::command]
pub async fn auto_download_with_dependencies(
    instance_dir: String,
    mod_id: String,
    mc_version: String,
    loader: String,
) -> Result<Vec<DependencyDownloadResult>, String> {
    let mods_dir = Path::new(&instance_dir).join("mods");
    std::fs::create_dir_all(&mods_dir).map_err(|e| format!("创建mods目录失败: {}", e))?;

    // Everything already in mods/ (hash, mod id, Modrinth project) is treated as
    // installed: a second copy of a mod crashes Forge / NeoForge on startup.
    let mut index = mod_links::load_installed_mod_index(vec![mods_dir.clone()]).await;
    let results = install_dependency_tree(
        &mods_dir,
        &mut index,
        mod_id,
        |target, lookup| {
            let mc_version = mc_version.clone();
            let loader = loader.clone();
            async move { lookup_dependency_candidates(&target, lookup, &mc_version, &loader).await }
        },
        |version| async move { fetch_modrinth_version_dependencies(&version).await },
    )
    .await;

    Ok(results)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoaderDependencyError {
    pub error_type: String,
    pub mod_id: String,
    pub required_version: Option<String>,
    pub required_by: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoaderLogReport {
    pub has_crash: bool,
    pub errors: Vec<LoaderDependencyError>,
    pub summary: String,
}

/// Dependencies `auto_download_with_dependencies` never installs on its own:
/// loaders, the game, Fabric API modules and library platforms such as
/// Architectury. Fabric API itself is installed like any other mod, unless a
/// jar already provides it (e.g. Quilted Fabric API), which the installed-mod
/// index catches.
fn blocks_auto_install(mod_id: &str) -> bool {
    is_platform_dep(mod_id) && mod_links::normalize_mod_key(mod_id) != "fabricapi"
}

fn is_platform_dep(mod_id: &str) -> bool {
    matches!(
        mod_id.to_ascii_lowercase().as_str(),
        "minecraft" | "forge" | "neoforge" | "fabricloader" | "fabric" | "fabric-api"
            | "quilt_loader" | "java" | "liteloader" | "minecraftforge" | "fabric-api-base"
            | "fabric-api-lookup-api-v1" | "fabric-biome-api-v1" | "fabric-block-api-v1"
            | "fabric-blockrenderlayer-v1" | "fabric-command-api-v1" | "fabric-command-api-v2"
            | "fabric-content-registries-v0" | "fabric-crash-report-info-v1"
            | "fabric-data-attachment-api-v1" | "fabric-dimensions-v1" | "fabric-entity-events-v1"
            | "fabric-events-interaction-v0" | "fabric-events-lifecycle-v0"
            | "fabric-game-rule-api-v1" | "fabric-gametest-api-v1" | "fabric-item-api-v1"
            | "fabric-item-groups-v0" | "fabric-key-binding-api-v1" | "fabric-lifecycle-events-v1"
            | "fabric-loot-api-v2" | "fabric-message-api-v1" | "fabric-mining-level-api-v1"
            | "fabric-model-loading-api-v1" | "fabric-models-v0" | "fabric-networking-api-v1"
            | "fabric-networking-v0" | "fabric-object-builder-api-v1" | "fabric-particles-v1"
            | "fabric-recipe-api-v1" | "fabric-registry-sync-v0" | "fabric-renderer-api-v1"
            | "fabric-renderer-indigo" | "fabric-rendering-fluids-v1" | "fabric-rendering-v0"
            | "fabric-rendering-v1" | "fabric-resource-loader-v0" | "fabric-screen-api-v1"
            | "fabric-screen-handler-api-v1" | "fabric-sound-api-v1" | "fabric-textures-v0"
            | "fabric-transfer-api-v1" | "fabric-transitive-access-wideners-v1"
            | "forgeconfigapiport" | "kotlinforforge" | "architectury"
            | "mixinextras" | "jni" | "com_github_llamalad7_mixinextras"
    )
}

#[tauri::command]
pub async fn analyze_loader_logs(instance_dir: String) -> Result<LoaderLogReport, String> {
    let inst_path = Path::new(&instance_dir);
    let logs_dir = inst_path.join("logs");
    let run_log = logs_dir.join("latest.log");
    let crash_dir = inst_path.join("crash-reports");

    let mut all_errors: Vec<LoaderDependencyError> = Vec::new();

    let mut try_files: Vec<PathBuf> = Vec::new();
    if run_log.exists() { try_files.push(run_log.clone()); }

    if crash_dir.exists() {
        if let Ok(mut entries) = std::fs::read_dir(&crash_dir) {
            let mut crash_files: Vec<PathBuf> = Vec::new();
            while let Some(Ok(entry)) = entries.next() {
                crash_files.push(entry.path());
            }
            crash_files.sort_by(|a, b| {
                let ta = a.metadata().and_then(|m| m.modified()).ok();
                let tb = b.metadata().and_then(|m| m.modified()).ok();
                tb.cmp(&ta)
            });
            for f in crash_files.into_iter().take(3) {
                try_files.push(f);
            }
        }
    }

    if let Ok(latestlog) = std::fs::read_to_string(&run_log) {
        parse_loader_errors(&latestlog, &mut all_errors);
    }

    for log_file in try_files.iter().skip(1) {
        if let Ok(content) = std::fs::read_to_string(log_file) {
            parse_loader_errors(&content, &mut all_errors);
        }
    }

    let has_crash = !all_errors.is_empty();

    let mut summary_parts: Vec<String> = Vec::new();
    let missing_count = all_errors.iter().filter(|e| e.error_type == "missing").count();
    let mismatch_count = all_errors.iter().filter(|e| e.error_type == "version_mismatch").count();
    let incompatible_count = all_errors.iter().filter(|e| e.error_type == "incompatible").count();

    if missing_count > 0 {
        summary_parts.push(format!("缺失 {} 个必需模组", missing_count));
    }
    if mismatch_count > 0 {
        summary_parts.push(format!("{} 个模组版本不匹配", mismatch_count));
    }
    if incompatible_count > 0 {
        summary_parts.push(format!("{} 个模组不兼容", incompatible_count));
    }

    let summary = if summary_parts.is_empty() {
        if has_crash {
            "检测到启动错误，但无法解析具体依赖问题".to_string()
        } else {
            "未检测到 ModLoader 依赖错误".to_string()
        }
    } else {
        summary_parts.join("；")
    };

    Ok(LoaderLogReport { has_crash, errors: all_errors, summary })
}

fn parse_loader_errors(log_content: &str, out_errors: &mut Vec<LoaderDependencyError>) {
    let mut seen = std::collections::HashSet::new();

    for raw_line in log_content.lines() {
        let line = raw_line.trim();

        if line.contains("MissingModsException") || line.contains("ModLoadingException") || line.contains("errors occurred during event") {
            continue;
        }

        if line.contains("net.minecraftforge.fml.MissingModsException") || line.contains("Mods require missing mods") {
            parse_forge_missing_mods_block(log_content, out_errors, &mut seen);
        }

        let forge_pat = regex_parse(
            r"Mod\s+'([^']+)'\s+requires?\s+(\w+mod|forge|mod|mods)\s+(.+?)\s+version\s+(.+?),\s+but\s+only\s+wrong\s+version\s+(.+?)\s+is\s+installed",
            line,
        );
        if let Some(caps) = forge_pat {
            let err = LoaderDependencyError {
                error_type: "version_mismatch".to_string(),
                mod_id: caps.get(2).cloned().unwrap_or_default(),
                required_version: caps.get(4).cloned(),
                required_by: caps.get(1).cloned(),
                message: line.to_string(),
            };
            let key = format!("{}:{}", err.error_type, err.mod_id);
            if !seen.contains(&key) { seen.insert(key); out_errors.push(err); }
            continue;
        }

        let forge_missing = regex_parse(
            r"^\s*-\s+Mod\s+`?([a-zA-Z0-9_.-]+)`?:\s*(.+)`,?\s*required\s+by\s+`?([a-zA-Z0-9_.-]+)`?",
            line,
        );
        if let Some(caps) = forge_missing {
            let err = LoaderDependencyError {
                error_type: "missing".to_string(),
                mod_id: caps.get(1).cloned().unwrap_or_default(),
                required_version: caps.get(2).cloned().and_then(|v| {
                    let v = v.trim_matches(|c| c == '`' || c == '\'' || c == ' ');
                    if v.is_empty() { None } else { Some(v.to_string()) }
                }),
                required_by: caps.get(3).cloned(),
                message: line.to_string(),
            };
            if !err.mod_id.is_empty() {
                let key = format!("{}:{}", err.error_type, err.mod_id);
                if !seen.contains(&key) { seen.insert(key); out_errors.push(err); }
            }
            continue;
        }

        let forge_line = regex_parse(
            r"^-\s+`?([a-zA-Z0-9_.-]+)`?\s+any\s+version\s+.{0,40}required\s+by\s+`?([a-zA-Z0-9_.-]+)`?",
            line,
        );
        if let Some(caps) = forge_line {
            let err = LoaderDependencyError {
                error_type: "missing".to_string(),
                mod_id: caps.get(1).cloned().unwrap_or_default(),
                required_version: None,
                required_by: caps.get(2).cloned(),
                message: line.to_string(),
            };
            if !err.mod_id.is_empty() {
                let key = format!("{}:{}", err.error_type, err.mod_id);
                if !seen.contains(&key) { seen.insert(key); out_errors.push(err); }
            }
            continue;
        }

        let fabric_alt = regex_parse(
            r"Mod\s+`([a-z0-9_.-]+)`\s+requires\s+any\s+version\s+of\s+`([a-z0-9_.-]+)`,\s+which\s+is\s+missing",
            line,
        );
        if let Some(caps) = fabric_alt {
            let err = LoaderDependencyError {
                error_type: "missing".to_string(),
                mod_id: caps.get(2).cloned().unwrap_or_default(),
                required_version: None,
                required_by: caps.get(1).cloned(),
                message: line.to_string(),
            };
            let key = format!("{}:{}", err.error_type, err.mod_id);
            if !seen.contains(&key) { seen.insert(key); out_errors.push(err); }
            continue;
        }

        let fabric_ver = regex_parse(
            r"Mod\s+`([a-z0-9_.-]+)`\s+requires\s+version\s+(.+?)\s+of\s+`([a-z0-9_.-]+)`,\s+which\s+is\s+missing|only\s+version\s+(.+?)\s+is\s+present",
            line,
        );
        if let Some(caps) = fabric_ver {
            let mod_id = caps.get(3).or_else(|| caps.get(1)).cloned().unwrap_or_default();
            let ver = caps.get(2).or_else(|| caps.get(4)).cloned();
            let err = LoaderDependencyError {
                error_type: if line.contains("is missing") { "missing".to_string() } else { "version_mismatch".to_string() },
                mod_id,
                required_version: ver,
                required_by: caps.get(1).cloned(),
                message: line.to_string(),
            };
            if !err.mod_id.is_empty() {
                let key = format!("{}:{}", err.error_type, err.mod_id);
                if !seen.contains(&key) { seen.insert(key); out_errors.push(err); }
            }
            continue;
        }

        if line.contains("Conflicting") || line.contains("conflicts with") || line.contains("incompatible with") {
            let incomp = regex_parse(
                r"Mod\s+`?([a-zA-Z0-9_.-]+)`?\s+(?:conflicts with|incompatible with|is incompatible)\s+`?([a-zA-Z0-9_.-]+)`?",
                line,
            );
            if let Some(caps) = incomp {
                let err = LoaderDependencyError {
                    error_type: "incompatible".to_string(),
                    mod_id: caps.get(2).cloned().unwrap_or_default(),
                    required_version: None,
                    required_by: caps.get(1).cloned(),
                    message: line.to_string(),
                };
                if !err.mod_id.is_empty() {
                    let key = format!("{}:{}", err.error_type, err.mod_id);
                    if !seen.contains(&key) { seen.insert(key); out_errors.push(err); }
                }
            }
        }
    }
}

fn regex_parse(pattern: &str, text: &str) -> Option<Vec<String>> {
    use regex::Regex;
    let re = Regex::new(pattern).ok()?;
    re.captures(text).map(|caps| {
        caps.iter().skip(1).map(|m| m.map(|x| x.as_str().to_string()).unwrap_or_default()).collect()
    })
}

fn parse_forge_missing_mods_block(log: &str, out: &mut Vec<LoaderDependencyError>, seen: &mut std::collections::HashSet<String>) {
    let mut in_block = false;
    for line in log.lines() {
        let trimmed = line.trim();
        if trimmed.contains("MissingModsException") {
            in_block = true;
            continue;
        }
        if in_block {
            if trimmed.is_empty() || (trimmed.contains("at ") && trimmed.contains('(')) {
                break;
            }

            let mod_extract = regex_parse(r"`([a-zA-Z0-9_.-]+)`", trimmed);
            if let Some(caps) = mod_extract {
                if !caps.is_empty() {
                    for mid in caps.iter() {
                        if !mid.is_empty() && !is_platform_dep(mid) {
                            let key = format!("missing:{}", mid);
                            if !seen.contains(&key) {
                                seen.insert(key.clone());
                                out.push(LoaderDependencyError {
                                    error_type: "missing".to_string(),
                                    mod_id: mid.clone(),
                                    required_version: None,
                                    required_by: None,
                                    message: trimmed.to_string(),
                                });
                            }
                        }
                    }
                }
            }
        }
    }
}

#[tauri::command]
pub async fn deep_analyze_with_api(
    instance_dir: String,
    mc_version: String,
    loader: String,
) -> Result<ModDependenciesAnalysis, String> {
    let path = Path::new(&instance_dir);
    let mut analysis = analyze_mod_dependencies(path);

    let mods_dir = path.join("mods");
    if !mods_dir.exists() { return Ok(analysis); }

    let mods = parse_mods_in_dir(mods_dir.to_string_lossy().to_string());

    let sem = Arc::new(tokio::sync::Semaphore::new(3));
    let mut tasks = Vec::new();

    for mod_info in mods.iter().take(20) {
        if is_platform_dep(&mod_info.mod_id) {
            continue;
        }
        let permit = sem.clone().acquire_owned().await.ok();
        let mc = mc_version.clone();
        let ld = loader.clone();
        let mid = mod_info.mod_id.clone();
        let name = mod_info.name.clone();

        let task = tokio::spawn(async move {
            let _p = permit;
            let (mr, cf) = tokio::join!(
                search_modrinth_with_deps(&mid, &mc, &ld),
                search_curseforge_with_deps(&mid, &mc, &ld)
            );
            let deps_list: Vec<ApiDependency> = mr
                .map(|m| m.dependencies)
                .or_else(|| cf.map(|c| c.dependencies))
                .unwrap_or_default();
            (mid, name, deps_list)
        });
        tasks.push(task);
    }

    let requirements: Vec<(String, Vec<ApiDependency>)> = join_all(tasks)
        .await
        .into_iter()
        .filter_map(|result| result.ok())
        .map(|(mod_id, _name, deps)| (mod_id, deps))
        .collect();
    let installed_ids: HashSet<String> = mods.iter().map(|m| m.mod_id.clone()).collect();
    add_api_requirements(&mut analysis, &installed_ids, requirements);

    Ok(analysis)
}

/// Adds what the APIs say the installed mods require to `analysis`. A required
/// Modrinth version whose project could not be looked up cannot be compared
/// with the installed mods; it is listed as unchecked, so the analysis is not
/// reported as resolved.
fn add_api_requirements(
    analysis: &mut ModDependenciesAnalysis,
    installed_ids: &HashSet<String>,
    requirements: Vec<(String, Vec<ApiDependency>)>,
) {
    let mut api_required_map: std::collections::HashMap<String, Vec<(String, String)>> = std::collections::HashMap::new();

    for (mod_id, deps) in requirements {
        for dep in deps {
            if dep.dependency_type != "required" || is_platform_dep(&dep.mod_id) {
                continue;
            }
            if dep.is_version_only() {
                let version_id = dep.modrinth_version_id.clone().unwrap_or_default();
                match analysis.unchecked_dependencies.iter_mut().find(|issue| issue.mod_id == version_id) {
                    Some(issue) if issue.required_by.contains(&mod_id) => {}
                    Some(issue) => issue.required_by.push(mod_id.clone()),
                    None => analysis.unchecked_dependencies.push(ModDependencyIssue {
                        mod_id: version_id.clone(),
                        mod_name: version_id,
                        issue_type: "unchecked".to_string(),
                        required_by: vec![mod_id.clone()],
                        version: None,
                        recommended_version: None,
                    }),
                }
                continue;
            }
            api_required_map
                .entry(dep.mod_id.clone())
                .or_default()
                .push((mod_id.clone(), dep.version_range.clone().unwrap_or_default()));
        }
    }

    for (dep_id, requesters) in &api_required_map {
        if !installed_ids.contains(dep_id) {
            let required_by: Vec<String> = requesters.iter().map(|(r, _)| r.clone()).collect();
            let recommended = requesters.iter().find(|(_, v)| !v.is_empty()).map(|(_, v)| v.clone());

            if !analysis.missing_dependencies.iter().any(|m| m.mod_id == *dep_id) {
                analysis.missing_dependencies.push(ModDependencyIssue {
                    mod_id: dep_id.clone(),
                    mod_name: dep_id.clone(),
                    issue_type: "missing".to_string(),
                    required_by,
                    version: None,
                    recommended_version: recommended,
                });
            }
        }
    }

    analysis.all_resolved = analysis.missing_dependencies.is_empty()
        && analysis.version_mismatches.is_empty()
        && analysis.incompatible_mods.is_empty()
        && analysis.unchecked_dependencies.is_empty();
}

fn format_timestamp() -> String {
    let d = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let secs = d.as_secs();
    let days_since_epoch = secs / 86400;
    let time_of_day = secs % 86400;
    let (year, month, day) = days_from_epoch(days_since_epoch);
    let hour = time_of_day / 3600;
    let minute = (time_of_day % 3600) / 60;
    let second = time_of_day % 60;
    format!("{:04}{:02}{:02}_{:02}{:02}{:02}", year, month, day, hour, minute, second)
}

fn days_from_epoch(days: u64) -> (i32, u32, u32) {
    let mut y: i32 = 1970;
    let mut remaining = days as i64;
    loop {
        let days_in_year = if is_leap_year(y) { 366 } else { 365 };
        if remaining < days_in_year as i64 {
            break;
        }
        remaining -= days_in_year as i64;
        y += 1;
    }
    let mdays: [i64; 12] = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut m: u32 = 1;
    loop {
        let dim = if m == 2 && is_leap_year(y) { 29 } else { mdays[(m - 1) as usize] };
        if remaining < dim {
            break;
        }
        remaining -= dim;
        m += 1;
    }
    (y, m, (remaining + 1) as u32)
}

fn is_leap_year(y: i32) -> bool {
    (y % 4 == 0 && y % 100 != 0) || (y % 400 == 0)
}

#[tauri::command]
pub async fn export_launch_report(
    minecraft_path: String,
    version_name: String,
    launch_parameters: String,
    account_type: String,
    report_json: String,
    console_logs: String,
    load_type: Option<String>,
    load_name: Option<String>,
) -> Result<String, String> {
    // 用和启动一致的版本隔离判定，否则隔离实例的日志/崩溃报告根本导不出来
    // (PR #106 cqw-acq 已有问题 3)
    let game_dir = crate::handler::launcher::resolve_game_directory_for(
        &minecraft_path,
        &version_name,
        load_type.as_deref().unwrap_or("0"),
        load_name.as_deref().unwrap_or(""),
    );

    let export_dir = game_dir.join("crash-reports");
    std::fs::create_dir_all(&export_dir).map_err(|e| format!("创建导出目录失败: {}", e))?;

    let timestamp = format_timestamp();
    let safe_version = version_name.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
    let zip_filename = format!("launch_report_{}_{}.zip", safe_version, timestamp);
    let zip_path = export_dir.join(&zip_filename);

    let file = std::fs::File::create(&zip_path).map_err(|e| format!("创建zip文件失败: {}", e))?;
    let mut zip = ZipWriter::new(file);

    let report_data = report_json.as_bytes();
    zip.start_file(
        "report.json",
        FileOptions::default().compression_method(CompressionMethod::Deflated),
    )
    .map_err(|e| format!("添加report.json失败: {}", e))?;
    zip.write_all(report_data)
        .map_err(|e| format!("写入report.json失败: {}", e))?;

    let params_content = format!(
        "版本: {}\n账户类型: {}\n启动参数:\n{}",
        version_name, account_type, launch_parameters
    );
    zip.start_file(
        "launch_parameters.txt",
        FileOptions::default().compression_method(CompressionMethod::Deflated),
    )
    .map_err(|e| format!("添加launch_parameters.txt失败: {}", e))?;
    zip.write_all(params_content.as_bytes())
        .map_err(|e| format!("写入launch_parameters.txt失败: {}", e))?;

    let logs_dir = game_dir.join("logs");
    let latest_log = logs_dir.join("latest.log");
    if latest_log.exists() {
        if let Ok(log_content) = std::fs::read_to_string(&latest_log) {
            zip.start_file(
                "latest.log",
                FileOptions::default().compression_method(CompressionMethod::Deflated),
            )
            .map_err(|e| format!("添加latest.log失败: {}", e))?;
            zip.write_all(log_content.as_bytes())
                .map_err(|e| format!("写入latest.log失败: {}", e))?;
        }
    }

    if !console_logs.trim().is_empty() {
        zip.start_file(
            "console.log",
            FileOptions::default().compression_method(CompressionMethod::Deflated),
        )
        .map_err(|e| format!("添加console.log失败: {}", e))?;
        zip.write_all(console_logs.as_bytes())
            .map_err(|e| format!("写入console.log失败: {}", e))?;
    }

    let result = zip.finish();
    if let Err(e) = result {
        return Err(format!("完成zip失败: {}", e));
    }

    Ok(zip_path.to_string_lossy().to_string())
}

#[cfg(test)]
mod dependency_install_tests {
    use super::*;
    use crate::handler::mod_links::test_http::TestServer;
    use serde_json::json;

    fn jar_bytes(fabric_mod_json: &str) -> Vec<u8> {
        jar_entry_bytes("fabric.mod.json", fabric_mod_json)
    }

    fn jar_entry_bytes(entry: &str, content: &str) -> Vec<u8> {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = FileOptions::default().compression_method(CompressionMethod::Stored);
        writer.start_file(entry, options).unwrap();
        writer.write_all(content.as_bytes()).unwrap();
        writer.finish().unwrap().into_inner()
    }

    fn temp_mods_dir(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rtl-dep-install-{}-{}-{}", name, std::process::id(), nanos));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn search_result(slug: &str, url: String, file_name: &str) -> ModSearchResult {
        ModSearchResult {
            source: "modrinth".to_string(),
            mod_id: slug.to_string(),
            slug: slug.to_string(),
            title: slug.to_string(),
            download_url: Some(url),
            file_name: Some(file_name.to_string()),
            mc_versions: vec!["1.21.1".to_string()],
            loaders: vec!["fabric".to_string()],
            version_number: None,
            project_id: Some(format!("project-{}", slug)),
            file_sha1: Vec::new(),
        }
    }

    fn jar_names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().to_string())
            .collect();
        names.sort();
        names
    }

    #[tokio::test]
    async fn installs_missing_mod_and_never_adds_a_second_copy() {
        let sodium_json = r#"{"schemaVersion":1,"id":"sodium","version":"0.8.13+mc1.21.1"}"#;
        let server = TestServer::start(vec![
            ("/sodium-beta.jar", jar_bytes(r#"{"schemaVersion":1,"id":"sodium","version":"0.8.14-beta.2"}"#)),
            ("/sodium-extra.jar", jar_bytes(r#"{"schemaVersion":1,"id":"sodium-extra","version":"0.9.5"}"#)),
        ]);
        let mods_dir = temp_mods_dir("install");
        std::fs::write(mods_dir.join("sodium-fabric-0.8.13+mc1.21.1.jar"), jar_bytes(sodium_json)).unwrap();
        let mut index = InstalledModIndex::scan(&mods_dir);

        // Same project slug: recognised before anything is downloaded.
        let sodium = search_result("sodium", format!("{}/sodium-beta.jar", server.base), "sodium-fabric-0.8.14-beta.2+mc1.21.1.jar");
        assert!(matches!(
            install_mod_candidate(&mods_dir, &mut index, &sodium).await,
            InstallOutcome::AlreadyInstalled(_)
        ));
        assert_eq!(server.hits(), 0);

        // Unknown slug, but the downloaded jar declares the installed mod id:
        // the temporary file is discarded instead of becoming a duplicate.
        let mirror = search_result("sodium-mirror", format!("{}/sodium-beta.jar", server.base), "sodium-mirror.jar");
        match install_mod_candidate(&mods_dir, &mut index, &mirror).await {
            InstallOutcome::AlreadyInstalled(found) => assert!(found.reason.contains("sodium"), "{}", found.reason),
            InstallOutcome::Installed { .. } => panic!("duplicate sodium was installed"),
            InstallOutcome::Failed(error) => panic!("unexpected failure: {}", error),
        }
        assert_eq!(server.hits(), 1);
        assert_eq!(jar_names(&mods_dir), vec!["sodium-fabric-0.8.13+mc1.21.1.jar"]);

        // A missing mod is installed, then recognised on the next attempt.
        let extra = search_result("sodium-extra", format!("{}/sodium-extra.jar", server.base), "sodium-extra-fabric-0.9.5+mc1.21.1.jar");
        assert!(matches!(
            install_mod_candidate(&mods_dir, &mut index, &extra).await,
            InstallOutcome::Installed { .. }
        ));
        assert_eq!(
            jar_names(&mods_dir),
            vec!["sodium-extra-fabric-0.9.5+mc1.21.1.jar", "sodium-fabric-0.8.13+mc1.21.1.jar"]
        );
        assert!(matches!(
            install_mod_candidate(&mods_dir, &mut index, &extra).await,
            InstallOutcome::AlreadyInstalled(_)
        ));
        assert_eq!(server.hits(), 2);

        let _ = std::fs::remove_dir_all(&mods_dir);
    }

    #[test]
    fn search_prefers_exact_slug_or_title() {
        let hits = vec![
            json!({"slug": "sodium-extra", "title": "Sodium Extra"}),
            json!({"slug": "sodium", "title": "Sodium"}),
        ];
        assert_eq!(pick_search_hit(&hits, "sodium", "slug", "title").unwrap()["slug"], "sodium");
        assert_eq!(pick_search_hit(&hits, "Sodium Extra", "slug", "title").unwrap()["slug"], "sodium-extra");
        // Without an exact match the relevance order is kept.
        assert_eq!(pick_search_hit(&hits, "rubidium", "slug", "title").unwrap()["slug"], "sodium-extra");
    }

    #[test]
    fn curseforge_relation_types_follow_the_api() {
        assert_eq!(curseforge_relation_kind(3), Some("required"));
        assert_eq!(curseforge_relation_kind(2), Some("optional"));
        assert_eq!(curseforge_relation_kind(5), Some("incompatible"));
        // Embedded libraries, tools and includes are not dependencies to install.
        assert_eq!(curseforge_relation_kind(1), None);
        assert_eq!(curseforge_relation_kind(4), None);
        assert_eq!(curseforge_relation_kind(6), None);
    }

    #[test]
    fn id_only_dependency_targets_are_not_name_searched() {
        let target = DependencyTarget {
            query: "AANobbMI".to_string(),
            modrinth_project_id: Some("AANobbMI".to_string()),
            modrinth_version_id: None,
            curseforge_mod_id: None,
            depth: 1,
        };
        assert!(target.query_is_id());
        assert!(!DependencyTarget::root("sodium".to_string()).query_is_id());

        let platforms = |target: &DependencyTarget, failed: &[&str]| {
            target.searchable_platforms(&failed.iter().map(|source| source.to_string()).collect::<Vec<_>>())
        };
        assert_eq!(platforms(&target, &[]), (false, false));
        for dependency in [
            ApiDependency { mod_id: "curseforge_394468".to_string(), ..curseforge_only(394468) },
            ApiDependency { mod_id: "versiononly".to_string(), ..version_only("versiononly") },
        ] {
            assert_eq!(platforms(&DependencyTarget::required_by(&dependency, 1), &[]), (false, false));
        }

        // With a slug, the platforms that have not failed yet are searched.
        let named = DependencyTarget { query: "sodium".to_string(), ..target };
        assert_eq!(platforms(&named, &[]), (true, true));
        assert_eq!(platforms(&named, &["modrinth"]), (false, true));
        assert_eq!(platforms(&named, &["curseforge"]), (true, false));
        assert_eq!(platforms(&DependencyTarget::root("sodium".to_string()), &[]), (true, true));
    }

    fn version_only(version_id: &str) -> ApiDependency {
        ApiDependency {
            mod_id: version_id.to_string(),
            slug: None,
            dependency_type: "required".to_string(),
            version_range: None,
            modrinth_project_id: None,
            modrinth_version_id: Some(version_id.to_string()),
            curseforge_mod_id: None,
        }
    }

    fn curseforge_only(mod_id: i64) -> ApiDependency {
        ApiDependency { modrinth_version_id: None, curseforge_mod_id: Some(mod_id), ..version_only("") }
    }

    #[tokio::test]
    async fn required_versions_without_a_known_project_are_kept() {
        let server = TestServer::start(vec![
            ("/v2/version/known", json!({ "id": "known", "project_id": "SODIUM" }).to_string().into_bytes()),
            ("/v2/projects", json!([{ "id": "SODIUM", "slug": "sodium" }]).to_string().into_bytes()),
        ]);
        let version = json!({ "dependencies": [
            { "project_id": null, "version_id": "known", "dependency_type": "required" },
            { "project_id": null, "version_id": "gone", "dependency_type": "required" },
            { "project_id": null, "version_id": "gone-too", "dependency_type": "optional" },
            { "project_id": null, "version_id": null, "dependency_type": "required" },
        ] });
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let dependencies = fetch_modrinth_version_dependencies_at(&client, &server.base, &version).await;
        let kept: Vec<(&str, Option<&str>, Option<&str>)> = dependencies
            .iter()
            .map(|dep| (dep.mod_id.as_str(), dep.modrinth_project_id.as_deref(), dep.modrinth_version_id.as_deref()))
            .collect();
        assert_eq!(kept, vec![("sodium", Some("SODIUM"), Some("known")), ("gone", None, Some("gone"))]);
        assert!(dependencies[1].is_version_only() && !dependencies[0].is_version_only());

        let target = DependencyTarget::required_by(&dependencies[1], 1);
        assert_eq!(target.keys(), vec!["modrinth-version:gone".to_string()]);
        assert!(target.has_project());
    }

    /// Runs the tree for `root`, which is installed as `root.jar` and requires
    /// `dependency`; `found` are the candidates for that dependency.
    async fn install_dependency_of_root(
        mods_dir: &Path,
        dependency: ApiDependency,
        found: Vec<ModWithDeps>,
    ) -> (Vec<(String, bool, String)>, Vec<(String, CandidateLookup)>) {
        std::fs::write(mods_dir.join("root.jar"), mod_jar("root")).unwrap();
        let mut index = identified_index(mods_dir, &[("root", &[])]);
        let lookups = std::cell::RefCell::new(Vec::new());
        let results = install_dependency_tree(
            mods_dir,
            &mut index,
            "root".to_string(),
            |target, lookup| {
                lookups.borrow_mut().push((target.query.clone(), lookup.clone()));
                std::future::ready(if lookup == CandidateLookup::Direct { found.clone() } else { Vec::new() })
            },
            |_| std::future::ready(vec![dependency.clone()]),
        )
        .await;
        let rows = results
            .into_iter()
            .map(|result| (result.mod_id, result.success, result.source))
            .collect();
        (rows, lookups.into_inner())
    }

    #[tokio::test]
    async fn version_only_dependencies_are_installed_or_reported() {
        let server = TestServer::start(vec![("/sodium.jar", mod_jar("sodium")), ("/arch.jar", mod_jar("architectury"))]);
        let candidate = |slug: &str, path: &str| ModWithDeps {
            search_result: search_result(slug, format!("{}{}", server.base, path), &format!("{}.jar", slug)),
            dependencies: Vec::new(),
        };

        // Resolved by its version after all.
        let mods_dir = temp_mods_dir("version-only");
        let found = vec![candidate("sodium", "/sodium.jar")];
        let (rows, lookups) = install_dependency_of_root(&mods_dir, version_only("v1"), found).await;
        assert_eq!(rows, vec![row("root", true, "local"), row("v1", true, "modrinth")]);
        assert_eq!(jar_names(&mods_dir), vec!["root.jar", "sodium.jar"]);
        assert_eq!(lookups, vec![("v1".to_string(), CandidateLookup::Direct)]);

        // Still unknown: a failed row instead of nothing.
        let unknown_dir = temp_mods_dir("version-unknown");
        let (rows, _) = install_dependency_of_root(&unknown_dir, version_only("v1"), Vec::new()).await;
        assert_eq!(rows, vec![row("root", true, "local"), row("v1", false, "not_found")]);

        // It turns out to be a mod that is never installed automatically.
        let blocked_dir = temp_mods_dir("version-blocked");
        let found = vec![candidate("architectury", "/arch.jar")];
        let (rows, _) = install_dependency_of_root(&blocked_dir, version_only("v1"), found).await;
        assert_eq!(rows, vec![row("root", true, "local")]);
        assert_eq!(jar_names(&blocked_dir), vec!["root.jar"]);

        for dir in [mods_dir, unknown_dir, blocked_dir] {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[tokio::test]
    async fn other_platform_is_searched_only_after_a_failed_install() {
        let server = TestServer::start(vec![
            ("/bad.jar", ERROR_PAGE.to_vec()),
            ("/good.jar", mod_jar("sodium")),
            ("/mr.jar", mod_jar("sodium")),
        ]);
        let modrinth = |path: &str| ModWithDeps {
            search_result: search_result("sodium", format!("{}{}", server.base, path), "sodium-mr.jar"),
            dependencies: Vec::new(),
        };
        let curseforge = {
            let mut found = search_result("sodium", format!("{}/good.jar", server.base), "sodium-cf.jar");
            found.source = "curseforge".to_string();
            found.project_id = Some("394468".to_string());
            ModWithDeps { search_result: found, dependencies: Vec::new() }
        };
        let install = |mods_dir: PathBuf, direct: Vec<ModWithDeps>, searched: Vec<ModWithDeps>| async move {
            std::fs::write(mods_dir.join("root.jar"), mod_jar("root")).unwrap();
            let mut index = identified_index(&mods_dir, &[("root", &[])]);
            let lookups = std::cell::RefCell::new(Vec::new());
            let results = install_dependency_tree(
                &mods_dir,
                &mut index,
                "root".to_string(),
                |_, lookup| {
                    lookups.borrow_mut().push(lookup.clone());
                    std::future::ready(match lookup {
                        CandidateLookup::Direct => direct.clone(),
                        CandidateLookup::Search { .. } => searched.clone(),
                    })
                },
                |_| std::future::ready(vec![required("sodium")]),
            )
            .await;
            let last = results.into_iter().last().unwrap();
            ((last.success, last.source), lookups.into_inner())
        };

        // The direct install works: nothing is searched.
        let dir = temp_mods_dir("direct");
        let (result, lookups) = install(dir.clone(), vec![modrinth("/mr.jar")], vec![curseforge.clone()]).await;
        assert_eq!(result, (true, "modrinth".to_string()));
        assert_eq!(lookups, vec![CandidateLookup::Direct]);
        assert_eq!(jar_names(&dir), vec!["root.jar", "sodium-mr.jar"]);

        // The direct download is an error page: the other platform is searched.
        let fallback_dir = temp_mods_dir("direct-failed");
        let (result, lookups) = install(fallback_dir.clone(), vec![modrinth("/bad.jar")], vec![curseforge]).await;
        assert_eq!(result, (true, "curseforge".to_string()));
        assert_eq!(
            lookups,
            vec![
                CandidateLookup::Direct,
                CandidateLookup::Search { failed_sources: vec!["modrinth".to_string()] },
            ]
        );
        assert_eq!(jar_names(&fallback_dir), vec!["root.jar", "sodium-cf.jar"]);

        for dir in [dir, fallback_dir] {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[tokio::test]
    async fn similar_names_do_not_count_as_installed() {
        // `example_lib` is installed; the new mod needs `examplelib`.
        let server = TestServer::start(vec![("/examplelib.jar", mod_jar("examplelib"))]);
        let mods_dir = temp_mods_dir("similar");
        std::fs::write(mods_dir.join("example_lib.jar"), mod_jar("example_lib")).unwrap();
        let mut index = identified_index(&mods_dir, &[]);
        let results = install_tree(&mods_dir, &mut index, "examplelib", &server.base, &[]).await;
        assert_eq!(results, vec![row("examplelib", true, "modrinth")]);
        assert_eq!(jar_names(&mods_dir), vec!["example_lib.jar", "examplelib.jar"]);

        // The same for the checks of a single missing mod.
        let instance = temp_mods_dir("similar-instance");
        std::fs::create_dir_all(instance.join("mods")).unwrap();
        std::fs::write(
            instance.join("mods").join("example_lib.jar"),
            jar_bytes(r#"{"schemaVersion":1,"id":"example_lib","version":"1","provides":["example_alias"]}"#),
        )
        .unwrap();
        // No metadata: the file name says nothing.
        std::fs::write(instance.join("mods").join("sodium.jar"), jar_entry_bytes("a.txt", "a")).unwrap();
        let check = |mod_id: &str| {
            check_mod_installed(instance.to_string_lossy().to_string(), mod_id.to_string()).unwrap()
        };
        assert!(check("example_lib") && check("Example_Lib") && check("example_alias"));
        assert!(!check("examplelib") && !check("example-alias") && !check("sodium"));
        let _ = std::fs::remove_dir_all(&instance);
        let _ = std::fs::remove_dir_all(&mods_dir);
    }

    #[tokio::test]
    async fn downloaded_jars_are_judged_by_their_exact_ids() {
        let server = TestServer::start(vec![
            ("/other.jar", mod_jar("examplelib")),
            ("/same.jar", jar_bytes(r#"{"schemaVersion":1,"id":"renamed","version":"2","provides":["example_lib"]}"#)),
        ]);
        let mods_dir = temp_mods_dir("exact-ids");
        std::fs::write(mods_dir.join("installed.jar"), mod_jar("example_lib")).unwrap();
        let mut index = InstalledModIndex::scan(&mods_dir);

        // Declares an installed id through `provides`, under another slug.
        let same = search_result("some-slug", format!("{}/same.jar", server.base), "same.jar");
        assert!(matches!(
            install_mod_candidate(&mods_dir, &mut index, &same).await,
            InstallOutcome::AlreadyInstalled(_)
        ));
        // Declares a similar id only: another mod.
        let other = search_result("example-lib", format!("{}/other.jar", server.base), "other.jar");
        assert_installed(&install_mod_candidate(&mods_dir, &mut index, &other).await);
        assert_eq!(jar_names(&mods_dir), vec!["installed.jar", "other.jar"]);
        let _ = std::fs::remove_dir_all(&mods_dir);
    }

    #[tokio::test]
    async fn already_installed_missing_mod_is_found_offline() {
        let instance = temp_mods_dir("offline-instance");
        std::fs::create_dir_all(instance.join("mods")).unwrap();
        std::fs::write(
            instance.join("mods").join("qfapi.jar"),
            jar_entry_bytes(
                "quilt.mod.json",
                r#"{"schema_version":1,"quilt_loader":{"id":"quilted_fabric_api","provides":[{"id":"fabric-api"}]}}"#,
            ),
        )
        .unwrap();
        let result = auto_download_missing_dependency(
            instance.to_string_lossy().to_string(),
            "fabric-api".to_string(),
            "1.21.1".to_string(),
            "quilt".to_string(),
        )
        .await
        .unwrap();
        assert!(result.success);
        assert_eq!(result.source, "local");
        let _ = std::fs::remove_dir_all(&instance);
    }

    /// A chain `m0 -> m1 -> ...` (`width` 1) or a root with many dependencies.
    async fn install_wide_tree(mods_dir: &Path, requires: &[(String, Vec<String>)]) -> Vec<DependencyDownloadResult> {
        let names: Vec<String> = requires
            .iter()
            .flat_map(|(name, needs)| std::iter::once(name.clone()).chain(needs.iter().cloned()))
            .collect();
        let paths: Vec<String> = names.iter().map(|name| format!("/{}.jar", name)).collect();
        let server = TestServer::start(
            names.iter().zip(&paths).map(|(name, path)| (path.as_str(), mod_jar(name))).collect(),
        );
        let mut index = identified_index(mods_dir, &[]);
        install_dependency_tree(
            mods_dir,
            &mut index,
            names[0].clone(),
            |target, _| {
                let slug = target.query;
                let dependencies = requires
                    .iter()
                    .find(|(name, _)| *name == slug)
                    .map(|(_, needs)| needs.iter().map(|need| required(need)).collect())
                    .unwrap_or_default();
                std::future::ready(vec![ModWithDeps {
                    search_result: search_result(&slug, format!("{}/{}.jar", server.base, slug), &format!("{}.jar", slug)),
                    dependencies,
                }])
            },
            |_| std::future::ready(Vec::new()),
        )
        .await
    }

    #[tokio::test]
    async fn dependencies_beyond_a_limit_are_reported_as_unchecked() {
        let chain = |length: usize| -> Vec<(String, Vec<String>)> {
            (0..length).map(|index| (format!("m{}", index), vec![format!("m{}", index + 1)])).collect()
        };
        // Depth 5 is still installed.
        let dir = temp_mods_dir("depth-ok");
        let results = install_wide_tree(&dir, &chain(5)).await;
        assert_eq!(results.len(), 6);
        assert!(results.iter().all(|result| result.success));

        // Depth 6 is not looked at, and the result says so.
        let deep_dir = temp_mods_dir("depth-limit");
        let results = install_wide_tree(&deep_dir, &chain(6)).await;
        assert_eq!(jar_names(&deep_dir).len(), 6);
        let last = results.last().unwrap();
        assert_eq!((last.mod_id.as_str(), last.success, last.source.as_str()), ("m0", false, "limit"));
        assert!(last.message.contains("未检查") && last.message.contains("m6"), "{}", last.message);

        // Unless it is installed anyway.
        let known_dir = temp_mods_dir("depth-known");
        std::fs::write(known_dir.join("m6.jar"), mod_jar("m6")).unwrap();
        let results = install_wide_tree(&known_dir, &chain(6)).await;
        assert!(results.iter().all(|result| result.success));

        // The root and 31 dependencies reach the limit of 32.
        let star = |count: usize| vec![("root".to_string(), (0..count).map(|index| format!("d{}", index)).collect())];
        let full_dir = temp_mods_dir("count-ok");
        let results = install_wide_tree(&full_dir, &star(31)).await;
        assert!(results.len() == 32 && results.iter().all(|result| result.success));
        let star_dir = temp_mods_dir("count-limit");
        let results = install_wide_tree(&star_dir, &star(33)).await;
        assert_eq!(jar_names(&star_dir).len(), 32);
        let failed: Vec<&DependencyDownloadResult> = results.iter().filter(|result| !result.success).collect();
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].mod_id, "root");
        assert!(failed[0].message.contains("d31, d32"), "{}", failed[0].message);

        for dir in [dir, deep_dir, known_dir, full_dir, star_dir] {
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn only_fabric_api_is_unblocked_for_auto_install() {
        assert!(!blocks_auto_install("fabric-api"));
        assert!(!blocks_auto_install("Fabric-API"));
        assert!(!blocks_auto_install("sodium"));
        // Library platforms, loaders and single Fabric API modules stay blocked.
        for mod_id in ["architectury", "fabric-api-base", "fabric-networking-api-v1", "fabricloader", "minecraft", "quilt_loader", "kotlinforforge"] {
            assert!(blocks_auto_install(mod_id), "{} should stay blocked", mod_id);
        }
        // Log parsing and deep analysis still treat fabric-api as a platform mod.
        assert!(is_platform_dep("fabric-api"));
    }

    #[test]
    fn quilt_search_also_finds_fabric_projects() {
        let facets = |loader: &str| -> serde_json::Value {
            let url = modrinth_search_url("sodium", "1.21.1", loader);
            let encoded = url.split("facets=").nth(1).unwrap().split('&').next().unwrap();
            serde_json::from_str(&urlencoding::decode(encoded).unwrap()).unwrap()
        };
        assert_eq!(facets("Quilt")[0], json!(["categories:quilt", "categories:fabric"]));
        // A Fabric instance never searches Quilt-only projects.
        assert_eq!(facets("fabric")[0], json!(["categories:fabric"]));
        assert_eq!(facets("vanilla")[0], json!(["versions:1.21.1"]));

        // CurseForge cannot OR loader types in a search: Quilt is not filtered
        // server-side and the file is chosen locally.
        assert_eq!(curseforge_loader_type("quilt"), "");
        assert_eq!(curseforge_loader_type("fabric"), "4");
        assert_eq!(curseforge_loader_type("NeoForge"), "6");
    }

    #[tokio::test]
    async fn quilted_fabric_api_counts_as_fabric_api() {
        let server = TestServer::start(vec![(
            "/fabric-api.jar",
            jar_bytes(r#"{"schemaVersion":1,"id":"fabric-api","version":"0.116.7+1.21.1"}"#),
        )]);
        let mods_dir = temp_mods_dir("qfapi");
        std::fs::write(
            mods_dir.join("qfapi-11.0.0+0.116.7-1.21.1.jar"),
            jar_entry_bytes(
                "quilt.mod.json",
                r#"{"schema_version":1,"quilt_loader":{"group":"org.quiltmc.quilted-fabric-api","id":"quilted_fabric_api","version":"11.0.0","provides":[{"id":"fabric-api","version":"0.116.7"}]}}"#,
            ),
        )
        .unwrap();
        let mut index = InstalledModIndex::scan(&mods_dir);

        // Required by a Fabric mod on a Quilt instance: already provided.
        let fabric_api = DependencyTarget::required_by(
            &ApiDependency {
                mod_id: "fabric-api".to_string(),
                slug: Some("fabric-api".to_string()),
                dependency_type: "required".to_string(),
                version_range: None,
                modrinth_project_id: Some("P7dR8mSH".to_string()),
                modrinth_version_id: None,
                curseforge_mod_id: None,
            },
            1,
        );
        assert!(index.find_exact(&fabric_api.identity()).is_some());

        let candidate = search_result("fabric-api", format!("{}/fabric-api.jar", server.base), "fabric-api-0.116.7+1.21.1.jar");
        assert!(matches!(
            install_mod_candidate(&mods_dir, &mut index, &candidate).await,
            InstallOutcome::AlreadyInstalled(_)
        ));
        assert_eq!(server.hits(), 0);

        // Even under another slug the downloaded fabric-api jar is discarded.
        let mirror = search_result("fapi-mirror", format!("{}/fabric-api.jar", server.base), "fapi-mirror.jar");
        assert!(matches!(
            install_mod_candidate(&mods_dir, &mut index, &mirror).await,
            InstallOutcome::AlreadyInstalled(_)
        ));
        assert_eq!(server.hits(), 1);
        assert_eq!(jar_names(&mods_dir), vec!["qfapi-11.0.0+0.116.7-1.21.1.jar"]);

        // Without QFAPI, fabric-api is installed like any other dependency.
        let fabric_dir = temp_mods_dir("fabric-api");
        let mut fabric_index = InstalledModIndex::scan(&fabric_dir);
        assert!(fabric_index.find_exact(&fabric_api.identity()).is_none());
        assert!(matches!(
            install_mod_candidate(&fabric_dir, &mut fabric_index, &candidate).await,
            InstallOutcome::Installed { .. }
        ));
        assert_eq!(jar_names(&fabric_dir), vec!["fabric-api-0.116.7+1.21.1.jar"]);

        let _ = std::fs::remove_dir_all(&mods_dir);
        let _ = std::fs::remove_dir_all(&fabric_dir);
    }

    fn mod_jar(mod_id: &str) -> Vec<u8> {
        jar_bytes(&json!({ "schemaVersion": 1, "id": mod_id, "version": "1.0" }).to_string())
    }

    const ERROR_PAGE: &[u8] = b"<!DOCTYPE html><html><body>502 Bad Gateway</body></html>";

    fn assert_installed(outcome: &InstallOutcome) {
        match outcome {
            InstallOutcome::Installed { .. } => {}
            InstallOutcome::AlreadyInstalled(found) => panic!("already installed: {}", found.reason),
            InstallOutcome::Failed(error) => panic!("failed: {}", error),
        }
    }

    #[tokio::test]
    async fn failed_attempt_leaves_other_downloads_alone() {
        let server = TestServer::start(vec![("/good.jar", mod_jar("sodium")), ("/bad.jar", ERROR_PAGE.to_vec())]);
        let mods_dir = temp_mods_dir("temp-files");
        let good = search_result("sodium", format!("{}/good.jar", server.base), "sodium.jar");
        let bad = search_result("sodium", format!("{}/bad.jar", server.base), "sodium.jar");

        // Another attempt for the same file is still downloading.
        let other = TempDownload::new(&mods_dir, "sodium.jar");
        std::fs::write(&other.path, b"partial").unwrap();
        std::fs::write(mods_dir.join(".sodium.jar.rtl-part"), b"partial").unwrap();
        assert_ne!(other.path, TempDownload::new(&mods_dir, "sodium.jar").path);
        assert!(other.path.extension().map(|extension| extension != "jar").unwrap());

        let mut index = InstalledModIndex::scan(&mods_dir);
        assert!(matches!(
            install_mod_candidate(&mods_dir, &mut index, &bad).await,
            InstallOutcome::Failed(_)
        ));
        assert!(other.path.exists());
        assert!(mods_dir.join(".sodium.jar.rtl-part").exists());
        drop(other);
        std::fs::remove_file(mods_dir.join(".sodium.jar.rtl-part")).unwrap();

        // A failing and a succeeding attempt at the same time.
        let (mut first, mut second) = (InstalledModIndex::default(), InstalledModIndex::default());
        let (failed, installed) = tokio::join!(
            install_mod_candidate(&mods_dir, &mut first, &bad),
            install_mod_candidate(&mods_dir, &mut second, &good),
        );
        assert!(matches!(failed, InstallOutcome::Failed(_)));
        assert_installed(&installed);
        assert_eq!(jar_names(&mods_dir), vec!["sodium.jar"]);
        let _ = std::fs::remove_dir_all(&mods_dir);
    }

    #[tokio::test]
    async fn error_pages_are_not_installed_as_jars() {
        let server = TestServer::start(vec![
            ("/page.jar", ERROR_PAGE.to_vec()),
            ("/no-metadata.jar", jar_entry_bytes("readme.txt", "library without mod metadata")),
        ]);
        let mods_dir = temp_mods_dir("error-page");
        let mut index = InstalledModIndex::scan(&mods_dir);

        let page = search_result("sodium", format!("{}/page.jar", server.base), "sodium.jar");
        match install_mod_candidate(&mods_dir, &mut index, &page).await {
            InstallOutcome::Failed(error) => assert!(error.contains("jar"), "{}", error),
            _ => panic!("an HTML page was accepted"),
        }
        assert!(jar_names(&mods_dir).is_empty());
        assert!(index.find_exact(&candidate_identity(&page)).is_none());

        // A valid jar is fine even when no mod id can be read from it.
        let library = search_result("library", format!("{}/no-metadata.jar", server.base), "library.jar");
        assert_installed(&install_mod_candidate(&mods_dir, &mut index, &library).await);
        assert_eq!(jar_names(&mods_dir), vec!["library.jar"]);
        let _ = std::fs::remove_dir_all(&mods_dir);
    }

    #[tokio::test]
    async fn concurrent_installs_of_one_mod_publish_a_single_jar() {
        let server = TestServer::start(vec![
            ("/modrinth.jar", mod_jar("sodium")),
            ("/curseforge.jar", jar_bytes(r#"{"schemaVersion":1,"id":"sodium","version":"2.0"}"#)),
        ]);
        let mods_dir = temp_mods_dir("concurrent");
        // Two runs, each with its own snapshot of the still empty directory.
        let (mut first, mut second) = (InstalledModIndex::scan(&mods_dir), InstalledModIndex::scan(&mods_dir));
        let one = search_result("sodium-a", format!("{}/modrinth.jar", server.base), "sodium-a.jar");
        let two = search_result("sodium-b", format!("{}/curseforge.jar", server.base), "sodium-b.jar");
        let (left, right) = tokio::join!(
            install_mod_candidate(&mods_dir, &mut first, &one),
            install_mod_candidate(&mods_dir, &mut second, &two),
        );
        let installed = [&left, &right]
            .iter()
            .filter(|outcome| matches!(outcome, InstallOutcome::Installed { .. }))
            .count();
        let duplicates = [&left, &right]
            .iter()
            .filter(|outcome| matches!(outcome, InstallOutcome::AlreadyInstalled(_)))
            .count();
        assert_eq!((installed, duplicates), (1, 1));
        assert_eq!(jar_names(&mods_dir).len(), 1);
        assert_eq!(server.hits(), 2);
        let _ = std::fs::remove_dir_all(&mods_dir);
    }

    #[tokio::test]
    async fn existing_files_are_never_overwritten() {
        let server = TestServer::start(vec![("/new.jar", mod_jar("sodium"))]);
        let mods_dir = temp_mods_dir("overwrite");
        let sodium = search_result("sodium", format!("{}/new.jar", server.base), "mod.jar");
        let is_conflict = |outcome: &InstallOutcome| match outcome {
            InstallOutcome::Failed(error) => error.contains("同名文件已存在但不是这个模组: mod.jar"),
            _ => false,
        };

        // Another mod under the same name, before and after the scan.
        let existing = mod_jar("lithium");
        let mut early = InstalledModIndex::scan(&mods_dir);
        std::fs::write(mods_dir.join("mod.jar"), &existing).unwrap();
        let mut late = InstalledModIndex::scan(&mods_dir);
        assert!(is_conflict(&install_mod_candidate(&mods_dir, &mut early, &sodium).await));
        assert!(is_conflict(&install_mod_candidate(&mods_dir, &mut late, &sodium).await));
        assert_eq!(std::fs::read(mods_dir.join("mod.jar")).unwrap(), existing);
        // Nothing else is left behind, under any name.
        assert_eq!(std::fs::read_dir(&mods_dir).unwrap().count(), 1);

        // The same mod under that name is installed, whatever its version.
        std::fs::write(
            mods_dir.join("mod.jar"),
            jar_bytes(r#"{"schemaVersion":1,"id":"sodium","version":"0.1"}"#),
        )
        .unwrap();
        assert!(matches!(
            install_mod_candidate(&mods_dir, &mut InstalledModIndex::default(), &sodium).await,
            InstallOutcome::AlreadyInstalled(_)
        ));
        let _ = std::fs::remove_dir_all(&mods_dir);
    }

    #[tokio::test]
    async fn error_page_under_the_jar_name_is_not_an_installed_mod() {
        // An HTML page saved as sodium.jar, e.g. by an older launcher version.
        let server = TestServer::start(vec![("/sodium.jar", mod_jar("sodium"))]);
        let mods_dir = temp_mods_dir("html-jar");
        std::fs::write(mods_dir.join("sodium.jar"), ERROR_PAGE).unwrap();
        let mut index = identified_index(&mods_dir, &[]);
        let results = install_tree(&mods_dir, &mut index, "sodium", &server.base, &[]).await;
        assert_eq!(results, vec![row("sodium", false, "not_found")]);
        assert_eq!(std::fs::read(mods_dir.join("sodium.jar")).unwrap(), ERROR_PAGE);
        assert_eq!(jar_names(&mods_dir), vec!["sodium.jar"]);
        let _ = std::fs::remove_dir_all(&mods_dir);
    }

    fn unsupported(_: &Path, _: &Path) -> std::io::Result<()> {
        Err(std::io::Error::from(std::io::ErrorKind::Unsupported))
    }

    fn denied(_: &Path, _: &Path) -> std::io::Result<()> {
        Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied))
    }

    #[test]
    fn publishing_never_replaces_or_truncates_a_file() {
        let dir = temp_mods_dir("publish");
        // Every step on its own and the steps a file system without hard links,
        // or without atomic renames either, is left with.
        let move_sets: [&[MoveFile]; 6] = [
            &MOVES_WITHOUT_OVERWRITE,
            &[hard_link_file],
            &[rename_exclusive],
            &[rename_if_absent],
            &[unsupported, rename_exclusive, rename_if_absent],
            &[unsupported, unsupported, rename_if_absent],
        ];
        for (number, moves) in move_sets.iter().enumerate() {
            let target = dir.join(format!("mod-{}.jar", number));
            let temp = TempDownload::new(&dir, "mod.jar");
            std::fs::write(&temp.path, b"complete").unwrap();
            publish_without_overwrite(&temp.path, &target, moves).unwrap();
            drop(temp);
            assert_eq!(std::fs::read(&target).unwrap(), b"complete", "set {}", number);

            let temp = TempDownload::new(&dir, "mod.jar");
            std::fs::write(&temp.path, b"newer").unwrap();
            let error = publish_without_overwrite(&temp.path, &target, moves).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists, "set {}", number);
            drop(temp);
            assert_eq!(std::fs::read(&target).unwrap(), b"complete", "set {}", number);
            std::fs::remove_file(&target).unwrap();
            // No download is left over either way.
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "set {}", number);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failed_publication_leaves_nothing_at_the_target() {
        let dir = temp_mods_dir("publish-failed");
        let target = dir.join("mod.jar");
        let temp = TempDownload::new(&dir, "mod.jar");
        std::fs::write(&temp.path, b"complete").unwrap();
        // When nothing works the file system's own error is returned and the
        // target never exists, not even in part.
        let error = publish_without_overwrite(&temp.path, &target, &[unsupported, unsupported, denied]).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
        assert!(!target.exists());
        drop(temp);
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        // A download that vanished is an error as well.
        assert!(publish_without_overwrite(&dir.join("gone"), &target, &MOVES_WITHOUT_OVERWRITE).is_err());
        assert!(!target.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn pinned_modrinth_versions_reach_the_install_target() {
        let version = json!({ "dependencies": [
            { "project_id": "AANobbMI", "version_id": "pinned01", "dependency_type": "required" },
            { "project_id": "P7dR8mSH", "version_id": null, "dependency_type": "required" },
            { "project_id": null, "version_id": "versiononly", "dependency_type": "optional" },
            { "project_id": "EMBEDDED", "version_id": null, "dependency_type": "embedded" },
        ] });
        let refs = modrinth_dependency_refs(&version);
        let ids: Vec<(Option<&str>, Option<&str>)> = refs
            .iter()
            .map(|dep| (dep.modrinth_project_id.as_deref(), dep.modrinth_version_id.as_deref()))
            .collect();
        assert_eq!(
            ids,
            vec![(Some("AANobbMI"), Some("pinned01")), (Some("P7dR8mSH"), None), (None, Some("versiononly"))]
        );
        let target = DependencyTarget::required_by(&refs[0], 1);
        assert_eq!(target.modrinth_project_id.as_deref(), Some("AANobbMI"));
        assert_eq!(target.modrinth_version_id.as_deref(), Some("pinned01"));
        // Pinning does not change which project the target is.
        assert_eq!(target.keys(), vec!["modrinth:AANobbMI".to_string()]);
    }

    fn required(slug: &str) -> ApiDependency {
        ApiDependency {
            mod_id: slug.to_string(),
            slug: Some(slug.to_string()),
            dependency_type: "required".to_string(),
            version_range: None,
            modrinth_project_id: Some(format!("project-{}", slug)),
            modrinth_version_id: None,
            curseforge_mod_id: None,
        }
    }

    /// Installs `root`, resolving every target to `{base}/{slug}.jar` with the
    /// dependencies `requires` gives it. Installed versions list theirs as slugs.
    async fn install_tree(
        mods_dir: &Path,
        index: &mut InstalledModIndex,
        root: &str,
        base: &str,
        requires: &[(&str, &[&str])],
    ) -> Vec<(String, bool, String)> {
        let results = install_dependency_tree(
            mods_dir,
            index,
            root.to_string(),
            |target, _| {
                let slug = target.query.clone();
                let dependencies = requires
                    .iter()
                    .find(|(name, _)| *name == slug)
                    .map(|(_, slugs)| slugs.iter().map(|slug| required(slug)).collect())
                    .unwrap_or_default();
                let found = ModWithDeps {
                    search_result: search_result(&slug, format!("{}/{}.jar", base, slug), &format!("{}.jar", slug)),
                    dependencies,
                };
                async move { vec![found] }
            },
            |version| async move {
                json_strings(&version, "slugs").iter().map(|slug| required(slug)).collect()
            },
        )
        .await;
        results
            .into_iter()
            .map(|result| (result.mod_id, result.success, result.source))
            .collect()
    }

    /// Loads `mods_dir` the way the command does: the installed files are known
    /// to Modrinth, with the given required slugs.
    fn identified_index(mods_dir: &Path, installed: &[(&str, &[&str])]) -> InstalledModIndex {
        let mut index = InstalledModIndex::scan(mods_dir);
        for (slug, requires) in installed {
            let sha1 = mod_links::file_sha1(&mods_dir.join(format!("{}.jar", slug))).unwrap();
            let version = json!({ "project_id": format!("project-{}", slug), "slugs": requires });
            index.apply_modrinth_versions(&json!({ sha1: version }));
        }
        index
    }

    fn row(mod_id: &str, success: bool, source: &str) -> (String, bool, String) {
        (mod_id.to_string(), success, source.to_string())
    }

    #[tokio::test]
    async fn repeated_repair_completes_dependencies_of_installed_mods() {
        // extra -> sodium -> base -> extra (a cycle), and the blocked architectury.
        let requires: &[(&str, &[&str])] = &[
            ("extra", &["sodium", "architectury"]),
            ("sodium", &["base"]),
            ("base", &["extra"]),
        ];
        let mods_dir = temp_mods_dir("repair");

        // First run: the dependency's download fails.
        let broken = TestServer::start(vec![("/extra.jar", mod_jar("extra")), ("/sodium.jar", ERROR_PAGE.to_vec())]);
        let mut index = identified_index(&mods_dir, &[]);
        let results = install_tree(&mods_dir, &mut index, "extra", &broken.base, requires).await;
        assert_eq!(results, vec![row("extra", true, "modrinth"), row("sodium", false, "not_found")]);
        assert_eq!(jar_names(&mods_dir), vec!["extra.jar"]);

        // Second run: the root is installed, what it needs is completed.
        let working = TestServer::start(vec![
            ("/extra.jar", mod_jar("extra")),
            ("/sodium.jar", mod_jar("sodium")),
            ("/base.jar", mod_jar("base")),
        ]);
        let mut index = identified_index(&mods_dir, &[("extra", &["sodium", "architectury"])]);
        let results = install_tree(&mods_dir, &mut index, "extra", &working.base, requires).await;
        assert_eq!(
            results,
            vec![row("extra", true, "local"), row("sodium", true, "modrinth"), row("base", true, "modrinth")]
        );
        assert_eq!(working.requests(), vec!["/sodium.jar", "/base.jar"]);

        // Third run: everything is there, nothing is downloaded.
        let mut index = identified_index(
            &mods_dir,
            &[("extra", &["sodium", "architectury"]), ("sodium", &["base"]), ("base", &["extra"])],
        );
        let results = install_tree(&mods_dir, &mut index, "extra", &working.base, requires).await;
        assert_eq!(results.len(), 3);
        assert!(results.iter().all(|(_, success, source)| *success && source == "local"));
        assert_eq!(working.hits(), 2);

        // A file Modrinth does not know: nothing is guessed from other versions.
        std::fs::remove_file(mods_dir.join("sodium.jar")).unwrap();
        let mut index = identified_index(&mods_dir, &[]);
        let results = install_tree(&mods_dir, &mut index, "extra", &working.base, requires).await;
        assert_eq!(results, vec![row("extra", true, "local")]);
        assert_eq!(working.hits(), 2);
        let _ = std::fs::remove_dir_all(&mods_dir);
    }

    #[tokio::test]
    async fn failed_candidate_does_not_hide_the_other_platform() {
        let server = TestServer::start(vec![
            ("/modrinth.jar", ERROR_PAGE.to_vec()),
            ("/curseforge.jar", mod_jar("sodium")),
        ]);
        let candidates = |curseforge_path: &str| {
            let modrinth = search_result("sodium", format!("{}/modrinth.jar", server.base), "sodium-mr.jar");
            let mut curseforge = search_result("sodium", format!("{}{}", server.base, curseforge_path), "sodium-cf.jar");
            curseforge.source = "curseforge".to_string();
            curseforge.project_id = Some("394468".to_string());
            vec![
                ModWithDeps { search_result: modrinth, dependencies: Vec::new() },
                ModWithDeps { search_result: curseforge, dependencies: Vec::new() },
            ]
        };
        let install = |mods_dir: PathBuf, found: Vec<ModWithDeps>| async move {
            let mut index = InstalledModIndex::scan(&mods_dir);
            install_dependency_tree(
                &mods_dir,
                &mut index,
                "sodium".to_string(),
                |_, lookup| {
                    std::future::ready(if lookup == CandidateLookup::Direct { Vec::new() } else { found.clone() })
                },
                |_| std::future::ready(Vec::new()),
            )
            .await
        };

        // The Modrinth download is an error page: CurseForge is used.
        let mods_dir = temp_mods_dir("fallback");
        let results = install(mods_dir.clone(), candidates("/curseforge.jar")).await;
        assert_eq!(results.len(), 1);
        assert!(results[0].success);
        assert_eq!(results[0].source, "curseforge");
        assert_eq!(jar_names(&mods_dir), vec!["sodium-cf.jar"]);

        // Both fail: reported, with the reason.
        let empty_dir = temp_mods_dir("fallback-none");
        let results = install(empty_dir.clone(), candidates("/gone.jar")).await;
        assert_eq!(results.len(), 1);
        assert!(!results[0].success);
        assert!(results[0].message.contains("404"), "{}", results[0].message);
        assert!(jar_names(&empty_dir).is_empty());

        let _ = std::fs::remove_dir_all(&mods_dir);
        let _ = std::fs::remove_dir_all(&empty_dir);
    }

    #[test]
    fn candidates_share_a_key_across_platforms() {
        let modrinth = search_result("sodium", String::new(), "a.jar");
        let mut curseforge = search_result("Sodium", String::new(), "b.jar");
        curseforge.source = "curseforge".to_string();
        curseforge.project_id = Some("394468".to_string());
        assert_eq!(candidate_keys(&modrinth), vec!["modrinth:project-sodium", "name:sodium"]);
        assert_eq!(candidate_keys(&curseforge), vec!["curseforge:394468", "name:sodium"]);
        assert_eq!(DependencyTarget::root("sodium".to_string()).keys(), vec!["name:sodium"]);
        // Different mods whose slugs only differ in punctuation stay apart.
        assert_ne!(
            candidate_keys(&search_result("example_lib", String::new(), "c.jar")),
            candidate_keys(&search_result("examplelib", String::new(), "d.jar"))
        );
    }

    #[test]
    fn id_only_targets_are_not_matched_by_declared_mod_ids() {
        let mut index = InstalledModIndex::default();
        index.add_jar("odd.jar", None, &["abcdefgh".to_string()]);
        index.add_jar("sodium.jar", None, &["sodium".to_string()]);
        let version = DependencyTarget::required_by(&version_only("abcdefgh"), 1);
        assert!(index.find_exact(&version.identity()).is_none());
        let curseforge = DependencyTarget::required_by(
            &ApiDependency { mod_id: "curseforge_394468".to_string(), ..curseforge_only(394468) },
            1,
        );
        assert!(curseforge.identity().names.is_empty());
        assert!(index.find_exact(&DependencyTarget::root("sodium".to_string()).identity()).is_some());
    }

    #[tokio::test]
    async fn version_id_matching_an_installed_mod_id_is_still_installed() {
        let server = TestServer::start(vec![("/sodium.jar", mod_jar("sodium"))]);
        let mods_dir = temp_mods_dir("version-named");
        // A jar that happens to declare the version id as its mod id.
        std::fs::write(mods_dir.join("odd.jar"), mod_jar("v1")).unwrap();
        let found = vec![ModWithDeps {
            search_result: search_result("sodium", format!("{}/sodium.jar", server.base), "sodium.jar"),
            dependencies: Vec::new(),
        }];
        let (rows, _) = install_dependency_of_root(&mods_dir, version_only("v1"), found).await;
        assert_eq!(rows, vec![row("root", true, "local"), row("v1", true, "modrinth")]);
        assert_eq!(jar_names(&mods_dir), vec!["odd.jar", "root.jar", "sodium.jar"]);
        let _ = std::fs::remove_dir_all(&mods_dir);
    }

    #[test]
    fn id_only_targets_are_searched_by_a_learned_slug() {
        let version = DependencyTarget::required_by(&version_only("v1"), 1);
        assert_eq!(version.searched_as(Some("sodium")).query, "sodium");
        assert_eq!(version.searched_as(Some("sodium")).searchable_platforms(&["modrinth".to_string()]), (false, true));
        // Without a slug it stays unsearchable.
        assert_eq!(version.searched_as(Some(" ")).searchable_platforms(&[]), (false, false));
        assert_eq!(version.searched_as(None).searchable_platforms(&[]), (false, false));
        // A target with a name keeps it.
        assert_eq!(DependencyTarget::root("lithium".to_string()).searched_as(Some("sodium")).query, "lithium");
    }

    #[tokio::test]
    async fn dependency_known_by_version_tries_the_other_platform_after_a_failed_install() {
        let server = TestServer::start(vec![("/bad.jar", ERROR_PAGE.to_vec()), ("/good.jar", mod_jar("sodium"))]);
        let direct = ModWithDeps {
            search_result: search_result("sodium", format!("{}/bad.jar", server.base), "sodium-mr.jar"),
            dependencies: Vec::new(),
        };
        let searched = {
            let mut found = search_result("sodium", format!("{}/good.jar", server.base), "sodium-cf.jar");
            found.source = "curseforge".to_string();
            found.project_id = Some("394468".to_string());
            ModWithDeps { search_result: found, dependencies: Vec::new() }
        };
        let mods_dir = temp_mods_dir("version-other-platform");
        std::fs::write(mods_dir.join("root.jar"), mod_jar("root")).unwrap();
        let mut index = identified_index(&mods_dir, &[("root", &[])]);
        let lookups = std::cell::RefCell::new(Vec::new());
        let results = install_dependency_tree(
            &mods_dir,
            &mut index,
            "root".to_string(),
            |target, lookup| {
                lookups.borrow_mut().push((target.query.clone(), lookup.clone()));
                std::future::ready(match lookup {
                    CandidateLookup::Direct => vec![direct.clone()],
                    CandidateLookup::Search { .. } => vec![searched.clone()],
                })
            },
            |_| std::future::ready(vec![version_only("v1")]),
        )
        .await;
        let rows: Vec<_> = results.into_iter().map(|result| (result.mod_id, result.success, result.source)).collect();
        assert_eq!(rows, vec![row("root", true, "local"), row("v1", true, "curseforge")]);
        assert_eq!(
            lookups.into_inner(),
            vec![
                ("v1".to_string(), CandidateLookup::Direct),
                ("sodium".to_string(), CandidateLookup::Search { failed_sources: vec!["modrinth".to_string()] }),
            ]
        );
        assert_eq!(jar_names(&mods_dir), vec!["root.jar", "sodium-cf.jar"]);
        let _ = std::fs::remove_dir_all(&mods_dir);
    }

    #[test]
    fn unchecked_required_versions_keep_the_analysis_unresolved() {
        let empty = ModDependenciesAnalysis {
            total_mods: 2,
            missing_dependencies: Vec::new(),
            version_mismatches: Vec::new(),
            incompatible_mods: Vec::new(),
            unchecked_dependencies: Vec::new(),
            all_resolved: true,
        };
        let installed: HashSet<String> = ["first", "second", "sodium"].iter().map(|id| id.to_string()).collect();
        let sodium = ApiDependency {
            mod_id: "sodium".to_string(),
            slug: Some("sodium".to_string()),
            modrinth_project_id: Some("AANobbMI".to_string()),
            ..version_only("known")
        };

        let mut analysis = empty.clone();
        add_api_requirements(
            &mut analysis,
            &installed,
            vec![
                ("first".to_string(), vec![sodium.clone(), version_only("gone")]),
                ("second".to_string(), vec![version_only("gone")]),
            ],
        );
        assert!(analysis.missing_dependencies.is_empty());
        assert_eq!(analysis.unchecked_dependencies.len(), 1);
        assert_eq!(analysis.unchecked_dependencies[0].mod_id, "gone");
        assert_eq!(analysis.unchecked_dependencies[0].required_by, vec!["first", "second"]);
        assert!(!analysis.all_resolved);

        let mut resolved = empty;
        add_api_requirements(&mut resolved, &installed, vec![("first".to_string(), vec![sodium])]);
        assert!(resolved.unchecked_dependencies.is_empty());
        assert!(resolved.all_resolved);
    }
}
