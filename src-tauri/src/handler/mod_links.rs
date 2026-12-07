use crate::http_client::{
    curseforge_class_ids, curseforge_client, get_with_retry, global_semaphore, modrinth_client,
    shared_client, RetryConfig,
};
use futures::future::join_all;
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::fs::{self, File};
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};
use zip::ZipArchive;
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ModLink {
    pub name: String,
    pub url: String,
}
#[tauri::command]
pub async fn get_mod_links(modId: String) -> Result<String, String> {
    let url = format!("https://www.curseforge.com/minecraft/mc-mods/{}", modId);
    let client = shared_client().await;
    let links_to_resolve: Vec<(String, String)> = {
        match client.get(&url).send().await {
            Ok(response) => match response.text().await {
                Ok(html) => {
                    let document = Html::parse_document(&html);
                    let ul_selector_str = String::from("ul.common-link-icon-frame");
                    let ul_selector = Selector::parse(&ul_selector_str).unwrap();
                    let mut links = Vec::new();
                    for ul in document.select(&ul_selector) {
                        let li_selector = Selector::parse("li").unwrap();
                        for li in ul.select(&li_selector) {
                            let a_selector = Selector::parse("a").unwrap();
                            for a in li.select(&a_selector) {
                                let name = a.text().collect::<String>();
                                if let Some(href) = a.value().attr("href") {
                                    if href.starts_with("/") {
                                        let full_url =
                                            format!("https://www.curseforge.com{}", href);
                                        links.push((name, full_url));
                                    }
                                }
                            }
                        }
                    }
                    links
                }
                Err(e) => {
                    eprintln!("Failed to get response text: {}", e);
                    return Err(format!("Failed to get response text: {}", e));
                }
            },
            Err(e) => {
                eprintln!("Request failed: {}", e);
                return Err(format!("Request failed: {}", e));
            }
        }
    };
    let mut links = Vec::new();
    for (name, full_url) in links_to_resolve {
        match client.get(&full_url).send().await {
            Ok(resp) => {
                let final_url: String = resp.url().to_string();
                links.push(ModLink {
                    name,
                    url: final_url,
                });
            }
            Err(e) => {
                eprintln!("Failed to get redirect URL: {}", e);
            }
        }
    }
    match serde_json::to_string(&links) {
        Ok(json) => Ok(json),
        Err(e) => Err(format!("Failed to serialize result: {}", e)),
    }
}
#[tauri::command]
pub async fn get_curseforge_mod_files(modId: String) -> Result<String, String> {
    let url = format!("https://www.curseforge.com/minecraft/mc-mods/{}", modId);
    let client = shared_client().await;
    let links_to_check: Vec<(String, String)> = {
        match client.get(&url).send().await {
            Ok(response) => match response.text().await {
                Ok(html) => {
                    let document = Html::parse_document(&html);
                    let ul_selector_str = String::from("ul.common-link-icon-frame");
                    let ul_selector = Selector::parse(&ul_selector_str).unwrap();
                    let mut links = Vec::new();
                    for ul in document.select(&ul_selector) {
                        let li_selector = Selector::parse("li").unwrap();
                        for li in ul.select(&li_selector) {
                            let a_selector = Selector::parse("a").unwrap();
                            for a in li.select(&a_selector) {
                                let name = a.text().collect::<String>();
                                if let Some(href) = a.value().attr("href") {
                                    if href.starts_with("/") {
                                        let full_url =
                                            format!("https://www.curseforge.com{}", href);
                                        links.push((name, full_url));
                                    }
                                }
                            }
                        }
                    }
                    links
                }
                Err(e) => {
                    eprintln!("Failed to get response text: {}", e);
                    return Err(format!("Failed to get response text: {}", e));
                }
            },
            Err(e) => {
                eprintln!("Request failed: {}", e);
                return Err(format!("Request failed: {}", e));
            }
        }
    };
    for (_, full_url) in links_to_check {
        match client.head(&full_url).send().await {
            Ok(resp) => {
                let final_url: String = resp.url().to_string();
                if final_url.contains("curseforge") {
                    let parts: Vec<&str> = final_url.split('/').collect();
                    if let Some(mod_id) = parts.last() {
                        match get_mod_files(mod_id).await {
                            Ok(mod_files) => match serde_json::to_string(&mod_files) {
                                Ok(json) => return Ok(json),
                                Err(e) => return Err(format!("Failed to serialize result: {}", e)),
                            },
                            Err(e) => {
                                eprintln!("Failed to get mod files: {}", e);
                                continue;
                            }
                        }
                    }
                }
            }
            Err(e) => {
                eprintln!("Failed to get redirect URL: {}", e);
            }
        }
    }
    Err("No curseforge link found or failed to get mod files".to_string())
}
#[tauri::command]
pub async fn get_mod_files_by_slug(slug: String) -> Result<String, String> {
    let trimmed = slug.trim();
    if trimmed.is_empty() {
        return Err("slug cannot be empty".to_string());
    }
    match get_mod_files(trimmed).await {
        Ok(mod_files) => match serde_json::to_string(&mod_files) {
            Ok(json) => Ok(json),
            Err(e) => Err(format!("Failed to serialize result: {}", e)),
        },
        Err(e) => Err(format!("Failed to get mod files: {}", e)),
    }
}
#[tauri::command]
pub async fn get_modrinth_mod_files(slug: String) -> Result<String, String> {
    let trimmed = slug.trim();
    if trimmed.is_empty() {
        return Err("slug cannot be empty".to_string());
    }
    let client = modrinth_client().await;
    let versions_url = format!("https://api.modrinth.com/v2/project/{}/version", trimmed);
    let files_response = get_with_retry(
        &client,
        &versions_url,
        Some(RetryConfig {
            max_retries: 3,
            initial_delay_ms: 600,
            max_delay_ms: 3000,
        }),
    )
    .await
    .map_err(|e| format!("Modrinth version fetch failed (retried 3 times): {}", e))?;
    if !files_response.status().is_success() {
        let status = files_response.status();
        if status == reqwest::StatusCode::NOT_FOUND {
            return Err(format!("Project not found on Modrinth: {}", trimmed));
        }
        return Err(format!(
            "Modrinth version API returned error status: {}",
            status
        ));
    }
    let files_text = files_response
        .text()
        .await
        .map_err(|e| format!("Failed to read version response: {}", e))?;
    let versions_json: serde_json::Value = serde_json::from_str(&files_text)
        .map_err(|e| format!("Failed to parse version JSON: {}", e))?;
    let versions = versions_json
        .as_array()
        .ok_or_else(|| String::from("Array not found in version response"))?;
    if versions.is_empty() {
        return Err(format!(
            "Modrinth project {} has no available release versions",
            trimmed
        ));
    }
    let mut version_map: HashMap<String, Vec<(Vec<String>, String)>> = HashMap::new();
    for version in versions {
        let files_field = version.get("files").and_then(|f| f.as_array());
        let download_url = files_field.and_then(|files_list| {
            files_list
                .iter()
                .find(|file| {
                    file.get("primary")
                        .and_then(|p| p.as_bool())
                        .unwrap_or(false)
                })
                .or_else(|| files_list.first())
                .and_then(|f| f.get("url").and_then(|u| u.as_str()))
                .map(|s| s.to_string())
        });
        let download_url = match download_url {
            Some(url) => url,
            None => continue,
        };
        let game_versions: Vec<serde_json::Value> = version
            .get("game_versions")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let version_type = version
            .get("version_type")
            .and_then(|t| t.as_str())
            .unwrap_or("release");
        let version_number = version
            .get("version_number")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let loaders: Vec<serde_json::Value> = version
            .get("loaders")
            .and_then(|l| l.as_array())
            .cloned()
            .unwrap_or_default();
        let loader_names: Vec<String> = loaders
            .iter()
            .filter_map(|l| {
                l.as_str().map(|s| {
                    let s_lower = s.to_lowercase();
                    if s_lower == "fabric" {
                        "Fabric".to_string()
                    } else if s_lower == "neoforge" {
                        "NeoForge".to_string()
                    } else if s_lower == "quilt" {
                        "Quilt".to_string()
                    } else {
                        s.to_string()
                    }
                })
            })
            .collect();
        for gv in game_versions.iter().filter_map(|v| v.as_str()) {
            let mut entry_tags: Vec<String> = Vec::new();
            entry_tags.push(version_number.clone());
            for loader in &loader_names {
                entry_tags.push(loader.clone());
            }
            let release_tag = match version_type {
                "release" => "正式版".to_string(),
                "beta" => "Beta".to_string(),
                "alpha" => "Alpha".to_string(),
                _ => "正式版".to_string(),
            };
            entry_tags.push(release_tag);
            let gv_str = gv.to_string();
            let mut dot_count = 0;
            let mut all_digit_or_dot = true;
            for c in gv_str.chars() {
                if c == '.' {
                    dot_count += 1;
                } else if !c.is_ascii_digit() {
                    all_digit_or_dot = false;
                    break;
                }
            }
            if all_digit_or_dot && (dot_count == 1 || dot_count == 2) {
                version_map
                    .entry(gv_str)
                    .or_insert_with(Vec::new)
                    .push((entry_tags, download_url.clone()));
            }
        }
    }
    if version_map.is_empty() {
        return Err("No valid mod files found (mod may not have releases on Modrinth)".to_string());
    }
    match serde_json::to_string(&version_map) {
        Ok(json) => Ok(json),
        Err(e) => Err(format!("Failed to serialize result: {}", e)),
    }
}

/// Search Modrinth through the native HTTP client instead of the WebView.
/// This avoids WebView CORS and proxy-policy failures being reported as an
/// unavailable Modrinth source.
#[tauri::command]
pub async fn search_modrinth_projects(
    query: String,
    project_type: Option<String>,
    limit: Option<u32>,
) -> Result<String, String> {
    let query = query.trim();
    if query.is_empty() {
        return Err("query cannot be empty".to_string());
    }

    let limit = limit.unwrap_or(25).clamp(1, 100);
    let url = if let Some(project_type) = project_type {
        let project_type = project_type.trim().to_ascii_lowercase();
        if !matches!(
            project_type.as_str(),
            "mod" | "modpack" | "resourcepack" | "shader" | "datapack" | "world"
        ) {
            return Err(format!("unsupported Modrinth project type: {}", project_type));
        }
        let facets = format!(r#"[["project_type:{}"]]"#, project_type);
        format!(
            "https://api.modrinth.com/v2/search?query={}&limit={}&facets={}",
            urlencoding(query),
            limit,
            urlencoding(&facets),
        )
    } else {
        format!(
            "https://api.modrinth.com/v2/search?query={}&limit={}",
            urlencoding(query),
            limit,
        )
    };
    let client = modrinth_client().await;
    let response = get_with_retry(
        &client,
        &url,
        Some(RetryConfig {
            max_retries: 3,
            initial_delay_ms: 500,
            max_delay_ms: 3000,
        }),
    )
    .await
    .map_err(|error| format!("Modrinth search failed (retried 3 times): {}", error))?;

    if !response.status().is_success() {
        return Err(format!("Modrinth search returned HTTP {}", response.status()));
    }
    response
        .text()
        .await
        .map_err(|error| format!("Failed to read Modrinth search response: {}", error))
}

#[tauri::command]
pub async fn get_modrinth_project(slug: String) -> Result<String, String> {
    let slug = slug.trim();
    if slug.is_empty() {
        return Err("slug cannot be empty".to_string());
    }

    let url = format!("https://api.modrinth.com/v2/project/{}", urlencoding(slug));
    let client = modrinth_client().await;
    let response = get_with_retry(&client, &url, None)
        .await
        .map_err(|error| format!("Modrinth project fetch failed: {}", error))?;
    if !response.status().is_success() {
        return Err(format!("Modrinth project fetch returned HTTP {}", response.status()));
    }
    response
        .text()
        .await
        .map_err(|error| format!("Failed to read Modrinth project response: {}", error))
}

const MAX_AUTO_RESOLVED_DEPENDENCIES: usize = 32;
/// Upper bound on references a dependency walk looks at, including installed
/// mods whose own requirements are only checked.
const MAX_DEPENDENCY_WALK_STEPS: usize = 256;
const MODRINTH_API_BASE: &str = "https://api.modrinth.com";
const CURSEFORGE_API_BASE: &str = "https://api.curseforge.com";
/// CurseForge caps `pageSize` at 50. Together with the `gameVersion` filter a few
/// pages cover every file a project published for one Minecraft version.
const CURSEFORGE_FILES_PAGE_SIZE: usize = 50;
const CURSEFORGE_MAX_FILE_PAGES: usize = 8;
/// Loader keywords in match order: `neoforge` must be tested before `forge`,
/// which it contains.
const KNOWN_MOD_LOADERS: [&str; 6] = ["neoforge", "fabric", "quilt", "liteloader", "ornithe", "forge"];

#[derive(Debug, Serialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ResolvedModDependency {
    pub project_id: String,
    pub project_slug: String,
    pub project_name: String,
    pub download_url: String,
}

/// Why a required dependency was neither downloaded nor found installed.
#[derive(Debug, Serialize, Clone, Copy, PartialEq)]
#[serde(rename_all = "camelCase")]
pub enum UnresolvedDependencyReason {
    /// The platform could not be asked about it.
    LookupFailed,
    /// It has no file for this Minecraft version and loader. A hint rather than
    /// a failure: authors also list dependencies of another loader's build.
    NoCompatibleFile,
    /// The walk stopped at a limit before looking at it.
    LimitReached,
    /// The selected file itself was not found, so nothing was checked.
    SelectedFileNotFound,
    /// Another file already has its name in the download directory.
    FileNameConflict,
}

#[derive(Debug, Serialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct UnresolvedModDependency {
    pub platform: String,
    /// Project id; for a Modrinth reference without one, its version id.
    pub project_id: String,
    pub name: String,
    pub reason: UnresolvedDependencyReason,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// What the download page gets for a selected file: the dependencies to
/// download, and those it has to tell the user about.
#[derive(Debug, Default, Serialize, Clone, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ModDependencyResolution {
    pub dependencies: Vec<ResolvedModDependency>,
    pub unresolved: Vec<UnresolvedModDependency>,
}

fn json_string(value: &serde_json::Value, key: &str) -> Option<String> {
    value.get(key).and_then(|field| field.as_str()).map(str::to_owned)
}

/// Maps a loader name from the UI, an instance or a folder name to the loader
/// tag used by Modrinth and CurseForge. `None` means the loader is unknown
/// (vanilla, "universal", or a name without any loader keyword).
pub(crate) fn canonical_mod_loader(raw: &str) -> Option<&'static str> {
    let lower = raw.trim().to_ascii_lowercase();
    KNOWN_MOD_LOADERS.iter().copied().find(|loader| lower.contains(loader))
}

/// Loaders whose builds an instance of `mod_loader` can run, best first.
/// Quilt runs Fabric mods, so a Quilt instance falls back to Fabric builds when
/// a dependency has no Quilt build; a Fabric instance never takes Quilt-only
/// builds. An unknown loader accepts nothing.
pub(crate) fn accepted_mod_loaders(mod_loader: &str) -> Vec<&'static str> {
    match canonical_mod_loader(mod_loader) {
        Some("quilt") => vec!["quilt", "fabric"],
        Some(loader) => vec![loader],
        None => Vec::new(),
    }
}

/// Position in `accepted` of the first loader listed in `available`
/// (0 = preferred loader), or `None` when none of them is listed.
fn loader_preference(accepted: &[&str], available: &[&str]) -> Option<usize> {
    accepted.iter().position(|loader| {
        available
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(loader))
    })
}

/// Sort key of a compatible dependency candidate (a Modrinth version or a
/// CurseForge file).
#[derive(Debug, Clone, Copy)]
struct DependencyCandidateRank<'a> {
    /// 0 release, 1 beta, 2 alpha.
    channel: u8,
    /// Position of the candidate's loader in `accepted_mod_loaders`: 0 for the
    /// instance's own loader, 1 for the Fabric fallback of a Quilt instance.
    loader: usize,
    /// RFC 3339 publish date; compares chronologically as a string.
    published: &'a str,
}

/// The one ordering used for every dependency candidate, on the download page
/// and in launch diagnostics alike: release before beta before alpha; within a
/// channel a build for the instance's own loader before the Fabric fallback of a
/// Quilt instance (a Fabric release beats a Quilt beta, a Quilt release beats a
/// Fabric release); then the newest. `Less` means `left` is preferred.
fn compare_dependency_candidates(
    left: &DependencyCandidateRank,
    right: &DependencyCandidateRank,
) -> std::cmp::Ordering {
    left.channel
        .cmp(&right.channel)
        .then_with(|| left.loader.cmp(&right.loader))
        .then_with(|| right.published.cmp(left.published))
}

pub(crate) fn primary_modrinth_file(version: &serde_json::Value) -> Option<&serde_json::Value> {
    let files = version.get("files")?.as_array()?;
    files
        .iter()
        .find(|file| is_primary_modrinth_file(file))
        .or_else(|| files.iter().find(|file| !is_auxiliary_modrinth_file(file)))
        .or_else(|| files.first())
}

fn is_primary_modrinth_file(file: &serde_json::Value) -> bool {
    file.get("primary").and_then(|primary| primary.as_bool()).unwrap_or(false)
}

/// Whether a file of a Modrinth version is an attachment rather than a jar the
/// game runs: sources, javadoc, a dev jar, a signature or a resource pack. Older
/// uploads have no `file_type`, so sources and javadoc are also told by name.
/// Anything doubtful counts as a runtime jar: a version may ship several, and
/// installing a second copy of a mod is worse than not completing one.
fn is_auxiliary_modrinth_file(file: &serde_json::Value) -> bool {
    if is_primary_modrinth_file(file) {
        return false;
    }
    match file.get("file_type").and_then(|kind| kind.as_str()) {
        Some("sources-jar" | "javadoc-jar" | "dev-jar" | "signature")
        | Some("required-resource-pack" | "optional-resource-pack") => true,
        _ => {
            let name = json_string(file, "filename").unwrap_or_default().to_ascii_lowercase();
            ["-sources.jar", "-javadoc.jar"].iter().any(|suffix| name.ends_with(suffix))
        }
    }
}

/// The file of `version` with this lower-cased SHA-1.
fn modrinth_file_with_sha1<'a>(version: &'a serde_json::Value, sha1: &str) -> Option<&'a serde_json::Value> {
    version.get("files")?.as_array()?.iter().find(|file| {
        file.get("hashes")
            .and_then(|hashes| hashes.get("sha1"))
            .and_then(|hash| hash.as_str())
            .map(|hash| hash.eq_ignore_ascii_case(sha1))
            .unwrap_or(false)
    })
}

pub(crate) fn primary_modrinth_file_url(version: &serde_json::Value) -> Option<String> {
    primary_modrinth_file(version)?
        .get("url")?
        .as_str()
        .map(str::to_owned)
}

/// SHA-1 of the file that would be installed for a Modrinth version (its other
/// files may be sources), lower-cased.
pub(crate) fn modrinth_runtime_sha1(version: &serde_json::Value) -> Option<String> {
    primary_modrinth_file(version)?
        .get("hashes")?
        .get("sha1")?
        .as_str()
        .map(str::to_ascii_lowercase)
}

fn required_modrinth_dependencies(version: &serde_json::Value) -> Vec<serde_json::Value> {
    version
        .get("dependencies")
        .and_then(|dependencies| dependencies.as_array())
        .map(|dependencies| {
            dependencies
                .iter()
                .filter(|dependency| {
                    dependency
                        .get("dependency_type")
                        .and_then(|kind| kind.as_str())
                        == Some("required")
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// How well a Modrinth version's loader fits the instance: `None` unless it
/// lists the exact Minecraft version and a loader the instance can run (see
/// `accepted_mod_loaders`); otherwise 0 for the instance's own loader and 1 for
/// the Fabric fallback of a Quilt instance, which only matters between
/// candidates of the same channel (`compare_dependency_candidates`). An unknown loader matches nothing:
/// guessing one would install a jar the instance cannot load.
fn modrinth_loader_rank(
    version: &serde_json::Value,
    mc_version: &str,
    mod_loader: &str,
) -> Option<usize> {
    let mc_version = mc_version.trim();
    let supports_game_version = !mc_version.is_empty()
        && version
            .get("game_versions")
            .and_then(|versions| versions.as_array())
            .map(|versions| versions.iter().any(|version| version.as_str() == Some(mc_version)))
            .unwrap_or(false);
    if !supports_game_version {
        return None;
    }

    let loaders: Vec<&str> = version
        .get("loaders")
        .and_then(|loaders| loaders.as_array())?
        .iter()
        .filter_map(|loader| loader.as_str())
        .collect();
    loader_preference(&accepted_mod_loaders(mod_loader), &loaders)
}

fn version_is_compatible(
    version: &serde_json::Value,
    mc_version: &str,
    mod_loader: &str,
) -> bool {
    modrinth_loader_rank(version, mc_version, mod_loader).is_some()
}

fn modrinth_channel_rank(version: &serde_json::Value) -> u8 {
    match version.get("version_type").and_then(|kind| kind.as_str()) {
        Some("release") => 0,
        Some("beta") => 1,
        Some("alpha") => 2,
        _ => 3,
    }
}

/// Chooses the version to install for a dependency among versions that match
/// the Minecraft version and loader, ordered by `compare_dependency_candidates`;
/// API order breaks remaining ties.
pub(crate) fn select_modrinth_version<'a>(
    versions: &'a [serde_json::Value],
    mc_version: &str,
    mod_loader: &str,
) -> Option<&'a serde_json::Value> {
    versions
        .iter()
        .filter(|version| primary_modrinth_file_url(version).is_some())
        .filter_map(|version| {
            let loader = modrinth_loader_rank(version, mc_version, mod_loader)?;
            let rank = DependencyCandidateRank {
                channel: modrinth_channel_rank(version),
                loader,
                published: version
                    .get("date_published")
                    .and_then(|date| date.as_str())
                    .unwrap_or(""),
            };
            Some((rank, version))
        })
        .enumerate()
        .min_by(|(left_index, (left, _)), (right_index, (right, _))| {
            compare_dependency_candidates(left, right).then_with(|| left_index.cmp(right_index))
        })
        .map(|(_, (_, version))| version)
}

async fn get_modrinth_json(
    client: &reqwest::Client,
    url: &str,
) -> Result<serde_json::Value, String> {
    let response = get_with_retry(client, url, Some(RetryConfig {
        max_retries: 2,
        initial_delay_ms: 400,
        max_delay_ms: 1600,
    }))
    .await?;
    if !response.status().is_success() {
        return Err(format!("Modrinth API returned {} for {}", response.status(), url));
    }
    response
        .json::<serde_json::Value>()
        .await
        .map_err(|error| format!("Failed to parse Modrinth response: {}", error))
}

/// Versions of a Modrinth project, narrowed server-side to the Minecraft
/// version and loader. `select_modrinth_version` re-checks both locally.
pub(crate) async fn fetch_modrinth_project_versions(
    client: &reqwest::Client,
    project: &str,
    mc_version: &str,
    mod_loader: &str,
) -> Result<Vec<serde_json::Value>, String> {
    fetch_modrinth_project_versions_at(client, MODRINTH_API_BASE, project, mc_version, mod_loader).await
}

async fn fetch_modrinth_project_versions_at(
    client: &reqwest::Client,
    api_base: &str,
    project: &str,
    mc_version: &str,
    mod_loader: &str,
) -> Result<Vec<serde_json::Value>, String> {
    let mut params = Vec::new();
    let mc_version = mc_version.trim();
    if !mc_version.is_empty() {
        params.push(format!(
            "game_versions={}",
            urlencoding(&serde_json::json!([mc_version]).to_string()),
        ));
    }
    let loaders = accepted_mod_loaders(mod_loader);
    if !loaders.is_empty() {
        // Modrinth matches versions listing any of these loaders.
        params.push(format!(
            "loaders={}",
            urlencoding(&serde_json::json!(loaders).to_string()),
        ));
    }
    let mut url = format!("{}/v2/project/{}/version", api_base, urlencoding(project));
    if !params.is_empty() {
        url.push('?');
        url.push_str(&params.join("&"));
    }
    let versions = get_modrinth_json(client, &url).await?;
    Ok(versions.as_array().cloned().unwrap_or_default())
}

pub(crate) async fn get_modrinth_project_identity(
    client: &reqwest::Client,
    project_id: &str,
) -> (String, String) {
    let fallback = project_id.to_string();
    let url = format!("https://api.modrinth.com/v2/project/{}", urlencoding(project_id));
    let Ok(project) = get_modrinth_json(client, &url).await else {
        return (fallback.clone(), fallback);
    };
    let slug = json_string(&project, "slug").unwrap_or_else(|| fallback.clone());
    let name = json_string(&project, "title").unwrap_or_else(|| slug.clone());
    (slug, name)
}

/// The Modrinth version to install for a dependency. A pinned `version_id` is
/// used when it fits this Minecraft version and loader; otherwise (or when it
/// cannot be fetched) the best version of the project is chosen with
/// `select_modrinth_version`. Shared by the download page and diagnostics.
pub(crate) async fn resolve_modrinth_dependency_version(
    client: &reqwest::Client,
    project_id: Option<&str>,
    version_id: Option<&str>,
    mc_version: &str,
    mod_loader: &str,
) -> Result<Option<serde_json::Value>, String> {
    resolve_modrinth_dependency_version_at(client, MODRINTH_API_BASE, project_id, version_id, mc_version, mod_loader)
        .await
}

async fn resolve_modrinth_dependency_version_at(
    client: &reqwest::Client,
    api_base: &str,
    project_id: Option<&str>,
    version_id: Option<&str>,
    mc_version: &str,
    mod_loader: &str,
) -> Result<Option<serde_json::Value>, String> {
    let mut project_id = project_id.map(str::to_owned).filter(|id| !id.is_empty());

    if let Some(version_id) = version_id.filter(|id| !id.is_empty()) {
        let url = format!("{}/v2/version/{}", api_base, urlencoding(version_id));
        match get_modrinth_json(client, &url).await {
            Ok(version)
                if version_is_compatible(&version, mc_version, mod_loader)
                    && primary_modrinth_file_url(&version).is_some() =>
            {
                return Ok(Some(version));
            }
            Ok(version) => {
                println!(
                    "[ModDeps] 前置固定版本 {} 不兼容 {} / {}，改为按项目选择版本",
                    version_id, mc_version, mod_loader
                );
                if project_id.is_none() {
                    project_id = json_string(&version, "project_id");
                }
            }
            Err(error) if project_id.is_none() => return Err(error),
            Err(error) => eprintln!("[ModDeps] 获取前置固定版本 {} 失败: {}", version_id, error),
        }
    }

    let Some(project_id) = project_id else {
        return Ok(None);
    };
    let versions =
        fetch_modrinth_project_versions_at(client, api_base, &project_id, mc_version, mod_loader).await?;
    Ok(select_modrinth_version(&versions, mc_version, mod_loader).cloned())
}

// ---------------------------------------------------------------------------
// Installed-mod detection
// ---------------------------------------------------------------------------

/// Loose identity key for mod ids and project slugs: `sodium-extra`,
/// `sodium_extra` and `Sodium Extra` all become `sodiumextra`.
pub(crate) fn normalize_mod_key(value: &str) -> String {
    value
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// What a mods directory already contains. Used to avoid installing a second
/// copy of a mod while completing required dependencies: Fabric tolerates
/// duplicates, Forge and NeoForge refuse to start.
#[derive(Debug, Default, Clone)]
pub(crate) struct InstalledModIndex {
    entries: Vec<InstalledModEntry>,
}

/// One installed jar, or a candidate recorded earlier in the same run.
#[derive(Debug, Default, Clone)]
struct InstalledModEntry {
    /// Lower-cased file name. Says nothing about which mod it is.
    file_name: Option<String>,
    /// Lower-cased SHA-1.
    sha1: HashSet<String>,
    /// Recorded in this run instead of found on disk.
    picked: bool,
    /// Mod ids and `provides` aliases the jar declares, plus its project slug,
    /// lower-cased. Such a name counts as installed outright.
    exact_names: HashSet<String>,
    /// The same names through `normalize_mod_key`, for loose matches.
    loose_names: HashSet<String>,
    modrinth_project_id: Option<String>,
    /// The Modrinth version of this exact file (looked up by SHA-1), if known.
    modrinth_version: Option<serde_json::Value>,
}

impl InstalledModEntry {
    fn add_names(&mut self, names: &[String]) {
        for name in names {
            let exact = name.trim().to_ascii_lowercase();
            if exact.is_empty() {
                continue;
            }
            let loose = normalize_mod_key(&exact);
            self.exact_names.insert(exact);
            if !loose.is_empty() {
                self.loose_names.insert(loose);
            }
        }
    }
}

/// How a dependency candidate identifies itself before it is installed.
#[derive(Debug, Default, Clone)]
pub(crate) struct ModCandidateIdentity {
    pub modrinth_project_id: Option<String>,
    /// Project slugs or mod ids naming the candidate.
    pub names: Vec<String>,
    pub sha1: Vec<String>,
}

/// An installed mod that satisfies a candidate.
#[derive(Debug, Clone)]
pub(crate) struct InstalledMatch {
    /// Why the candidate counts as installed, for logs and results.
    pub reason: String,
    /// Modrinth versions of the installed files (one per copy, for example in
    /// the download cache and in the instance). Their own required dependencies
    /// still have to be present. Empty when the files are not known to Modrinth:
    /// the requirements of another version are never used in their place.
    pub modrinth_versions: Vec<serde_json::Value>,
    /// Picked earlier in this run instead of found on disk.
    pub picked: bool,
}

impl InstalledMatch {
    /// Required dependencies of the installed versions, as Modrinth dependency
    /// objects.
    pub(crate) fn required_dependencies(&self) -> Vec<serde_json::Value> {
        self.modrinth_versions
            .iter()
            .flat_map(required_modrinth_dependencies)
            .collect()
    }
}

impl InstalledModIndex {
    /// Indexes every `.jar` in `dir`: file name, SHA-1 and declared mod ids.
    /// Disabled jars (`*.jar.disabled`) are not loaded and are ignored.
    pub(crate) fn scan(dir: &Path) -> Self {
        Self::scan_jars(dir, &HashSet::new())
    }

    /// Like `scan`, skipping jars whose lower-cased file name is in `known`:
    /// with `file_names` of an earlier scan, only jars that appeared since.
    pub(crate) fn scan_jars(dir: &Path, known: &HashSet<String>) -> Self {
        use rayon::prelude::*;

        let mut index = Self::default();
        let Ok(entries) = fs::read_dir(dir) else {
            return index;
        };
        let jars: Vec<PathBuf> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| {
                path.is_file()
                    && path
                        .extension()
                        .and_then(|extension| extension.to_str())
                        .map(|extension| extension.eq_ignore_ascii_case("jar"))
                        .unwrap_or(false)
                    && path
                        .file_name()
                        .map(|name| !known.contains(&name.to_string_lossy().to_ascii_lowercase()))
                        .unwrap_or(false)
            })
            .collect();
        let scanned: Vec<(String, Option<String>, Vec<String>)> = jars
            .par_iter()
            .map(|path| {
                let file_name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().to_string())
                    .unwrap_or_default();
                (file_name, file_sha1(path), jar_mod_ids(path))
            })
            .collect();
        for (file_name, sha1, mod_ids) in scanned {
            index.add_jar(&file_name, sha1.as_deref(), &mod_ids);
        }
        index
    }

    /// Indexes several directories as one: a mod present in any of them counts
    /// as installed. Missing directories are skipped.
    pub(crate) fn scan_all(dirs: &[PathBuf]) -> Self {
        let mut index = Self::default();
        for dir in dirs {
            index.merge(Self::scan(dir));
        }
        index
    }

    pub(crate) fn merge(&mut self, other: Self) {
        self.entries.extend(other.entries);
    }

    pub(crate) fn file_names(&self) -> HashSet<String> {
        self.entries.iter().filter_map(|entry| entry.file_name.clone()).collect()
    }

    pub(crate) fn add_jar(&mut self, file_name: &str, sha1: Option<&str>, mod_ids: &[String]) {
        let mut entry = InstalledModEntry {
            file_name: Some(file_name.to_ascii_lowercase()).filter(|name| !name.is_empty()),
            sha1: sha1.map(str::to_ascii_lowercase).into_iter().collect(),
            ..Default::default()
        };
        entry.add_names(mod_ids);
        self.entries.push(entry);
    }

    /// Attaches the result of Modrinth `POST /v2/version_files` (versions keyed
    /// by SHA-1) to the indexed files. Returns the Modrinth projects found.
    pub(crate) fn apply_modrinth_versions(&mut self, versions_by_hash: &serde_json::Value) -> Vec<String> {
        let mut project_ids = Vec::new();
        let Some(versions) = versions_by_hash.as_object() else {
            return project_ids;
        };
        for (hash, version) in versions {
            let hash = hash.to_ascii_lowercase();
            // A sources jar of the project is not the mod.
            if modrinth_file_with_sha1(version, &hash).map(is_auxiliary_modrinth_file).unwrap_or(false) {
                continue;
            }
            let project_id = json_string(version, "project_id");
            if let Some(project_id) = &project_id {
                if !project_ids.contains(project_id) {
                    project_ids.push(project_id.clone());
                }
            }
            for entry in self.entries.iter_mut().filter(|entry| entry.sha1.contains(&hash)) {
                entry.modrinth_project_id = project_id.clone();
                entry.modrinth_version = Some(version.clone());
            }
        }
        project_ids
    }

    /// Adds the slug of a Modrinth project to the files belonging to it.
    pub(crate) fn apply_modrinth_slug(&mut self, project_id: &str, slug: &str) {
        for entry in self
            .entries
            .iter_mut()
            .filter(|entry| entry.modrinth_project_id.as_deref() == Some(project_id))
        {
            entry.add_names(&[slug.to_string()]);
        }
    }

    pub(crate) fn sha1_hashes(&self) -> Vec<String> {
        let mut hashes: Vec<String> = self.entries.iter().flat_map(|entry| entry.sha1.iter().cloned()).collect();
        hashes.sort();
        hashes.dedup();
        hashes
    }

    /// Describes the match with `entry`, including every other copy of the same
    /// Modrinth project.
    fn installed_match(&self, entry: &InstalledModEntry, reason: String) -> InstalledMatch {
        let modrinth_versions = match &entry.modrinth_project_id {
            Some(project_id) => self
                .entries
                .iter()
                .filter(|other| other.modrinth_project_id.as_ref() == Some(project_id))
                .filter_map(|other| other.modrinth_version.clone())
                .collect(),
            None => entry.modrinth_version.iter().cloned().collect(),
        };
        InstalledMatch { reason, modrinth_versions, picked: entry.picked }
    }

    /// The installed mod `candidate` certainly duplicates, or `None`.
    ///
    /// Checked in order: same file hash; same Modrinth project; a name equal
    /// (ignoring case) to a declared mod id, `provides` alias or slug. Equal file
    /// names prove nothing: the file may be another mod or an error page.
    pub(crate) fn find_exact(&self, candidate: &ModCandidateIdentity) -> Option<InstalledMatch> {
        for hash in &candidate.sha1 {
            let hash = hash.to_ascii_lowercase();
            if let Some(entry) = self.entries.iter().find(|entry| entry.sha1.contains(&hash)) {
                let short: String = hash.chars().take(12).collect();
                return Some(self.installed_match(entry, format!("相同文件已存在 (sha1 {})", short)));
            }
        }
        if let Some(project_id) = &candidate.modrinth_project_id {
            if let Some(entry) = self
                .entries
                .iter()
                .find(|entry| entry.modrinth_project_id.as_ref() == Some(project_id))
            {
                return Some(self.installed_match(entry, format!("Modrinth 项目 {} 已安装", project_id)));
            }
        }
        for name in &candidate.names {
            let exact = name.trim().to_ascii_lowercase();
            if exact.is_empty() {
                continue;
            }
            if let Some(entry) = self.entries.iter().find(|entry| entry.exact_names.contains(&exact)) {
                return Some(self.installed_match(entry, format!("已安装 mod id 为 {} 的模组", name)));
            }
        }
        None
    }

    /// `find_exact`, then names that are only similar: equal after
    /// `normalize_mod_key` (`example_lib` vs `examplelib`), unless both sides
    /// have a known Modrinth project and the projects differ.
    ///
    /// A guess, for the download page only. It decides before anything is
    /// downloaded and only knows project slugs, which often differ from the mod
    /// id in punctuation; without this layer a CurseForge project would be
    /// downloaded next to the Modrinth build of the same mod. It can miss a
    /// dependency that merely has a similar name. Wherever a jar can be read
    /// first (diagnostics), use `find_exact` with the ids it declares.
    pub(crate) fn find_similar(&self, candidate: &ModCandidateIdentity) -> Option<InstalledMatch> {
        if let Some(found) = self.find_exact(candidate) {
            return Some(found);
        }
        let different_project = |entry: &InstalledModEntry| match (
            candidate.modrinth_project_id.as_ref(),
            entry.modrinth_project_id.as_ref(),
        ) {
            (Some(wanted), Some(installed)) => wanted != installed,
            _ => false,
        };
        for name in &candidate.names {
            let loose = normalize_mod_key(name);
            if loose.is_empty() {
                continue;
            }
            if let Some(entry) = self
                .entries
                .iter()
                .find(|entry| entry.loose_names.contains(&loose) && !different_project(entry))
            {
                return Some(self.installed_match(entry, format!("已安装名称相近的模组 {}", name)));
            }
        }
        None
    }

    /// Whether any indexed mod declares `name`, exactly or loosely.
    pub(crate) fn has_mod_key(&self, name: &str) -> bool {
        let exact = name.trim().to_ascii_lowercase();
        let loose = normalize_mod_key(name);
        !exact.is_empty()
            && self
                .entries
                .iter()
                .any(|entry| entry.exact_names.contains(&exact) || (!loose.is_empty() && entry.loose_names.contains(&loose)))
    }

    /// Records a candidate chosen for installation so that later candidates in
    /// the same run are deduplicated against it.
    pub(crate) fn record(&mut self, candidate: &ModCandidateIdentity) {
        self.record_as(candidate, None);
    }

    /// Records a candidate that was saved as `file_name`.
    pub(crate) fn record_file(&mut self, candidate: &ModCandidateIdentity, file_name: &str) {
        self.record_as(candidate, Some(file_name.to_ascii_lowercase()));
    }

    fn record_as(&mut self, candidate: &ModCandidateIdentity, file_name: Option<String>) {
        let mut entry = InstalledModEntry {
            file_name,
            sha1: candidate.sha1.iter().map(|hash| hash.to_ascii_lowercase()).collect(),
            picked: true,
            modrinth_project_id: candidate.modrinth_project_id.clone(),
            ..Default::default()
        };
        entry.add_names(&candidate.names);
        self.entries.push(entry);
    }
}

pub(crate) fn file_sha1(path: &Path) -> Option<String> {
    use sha1::{Digest, Sha1};
    use std::io::Read;

    let mut file = File::open(path).ok()?;
    let mut hasher = Sha1::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Some(hex::encode(hasher.finalize()))
}

/// Mod ids a jar declares in its metadata: fabric.mod.json, quilt.mod.json
/// (with `provides`), every `[[mods]]` entry of a mods.toml and every `modid` of
/// an mcmod.info. Where a jar declares no id, `mod_parser` makes one up from the
/// file name; only what the metadata itself states is returned, so such an id
/// is left out.
pub(crate) fn jar_mod_ids(path: &Path) -> Vec<String> {
    let mut ids = Vec::new();
    if let Ok(file) = File::open(path) {
        if let Ok(mut archive) = ZipArchive::new(BufReader::new(file)) {
            for (name, content) in mod_metadata_files(&mut archive) {
                match name.as_str() {
                    "fabric.mod.json" => ids.extend(fabric_mod_json_ids(&content)),
                    "quilt.mod.json" => ids.extend(quilt_mod_json_ids(&content)),
                    "mcmod.info" => ids.extend(mcmod_info_ids(&content)),
                    _ => ids.extend(mods_toml_mod_ids(&content)),
                }
            }
        }
    }
    let mut seen = HashSet::new();
    ids.retain(|id| !id.trim().is_empty() && seen.insert(id.trim().to_ascii_lowercase()));
    ids
}

/// The metadata files mods declare their ids in, as (lowercase name, content).
fn mod_metadata_files<R: std::io::Read + std::io::Seek>(archive: &mut ZipArchive<R>) -> Vec<(String, String)> {
    let names: Vec<String> = archive
        .file_names()
        .filter(|name| {
            matches!(
                name.to_ascii_lowercase().as_str(),
                "meta-inf/mods.toml"
                    | "meta-inf/neoforge.mods.toml"
                    | "meta-inf/forge.mods.toml"
                    | "fabric.mod.json"
                    | "quilt.mod.json"
                    | "mcmod.info"
            )
        })
        .map(str::to_owned)
        .collect();
    names
        .iter()
        .filter_map(|name| Some((name.to_ascii_lowercase(), read_zip_text(archive, name)?)))
        .collect()
}

fn read_zip_text<R: std::io::Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
) -> Option<String> {
    let mut entry = archive.by_name(name).ok()?;
    let mut content = String::new();
    std::io::Read::read_to_string(&mut entry, &mut content).ok()?;
    Some(content)
}

fn fabric_mod_json_ids(content: &str) -> Vec<String> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(content.trim_start_matches('\u{feff}')) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = json_string(&json, "id").into_iter().collect();
    if let Some(provides) = json.get("provides").and_then(|provides| provides.as_array()) {
        ids.extend(provides.iter().filter_map(|id| id.as_str()).map(str::to_owned));
    }
    ids
}

/// `modid` of every entry of an mcmod.info, a list or `{"modList": [...]}`.
fn mcmod_info_ids(content: &str) -> Vec<String> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(content.trim_start_matches('\u{feff}')) else {
        return Vec::new();
    };
    let entries = json.as_array().or_else(|| json.get("modList").and_then(|list| list.as_array()));
    entries
        .into_iter()
        .flatten()
        .filter_map(|entry| json_string(entry, "modid"))
        .collect()
}

fn quilt_mod_json_ids(content: &str) -> Vec<String> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(content.trim_start_matches('\u{feff}')) else {
        return Vec::new();
    };
    let Some(loader) = json.get("quilt_loader") else {
        return Vec::new();
    };
    let mut ids: Vec<String> = json_string(loader, "id").into_iter().collect();
    if let Some(provides) = loader.get("provides").and_then(|provides| provides.as_array()) {
        ids.extend(provides.iter().filter_map(|provided| {
            provided
                .as_str()
                .map(str::to_owned)
                .or_else(|| json_string(provided, "id"))
        }));
    }
    ids
}

/// `content` without the text of TOML multi-line strings (`"""` and `'''`), so
/// that a line scan does not mistake a description for tables and keys. Comments
/// and single-line strings are kept and never open a multi-line string.
fn strip_toml_multiline_strings(content: &str) -> String {
    let mut output = String::with_capacity(content.len());
    let mut rest = content;
    let mut in_comment = false;
    // Quote of the single-line string being read, if any.
    let mut in_string: Option<char> = None;
    while let Some(current) = rest.chars().next() {
        if current == '\n' {
            in_comment = false;
            in_string = None;
        } else if !in_comment {
            match in_string {
                Some('"') if current == '\\' => {
                    // Keep the escaped character from closing the string.
                    let escaped = rest[1..].chars().next().filter(|next| *next != '\n');
                    let end = 1 + escaped.map(char::len_utf8).unwrap_or(0);
                    output.push_str(&rest[..end]);
                    rest = &rest[end..];
                    continue;
                }
                Some(quote) if current == quote => in_string = None,
                Some(_) => {}
                None if current == '#' => in_comment = true,
                None if current == '"' || current == '\'' => {
                    let delimiter = if current == '"' { "\"\"\"" } else { "'''" };
                    if let Some(body) = rest.strip_prefix(delimiter) {
                        rest = skip_toml_multiline_body(body, current);
                        continue;
                    }
                    in_string = Some(current);
                }
                None => {}
            }
        }
        output.push(current);
        rest = &rest[current.len_utf8()..];
    }
    output
}

/// What follows a multi-line string, given its text after the opening quotes.
/// Empty when the string is never closed.
fn skip_toml_multiline_body(body: &str, quote: char) -> &str {
    let mut quotes = 0;
    let mut escaped = false;
    for (index, current) in body.char_indices() {
        if escaped {
            escaped = false;
            quotes = 0;
            continue;
        }
        if current == quote {
            quotes += 1;
            continue;
        }
        // Up to two quotes may directly precede the closing three.
        if quotes >= 3 {
            return &body[index..];
        }
        quotes = 0;
        escaped = quote == '"' && current == '\\';
    }
    ""
}

/// `modId` of every `[[mods]]` table. `modId` keys inside `[[dependencies.*]]`
/// name required mods, not this jar, and are ignored.
fn mods_toml_mod_ids(content: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut in_mods_table = false;
    for raw_line in strip_toml_multiline_strings(content).lines() {
        let line = raw_line.trim();
        if line.starts_with('[') {
            let header: String = line
                .split('#')
                .next()
                .unwrap_or("")
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            in_mods_table = header == "[[mods]]";
            continue;
        }
        if !in_mods_table {
            continue;
        }
        let Some(rest) = line.strip_prefix("modId") else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            continue;
        };
        if let Some(end) = rest[1..].find(quote) {
            ids.push(rest[1..1 + end].to_string());
        }
    }
    ids
}

/// Adds the Modrinth version and project of each indexed file (looked up by
/// SHA-1). This identifies installed jars exactly even when their mod id
/// differs from the project slug, gives CurseForge candidates a slug to match
/// against, and tells which dependencies the installed version itself needs.
/// Network failures only make detection less precise; they never abort.
pub(crate) async fn enrich_installed_index_with_modrinth(
    client: &reqwest::Client,
    index: &mut InstalledModIndex,
) {
    enrich_installed_index_with_modrinth_at(client, MODRINTH_API_BASE, index).await
}

async fn enrich_installed_index_with_modrinth_at(
    client: &reqwest::Client,
    api_base: &str,
    index: &mut InstalledModIndex,
) {
    let hashes = index.sha1_hashes();
    if hashes.is_empty() {
        return;
    }
    let mut project_ids: Vec<String> = Vec::new();
    for chunk in hashes.chunks(200) {
        let body = serde_json::json!({ "hashes": chunk, "algorithm": "sha1" });
        let response = client
            .post(format!("{}/v2/version_files", api_base))
            .timeout(std::time::Duration::from_secs(20))
            .json(&body)
            .send()
            .await;
        let versions = match response {
            Ok(response) if response.status().is_success() => {
                match response.json::<serde_json::Value>().await {
                    Ok(versions) => versions,
                    Err(error) => {
                        eprintln!("[ModDeps] 解析 Modrinth 文件哈希查询结果失败: {}", error);
                        continue;
                    }
                }
            }
            Ok(response) => {
                eprintln!("[ModDeps] Modrinth 文件哈希查询返回 {}", response.status());
                continue;
            }
            Err(error) => {
                eprintln!("[ModDeps] Modrinth 文件哈希查询失败: {}", error);
                continue;
            }
        };
        for project_id in index.apply_modrinth_versions(&versions) {
            if !project_ids.contains(&project_id) {
                project_ids.push(project_id);
            }
        }
    }
    for chunk in project_ids.chunks(100) {
        let ids = serde_json::json!(chunk).to_string();
        let url = format!("{}/v2/projects?ids={}", api_base, urlencoding(&ids));
        match get_modrinth_json(client, &url).await {
            Ok(projects) => {
                for project in projects.as_array().into_iter().flatten() {
                    if let (Some(project_id), Some(slug)) = (json_string(project, "id"), json_string(project, "slug")) {
                        index.apply_modrinth_slug(&project_id, &slug);
                    }
                }
            }
            Err(error) => eprintln!("[ModDeps] 获取已安装 Modrinth 项目信息失败: {}", error),
        }
    }
}

/// Scans `dirs` off the async runtime and enriches the result with Modrinth
/// projects.
pub(crate) async fn load_installed_mod_index(dirs: Vec<PathBuf>) -> InstalledModIndex {
    let mut index = tokio::task::spawn_blocking(move || InstalledModIndex::scan_all(&dirs))
        .await
        .unwrap_or_default();
    let client = modrinth_client().await;
    enrich_installed_index_with_modrinth(&client, &mut index).await;
    index
}

/// Whether the selected instance can run mods downloaded for `target_mc` /
/// `target_loader`: same Minecraft version, and a loader that accepts builds
/// for the target loader (a Quilt instance also runs Fabric downloads). Only
/// then do its mods count as installed for the download page.
pub(crate) fn instance_matches_download_target(
    instance_mc: &str,
    instance_loader: &str,
    target_mc: &str,
    target_loader: &str,
) -> bool {
    let target_mc = target_mc.trim();
    if target_mc.is_empty() || instance_mc.trim() != target_mc {
        return false;
    }
    match canonical_mod_loader(target_loader) {
        Some(target) => accepted_mod_loaders(instance_loader).contains(&target),
        None => false,
    }
}

/// Directories checked for already installed dependencies on the download
/// page: the shared download cache for this Minecraft version and loader, plus
/// `<instance>/mods` of the selected instance when it matches the download.
fn dependency_index_dirs(
    cache_dir: Option<PathBuf>,
    instance_dir: Option<&str>,
    instance_mc_version: Option<&str>,
    instance_loader: Option<&str>,
    mc_version: &str,
    mod_loader: &str,
) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = cache_dir.into_iter().collect();
    let Some(instance_dir) = instance_dir.map(str::trim).filter(|dir| !dir.is_empty()) else {
        return dirs;
    };
    let matches = instance_matches_download_target(
        instance_mc_version.unwrap_or(""),
        instance_loader.unwrap_or(""),
        mc_version,
        mod_loader,
    );
    if matches {
        dirs.push(Path::new(instance_dir).join("mods"));
    } else {
        println!(
            "[ModDeps] 选中实例 ({} / {}) 与下载目标 ({} / {}) 不匹配，不参与已安装检查",
            instance_mc_version.unwrap_or("?"),
            instance_loader.unwrap_or("?"),
            mc_version,
            mod_loader
        );
    }
    dirs
}

/// Directory the download page saves mods for this version and loader into.
fn mod_download_dir(mc_version: &str, mod_loader: &str) -> Option<PathBuf> {
    get_resource_download_dir("mod", mc_version, mod_loader)
        .map_err(|error| eprintln!("[ModDeps] 无法定位 Mod 下载目录，跳过缓存目录的已安装检查: {}", error))
        .ok()
}

// ---------------------------------------------------------------------------
// Dependency walk
// ---------------------------------------------------------------------------

/// A required dependency as the platforms reference it: a Modrinth dependency
/// object (`project_id` and/or `version_id`) or a CurseForge mod id.
#[derive(Debug, Clone)]
pub(crate) enum DependencyReference {
    Modrinth(serde_json::Value),
    CurseForge(i64),
}

impl DependencyReference {
    /// Project key, known unless the reference is version-only.
    fn key(&self) -> Option<String> {
        match self {
            Self::Modrinth(dependency) => {
                json_string(dependency, "project_id").map(|id| format!("modrinth:{}", id))
            }
            Self::CurseForge(project_id) => Some(format!("curseforge:{}", project_id)),
        }
    }

    /// Requirements of an installed mod's own version. Installed files are
    /// identified on Modrinth only, so these are always Modrinth references.
    fn installed_requires(found: &InstalledMatch) -> Vec<Self> {
        found.required_dependencies().into_iter().map(Self::Modrinth).collect()
    }

    fn unresolved(&self, reason: UnresolvedDependencyReason, detail: Option<String>) -> UnresolvedModDependency {
        let (platform, project_id) = match self {
            Self::Modrinth(dependency) => (
                "modrinth",
                json_string(dependency, "project_id")
                    .or_else(|| json_string(dependency, "version_id"))
                    .unwrap_or_default(),
            ),
            Self::CurseForge(project_id) => ("curseforge", project_id.to_string()),
        };
        UnresolvedModDependency {
            platform: platform.to_string(),
            name: project_id.clone(),
            project_id,
            reason,
            detail,
        }
    }
}

/// A dependency resolved to a concrete file, plus the references it requires.
pub(crate) struct ResolvedDependencyNode {
    /// Stable project key such as `modrinth:AANobbMI` or `curseforge:394468`.
    pub key: String,
    pub identity: ModCandidateIdentity,
    pub dependency: ResolvedModDependency,
    pub requires: Vec<DependencyReference>,
}

/// On whose behalf a reference is followed.
#[derive(Debug, Clone, Copy, PartialEq)]
enum RequiredBy {
    /// The mod being downloaded, directly or through other new mods.
    NewMod,
    /// A mod that is already installed, and nothing else so far.
    InstalledMod,
}

/// A project the walk is done with.
struct SettledDependency {
    required_by: RequiredBy,
    /// Requirements of the file picked for it; empty when it is installed.
    requires: Vec<DependencyReference>,
}

/// Breadth-first walk over required dependencies and their own requirements.
///
/// * Each project is settled once, so dependency cycles terminate. Version-only
///   references learn their project from `resolve`.
/// * A dependency already in `installed` (or picked earlier in this walk) is not
///   picked again, but the requirements of the *installed* version are still
///   walked: a missing dependency of an installed dependency is completed too.
///   When the installed version is unknown, its requirements are not guessed
///   from another version.
/// * A Modrinth project already installed is recognised before `resolve`, so
///   fully satisfied dependencies cost no version lookup.
/// * A requirement of the new mod that cannot be looked up, has no compatible
///   file (`resolve` returns `None`) or is left over at a limit is reported in
///   `unresolved`; the rest of the walk goes on. Below an installed mod the same
///   is only logged, and does not settle the project: when the new mod turns out
///   to need it too, it is looked up again.
pub(crate) async fn walk_required_dependencies<F, Fut>(
    roots: Vec<DependencyReference>,
    root_key: Option<String>,
    installed: &mut InstalledModIndex,
    mut resolve: F,
) -> ModDependencyResolution
where
    F: FnMut(DependencyReference) -> Fut,
    Fut: std::future::Future<Output = Result<Option<ResolvedDependencyNode>, String>>,
{
    use UnresolvedDependencyReason::{LimitReached, LookupFailed, NoCompatibleFile};

    let mut queue: VecDeque<(DependencyReference, RequiredBy)> =
        roots.into_iter().map(|root| (root, RequiredBy::NewMod)).collect();
    let mut settled: HashMap<String, SettledDependency> = HashMap::new();
    if let Some(key) = root_key {
        settled.insert(key, SettledDependency { required_by: RequiredBy::NewMod, requires: Vec::new() });
    }
    // Projects that are not settled but need no further lookup.
    let mut reported: HashSet<String> = HashSet::new();
    let mut skipped: HashSet<String> = HashSet::new();
    let mut resolution = ModDependencyResolution::default();
    let mut steps = 0;

    while resolution.dependencies.len() < MAX_AUTO_RESOLVED_DEPENDENCIES && steps < MAX_DEPENDENCY_WALK_STEPS {
        let Some((reference, required_by)) = queue.pop_front() else {
            break;
        };
        steps += 1;
        let key = reference.key();
        if let Some(key) = &key {
            if let Some(done) = settled.get_mut(key) {
                queue.extend(done.requirements_to_revisit(required_by));
                continue;
            }
            if reported.contains(key) || (required_by == RequiredBy::InstalledMod && skipped.contains(key)) {
                continue;
            }
            if let Some(found) = find_installed_project(installed, key) {
                println!("[ModDeps] 前置 {} 已安装（{}），继续检查它自己的前置", key, found.reason);
                queue.extend(
                    DependencyReference::installed_requires(&found)
                        .into_iter()
                        .map(|reference| (reference, RequiredBy::InstalledMod)),
                );
                settled.insert(key.clone(), SettledDependency { required_by, requires: Vec::new() });
                continue;
            }
        }

        let (reason, detail) = match resolve(reference.clone()).await {
            Ok(Some(node)) => {
                if let Some(done) = settled.get_mut(&node.key) {
                    queue.extend(done.requirements_to_revisit(required_by));
                    continue;
                }
                // Reached by its version after a failed lookup by project.
                resolution
                    .unresolved
                    .retain(|entry| format!("{}:{}", entry.platform, entry.project_id) != node.key);
                // The index lists what the download page knows before anything
                // is downloaded, hence the match on similar names.
                if let Some(found) = installed.find_similar(&node.identity) {
                    println!("[ModDeps] 跳过已安装的前置 {}: {}", node.dependency.project_name, found.reason);
                    queue.extend(
                        DependencyReference::installed_requires(&found)
                            .into_iter()
                            .map(|reference| (reference, RequiredBy::InstalledMod)),
                    );
                    if found.picked && required_by == RequiredBy::NewMod {
                        // The other platform's build of a mod picked above,
                        // perhaps only for an installed mod.
                        queue.extend(node.requires.into_iter().map(|reference| (reference, required_by)));
                    }
                    settled.insert(node.key, SettledDependency { required_by, requires: Vec::new() });
                    continue;
                }
                installed.record(&node.identity);
                queue.extend(node.requires.iter().cloned().map(|reference| (reference, required_by)));
                settled.insert(node.key, SettledDependency { required_by, requires: node.requires });
                resolution.dependencies.push(node.dependency);
                continue;
            }
            Ok(None) => (NoCompatibleFile, None),
            Err(error) => (LookupFailed, Some(error)),
        };
        let unresolved = reference.unresolved(reason, detail);
        eprintln!("[ModDeps] 未解决的前置 ({:?}): {:?}", required_by, unresolved);
        if required_by == RequiredBy::InstalledMod {
            skipped.extend(key);
        } else if reported.insert(key.unwrap_or_else(|| format!("version:{}", unresolved.project_id))) {
            resolution.unresolved.push(unresolved);
        }
    }

    // Whatever a limit left over, unless it needs no work anyway.
    for (reference, required_by) in queue {
        let key = reference.key();
        let done = key
            .as_ref()
            .map(|key| settled.contains_key(key) || find_installed_project(installed, key).is_some())
            .unwrap_or(false);
        if done {
            continue;
        }
        let unresolved = reference.unresolved(LimitReached, None);
        eprintln!("[ModDeps] 达到上限，未检查的前置 ({:?}): {:?}", required_by, unresolved);
        if required_by == RequiredBy::NewMod
            && reported.insert(key.unwrap_or_else(|| format!("version:{}", unresolved.project_id)))
        {
            resolution.unresolved.push(unresolved);
        }
    }

    resolution
}

impl SettledDependency {
    /// Requirements to walk again because the new mod needs this project too,
    /// which so far was only followed for an installed mod.
    fn requirements_to_revisit(&mut self, required_by: RequiredBy) -> Vec<(DependencyReference, RequiredBy)> {
        if required_by == RequiredBy::InstalledMod || self.required_by == RequiredBy::NewMod {
            return Vec::new();
        }
        self.required_by = RequiredBy::NewMod;
        self.requires
            .iter()
            .cloned()
            .map(|reference| (reference, RequiredBy::NewMod))
            .collect()
    }
}

/// The installed mod of a `modrinth:` project key.
fn find_installed_project(installed: &InstalledModIndex, key: &str) -> Option<InstalledMatch> {
    installed.find_exact(&ModCandidateIdentity {
        modrinth_project_id: Some(key.strip_prefix("modrinth:")?.to_string()),
        ..Default::default()
    })
}

async fn resolve_dependency_reference(
    reference: DependencyReference,
    mc_version: &str,
    mod_loader: &str,
) -> Result<Option<ResolvedDependencyNode>, String> {
    match reference {
        DependencyReference::Modrinth(dependency) => {
            let client = modrinth_client().await;
            resolve_modrinth_dependency_node(&client, dependency, mc_version, mod_loader).await
        }
        DependencyReference::CurseForge(project_id) => {
            let client = curseforge_client().await;
            resolve_curseforge_dependency_node(&client, project_id, mc_version, mod_loader).await
        }
    }
}

/// The selected instance as the download page passes it.
struct SelectedInstance {
    dir: Option<String>,
    mc_version: Option<String>,
    loader: Option<String>,
}

/// Walks the dependencies of the selected file with the real platform APIs.
/// `root` is the selected mod when its project key alone does not identify it.
async fn walk_download_dependencies(
    roots: Vec<DependencyReference>,
    root_key: Option<String>,
    root: Option<ModCandidateIdentity>,
    mc_version: String,
    mod_loader: String,
    instance: SelectedInstance,
) -> ModDependencyResolution {
    let download_dir = mod_download_dir(&mc_version, &mod_loader);
    let dirs = dependency_index_dirs(
        download_dir.clone(),
        instance.dir.as_deref(),
        instance.mc_version.as_deref(),
        instance.loader.as_deref(),
        &mc_version,
        &mod_loader,
    );
    let taken_names = download_dir.as_deref().map(lowercase_file_names).unwrap_or_default();
    let mut installed = load_installed_mod_index(dirs).await;
    if let Some(root) = root {
        installed.record(&root);
    }
    let mut resolution = walk_required_dependencies(roots, root_key, &mut installed, |reference| {
        let mc_version = mc_version.clone();
        let mod_loader = mod_loader.clone();
        async move { resolve_dependency_reference(reference, &mc_version, &mod_loader).await }
    })
    .await;
    report_file_name_conflicts(&mut resolution, &taken_names);
    if !resolution.unresolved.is_empty() {
        let modrinth = modrinth_client().await;
        let curseforge = curseforge_client().await;
        name_unresolved_dependencies(
            (&modrinth, MODRINTH_API_BASE),
            (&curseforge, CURSEFORGE_API_BASE),
            &mut resolution.unresolved,
        )
        .await;
    }
    resolution
}

fn lowercase_file_names(dir: &Path) -> HashSet<String> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_ascii_lowercase())
        .collect()
}

/// Moves dependencies whose file name was taken in the download directory when
/// it was indexed, or is taken by an earlier dependency of the same list, to the
/// unresolved ones. The downloader considers such a file downloaded, whatever it
/// contains, and the walk has already left out files known to be the same mod.
fn report_file_name_conflicts(resolution: &mut ModDependencyResolution, taken_names: &HashSet<String>) {
    let mut taken = taken_names.clone();
    let dependencies = std::mem::take(&mut resolution.dependencies);
    for dependency in dependencies {
        let file_name = extract_filename_from_url(&dependency.download_url);
        if taken.insert(file_name.to_ascii_lowercase()) {
            resolution.dependencies.push(dependency);
            continue;
        }
        let platform = if curseforge_host(&dependency.download_url) { "curseforge" } else { "modrinth" };
        resolution.unresolved.push(UnresolvedModDependency {
            platform: platform.to_string(),
            project_id: dependency.project_id,
            name: dependency.project_name,
            reason: UnresolvedDependencyReason::FileNameConflict,
            detail: Some(file_name),
        });
    }
}

/// Replaces the ids the walk knows unresolved dependencies by with project
/// names. Best effort: what cannot be looked up keeps its id.
async fn name_unresolved_dependencies(
    (modrinth, modrinth_base): (&reqwest::Client, &str),
    (curseforge, curseforge_base): (&reqwest::Client, &str),
    unresolved: &mut [UnresolvedModDependency],
) {
    let unnamed = |entry: &UnresolvedModDependency, platform: &str| {
        entry.platform == platform && entry.name == entry.project_id && !entry.project_id.is_empty()
    };
    let ids: Vec<String> = unresolved
        .iter()
        .filter(|entry| unnamed(entry, "modrinth"))
        .map(|entry| entry.project_id.clone())
        .collect();
    if !ids.is_empty() {
        let url = format!("{}/v2/projects?ids={}", modrinth_base, urlencoding(&serde_json::json!(ids).to_string()));
        if let Ok(projects) = get_modrinth_json(modrinth, &url).await {
            for project in projects.as_array().into_iter().flatten() {
                let (Some(id), Some(title)) = (json_string(project, "id"), json_string(project, "title")) else {
                    continue;
                };
                for entry in unresolved.iter_mut().filter(|entry| unnamed(entry, "modrinth") && entry.project_id == id) {
                    entry.name = title.clone();
                }
            }
        }
    }
    let ids: Vec<i64> = unresolved
        .iter()
        .filter(|entry| unnamed(entry, "curseforge"))
        .filter_map(|entry| entry.project_id.parse().ok())
        .collect();
    if !ids.is_empty() {
        let response = curseforge
            .post(format!("{}/v1/mods", curseforge_base))
            .timeout(std::time::Duration::from_secs(20))
            .json(&serde_json::json!({ "modIds": ids }))
            .send()
            .await;
        let projects = match response {
            Ok(response) => response.json::<serde_json::Value>().await.unwrap_or_default(),
            Err(_) => return,
        };
        for project in projects.get("data").and_then(|data| data.as_array()).into_iter().flatten() {
            let (Some(id), Some(name)) =
                (project.get("id").and_then(|id| id.as_i64()), json_string(project, "name"))
            else {
                continue;
            };
            let id = id.to_string();
            for entry in unresolved.iter_mut().filter(|entry| unnamed(entry, "curseforge") && entry.project_id == id) {
                entry.name = name.clone();
            }
        }
    }
}

/// The answer when the selected file itself cannot be found: nothing is known
/// about its dependencies, which is not the same as "none".
fn selected_file_not_found(platform: &str, project: &str, detail: Option<String>) -> ModDependencyResolution {
    ModDependencyResolution {
        dependencies: Vec::new(),
        unresolved: vec![UnresolvedModDependency {
            platform: platform.to_string(),
            project_id: project.to_string(),
            name: project.to_string(),
            reason: UnresolvedDependencyReason::SelectedFileNotFound,
            detail,
        }],
    }
}

async fn resolve_modrinth_dependency_node(
    client: &reqwest::Client,
    dependency: serde_json::Value,
    mc_version: &str,
    mod_loader: &str,
) -> Result<Option<ResolvedDependencyNode>, String> {
    let pinned_project = json_string(&dependency, "project_id");
    let pinned_version = json_string(&dependency, "version_id");
    let Some(version) = resolve_modrinth_dependency_version(
        client,
        pinned_project.as_deref(),
        pinned_version.as_deref(),
        mc_version,
        mod_loader,
    )
    .await?
    else {
        return Ok(None);
    };
    let Some(download_url) = primary_modrinth_file_url(&version) else {
        return Ok(None);
    };
    let Some(project_id) = json_string(&version, "project_id").or(pinned_project) else {
        return Ok(None);
    };
    let (project_slug, project_name) = get_modrinth_project_identity(client, &project_id).await;
    Ok(Some(ResolvedDependencyNode {
        key: format!("modrinth:{}", project_id),
        identity: ModCandidateIdentity {
            modrinth_project_id: Some(project_id.clone()),
            names: vec![project_slug.clone()],
            sha1: modrinth_runtime_sha1(&version).into_iter().collect(),
        },
        requires: required_modrinth_dependencies(&version)
            .into_iter()
            .map(DependencyReference::Modrinth)
            .collect(),
        dependency: ResolvedModDependency {
            project_id,
            project_slug,
            project_name,
            download_url,
        },
    }))
}

/// Resolve the selected Modrinth file's transitive `required` dependencies.
///
/// Dependencies already present in the download directory for this Minecraft
/// version and loader, or in the selected instance (`instance_dir`, used only
/// when its version and loader match the download), are left out; the
/// requirements of their installed versions are still checked. What could not be
/// completed is listed in `unresolved`.
#[allow(dependency_on_unit_never_type_fallback)]
#[tauri::command]
pub async fn get_modrinth_required_dependencies(
    project_slug: String,
    mc_version: String,
    mod_loader: String,
    download_url: String,
    instance_dir: Option<String>,
    instance_mc_version: Option<String>,
    instance_loader: Option<String>,
) -> Result<ModDependencyResolution, String> {
    let project_slug = project_slug.trim();
    if project_slug.is_empty() || download_url.trim().is_empty() {
        return Ok(ModDependencyResolution::default());
    }

    let client = modrinth_client().await;
    let root_versions_url = format!(
        "{}/v2/project/{}/version",
        MODRINTH_API_BASE,
        urlencoding(project_slug),
    );
    let root_versions = get_modrinth_json(&client, &root_versions_url).await?;
    let Some(root_version) = root_versions.as_array().and_then(|versions| {
        versions.iter().find(|version| {
            version
                .get("files")
                .and_then(|files| files.as_array())
                .map(|files| {
                    files.iter().any(|file| {
                        file.get("url").and_then(|url| url.as_str()) == Some(download_url.as_str())
                    })
                })
                .unwrap_or(false)
        })
    }) else {
        return Ok(selected_file_not_found("modrinth", project_slug, None));
    };

    let resolution = walk_download_dependencies(
        required_modrinth_dependencies(root_version)
            .into_iter()
            .map(DependencyReference::Modrinth)
            .collect(),
        json_string(root_version, "project_id").map(|id| format!("modrinth:{}", id)),
        None,
        mc_version,
        mod_loader,
        SelectedInstance { dir: instance_dir, mc_version: instance_mc_version, loader: instance_loader },
    )
    .await;
    Ok(resolution)
}

pub(crate) fn curseforge_file_download_url(file: &serde_json::Value) -> Option<String> {
    if let Some(url) = json_string(file, "downloadUrl").filter(|url| !url.is_empty()) {
        return Some(url);
    }

    let file_id = file.get("id")?.as_i64()?;
    let file_name = json_string(file, "fileName")?;
    let first4 = file_id / 1000;
    let last3 = file_id % 1000;
    Some(format!(
        "https://edge.forgecdn.net/files/{}/{:03}/{}",
        first4,
        last3,
        urlencoding(&file_name),
    ))
}

fn curseforge_required_dependency_ids(file: &serde_json::Value) -> Vec<i64> {
    file.get("dependencies")
        .and_then(|dependencies| dependencies.as_array())
        .map(|dependencies| {
            dependencies
                .iter()
                // CurseForge FileRelationType::RequiredDependency is 3.
                .filter(|dependency| dependency.get("relationType").and_then(|kind| kind.as_i64()) == Some(3))
                .filter_map(|dependency| dependency.get("modId").and_then(|id| id.as_i64()))
                .collect()
        })
        .unwrap_or_default()
}

/// SHA-1 hashes of a CurseForge file (`HashAlgo::Sha1` is 1), lower-cased.
pub(crate) fn curseforge_file_sha1s(file: &serde_json::Value) -> Vec<String> {
    file.get("hashes")
        .and_then(|hashes| hashes.as_array())
        .map(|hashes| {
            hashes
                .iter()
                .filter(|hash| hash.get("algo").and_then(|algo| algo.as_i64()) == Some(1))
                .filter_map(|hash| hash.get("value").and_then(|value| value.as_str()))
                .map(str::to_ascii_lowercase)
                .collect()
        })
        .unwrap_or_default()
}

/// How well a CurseForge file fits the instance, like `modrinth_loader_rank`:
/// `None` unless the file lists the exact Minecraft version and fits the loader.
/// Files without a loader tag are legacy (mostly pre-1.14 Forge) or
/// loader-agnostic libraries and fit any loader at the best rank; with an
/// unknown loader only those fit. A Quilt instance takes Fabric-tagged files at
/// a lower rank.
fn curseforge_loader_rank(
    file: &serde_json::Value,
    mc_version: &str,
    mod_loader: &str,
) -> Option<usize> {
    let game_versions = file.get("gameVersions").and_then(|versions| versions.as_array())?;
    let mc_version = mc_version.trim();
    if mc_version.is_empty() || !game_versions.iter().any(|version| version.as_str() == Some(mc_version)) {
        return None;
    }

    let tagged_loaders: Vec<String> = game_versions
        .iter()
        .filter_map(|version| version.as_str())
        .map(|version| version.to_ascii_lowercase())
        .filter(|version| KNOWN_MOD_LOADERS.contains(&version.as_str()))
        .collect();
    if tagged_loaders.is_empty() {
        return Some(0);
    }
    let tagged: Vec<&str> = tagged_loaders.iter().map(String::as_str).collect();
    loader_preference(&accepted_mod_loaders(mod_loader), &tagged)
}

/// Chooses the CurseForge file for a dependency among files compatible with the
/// Minecraft version and loader, ordered by `compare_dependency_candidates`
/// (`releaseType` 1 release, 2 beta, 3 alpha; `fileDate`); the higher file id
/// breaks remaining ties. Server packs and unavailable files are never picked.
pub(crate) fn select_curseforge_compatible_file(
    files: &[serde_json::Value],
    mc_version: &str,
    mod_loader: &str,
) -> Option<serde_json::Value> {
    let id = |file: &serde_json::Value| file.get("id").and_then(|id| id.as_i64()).unwrap_or(0);
    files
        .iter()
        .filter(|file| {
            !file.get("isServerPack").and_then(|flag| flag.as_bool()).unwrap_or(false)
                && file.get("isAvailable").and_then(|flag| flag.as_bool()).unwrap_or(true)
                && curseforge_file_download_url(file).is_some()
        })
        .filter_map(|file| {
            let release_type = file
                .get("releaseType")
                .and_then(|kind| kind.as_i64())
                .filter(|kind| (1..=3).contains(kind))?;
            let rank = DependencyCandidateRank {
                channel: (release_type - 1) as u8,
                loader: curseforge_loader_rank(file, mc_version, mod_loader)?,
                published: file.get("fileDate").and_then(|date| date.as_str()).unwrap_or(""),
            };
            Some((rank, file))
        })
        .min_by(|(left, left_file), (right, right_file)| {
            compare_dependency_candidates(left, right).then_with(|| id(right_file).cmp(&id(left_file)))
        })
        .map(|(_, file)| file.clone())
}

async fn get_curseforge_json(
    client: &reqwest::Client,
    url: &str,
) -> Result<serde_json::Value, String> {
    let response = get_with_retry(client, url, Some(RetryConfig {
        max_retries: 2,
        initial_delay_ms: 400,
        max_delay_ms: 1600,
    }))
    .await?;
    if !response.status().is_success() {
        return Err(format!("CurseForge API returned {} for {}", response.status(), url));
    }
    response
        .json::<serde_json::Value>()
        .await
        .map_err(|error| format!("Failed to parse CurseForge response: {}", error))
}

/// Files of a CurseForge project, newest first. With `mc_version` the list is
/// filtered server-side, so older Minecraft versions are not cut off by paging.
pub(crate) async fn get_curseforge_files(
    client: &reqwest::Client,
    project_id: i64,
    mc_version: Option<&str>,
) -> Result<Vec<serde_json::Value>, String> {
    get_curseforge_files_at(client, CURSEFORGE_API_BASE, project_id, mc_version).await
}

async fn get_curseforge_files_at(
    client: &reqwest::Client,
    api_base: &str,
    project_id: i64,
    mc_version: Option<&str>,
) -> Result<Vec<serde_json::Value>, String> {
    let game_version_filter = mc_version
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .map(|version| format!("&gameVersion={}", urlencoding(version)))
        .unwrap_or_default();
    let mut files = Vec::new();
    for page in 0..CURSEFORGE_MAX_FILE_PAGES {
        let url = format!(
            "{}/v1/mods/{}/files?pageSize={}&index={}{}",
            api_base,
            project_id,
            CURSEFORGE_FILES_PAGE_SIZE,
            page * CURSEFORGE_FILES_PAGE_SIZE,
            game_version_filter,
        );
        let response = get_curseforge_json(client, &url).await?;
        let page_files = response
            .get("data")
            .and_then(|files| files.as_array())
            .cloned()
            .unwrap_or_default();
        let page_len = page_files.len();
        files.extend(page_files);
        let total = response
            .get("pagination")
            .and_then(|pagination| pagination.get("totalCount"))
            .and_then(|total| total.as_u64())
            .map(|total| total as usize);
        if page_len < CURSEFORGE_FILES_PAGE_SIZE || total.map(|total| files.len() >= total).unwrap_or(false) {
            break;
        }
    }
    Ok(files)
}

async fn get_curseforge_project_by_slug(
    client: &reqwest::Client,
    slug: &str,
) -> Result<serde_json::Value, String> {
    let url = format!(
        "https://api.curseforge.com/v1/mods/search?gameId=432&searchFilter={}",
        urlencoding(slug),
    );
    let response = get_curseforge_json(client, &url).await?;
    response
        .get("data")
        .and_then(|projects| projects.as_array())
        .and_then(|projects| {
            projects.iter().find(|project| {
                project.get("slug").and_then(|project_slug| project_slug.as_str())
                    .map(|project_slug| project_slug.eq_ignore_ascii_case(slug))
                    .unwrap_or(false)
            })
        })
        .cloned()
        .ok_or_else(|| format!("Project not found on CurseForge: {}", slug))
}

pub(crate) async fn get_curseforge_project_identity(
    client: &reqwest::Client,
    project_id: i64,
) -> (String, String) {
    let fallback = project_id.to_string();
    let url = format!("https://api.curseforge.com/v1/mods/{}", project_id);
    let Ok(response) = get_curseforge_json(client, &url).await else {
        return (fallback.clone(), fallback);
    };
    let project = response.get("data").unwrap_or(&response);
    let slug = json_string(project, "slug").unwrap_or_else(|| fallback.clone());
    let name = json_string(project, "name").unwrap_or_else(|| slug.clone());
    (slug, name)
}

async fn resolve_curseforge_dependency_node(
    client: &reqwest::Client,
    project_id: i64,
    mc_version: &str,
    mod_loader: &str,
) -> Result<Option<ResolvedDependencyNode>, String> {
    let files = get_curseforge_files(client, project_id, Some(mc_version)).await?;
    let Some(file) = select_curseforge_compatible_file(&files, mc_version, mod_loader) else {
        return Ok(None);
    };
    let Some(download_url) = curseforge_file_download_url(&file) else {
        return Ok(None);
    };
    let (project_slug, project_name) = get_curseforge_project_identity(client, project_id).await;
    Ok(Some(ResolvedDependencyNode {
        key: format!("curseforge:{}", project_id),
        identity: ModCandidateIdentity {
            modrinth_project_id: None,
            names: vec![project_slug.clone()],
            sha1: curseforge_file_sha1s(&file),
        },
        requires: curseforge_required_dependency_ids(&file)
            .into_iter()
            .map(DependencyReference::CurseForge)
            .collect(),
        dependency: ResolvedModDependency {
            project_id: project_id.to_string(),
            project_slug,
            project_name,
            download_url,
        },
    }))
}

/// Whether a download link points to the CurseForge CDN.
fn curseforge_host(link: &str) -> bool {
    url::Url::parse(link.trim())
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_ascii_lowercase))
        .map(|host| host == "forgecdn.net" || host.ends_with(".forgecdn.net"))
        .unwrap_or(false)
}

/// File id and file name of a CurseForge CDN link. The two path segments are
/// `id / 1000` and `id % 1000`, not padded: `https://edge.forgecdn.net/files/4466/12/x.jar`
/// (also `mediafilez.forgecdn.net`) is file 4466012.
fn parse_curseforge_cdn_link(link: &str) -> Option<(i64, String)> {
    if !curseforge_host(link) {
        return None;
    }
    let parsed = url::Url::parse(link.trim()).ok()?;
    let mut segments = parsed.path_segments()?;
    if segments.next()? != "files" {
        return None;
    }
    let thousands: i64 = segments.next()?.parse().ok()?;
    let rest: i64 = segments.next()?.parse().ok()?;
    let file_name = segments.next()?;
    if file_name.is_empty() || segments.next().is_some() || !(0..1000).contains(&rest) || thousands < 0 {
        return None;
    }
    let file_name = urlencoding::decode(file_name).ok()?.into_owned();
    Some((thousands.checked_mul(1000)?.checked_add(rest)?, file_name))
}

/// Whether `link` is the download link of `file`: the same URL, or the same
/// file id and name on another CDN host.
fn is_curseforge_file_link(file: &serde_json::Value, link: &str) -> bool {
    let Some(download_url) = curseforge_file_download_url(file) else {
        return false;
    };
    download_url == link
        || matches!(
            (parse_curseforge_cdn_link(&download_url), parse_curseforge_cdn_link(link)),
            (Some(left), Some(right)) if left == right
        )
}

/// The CurseForge file behind a CDN link, fetched by the id in the link
/// (`GET /v1/mods/{modId}/files/{fileId}`) and checked against the link.
/// `Ok(None)` when the link carries no file id.
async fn get_curseforge_file_by_link_at(
    client: &reqwest::Client,
    api_base: &str,
    project_id: i64,
    link: &str,
) -> Result<Option<serde_json::Value>, String> {
    let Some((file_id, _)) = parse_curseforge_cdn_link(link) else {
        return Ok(None);
    };
    let url = format!("{}/v1/mods/{}/files/{}", api_base, project_id, file_id);
    let response = get_curseforge_json(client, &url).await?;
    let file = response.get("data").cloned().unwrap_or_default();
    if !is_curseforge_file_link(&file, link) {
        return Err(format!("CurseForge 返回的文件 {} 与所选下载链接不一致", file_id));
    }
    Ok(Some(file))
}

/// The CurseForge file the user selected: fetched by the file id in its CDN
/// link, or else searched for in the project's file list. `Ok(Err(detail))` when
/// it is in neither.
async fn find_selected_curseforge_file(
    client: &reqwest::Client,
    api_base: &str,
    project_id: i64,
    download_url: &str,
    mc_version: &str,
) -> Result<Result<serde_json::Value, Option<String>>, String> {
    let lookup_error = match get_curseforge_file_by_link_at(client, api_base, project_id, download_url).await {
        Ok(Some(file)) => return Ok(Ok(file)),
        Ok(None) => None,
        Err(error) => Some(error),
    };
    for mc_filter in [Some(mc_version), None] {
        let files = get_curseforge_files_at(client, api_base, project_id, mc_filter).await?;
        if let Some(file) = files.into_iter().find(|file| is_curseforge_file_link(file, download_url)) {
            return Ok(Ok(file));
        }
    }
    Ok(Err(lookup_error))
}

/// Resolve the selected CurseForge file's transitive required dependencies.
/// CurseForge identifies required files by project rather than file ID, so the
/// best compatible file (release first) is selected for each dependency
/// project. Dependencies already present in the download directory for this
/// Minecraft version and loader, or in the matching selected instance, are left
/// out. What could not be completed is listed in `unresolved`.
#[allow(dependency_on_unit_never_type_fallback)]
#[tauri::command]
pub async fn get_curseforge_required_dependencies(
    project_slug: String,
    mc_version: String,
    mod_loader: String,
    download_url: String,
    instance_dir: Option<String>,
    instance_mc_version: Option<String>,
    instance_loader: Option<String>,
) -> Result<ModDependencyResolution, String> {
    let project_slug = project_slug.trim();
    let download_url = download_url.trim();
    if project_slug.is_empty() || download_url.is_empty() {
        return Ok(ModDependencyResolution::default());
    }

    let client = curseforge_client().await;
    let root_project = get_curseforge_project_by_slug(&client, project_slug).await?;
    let root_project_id = root_project
        .get("id")
        .and_then(|id| id.as_i64())
        .ok_or_else(|| format!("CurseForge project {} has no ID", project_slug))?;
    let selected =
        find_selected_curseforge_file(&client, CURSEFORGE_API_BASE, root_project_id, download_url, &mc_version).await?;
    let root_file = match selected {
        Ok(file) => file,
        Err(detail) => return Ok(selected_file_not_found("curseforge", project_slug, detail)),
    };

    // Requirements of installed mods are Modrinth references: one that leads
    // back to the mod being downloaded must not fetch it a second time.
    let root = ModCandidateIdentity {
        names: vec![project_slug.to_string()],
        sha1: curseforge_file_sha1s(&root_file),
        ..Default::default()
    };
    let resolution = walk_download_dependencies(
        curseforge_required_dependency_ids(&root_file)
            .into_iter()
            .map(DependencyReference::CurseForge)
            .collect(),
        Some(format!("curseforge:{}", root_project_id)),
        Some(root),
        mc_version,
        mod_loader,
        SelectedInstance { dir: instance_dir, mc_version: instance_mc_version, loader: instance_loader },
    )
    .await;
    Ok(resolution)
}

async fn get_mod_files(mod_id: &str) -> Result<HashMap<String, Vec<(Vec<String>, String)>>, Box<dyn std::error::Error>> {
    let client = curseforge_client().await;
    let class_ids = curseforge_class_ids::all();
    let mut search_urls: Vec<String> = Vec::with_capacity(class_ids.len() + 2);
    search_urls.push(format!(
        "https://api.curseforge.com/v1/mods/search?gameId=432&searchFilter={}",
        mod_id
    ));
    for cid in &class_ids {
        search_urls.push(format!(
            "https://api.curseforge.com/v1/mods/search?gameId=432&classId={}&searchFilter={}",
            cid, mod_id
        ));
    }
    search_urls.push(format!(
        "https://api.curseforge.com/v1/mods/search?gameId=432&classId=6&searchFilter={}",
        mod_id
    ));
    let mod_id_owned = mod_id.to_string();
    let retry_cfg = RetryConfig {
        max_retries: 3,
        initial_delay_ms: 600,
        max_delay_ms: 3000,
    };
    let semaphore = global_semaphore().await;
    let search_futures = search_urls.into_iter().map(|url| {
        let client = Arc::clone(&client);
        let mod_id = mod_id_owned.clone();
        let sem = Arc::clone(&semaphore);
        async move {
            let _permit = sem
                .acquire()
                .await
                .map_err(|e| format!("信号量获取失败: {}", e))?;
            match get_with_retry(&client, &url, Some(retry_cfg)).await {
                Ok(response) => {
                    if !response.status().is_success() {
                        return Err(format!(
                            "CurseForge API 返回错误状态: {}",
                            response.status()
                        ));
                    }
                    let text = response
                        .text()
                        .await
                        .map_err(|e| format!("读取响应失败: {}", e))?;
                    let json: serde_json::Value = serde_json::from_str(&text)
                        .map_err(|e| format!("解析 JSON 失败: {}", e))?;
                    Ok::<Option<(i64, bool)>, String>(
                        json.get("data")
                            .and_then(|d| d.as_array())
                            .and_then(|data| {
                                let exact = data.iter().find(|item| {
                                    item.get("slug")
                                        .and_then(|s| s.as_str())
                                        .map(|s| s.eq_ignore_ascii_case(&mod_id))
                                        .unwrap_or(false)
                                });
                                let chosen = exact.or_else(|| data.first());
                                chosen
                                    .and_then(|item| item.get("id").and_then(|i| i.as_i64()))
                                    .map(|id| (id, exact.is_some()))
                            }),
                    )
                }
                Err(e) => Err(format!(
                    "CurseForge API request failed (retried 3 times): {}",
                    e
                )),
            }
        }
    });
    let search_results: Vec<Result<Option<(i64, bool)>, String>> = join_all(search_futures).await;
    let mut cur_mod_id: Option<i64> = None;
    let mut last_error: Option<String> = None;
    for result in search_results {
        match result {
            Ok(Some((id, is_exact))) => {
                if is_exact {
                    cur_mod_id = Some(id);
                    break;
                }
                cur_mod_id = Some(id);
            }
            Ok(None) => {}
            Err(e) => {
                last_error = Some(e);
            }
        }
    }
    let cur_mod_id = match cur_mod_id {
        Some(id) => id,
        None => {
            return Err(last_error
                .unwrap_or_else(|| format!("CurseForge 上未找到项目: {}", mod_id))
                .into());
        }
    };
    let files_url = format!("https://api.curseforge.com/v1/mods/{}/files", cur_mod_id);
    let files_response = get_with_retry(&client, &files_url, Some(retry_cfg))
        .await
        .map_err(|e| format!("Mod files request failed (retried 3 times): {}", e))?;
    if !files_response.status().is_success() {
        return Err(format!(
            "Files API returned error status: {}",
            files_response.status()
        )
        .into());
    }
    let files_text = files_response
        .text()
        .await
        .map_err(|e| format!("Failed to read files response: {}", e))?;
    let files_json: serde_json::Value = serde_json::from_str(&files_text)
        .map_err(|e| format!("Failed to parse files JSON: {}", e))?;
    let mut version_map: HashMap<String, Vec<(Vec<String>, String)>> = HashMap::new();
    fn is_mc_version_like(s: &str) -> bool {
        if s.is_empty() {
            return false;
        }
        let trimmed = s.trim_end_matches(|c: char| c == 'x' || c == 'X' || c == '.');
        if trimmed.is_empty() {
            return false;
        }
        let mut dot_count = 0;
        for c in trimmed.chars() {
            if c == '.' {
                dot_count += 1;
            } else if !c.is_ascii_digit() {
                return false;
            }
        }
        dot_count >= 1 && dot_count <= 3
    }
    if let Some(files_data) = files_json.get("data").and_then(|d| d.as_array()) {
        for file in files_data {
            let download_url_opt = file
                .get("downloadUrl")
                .and_then(|u| u.as_str())
                .map(|s| s.to_string());
            let download_url = match download_url_opt {
                Some(url) if !url.is_empty() => url,
                _ => {
                    let file_id = match file.get("id").and_then(|i| i.as_i64()) {
                        Some(id) => id,
                        None => continue,
                    };
                    let file_name = match file.get("fileName").and_then(|n| n.as_str()) {
                        Some(n) => n.to_string(),
                        None => continue,
                    };
                    let id_str = file_id.to_string();
                    let (prefix, suffix) = if id_str.len() > 4 {
                        (&id_str[..4], &id_str[4..])
                    } else {
                        (&id_str[..], "")
                    };
                    let suffix_clean = suffix.trim_start_matches('0');
                    let suffix_final = if suffix_clean.is_empty() {
                        "0"
                    } else {
                        suffix_clean
                    };
                    format!(
                        "https://edge.forgecdn.net/files/{}/{}/{}",
                        prefix,
                        suffix_final,
                        urlencoding(&file_name)
                    )
                }
            };
            if let Some(game_versions) = file.get("gameVersions").and_then(|v| v.as_array()) {
                let mut mc_versions: Vec<String> = Vec::new();
                let mut other_versions: Vec<String> = Vec::new();
                for version in game_versions {
                    if let Some(v_str) = version.as_str() {
                        if is_mc_version_like(v_str) {
                            mc_versions.push(v_str.to_string());
                        } else {
                            other_versions.push(v_str.to_string());
                        }
                    }
                }
                if !mc_versions.is_empty() {
                    let release_type =
                        if let Some(rt) = file.get("releaseType").and_then(|r| r.as_i64()) {
                            match rt {
                                1 => "release",
                                2 => "beta",
                                _ => continue,
                            }
                        } else {
                            continue;
                        };
                    let mut versions_with_type = other_versions;
                    versions_with_type.push(release_type.to_string());
                    for mc_ver in &mc_versions {
                        version_map
                            .entry(mc_ver.clone())
                            .or_insert_with(Vec::new)
                            .push((versions_with_type.clone(), download_url.to_string()));
                    }
                }
            }
        }
    }
    if version_map.is_empty() {
        return Err(String::from("No valid files found matching Minecraft version").into());
    }
    Ok(version_map)
}
#[derive(Debug, Serialize, Clone)]
struct ModDownloadProgressPayload {
    task_id: u64,
    percent: f64,
}
#[derive(Debug, Serialize, Clone)]
struct ModDownloadFinishedPayload {
    task_id: u64,
    success: bool,
    error: Option<String>,
}
static MOD_TASK_COUNTER: AtomicU64 = AtomicU64::new(1000);
struct ModActiveTaskInfo {
    cancel: Arc<std::sync::atomic::AtomicBool>,
    _download_url: String,
    _file_name: String,
}
fn mod_active_tasks() -> &'static Mutex<std::collections::HashMap<u64, ModActiveTaskInfo>> {
    use std::collections::HashMap;
    static TASKS: std::sync::OnceLock<Mutex<HashMap<u64, ModActiveTaskInfo>>> =
        std::sync::OnceLock::new();
    TASKS.get_or_init(|| Mutex::new(HashMap::new()))
}
fn get_resource_download_dir(
    resource_kind: &str,
    mc_version: &str,
    mod_loader: &str,
) -> Result<PathBuf, String> {
    use crate::handler::cache_paths::{
        get_cache_dir_for_version, get_mod_cache_dir, parse_mod_loader, parse_resource_kind,
        CacheResourceKind, ModLoaderKind,
    };
    let kind = parse_resource_kind(resource_kind).unwrap_or(CacheResourceKind::Mod);
    if kind == CacheResourceKind::Mod {
        let loader = parse_mod_loader(mod_loader).unwrap_or(ModLoaderKind::Vanilla);
        get_mod_cache_dir(mc_version, loader)
    } else {
        get_cache_dir_for_version(kind, mc_version)
    }
}
fn extract_filename_from_url(url: &str) -> String {
    let cleaned = url.split('?').next().unwrap_or(url);
    let path = PathBuf::from(cleaned);
    let raw_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| {
            format!(
                "mod-{}.jar",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs()
            )
        });
    percent_decode(&raw_name)
}
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut result: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                result.push((h << 4) | l);
                i += 3;
                continue;
            }
        }
        if bytes[i] == b'+' {
            result.push(b' ');
        } else {
            result.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8(result).unwrap_or_else(|_| s.to_string())
}
fn urlencoding(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut result = String::with_capacity(bytes.len());
    for &b in bytes {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                result.push(b as char);
            }
            b' ' => result.push_str("%20"),
            _ => {
                result.push_str(&format!("%{:02x}", b));
            }
        }
    }
    result
}
fn hex(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}
fn extract_world_archive(zip_path: &Path, target_dir: &Path) -> Result<PathBuf, String> {
    let file_name = zip_path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| format!("无效的文件名: {}", zip_path.display()))?
        .to_string();
    let ext_zip = ".zip";
    let ext_zip_upper = ".ZIP";
    let ext_mcworld = ".mcworld";
    let ext_mcworld_upper = ".MCWORLD";
    let ext_rar = ".rar";
    let ext_rar_upper = ".RAR";
    let ext_7z = ".7z";
    let ext_7z_upper = ".7Z";
    let dir_name = file_name
        .replace(ext_zip, "")
        .replace(ext_zip_upper, "")
        .replace(ext_mcworld, "")
        .replace(ext_mcworld_upper, "")
        .replace(ext_rar, "")
        .replace(ext_rar_upper, "")
        .replace(ext_7z, "")
        .replace(ext_7z_upper, "");
    let extract_dir = target_dir.join(&dir_name);
    if extract_dir.exists() {
        let _ = fs::remove_dir_all(&extract_dir);
    }
    fs::create_dir_all(&extract_dir)
        .map_err(|e| format!("创建解压目录失败 {}: {}", extract_dir.display(), e))?;
    let file =
        File::open(zip_path).map_err(|e| format!("打开压缩包 {}: {}", zip_path.display(), e))?;
    let reader = BufReader::new(file);
    let mut archive =
        ZipArchive::new(reader).map_err(|e| format!("解析压缩包 {}: {}", zip_path.display(), e))?;
    for i in 0..archive.len() {
        let mut file = archive
            .by_index(i)
            .map_err(|e| format!("读取压缩包内文件[{}]: {}", i, e))?;
        let outpath = match file.enclosed_name() {
            Some(path) => path.to_owned(),
            None => continue,
        };
        if outpath.components().any(|c| match c {
            std::path::Component::ParentDir => true,
            _ => false,
        }) {
            continue;
        }
        let entry_path = extract_dir.join(&outpath);
        if file.is_dir() {
            fs::create_dir_all(&entry_path)
                .map_err(|e| format!("创建目录 {}: {}", entry_path.display(), e))?;
        } else {
            if let Some(parent) = entry_path.parent() {
                if !parent.exists() {
                    fs::create_dir_all(parent)
                        .map_err(|e| format!("创建父目录 {}: {}", parent.display(), e))?;
                }
            }
            let mut outfile = File::create(&entry_path)
                .map_err(|e| format!("创建文件 {}: {}", entry_path.display(), e))?;
            std::io::copy(&mut file, &mut outfile)
                .map_err(|e| format!("写入文件 {}: {}", entry_path.display(), e))?;
        }
    }
    if let Ok(entries) = fs::read_dir(&extract_dir) {
        let top_level: Vec<PathBuf> = entries.filter_map(|e| e.ok()).map(|e| e.path()).collect();
        if top_level.len() == 1 {
            let only_dir = &top_level[0];
            if only_dir.is_dir() {
                if let Ok(sub_entries) = fs::read_dir(only_dir) {
                    for entry in sub_entries.filter_map(|e| e.ok()) {
                        let src = entry.path();
                        let dst = extract_dir.join(entry.file_name());
                        let _ = fs::rename(&src, &dst);
                    }
                    let _ = fs::remove_dir(only_dir);
                }
            }
        }
    }
    Ok(extract_dir)
}
#[tauri::command]
#[allow(unused_variables)]
pub async fn download_resource_file(
    app: AppHandle,
    resourceKind: String,
    resourceSlug: String,
    resourceName: String,
    mcVersion: String,
    modLoader: String,
    downloadUrl: String,
) -> Result<u64, String> {
    let task_id = MOD_TASK_COUNTER.fetch_add(1, Ordering::SeqCst);
    let save_dir = get_resource_download_dir(&resourceKind, &mcVersion, &modLoader)?;
    let file_name = extract_filename_from_url(&downloadUrl);
    let save_dir_clone = save_dir.clone();
    let file_name_clone = file_name.clone();
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let mut tasks = mod_active_tasks().lock().unwrap();
        tasks.insert(
            task_id,
            ModActiveTaskInfo {
                cancel: cancel.clone(),
                _download_url: downloadUrl.clone(),
                _file_name: file_name.clone(),
            },
        );
    }
    let event_name = "mod-download-progress";
    // NOTE: 不要在这里立刻发 0% 事件！
    // 对于已存在且校验通过的文件，modular_download 内部会直接推送 100% 进度，
    // 如果这里先推送 0%，用户会看到进度条闪一下 0% 再跳到完成，体验不好。
    // 真正下载时，modular_download 的 try_download_to_temp 会从 0% 开始主动推送进度。
    let task = crate::downloader::modular_download::DownloadTask {
        file_name,
        target_dir: save_dir,
        urls: vec![downloadUrl.clone()],
        sha1: None, 
    };
    let app_clone = app.clone();
    let task_id_clone = task_id;
    let (progress_tx, mut progress_rx) = tokio::sync::mpsc::channel::<(u64, u64)>(32);
    tokio::spawn(async move {
        let app2 = app_clone.clone();
        let tid = task_id_clone;
        let progress_forward = tokio::spawn(async move {
            while let Some((downloaded, total)) = progress_rx.recv().await {
                let percent = if total > 0 {
                    (downloaded as f64 / total as f64) * 100.0
                } else {
                    downloaded as f64 / 1_000_000.0
                };
                let progress_event = "mod-download-progress";
                let _ = app2.emit(
                    progress_event,
                    ModDownloadProgressPayload {
                        task_id: tid,
                        percent,
                    },
                );
            }
        });
        let result = crate::downloader::modular_download::download_file(
            &task,
            Some(progress_tx),
            Some(cancel.clone()),
        )
        .await;
        let _ = progress_forward.await;
        match result {
            crate::downloader::modular_download::SingleDownloadResult::Success { size, .. } => {
                let kind_lower = resourceKind.to_ascii_lowercase();
                if kind_lower == "world" || kind_lower == "worlds" {
                    let zip_path = save_dir_clone.join(&file_name_clone);
                    match extract_world_archive(&zip_path, &save_dir_clone) {
                        Ok(extract_dir) => {
                            println!("[world] 存档解压完成: {}", extract_dir.display());
                            let _ = fs::remove_file(&zip_path);
                        }
                        Err(e) => {
                            eprintln!("[world] 存档解压失败: {}", e);
                        }
                    }
                }
                let finished_event = "mod-download-finished";
                let _ = app_clone.emit(
                    finished_event,
                    ModDownloadFinishedPayload {
                        task_id: task_id_clone,
                        success: true,
                        error: None,
                    },
                );
                let _ = size;
            }
            crate::downloader::modular_download::SingleDownloadResult::Failed { error, .. } => {
                let finished_event2 = "mod-download-finished";
                let _ = app_clone.emit(
                    finished_event2,
                    ModDownloadFinishedPayload {
                        task_id: task_id_clone,
                        success: false,
                        error: Some(error),
                    },
                );
            }
        }
    });
    Ok(task_id)
}
#[tauri::command]
pub async fn download_mod_file(
    app: AppHandle,
    modSlug: String,
    modName: String,
    mcVersion: String,
    modLoader: String,
    downloadUrl: String,
) -> Result<u64, String> {
    download_resource_file(
        app,
        "mod".to_string(),
        modSlug,
        modName,
        mcVersion,
        modLoader,
        downloadUrl,
    )
    .await
}
#[tauri::command]
pub fn cancel_mod_download(taskId: u64) -> Result<(), String> {
    let tasks = mod_active_tasks().lock().unwrap();
    if let Some(task) = tasks.get(&taskId) {
        task.cancel.store(true, Ordering::SeqCst);
        return Ok(());
    }
    Err("任务不存在".to_string())
}
#[tauri::command]
pub async fn search_curseforge_projects(
    query: String,
    category: String,
    page_size: Option<u32>,
) -> Result<String, String> {
    let client = curseforge_client().await;
    let semaphore = global_semaphore().await;
    let retry_cfg = RetryConfig {
        max_retries: 3,
        initial_delay_ms: 500,
        max_delay_ms: 3000,
    };
    let ps = page_size.unwrap_or(50);
    let is_mod_category = category == "mod" || category == "mods";
    let encoded_query = urlencoding(&query);
    let mut search_urls: Vec<String> = Vec::new();
    if is_mod_category {
        search_urls.push(format!(
            "https://api.curseforge.com/v1/mods/search?gameId=432&classId=6&searchFilter={}&pageSize={}",
            encoded_query, ps
        ));
    } else {
        let candidate_ids = curseforge_class_ids::candidates_for_type(&category);
        for cid in &candidate_ids {
            search_urls.push(format!(
                "https://api.curseforge.com/v1/mods/search?gameId=432&classId={}&searchFilter={}&pageSize={}",
                cid, encoded_query, ps
            ));
        }
        search_urls.push(format!(
            "https://api.curseforge.com/v1/mods/search?gameId=432&searchFilter={}&pageSize={}",
            encoded_query, ps
        ));
    }
    let search_futures = search_urls.into_iter().map(|url| {
        let client = Arc::clone(&client);
        let sem = Arc::clone(&semaphore);
        async move {
            let _permit = sem
                .acquire()
                .await
                .map_err(|e| format!("信号量获取失败: {}", e))?;
            match get_with_retry(&client, &url, Some(retry_cfg)).await {
                Ok(response) => {
                    if !response.status().is_success() {
                        return Err(format!(
                            "CurseForge API 返回错误状态: {}",
                            response.status()
                        ));
                    }
                    let text = response
                        .text()
                        .await
                        .map_err(|e| format!("读取响应失败: {}", e))?;
                    let json: serde_json::Value = serde_json::from_str(&text)
                        .map_err(|e| format!("解析 JSON 失败: {}", e))?;
                    Ok::<serde_json::Value, String>(json)
                }
                Err(e) => Err(format!(
                    "CurseForge API request failed (retried 3 times): {}",
                    e
                )),
            }
        }
    });
    let results: Vec<Result<serde_json::Value, String>> = join_all(search_futures).await;
    let mut all_projects: Vec<serde_json::Value> = Vec::new();
    let mut seen_ids: std::collections::HashSet<String> = std::collections::HashSet::new();
    for result in results {
        let Ok(json) = result else {
            continue;
        };
        let Some(data) = json.get("data").and_then(|d| d.as_array()) else {
            continue;
        };
        for item in data {
            let id = item
                .get("id")
                .and_then(|v| v.as_u64())
                .map(|v| v.to_string())
                .unwrap_or_default();
            if !id.is_empty() {
                if !seen_ids.insert(id) {
                    continue;
                }
            }
            if !is_mod_category {
                let class_id = item
                    .get("classId")
                    .and_then(|v| v.as_u64())
                    .map(|v| v as u32);
                let website_url = item
                    .get("links")
                    .and_then(|l| l.get("websiteUrl"))
                    .and_then(|w| w.as_str())
                    .unwrap_or("");
                if curseforge_class_ids::matches_type(class_id, website_url, &category) {
                    all_projects.push(item.clone());
                }
            } else {
                all_projects.push(item.clone());
            }
        }
    }
    all_projects.sort_by(|a, b| {
        let da = a
            .get("downloadCount")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let db = b
            .get("downloadCount")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        db.partial_cmp(&da).unwrap_or(std::cmp::Ordering::Equal)
    });
    let total_count = all_projects.len();
    let mut response_data = serde_json::Map::new();
    response_data.insert(
        "data".to_string(),
        serde_json::to_value(all_projects).unwrap(),
    );
    let mut pagination = serde_json::Map::new();
    pagination.insert(
        "total".to_string(),
        serde_json::Value::Number(total_count.into()),
    );
    pagination.insert("pageSize".to_string(), serde_json::Value::Number(ps.into()));
    pagination.insert("index".to_string(), serde_json::Value::Number(0u32.into()));
    response_data.insert(
        "pagination".to_string(),
        serde_json::Value::Object(pagination),
    );
    serde_json::to_string(&response_data).map_err(|_e| "Failed to serialize JSON".to_string())
}

/// HTTP server on 127.0.0.1 for tests; no test reaches the internet.
#[cfg(test)]
pub(crate) mod test_http {
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};

    pub(crate) struct TestServer {
        pub base: String,
        requests: Arc<Mutex<Vec<String>>>,
    }

    impl TestServer {
        /// Serves `routes` (path without query, body) with status 200 and
        /// everything else with 404.
        pub(crate) fn start(routes: Vec<(&str, Vec<u8>)>) -> Self {
            let routes: Vec<(String, Vec<u8>)> =
                routes.into_iter().map(|(path, body)| (path.to_string(), body)).collect();
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let base = format!("http://{}", listener.local_addr().unwrap());
            let requests = Arc::new(Mutex::new(Vec::new()));
            let log = Arc::clone(&requests);
            std::thread::spawn(move || {
                for stream in listener.incoming().flatten() {
                    let routes = routes.clone();
                    let log = Arc::clone(&log);
                    std::thread::spawn(move || answer(stream, &routes, &log));
                }
            });
            Self { base, requests }
        }

        /// Requested paths (with query), in arrival order.
        pub(crate) fn requests(&self) -> Vec<String> {
            self.requests.lock().unwrap().clone()
        }

        pub(crate) fn hits(&self) -> usize {
            self.requests.lock().unwrap().len()
        }
    }

    fn answer(mut stream: std::net::TcpStream, routes: &[(String, Vec<u8>)], log: &Mutex<Vec<String>>) {
        let mut request = Vec::new();
        let mut buffer = [0u8; 4096];
        let mut expected = None;
        while expected.map(|length| request.len() < length).unwrap_or(true) {
            match stream.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(read) => request.extend_from_slice(&buffer[..read]),
            }
            if expected.is_none() {
                if let Some(end) = request.windows(4).position(|window| window == b"\r\n\r\n") {
                    let head = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
                    let body = head
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|length| length.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    expected = Some(end + 4 + body);
                }
            }
        }
        let text = String::from_utf8_lossy(&request);
        let target = text.split_whitespace().nth(1).unwrap_or("/").to_string();
        log.lock().unwrap().push(target.clone());
        let path = target.split('?').next().unwrap_or("/");
        let (status, body) = match routes.iter().find(|(route, _)| route == path) {
            Some((_, body)) => ("200 OK", body.as_slice()),
            None => ("404 Not Found", &[][..]),
        };
        let head = format!("HTTP/1.1 {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", status, body.len());
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(body);
    }
}

#[cfg(test)]
mod dependency_resolution_tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    fn modrinth_version(
        number: &str,
        kind: &str,
        game_versions: &[&str],
        loaders: &[&str],
        published: &str,
    ) -> serde_json::Value {
        json!({
            "id": format!("id-{}", number),
            "project_id": "AANobbMI",
            "version_number": number,
            "version_type": kind,
            "game_versions": game_versions,
            "loaders": loaders,
            "date_published": published,
            "files": [{
                "url": format!("https://cdn.modrinth.com/{}.jar", number),
                "filename": format!("{}.jar", number),
                "primary": true,
                "hashes": { "sha1": format!("SHA-{}", number) }
            }]
        })
    }

    fn selected_number(versions: &[serde_json::Value], mc: &str, loader: &str) -> Option<String> {
        select_modrinth_version(versions, mc, loader)
            .and_then(|version| json_string(version, "version_number"))
    }

    #[test]
    fn release_is_preferred_over_newer_beta() {
        // Mirrors Sodium for Fabric 1.21.1 in the E2E run: the two newest
        // versions are betas, the auto-installer must still pick 0.8.13.
        let versions = vec![
            modrinth_version("0.8.14-beta.2", "beta", &["1.21.1"], &["fabric"], "2025-11-20T00:00:00Z"),
            modrinth_version("0.8.14-beta.1", "beta", &["1.21.1"], &["fabric"], "2025-11-10T00:00:00Z"),
            modrinth_version("0.8.13", "release", &["1.21.1"], &["fabric"], "2025-11-01T00:00:00Z"),
            modrinth_version("0.8.12", "release", &["1.21.1"], &["fabric"], "2025-10-01T00:00:00Z"),
        ];
        assert_eq!(selected_number(&versions, "1.21.1", "Fabric").as_deref(), Some("0.8.13"));
    }

    #[test]
    fn beta_is_used_only_without_a_matching_release() {
        // Releases exist, but not for Fabric on 1.21.1: the beta wins over the
        // alpha, and the releases of other loaders / versions stay excluded.
        let versions = vec![
            modrinth_version("2.0-alpha", "alpha", &["1.21.1"], &["fabric"], "2025-12-01T00:00:00Z"),
            modrinth_version("1.9-beta", "beta", &["1.21.1"], &["fabric"], "2025-11-01T00:00:00Z"),
            modrinth_version("1.8-neoforge", "release", &["1.21.1"], &["neoforge"], "2025-12-02T00:00:00Z"),
            modrinth_version("1.8-1.21.4", "release", &["1.21.4"], &["fabric"], "2025-12-03T00:00:00Z"),
        ];
        assert_eq!(selected_number(&versions, "1.21.1", "fabric").as_deref(), Some("1.9-beta"));
        assert_eq!(selected_number(&versions, "1.21.1", "neoforge").as_deref(), Some("1.8-neoforge"));
    }

    #[test]
    fn wrong_loader_or_minecraft_version_is_never_selected() {
        let versions = vec![
            modrinth_version("forge-build", "release", &["1.21.1"], &["forge"], "2025-01-01T00:00:00Z"),
            modrinth_version("other-mc", "release", &["1.21", "1.21.2"], &["fabric"], "2025-01-01T00:00:00Z"),
        ];
        assert_eq!(selected_number(&versions, "1.21.1", "fabric"), None);
        assert_eq!(selected_number(&versions, "1.21.1", "neoforge"), None);
        // An unknown loader cannot be matched, so nothing is guessed.
        assert_eq!(selected_number(&versions, "1.21.1", "universal"), None);
        assert_eq!(selected_number(&versions, "1.21.1", ""), None);
    }

    #[test]
    fn newest_release_wins_within_the_channel() {
        let versions = vec![
            modrinth_version("older", "release", &["1.20.1"], &["forge"], "2024-01-01T00:00:00Z"),
            modrinth_version("newer", "release", &["1.20.1"], &["forge"], "2024-06-01T00:00:00Z"),
        ];
        assert_eq!(selected_number(&versions, "1.20.1", "forge").as_deref(), Some("newer"));
    }

    #[test]
    fn loader_names_are_canonicalized() {
        assert_eq!(canonical_mod_loader("NeoForge"), Some("neoforge"));
        assert_eq!(canonical_mod_loader("1.21.1-neoforge-21.1.267"), Some("neoforge"));
        assert_eq!(canonical_mod_loader("fabricloader"), Some("fabric"));
        assert_eq!(canonical_mod_loader("e2e-fabric-1.21.1"), Some("fabric"));
        assert_eq!(canonical_mod_loader("quilt_loader"), Some("quilt"));
        assert_eq!(canonical_mod_loader("Forge"), Some("forge"));
        assert_eq!(canonical_mod_loader("universal"), None);
        assert_eq!(canonical_mod_loader("Vanilla"), None);
    }

    fn curseforge_file(id: i64, release_type: i64, versions: &[&str], date: &str) -> serde_json::Value {
        json!({
            "id": id,
            "fileName": format!("file-{}.jar", id),
            "downloadUrl": format!("https://edge.forgecdn.net/files/{}.jar", id),
            "releaseType": release_type,
            "gameVersions": versions,
            "fileDate": date,
            "hashes": [{ "value": format!("SHA{}", id), "algo": 1 }, { "value": "md5", "algo": 2 }]
        })
    }

    #[test]
    fn curseforge_prefers_release_for_the_matching_loader() {
        let mut server_pack = curseforge_file(5, 1, &["1.20.1", "Forge"], "2025-05-01T00:00:00Z");
        server_pack["isServerPack"] = json!(true);
        let files = vec![
            curseforge_file(1, 2, &["1.20.1", "Forge"], "2025-04-01T00:00:00Z"),
            curseforge_file(2, 1, &["1.20.1", "Fabric"], "2025-03-01T00:00:00Z"),
            curseforge_file(3, 1, &["1.20.1", "Forge"], "2025-02-01T00:00:00Z"),
            curseforge_file(4, 1, &["1.19.2", "Forge"], "2025-06-01T00:00:00Z"),
            server_pack,
        ];
        let picked = select_curseforge_compatible_file(&files, "1.20.1", "forge").unwrap();
        assert_eq!(picked["id"], 3);
        assert_eq!(curseforge_file_sha1s(&picked), vec!["sha3".to_string()]);

        // Only a beta exists for NeoForge: it is used as the fallback.
        let neo_files = vec![
            curseforge_file(6, 2, &["1.21.1", "NeoForge"], "2025-04-01T00:00:00Z"),
            curseforge_file(7, 1, &["1.21.1", "Fabric"], "2025-05-01T00:00:00Z"),
        ];
        let picked = select_curseforge_compatible_file(&neo_files, "1.21.1", "NeoForge").unwrap();
        assert_eq!(picked["id"], 6);
        assert!(select_curseforge_compatible_file(&neo_files, "1.20.1", "neoforge").is_none());
    }

    #[test]
    fn installed_index_matches_hash_project_and_mod_id() {
        let mut index = InstalledModIndex::default();
        index.add_jar("sodium-fabric-0.8.13+mc1.21.1.jar", Some("003C114C"), &["sodium".into(), "indium".into()]);
        index.add_jar("fabric-api.jar", Some("FAB1"), &["fabric-api".into()]);
        let projects = index.apply_modrinth_versions(&json!({ "fab1": { "project_id": "P7dR8mSH" } }));
        assert_eq!(projects, vec!["P7dR8mSH".to_string()]);

        let same_file = ModCandidateIdentity { sha1: vec!["003c114c".into()], ..Default::default() };
        assert!(index.find_exact(&same_file).is_some());

        let same_project = ModCandidateIdentity {
            modrinth_project_id: Some("P7dR8mSH".into()),
            names: vec!["something-else".into()],
            ..Default::default()
        };
        assert!(index.find_exact(&same_project).is_some());

        // A newer Sodium build: other hash, same mod id.
        let newer_sodium = ModCandidateIdentity {
            modrinth_project_id: Some("AANobbMI".into()),
            names: vec!["sodium".into()],
            sha1: vec!["a9b9ad08".into()],
        };
        assert!(index.find_exact(&newer_sodium).is_some());
        // Ids an installed mod `provides` count as installed too.
        let indium = ModCandidateIdentity { names: vec!["Indium".into()], ..Default::default() };
        assert!(index.find_exact(&indium).is_some());
        assert!(index.has_mod_key("Indium"));

        let sodium_extra = ModCandidateIdentity {
            modrinth_project_id: Some("PtjYWJkn".into()),
            names: vec!["sodium-extra".into()],
            sha1: vec!["7a4eddd9".into()],
        };
        assert!(index.find_similar(&sodium_extra).is_none());
        // Neither is the file name the jar of another mod happens to have.
        index.add_jar("sodium-extra.jar", Some("beef"), &["renamed-mod".into()]);
        assert!(index.find_similar(&sodium_extra).is_none());

        index.record_file(&sodium_extra, "Sodium-Extra-Fabric.jar");
        assert!(index.find_exact(&sodium_extra).map(|found| found.picked).unwrap_or(false));
        assert!(index.file_names().contains("sodium-extra-fabric.jar"));
        // Similar names count only where the caller asks for them.
        let similar = ModCandidateIdentity { names: vec!["sodium_extra".into()], ..Default::default() };
        assert!(index.find_exact(&similar).is_none());
        assert!(index.find_similar(&similar).is_some());
    }

    #[test]
    fn loose_names_do_not_merge_different_modrinth_projects() {
        let mut index = InstalledModIndex::default();
        index.add_jar("example_lib-1.0.jar", Some("aaaa"), &["example_lib".into(), "example_alias".into()]);
        let candidate = |project: Option<&str>, name: &str| ModCandidateIdentity {
            modrinth_project_id: project.map(str::to_owned),
            names: vec![name.to_string()],
            ..Default::default()
        };

        // The installed file is not known to Modrinth: the loose match stands.
        assert!(index.find_similar(&candidate(Some("OTHER"), "examplelib")).is_some());

        index.apply_modrinth_versions(&json!({ "aaaa": { "project_id": "EXAMPLE" } }));
        // Same letters, another project: a different mod.
        assert!(index.find_similar(&candidate(Some("OTHER"), "examplelib")).is_none());
        assert!(index.find_similar(&candidate(Some("OTHER"), "example-alias")).is_none());
        // Same project, or nothing to compare (CurseForge candidates).
        assert!(index.find_similar(&candidate(Some("EXAMPLE"), "examplelib")).is_some());
        assert!(index.find_similar(&candidate(None, "examplelib")).is_some());
        // The declared id or a `provides` alias counts whatever the project.
        assert!(index.find_exact(&candidate(Some("OTHER"), "Example_Lib")).is_some());
        assert!(index.find_exact(&candidate(Some("OTHER"), "example_alias")).is_some());

        // A slug learned from Modrinth is an exact name too.
        index.apply_modrinth_slug("EXAMPLE", "example-library");
        assert!(index.find_exact(&candidate(None, "example-library")).is_some());
    }

    /// A version like Sodium's: the mod, a second runtime jar, a sources jar
    /// without `file_type` (as on older uploads) and typed attachments.
    fn version_with_attachments() -> serde_json::Value {
        let file = |name: &str, hash: &str, primary: bool, kind: Option<&str>| {
            json!({
                "filename": name,
                "url": format!("https://example.invalid/{}", name),
                "primary": primary,
                "file_type": kind,
                "hashes": { "sha1": hash },
            })
        };
        json!({
            "project_id": "SODIUM",
            "dependencies": [],
            "files": [
                file("sodium-sources.jar", "51c0", false, None),
                file("sodium-javadoc.jar", "d0c0", false, Some("javadoc-jar")),
                file("sodium-dev.jar", "de00", false, Some("dev-jar")),
                file("sodium.jar.asc", "5160", false, Some("signature")),
                file("sodium.jar", "AA00", true, None),
                file("sodium-fabric-api.jar", "ab00", false, Some("unknown")),
            ],
        })
    }

    #[test]
    fn candidates_are_identified_by_the_runtime_file_only() {
        let version = version_with_attachments();
        assert_eq!(modrinth_runtime_sha1(&version).as_deref(), Some("aa00"));

        // The sources jar of the same version is installed, the mod is not.
        let mut index = InstalledModIndex::default();
        index.add_jar("sodium-sources.jar", Some("51c0"), &[]);
        let candidate = ModCandidateIdentity {
            sha1: modrinth_runtime_sha1(&version).into_iter().collect(),
            ..Default::default()
        };
        assert!(index.find_exact(&candidate).is_none());

        // Without a primary flag the first runtime file is taken.
        let mut unflagged = version;
        for file in unflagged["files"].as_array_mut().unwrap() {
            file["primary"] = json!(false);
        }
        assert_eq!(modrinth_runtime_sha1(&unflagged).as_deref(), Some("aa00"));
    }

    #[test]
    fn attachments_do_not_make_a_project_installed() {
        let versions = |hash: &str| json!({ hash: version_with_attachments() });
        let sodium = ModCandidateIdentity {
            modrinth_project_id: Some("SODIUM".into()),
            ..Default::default()
        };
        let installed_by = |hash: &str| {
            let mut index = InstalledModIndex::default();
            index.add_jar("some.jar", Some(hash), &[]);
            let projects = index.apply_modrinth_versions(&versions(hash));
            let found = index.find_exact(&sodium).is_some();
            assert_eq!(found, projects == vec!["SODIUM".to_string()], "{}", hash);
            found
        };
        for hash in ["51c0", "d0c0", "de00", "5160"] {
            assert!(!installed_by(hash), "{}", hash);
        }
        // The mod and a further runtime jar of the same version do.
        assert!(installed_by("aa00"));
        assert!(installed_by("ab00"));
        // So does a file the version does not list: when in doubt, installed.
        assert!(installed_by("ffff"));
    }

    fn unique_temp_dir(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("rtl-mod-deps-{}-{}-{}", name, std::process::id(), nanos));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_jar(dir: &Path, name: &str, entries: &[(&str, &str)]) {
        let file = File::create(dir.join(name)).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::FileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        for (entry, content) in entries {
            writer.start_file(*entry, options).unwrap();
            writer.write_all(content.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
    }

    #[test]
    fn scan_reads_fabric_quilt_and_forge_metadata() {
        let dir = unique_temp_dir("scan");
        write_jar(&dir, "sodium-fabric.jar", &[(
            "fabric.mod.json",
            r#"{"schemaVersion":1,"id":"sodium","version":"0.8.13","provides":["indium"]}"#,
        )]);
        write_jar(&dir, "qsl.jar", &[(
            "quilt.mod.json",
            r#"{"quilt_loader":{"id":"quilted_fabric_api","provides":["fabric-api",{"id":"fabric"}]}}"#,
        )]);
        write_jar(&dir, "neo-pack.jar", &[(
            "META-INF/neoforge.mods.toml",
            "modLoader=\"javafml\"\n[[mods]]\nmodId=\"firstmod\"\n[[mods]] # second\nmodId = 'secondmod'\n[[dependencies.firstmod]]\nmodId=\"geckolib\"\ntype=\"required\"\n",
        )]);
        write_jar(&dir, "disabled.jar.disabled", &[("fabric.mod.json", r#"{"id":"disabledmod"}"#)]);

        let index = InstalledModIndex::scan(&dir);
        for mod_id in ["sodium", "indium", "quilted_fabric_api", "fabric-api", "fabric", "firstmod", "secondmod"] {
            assert!(index.has_mod_key(mod_id), "{} should be indexed", mod_id);
        }
        // Dependencies declared in mods.toml are not installed mods.
        assert!(!index.has_mod_key("geckolib"));
        // Disabled jars are not loaded by the game.
        assert!(!index.has_mod_key("disabledmod"));
        assert_eq!(index.sha1_hashes().len(), 3);
        assert_eq!(
            index.sha1_hashes().contains(&file_sha1(&dir.join("qsl.jar")).unwrap()),
            true
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn jars_are_not_identified_by_their_file_name() {
        let dir = unique_temp_dir("no-metadata");
        write_jar(&dir, "sodium.jar", &[("a.class", "")]);
        write_jar(&dir, "lithium.jar", &[("META-INF/mods.toml", "modLoader=\"javafml\"\n[[mods]]\nversion=\"1\"\n")]);
        write_jar(&dir, "iris.jar", &[("fabric.mod.json", r#"{"schemaVersion":1,"version":"1.0"}"#)]);
        write_jar(&dir, "old.jar", &[("mcmod.info", r#"[{"modid":"legacymod","name":"Legacy"}]"#)]);
        write_jar(&dir, "jei.jar", &[("mcmod.info", r#"[{"name":"Something"}]"#)]);
        // The display name equals the id mod_parser derives from the file name.
        write_jar(&dir, "rei.jar", &[("mcmod.info", r#"[{"name":"rei"}]"#)]);
        write_jar(&dir, "pack.jar", &[(
            "mcmod.info",
            r#"{"modListVersion":2,"modList":[{"modid":"firstlegacy"},{"name":"No id"},{"modid":"secondlegacy"}]}"#,
        )]);
        write_jar(&dir, "forge-only.jar", &[("META-INF/forge.mods.toml", "[[mods]]\nmodId=\"forgeonly\"\n")]);

        // Reading the metadata must not turn the file name into a mod id.
        for name in ["sodium.jar", "lithium.jar", "iris.jar", "jei.jar", "rei.jar"] {
            assert!(jar_mod_ids(&dir.join(name)).is_empty(), "{}", name);
        }
        assert_eq!(jar_mod_ids(&dir.join("old.jar")), vec!["legacymod".to_string()]);
        assert_eq!(jar_mod_ids(&dir.join("pack.jar")), vec!["firstlegacy".to_string(), "secondlegacy".to_string()]);
        assert_eq!(jar_mod_ids(&dir.join("forge-only.jar")), vec!["forgeonly".to_string()]);

        let index = InstalledModIndex::scan(&dir);
        let installed = |name: &str| {
            index
                .find_similar(&ModCandidateIdentity { names: vec![name.to_string()], ..Default::default() })
                .is_some()
        };
        assert!(installed("legacymod"));
        assert!(!installed("sodium") && !installed("lithium") && !installed("iris") && !installed("jei"));
        assert!(!installed("rei"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn mods_toml_ids_ignore_multiline_strings() {
        let content = concat!(
            "# it's \"\"\" only a comment\r\n",
            "[[mods]]\r\n",
            "displayName = \"Create's \\\" mod\"\r\n",
            "modId = \"create\"\r\n",
            "description = '''\r\n[[mods]]\r\nmodId = \"fake_literal\"\r\n''''\r\n",
            "[[mods]] # second\r\n",
            "credits = \"\"\"\r\n[[mods]]\r\nmodId = \"fake_basic\" \\\"\"\"\r\n[[dependencies.x]]\r\n\"\"\"\r\n",
            "modId = 'ponder'\r\n",
            "[[dependencies.create]]\r\n",
            "modId = \"flywheel\"\r\n",
        );
        assert_eq!(mods_toml_mod_ids(content), vec!["create".to_string(), "ponder".to_string()]);
        // An inline multi-line string closes on its own line.
        assert_eq!(
            mods_toml_mod_ids("[[mods]]\ndescription='''modId=\"fake\"'''\nmodId=\"real\"\n"),
            vec!["real".to_string()]
        );
    }

    #[test]
    fn mods_toml_ids_skip_dependency_tables() {
        let content = "[[mods]]\nmodId=\"create\"\n[[dependencies.create]]\nmodId=\"flywheel\"\n[mods.extra]\nmodId=\"not-a-mod\"\n";
        assert_eq!(mods_toml_mod_ids(content), vec!["create".to_string()]);
    }

    fn dependency_ref(project: &str) -> serde_json::Value {
        json!({ "project_id": project, "version_id": null, "dependency_type": "required" })
    }

    /// A Modrinth reference to a project; `ver:C` refers to project C by a
    /// version id only.
    fn reference(text: &str) -> DependencyReference {
        DependencyReference::Modrinth(match text.strip_prefix("ver:") {
            Some(version) => json!({ "project_id": null, "version_id": version, "dependency_type": "required" }),
            None => dependency_ref(text),
        })
    }

    fn plain_node(project: &str, requires: &[&str]) -> ResolvedDependencyNode {
        let slug = format!("mod-{}", project.to_ascii_lowercase());
        ResolvedDependencyNode {
            key: format!("modrinth:{}", project),
            identity: ModCandidateIdentity {
                modrinth_project_id: Some(project.to_string()),
                names: vec![slug.clone()],
                ..Default::default()
            },
            dependency: ResolvedModDependency {
                project_id: project.to_string(),
                project_slug: slug.clone(),
                project_name: slug.clone(),
                download_url: format!("https://example.invalid/{}.jar", slug),
            },
            requires: requires.iter().map(|text| reference(text)).collect(),
        }
    }

    #[derive(Debug, Default, PartialEq)]
    struct Walked {
        picked: Vec<String>,
        unresolved: Vec<(String, UnresolvedDependencyReason)>,
        lookups: Vec<String>,
    }

    /// Walks `roots` of the mod ROOT. `graph` lists what the newest version of a
    /// project requires (nothing by default). Projects starting with `ERR` cannot
    /// be looked up, those starting with `NONE` have no compatible file.
    fn walk(roots: &[&str], graph: &[(&str, &[&str])], installed: &mut InstalledModIndex) -> Walked {
        let mut lookups = Vec::new();
        let resolution = futures::executor::block_on(walk_required_dependencies(
            roots.iter().map(|text| reference(text)).collect(),
            Some("modrinth:ROOT".to_string()),
            installed,
            |reference| {
                let DependencyReference::Modrinth(dependency) = &reference else {
                    unreachable!("only Modrinth references are used here");
                };
                let project = json_string(dependency, "project_id")
                    .or_else(|| json_string(dependency, "version_id"))
                    .unwrap();
                lookups.push(match reference.key() {
                    Some(_) => project.clone(),
                    None => format!("ver:{}", project),
                });
                let requires = graph.iter().find(|(name, _)| *name == project).map(|(_, requires)| *requires);
                std::future::ready(if project.starts_with("ERR") {
                    Err(format!("{} 查询失败", project))
                } else if project.starts_with("NONE") {
                    Ok(None)
                } else {
                    Ok(Some(plain_node(&project, requires.unwrap_or(&[]))))
                })
            },
        ));
        Walked {
            picked: resolution.dependencies.into_iter().map(|dependency| dependency.project_id).collect(),
            unresolved: resolution
                .unresolved
                .into_iter()
                .map(|entry| (entry.project_id, entry.reason))
                .collect(),
            lookups,
        }
    }

    fn lookup_failed(project: &str) -> (String, UnresolvedDependencyReason) {
        (project.to_string(), UnresolvedDependencyReason::LookupFailed)
    }

    #[test]
    fn walk_recurses_breaks_cycles_and_skips_installed() {
        let mut installed = InstalledModIndex::default();
        // D is already installed, so neither D nor its own requirement E is fetched.
        installed.add_jar("d.jar", None, &["mod-d".to_string()]);
        let graph: &[(&str, &[&str])] = &[
            ("A", &["ver:C", "ROOT"]),
            ("B", &["ver:A", "D"]),
            ("C", &["A"]),
            ("D", &["E"]),
            ("ROOT", &["A"]),
        ];
        let walked = walk(&["A", "B"], graph, &mut installed);
        // C is the dependency of a dependency and is still installed.
        assert_eq!(walked.picked, vec!["A", "B", "C"]);
        // The cycles A -> ROOT and C -> A stop at already visited projects;
        // "ver:A" is resolved once to learn its project, then dropped.
        assert_eq!(walked.lookups, vec!["A", "B", "ver:C", "ver:A", "D"]);
        assert!(walked.unresolved.is_empty());
        assert!(installed.find_exact(&plain_node("B", &[]).identity).is_some());
    }

    #[test]
    fn quilt_prefers_quilt_builds_and_falls_back_to_fabric() {
        assert_eq!(accepted_mod_loaders("Quilt"), vec!["quilt", "fabric"]);
        assert_eq!(accepted_mod_loaders("fabric"), vec!["fabric"]);
        assert!(accepted_mod_loaders("vanilla").is_empty());

        let versions = vec![
            modrinth_version("fabric-new", "release", &["1.21.1"], &["fabric"], "2025-06-01T00:00:00Z"),
            modrinth_version("quilt-old", "release", &["1.21.1"], &["quilt"], "2025-01-01T00:00:00Z"),
            modrinth_version("both", "release", &["1.20.1"], &["fabric", "quilt"], "2025-07-01T00:00:00Z"),
        ];
        // Same channel: a Quilt build wins over a newer Fabric build.
        assert_eq!(selected_number(&versions, "1.21.1", "quilt").as_deref(), Some("quilt-old"));
        // A Fabric instance never takes the Quilt-only build.
        assert_eq!(selected_number(&versions, "1.21.1", "fabric").as_deref(), Some("fabric-new"));
        // A build listing both loaders is a Quilt build.
        assert_eq!(selected_number(&versions, "1.20.1", "quilt").as_deref(), Some("both"));

        // Sodium on Quilt has only Fabric builds: the Fabric release is used,
        // still release before beta.
        let fabric_only = vec![
            modrinth_version("0.8.14-beta.2", "beta", &["1.21.1"], &["fabric"], "2025-11-20T00:00:00Z"),
            modrinth_version("0.8.13", "release", &["1.21.1"], &["fabric"], "2025-11-01T00:00:00Z"),
        ];
        assert_eq!(selected_number(&fabric_only, "1.21.1", "quilt").as_deref(), Some("0.8.13"));

        let quilt_only = vec![
            modrinth_version("qsl", "release", &["1.21.1"], &["quilt"], "2025-01-01T00:00:00Z"),
        ];
        assert_eq!(selected_number(&quilt_only, "1.21.1", "fabric"), None);
        // Forge and NeoForge do not borrow builds from each other.
        let forge_only = vec![
            modrinth_version("forge", "release", &["1.20.1"], &["forge"], "2025-01-01T00:00:00Z"),
        ];
        assert_eq!(selected_number(&forge_only, "1.20.1", "neoforge"), None);
    }

    #[test]
    fn modrinth_quilt_compares_channel_before_loader() {
        // Quilt has only a beta, Fabric has a release: the Fabric release wins.
        let versions = vec![
            modrinth_version("quilt-beta", "beta", &["1.21.1"], &["quilt"], "2025-09-01T00:00:00Z"),
            modrinth_version("fabric-release", "release", &["1.21.1"], &["fabric"], "2025-03-01T00:00:00Z"),
            modrinth_version("fabric-alpha", "alpha", &["1.21.1"], &["fabric"], "2025-10-01T00:00:00Z"),
        ];
        assert_eq!(selected_number(&versions, "1.21.1", "quilt").as_deref(), Some("fabric-release"));

        // Both have a release: the Quilt release wins, even though older.
        let mut both = versions.clone();
        both.push(modrinth_version("quilt-release", "release", &["1.21.1"], &["quilt"], "2025-01-01T00:00:00Z"));
        assert_eq!(selected_number(&both, "1.21.1", "quilt").as_deref(), Some("quilt-release"));

        // Only betas: still the Quilt one first, the newest Fabric beta otherwise.
        let betas = vec![
            modrinth_version("fabric-beta-new", "beta", &["1.21.1"], &["fabric"], "2025-12-01T00:00:00Z"),
            modrinth_version("quilt-beta", "beta", &["1.21.1"], &["quilt"], "2025-01-01T00:00:00Z"),
            modrinth_version("fabric-beta-old", "beta", &["1.21.1"], &["fabric"], "2025-06-01T00:00:00Z"),
        ];
        assert_eq!(selected_number(&betas, "1.21.1", "quilt").as_deref(), Some("quilt-beta"));
        assert_eq!(selected_number(&betas[..1], "1.21.1", "quilt").as_deref(), Some("fabric-beta-new"));
        assert_eq!(selected_number(&[betas[2].clone(), betas[0].clone()], "1.21.1", "quilt").as_deref(), Some("fabric-beta-new"));

        // Non-Quilt instances are unchanged: Fabric ignores the Quilt release.
        assert_eq!(selected_number(&both, "1.21.1", "fabric").as_deref(), Some("fabric-release"));
    }

    #[test]
    fn curseforge_quilt_compares_channel_before_loader() {
        // Quilt has only a beta, Fabric has a release: the Fabric release wins.
        let files = vec![
            curseforge_file(1, 2, &["1.21.1", "Quilt"], "2025-09-01T00:00:00Z"),
            curseforge_file(2, 1, &["1.21.1", "Fabric"], "2025-03-01T00:00:00Z"),
            curseforge_file(3, 3, &["1.21.1", "Fabric"], "2025-10-01T00:00:00Z"),
        ];
        assert_eq!(select_curseforge_compatible_file(&files, "1.21.1", "quilt").unwrap()["id"], 2);

        // Both have a release: the Quilt release wins, even though older.
        let mut both = files.clone();
        both.push(curseforge_file(4, 1, &["1.21.1", "Quilt"], "2025-01-01T00:00:00Z"));
        assert_eq!(select_curseforge_compatible_file(&both, "1.21.1", "Quilt").unwrap()["id"], 4);

        // Non-Quilt instances are unchanged.
        assert_eq!(select_curseforge_compatible_file(&both, "1.21.1", "fabric").unwrap()["id"], 2);
    }

    #[test]
    fn curseforge_quilt_falls_back_to_fabric_files() {
        let files = vec![
            curseforge_file(1, 1, &["1.21.1", "Fabric"], "2025-06-01T00:00:00Z"),
            curseforge_file(2, 1, &["1.21.1", "Quilt"], "2025-01-01T00:00:00Z"),
            curseforge_file(3, 1, &["1.21.1", "Forge"], "2025-07-01T00:00:00Z"),
        ];
        assert_eq!(select_curseforge_compatible_file(&files, "1.21.1", "quilt").unwrap()["id"], 2);
        assert_eq!(select_curseforge_compatible_file(&files, "1.21.1", "fabric").unwrap()["id"], 1);

        let fabric_files = vec![
            curseforge_file(4, 2, &["1.21.1", "Fabric"], "2025-06-01T00:00:00Z"),
            curseforge_file(5, 1, &["1.21.1", "Fabric"], "2025-05-01T00:00:00Z"),
        ];
        assert_eq!(select_curseforge_compatible_file(&fabric_files, "1.21.1", "Quilt").unwrap()["id"], 5);

        let quilt_files = vec![curseforge_file(6, 1, &["1.21.1", "Quilt"], "2025-01-01T00:00:00Z")];
        assert!(select_curseforge_compatible_file(&quilt_files, "1.21.1", "fabric").is_none());
    }

    #[test]
    fn selected_instance_is_checked_only_when_it_matches_the_download() {
        assert!(instance_matches_download_target("1.21.1", "Fabric", "1.21.1", "fabric"));
        // Fabric downloads also run on a Quilt instance, not the other way round.
        assert!(instance_matches_download_target("1.21.1", "quilt", "1.21.1", "Fabric"));
        assert!(!instance_matches_download_target("1.21.1", "fabric", "1.21.1", "quilt"));
        assert!(!instance_matches_download_target("1.21.4", "fabric", "1.21.1", "fabric"));
        assert!(!instance_matches_download_target("1.21.1", "neoforge", "1.21.1", "forge"));
        assert!(!instance_matches_download_target("1.21.1", "", "1.21.1", "fabric"));
        assert!(!instance_matches_download_target("", "fabric", "", "fabric"));

        let cache = unique_temp_dir("cache");
        let instance = unique_temp_dir("instance");
        fs::create_dir_all(instance.join("mods")).unwrap();
        write_jar(&cache, "sodium.jar", &[("fabric.mod.json", r#"{"id":"sodium"}"#)]);
        write_jar(&instance.join("mods"), "qfapi.jar", &[(
            "quilt.mod.json",
            r#"{"quilt_loader":{"id":"quilted_fabric_api","provides":[{"id":"fabric-api","version":"0.116.7"}]}}"#,
        )]);
        let instance_dir = instance.to_string_lossy().to_string();

        // No selected instance: only the download cache.
        let dirs = dependency_index_dirs(Some(cache.clone()), None, None, None, "1.21.1", "fabric");
        assert_eq!(dirs, vec![cache.clone()]);
        let index = InstalledModIndex::scan_all(&dirs);
        assert!(index.has_mod_key("sodium"));
        assert!(!index.has_mod_key("fabric-api"));

        // Matching instance: a mod in either directory counts as installed.
        let dirs = dependency_index_dirs(
            Some(cache.clone()),
            Some(&instance_dir),
            Some("1.21.1"),
            Some("Quilt"),
            "1.21.1",
            "fabric",
        );
        assert_eq!(dirs, vec![cache.clone(), instance.join("mods")]);
        let index = InstalledModIndex::scan_all(&dirs);
        assert!(index.has_mod_key("sodium"));
        assert!(index.has_mod_key("fabric-api"));

        // Another Minecraft version or loader: the instance is ignored.
        for (mc, loader) in [("1.20.1", "quilt"), ("1.21.1", "neoforge")] {
            let dirs = dependency_index_dirs(Some(cache.clone()), Some(&instance_dir), Some(mc), Some(loader), "1.21.1", "fabric");
            assert_eq!(dirs, vec![cache.clone()]);
        }
        // No cache directory: the matching instance alone is still checked.
        let dirs = dependency_index_dirs(None, Some(&instance_dir), Some("1.21.1"), Some("fabric"), "1.21.1", "fabric");
        assert_eq!(dirs, vec![instance.join("mods")]);

        let _ = fs::remove_dir_all(&cache);
        let _ = fs::remove_dir_all(&instance);
    }

    #[test]
    fn walk_skips_fabric_api_provided_by_quilted_fabric_api() {
        let dir = unique_temp_dir("qfapi");
        write_jar(&dir, "qfapi.jar", &[(
            "quilt.mod.json",
            r#"{"quilt_loader":{"id":"quilted_fabric_api","provides":[{"id":"fabric-api","version":"0.116.7"}]}}"#,
        )]);
        let mut installed = InstalledModIndex::scan_all(&[dir.clone()]);
        let node = |project: &str, slug: &str, requires: &[&str]| {
            let mut node = plain_node(project, requires);
            node.identity.names = vec![slug.to_string()];
            node.dependency.project_slug = slug.to_string();
            node
        };

        // sodium-extra -> sodium (missing) and fabric-api (provided by QFAPI).
        let resolution = futures::executor::block_on(walk_required_dependencies(
            vec![reference("AANobbMI"), reference("P7dR8mSH")],
            Some("modrinth:PtjYWJkn".to_string()),
            &mut installed,
            |reference| {
                std::future::ready(Ok(match reference.key().as_deref() {
                    Some("modrinth:AANobbMI") => Some(node("AANobbMI", "sodium", &["P7dR8mSH"])),
                    Some("modrinth:P7dR8mSH") => Some(node("P7dR8mSH", "fabric-api", &[])),
                    _ => None,
                }))
            },
        ));
        let slugs: Vec<&str> = resolution.dependencies.iter().map(|dep| dep.project_slug.as_str()).collect();
        assert_eq!(slugs, vec!["sodium"]);
        assert!(resolution.unresolved.is_empty());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn walk_checks_the_dependencies_of_installed_versions() {
        // The selected mod needs A, which is installed and needs B (missing),
        // C (installed, needing A again), the failing ERR and NONE.
        let mut installed = InstalledModIndex::default();
        installed.add_jar("a.jar", Some("aa"), &["mod-a".into()]);
        installed.add_jar("c.jar", Some("cc"), &["mod-c".into()]);
        installed.apply_modrinth_versions(&json!({
            "aa": { "project_id": "A", "dependencies": [
                dependency_ref("ERR"),
                dependency_ref("NONE"),
                dependency_ref("B"),
                dependency_ref("C"),
                { "project_id": "OPT", "dependency_type": "optional" },
            ] },
            "cc": { "project_id": "C", "dependencies": [dependency_ref("A"), dependency_ref("ROOT")] },
        }));
        let walked = walk(&["A"], &[], &mut installed.clone());
        assert_eq!(walked.picked, vec!["B"]);
        // Installed projects cost no lookup, and what is only missing for an
        // installed mod is not held against the new one.
        assert_eq!(walked.lookups, vec!["ERR", "NONE", "B"]);
        assert!(walked.unresolved.is_empty());

        // Once B is there nothing is downloaded any more.
        installed.add_jar("b.jar", Some("bb"), &["mod-b".into()]);
        installed.apply_modrinth_versions(&json!({ "bb": { "project_id": "B", "dependencies": [] } }));
        let mut complete = InstalledModIndex::default();
        complete.merge(installed);
        complete.apply_modrinth_versions(&json!({
            "aa": { "project_id": "A", "dependencies": [dependency_ref("B"), dependency_ref("C")] },
        }));
        assert_eq!(walk(&["A"], &[], &mut complete), Walked::default());
    }

    /// A is installed and requires `requires`.
    fn installed_a(requires: &[&str]) -> InstalledModIndex {
        let mut installed = InstalledModIndex::default();
        installed.add_jar("a.jar", Some("aa"), &["mod-a".into()]);
        installed.apply_modrinth_versions(&json!({
            "aa": {
                "project_id": "A",
                "dependencies": requires.iter().map(|project| dependency_ref(project)).collect::<Vec<_>>(),
            },
        }));
        installed
    }

    #[test]
    fn failed_lookup_below_an_installed_mod_still_counts_for_the_new_mod() {
        // Installed A and the new B both need ERRX, whose lookup fails.
        let walked = walk(&["A", "B"], &[("B", &["ERRX"])], &mut installed_a(&["ERRX"]));
        assert_eq!(walked.picked, vec!["B"]);
        assert_eq!(walked.unresolved, vec![lookup_failed("ERRX")]);
        // Looked up again on behalf of the new mod.
        assert_eq!(walked.lookups, vec!["B", "ERRX", "ERRX"]);

        // The other way round it is reported once and not retried.
        let walked = walk(&["B", "A"], &[("B", &["ERRX"])], &mut installed_a(&["ERRX"]));
        assert_eq!(walked.unresolved, vec![lookup_failed("ERRX")]);
        assert_eq!(walked.lookups, vec!["B", "ERRX"]);

        // No compatible file is treated the same way.
        let walked = walk(&["A", "B"], &[("B", &["NONEX"])], &mut installed_a(&["NONEX"]));
        assert_eq!(
            walked.unresolved,
            vec![("NONEX".to_string(), UnresolvedDependencyReason::NoCompatibleFile)]
        );
    }

    #[test]
    fn lookup_retried_for_the_new_mod_can_succeed() {
        let mut attempts = 0;
        let resolution = futures::executor::block_on(walk_required_dependencies(
            vec![reference("A"), reference("B")],
            None,
            &mut installed_a(&["X"]),
            |reference| {
                let key = reference.key().unwrap();
                let first_x = key == "modrinth:X" && {
                    attempts += 1;
                    attempts == 1
                };
                std::future::ready(match key.as_str() {
                    _ if first_x => Err("暂时无法连接".to_string()),
                    "modrinth:X" => Ok(Some(plain_node("X", &[]))),
                    _ => Ok(Some(plain_node("B", &["X"]))),
                })
            },
        ));
        let picked: Vec<&str> = resolution.dependencies.iter().map(|dep| dep.project_id.as_str()).collect();
        assert_eq!(picked, vec!["B", "X"]);
        assert!(resolution.unresolved.is_empty());
    }

    #[test]
    fn requirements_of_shared_dependencies_count_for_the_new_mod() {
        // C is first picked for installed A, whose own failing ERRX is skipped;
        // the new B needs C as well, and with it ERRX.
        let graph: &[(&str, &[&str])] = &[("B", &["C"]), ("C", &["ERRX"])];
        let walked = walk(&["A", "B"], graph, &mut installed_a(&["C"]));
        assert_eq!(walked.picked, vec!["B", "C"]);
        assert_eq!(walked.unresolved, vec![lookup_failed("ERRX")]);
    }

    #[test]
    fn one_failed_lookup_does_not_abort_the_rest() {
        let graph: &[(&str, &[&str])] = &[("B", &["D"])];
        let walked = walk(&["ERR1", "B", "NONE1", "ver:ERR2"], graph, &mut InstalledModIndex::default());
        assert_eq!(walked.picked, vec!["B", "D"]);
        assert_eq!(
            walked.unresolved,
            vec![
                lookup_failed("ERR1"),
                ("NONE1".to_string(), UnresolvedDependencyReason::NoCompatibleFile),
                lookup_failed("ERR2"),
            ]
        );
    }

    #[test]
    fn dependencies_left_over_at_the_limit_are_listed() {
        let projects = |count: usize| (0..count).map(|index| format!("P{}", index)).collect::<Vec<_>>();
        let within = projects(MAX_AUTO_RESOLVED_DEPENDENCIES);
        let roots: Vec<&str> = within.iter().map(String::as_str).collect();
        let walked = walk(&roots, &[], &mut InstalledModIndex::default());
        assert_eq!(walked.picked.len(), MAX_AUTO_RESOLVED_DEPENDENCIES);
        assert!(walked.unresolved.is_empty());

        // Three more: one unchecked, one installed, one mentioned twice.
        let beyond = projects(MAX_AUTO_RESOLVED_DEPENDENCIES + 2);
        let mut roots: Vec<&str> = beyond.iter().map(String::as_str).collect();
        roots.extend(["A", "P33", "P0"]);
        let walked = walk(&roots, &[], &mut installed_a(&[]));
        assert_eq!(walked.picked.len(), MAX_AUTO_RESOLVED_DEPENDENCIES);
        let left_over = |project: &str| (project.to_string(), UnresolvedDependencyReason::LimitReached);
        assert_eq!(walked.unresolved, vec![left_over("P32"), left_over("P33")]);
    }

    #[test]
    fn taken_file_names_are_reported_instead_of_downloaded() {
        let dir = unique_temp_dir("taken");
        fs::write(dir.join("Mod-A.jar"), b"<html>error page</html>").unwrap();
        let taken_names = lowercase_file_names(&dir);
        // The index knows nothing about that file, so A is picked...
        let mut resolution = ModDependencyResolution {
            dependencies: vec![plain_node("A", &[]).dependency, plain_node("B", &[]).dependency],
            unresolved: Vec::new(),
        };
        resolution.dependencies[0].download_url = "https://edge.forgecdn.net/files/1/2/mod-a.jar".to_string();
        report_file_name_conflicts(&mut resolution, &taken_names);
        // ...but the downloader would take the file for the finished download.
        assert_eq!(resolution.dependencies, vec![plain_node("B", &[]).dependency]);
        assert_eq!(
            resolution.unresolved,
            vec![UnresolvedModDependency {
                platform: "curseforge".to_string(),
                project_id: "A".to_string(),
                name: "mod-a".to_string(),
                reason: UnresolvedDependencyReason::FileNameConflict,
                detail: Some("mod-a.jar".to_string()),
            }]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn dependencies_with_the_same_file_name_are_not_both_downloaded() {
        let mut resolution = ModDependencyResolution {
            dependencies: vec![plain_node("A", &[]).dependency, plain_node("B", &[]).dependency],
            unresolved: Vec::new(),
        };
        resolution.dependencies[0].download_url = "https://cdn.modrinth.com/data/A/versions/1/Core.jar".to_string();
        resolution.dependencies[1].download_url = "https://cdn.modrinth.com/data/B/versions/2/core.jar".to_string();
        let first = resolution.dependencies[0].clone();
        report_file_name_conflicts(&mut resolution, &HashSet::new());
        // Both would land on the same path, and the second would count as done.
        assert_eq!(resolution.dependencies, vec![first]);
        assert_eq!(resolution.unresolved.len(), 1);
        assert_eq!(resolution.unresolved[0].project_id, "B");
        assert_eq!(resolution.unresolved[0].reason, UnresolvedDependencyReason::FileNameConflict);
        assert_eq!(resolution.unresolved[0].detail.as_deref(), Some("core.jar"));
    }

    #[tokio::test]
    async fn unresolved_dependencies_are_named() {
        let server = test_http::TestServer::start(vec![
            ("/v2/projects", json!([{ "id": "FAB", "title": "Fabric API" }]).to_string().into_bytes()),
            ("/v1/mods", json!({ "data": [{ "id": 306612, "name": "Fabric API (CF)" }] }).to_string().into_bytes()),
        ]);
        let entry = |platform: &str, project: &str, name: &str| UnresolvedModDependency {
            platform: platform.to_string(),
            project_id: project.to_string(),
            name: name.to_string(),
            reason: UnresolvedDependencyReason::NoCompatibleFile,
            detail: None,
        };
        let mut unresolved = vec![
            entry("modrinth", "FAB", "FAB"),
            entry("modrinth", "GONE", "GONE"),
            entry("modrinth", "NAMED", "Already named"),
            entry("curseforge", "306612", "306612"),
            entry("curseforge", "some-slug", "some-slug"),
        ];
        let client = local_client();
        name_unresolved_dependencies((&client, &server.base), (&client, &server.base), &mut unresolved).await;
        let names: Vec<&str> = unresolved.iter().map(|entry| entry.name.as_str()).collect();
        assert_eq!(names, vec!["Fabric API", "GONE", "Already named", "Fabric API (CF)", "some-slug"]);
        // One request per platform.
        assert_eq!(server.hits(), 2);

        // Offline the ids stay.
        let mut offline = vec![entry("curseforge", "306612", "306612")];
        name_unresolved_dependencies((&client, &server.base), (&client, "http://127.0.0.1:9"), &mut offline).await;
        assert_eq!(offline[0].name, "306612");
    }

    #[test]
    fn the_page_gets_camel_case_fields_and_reasons() {
        let missing = selected_file_not_found("curseforge", "some-mod", None);
        assert_eq!(
            serde_json::to_value(&missing).unwrap(),
            json!({
                "dependencies": [],
                "unresolved": [{
                    "platform": "curseforge",
                    "projectId": "some-mod",
                    "name": "some-mod",
                    "reason": "selectedFileNotFound",
                }],
            })
        );
        use UnresolvedDependencyReason::*;
        assert_eq!(
            serde_json::to_value([LookupFailed, NoCompatibleFile, LimitReached, FileNameConflict]).unwrap(),
            json!(["lookupFailed", "noCompatibleFile", "limitReached", "fileNameConflict"])
        );
    }

    #[test]
    fn walk_does_not_guess_dependencies_of_unidentified_jars() {
        // A is installed but unknown to Modrinth: it is not downloaded, and the
        // requirements of the version that was looked up are not used for it.
        let mut installed = InstalledModIndex::default();
        installed.add_jar("a.jar", Some("aa"), &["mod-a".into()]);
        let walked = walk(&["A"], &[("A", &["B"])], &mut installed);
        assert!(walked.picked.is_empty() && walked.unresolved.is_empty());
    }

    #[test]
    fn every_installed_copy_contributes_its_requirements() {
        // Cache and instance hold different versions of the same project.
        let mut installed = InstalledModIndex::default();
        installed.add_jar("a-2.jar", Some("a2"), &["mod-a".into()]);
        installed.add_jar("a-1.jar", Some("a1"), &["mod-a".into()]);
        installed.apply_modrinth_versions(&json!({
            "a2": { "project_id": "A", "dependencies": [] },
            "a1": { "project_id": "A", "dependencies": [dependency_ref("B")] },
        }));
        assert_eq!(walk(&["A"], &[], &mut installed).picked, vec!["B"]);
    }

    fn local_client() -> reqwest::Client {
        reqwest::Client::builder().no_proxy().build().unwrap()
    }

    #[tokio::test]
    async fn enrichment_attaches_versions_to_the_matching_files() {
        let server = test_http::TestServer::start(vec![
            (
                "/v2/version_files",
                json!({ "aa": { "project_id": "A", "dependencies": [dependency_ref("B")] } }).to_string().into_bytes(),
            ),
            ("/v2/projects", json!([{ "id": "A", "slug": "a-slug" }]).to_string().into_bytes()),
        ]);
        let mut index = InstalledModIndex::default();
        index.add_jar("a.jar", Some("AA"), &["mod_a".into()]);
        index.add_jar("other.jar", Some("bb"), &["other".into()]);
        enrich_installed_index_with_modrinth_at(&local_client(), &server.base, &mut index).await;

        let find = |name: &str| {
            index
                .find_exact(&ModCandidateIdentity { names: vec![name.to_string()], ..Default::default() })
                .unwrap()
        };
        assert_eq!(find("a-slug").required_dependencies(), vec![dependency_ref("B")]);
        assert!(find("other").required_dependencies().is_empty());
        assert_eq!(server.hits(), 2);
    }

    #[tokio::test]
    async fn pinned_versions_are_used_only_when_they_fit() {
        let pinned_old = modrinth_version("1.0", "release", &["1.21.1"], &["fabric"], "2025-01-01T00:00:00Z");
        let newest = modrinth_version("2.0", "release", &["1.21.1"], &["fabric"], "2025-06-01T00:00:00Z");
        let wrong_mc = modrinth_version("0.9", "release", &["1.20.1"], &["fabric"], "2024-01-01T00:00:00Z");
        let server = test_http::TestServer::start(vec![
            ("/v2/version/id-1.0", pinned_old.to_string().into_bytes()),
            ("/v2/version/id-0.9", wrong_mc.to_string().into_bytes()),
            ("/v2/project/AANobbMI/version", json!([newest, pinned_old]).to_string().into_bytes()),
        ]);
        let client = local_client();
        let pick = |project: Option<&'static str>, version: Option<&'static str>| {
            let client = client.clone();
            let base = server.base.clone();
            async move {
                resolve_modrinth_dependency_version_at(&client, &base, project, version, "1.21.1", "fabric")
                    .await
                    .map(|found| found.and_then(|version| json_string(&version, "version_number")))
            }
        };

        // The pinned version fits: it wins over the newer release, and the
        // project's versions are not even listed.
        assert_eq!(pick(Some("AANobbMI"), Some("id-1.0")).await.unwrap().as_deref(), Some("1.0"));
        assert_eq!(server.requests(), vec!["/v2/version/id-1.0"]);
        // Made for another Minecraft version, or gone: the project's best one.
        assert_eq!(pick(Some("AANobbMI"), Some("id-0.9")).await.unwrap().as_deref(), Some("2.0"));
        assert_eq!(pick(None, Some("id-0.9")).await.unwrap().as_deref(), Some("2.0"));
        assert_eq!(pick(Some("AANobbMI"), Some("gone")).await.unwrap().as_deref(), Some("2.0"));
        assert_eq!(pick(Some("AANobbMI"), None).await.unwrap().as_deref(), Some("2.0"));
        // Nothing to fall back to.
        assert!(pick(None, Some("gone")).await.is_err());
        assert_eq!(pick(None, None).await.unwrap(), None);
    }

    #[test]
    fn curseforge_cdn_links_are_parsed_numerically() {
        let parse = |link: &str| parse_curseforge_cdn_link(link).map(|(id, name)| format!("{} {}", id, name));
        // Neither segment is padded and the first has no fixed length.
        assert_eq!(parse("https://edge.forgecdn.net/files/4466/12/x.jar").as_deref(), Some("4466012 x.jar"));
        assert_eq!(parse("https://mediafilez.forgecdn.net/files/12345/6/a%2Bb.jar").as_deref(), Some("12345006 a+b.jar"));
        assert_eq!(parse("https://edge.forgecdn.net/files/5013/012/x.jar").as_deref(), Some("5013012 x.jar"));
        assert_eq!(parse("https://edge.forgecdn.net/files/2/345/x.jar").as_deref(), Some("2345 x.jar"));
        for link in [
            "https://cdn.modrinth.com/files/4466/12/x.jar",
            "https://notforgecdn.net/files/4466/12/x.jar",
            "https://edge.forgecdn.net/files/4466/1200/x.jar",
            "https://edge.forgecdn.net/files/4466/x.jar",
            "https://edge.forgecdn.net/avatars/4466/12/x.png",
            "not a link",
        ] {
            assert_eq!(parse(link), None, "{}", link);
        }
    }

    #[tokio::test]
    async fn selected_curseforge_file_is_fetched_by_id() {
        let mut file = curseforge_file(4466012, 1, &["1.21.1", "Fabric"], "2025-01-01T00:00:00Z");
        file["downloadUrl"] = json!("https://edge.forgecdn.net/files/4466/12/a%2Bb.jar");
        let mut listed = curseforge_file(77, 1, &["1.21.1", "Fabric"], "2025-01-01T00:00:00Z");
        listed["downloadUrl"] = json!("https://example.invalid/listed.jar");
        let server = test_http::TestServer::start(vec![
            ("/v1/mods/10/files/4466012", json!({ "data": file }).to_string().into_bytes()),
            ("/v1/mods/10/files", json!({ "data": [listed] }).to_string().into_bytes()),
        ]);
        let client = local_client();
        let select = |link: &'static str| {
            let client = client.clone();
            let base = server.base.clone();
            async move { find_selected_curseforge_file(&client, &base, 10, link, "1.21.1").await }
        };

        // Found by id on any CDN host, without paging through the file list.
        let found = select("https://mediafilez.forgecdn.net/files/4466/12/a+b.jar").await.unwrap().unwrap();
        assert_eq!(found["id"], 4466012);
        assert_eq!(server.requests(), vec!["/v1/mods/10/files/4466012"]);

        // The id exists but belongs to another file: not accepted.
        let other = select("https://edge.forgecdn.net/files/4466/12/other.jar").await.unwrap();
        assert!(other.unwrap_err().unwrap().contains("不一致"));
        // Unknown id, or a link that is not listed: not found, which the page
        // tells apart from "no dependencies".
        assert!(select("https://edge.forgecdn.net/files/9999/1/x.jar").await.unwrap().is_err());
        assert_eq!(select("https://example.invalid/unlisted.jar").await.unwrap(), Err(None));
        // A link without an id is still found in the list.
        assert_eq!(select("https://example.invalid/listed.jar").await.unwrap().unwrap()["id"], 77);

        // When the list cannot be fetched either, the lookup as a whole failed.
        let unreachable = find_selected_curseforge_file(&client, &server.base, 11, "https://example.invalid/x.jar", "1.21.1");
        assert!(unreachable.await.is_err());
    }
}
