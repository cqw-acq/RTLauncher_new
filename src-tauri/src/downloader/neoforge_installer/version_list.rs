use super::is_legacy_neoforge_mc;
use crate::downloader::forge_installer::sort_loader_versions_desc;
use crate::http_client::shared_client;
use anyhow::{anyhow, Context, Result};
use serde::Deserialize;
use std::fmt;

/// NeoForge 官方 maven（Reposilite）的版本列表 API，后面拼 artifact 名（neoforge / forge）。
const NEOFORGE_MAVEN_VERSIONS_API: &str =
    "https://maven.neoforged.net/api/maven/versions/releases/net/neoforged";

/// 查询某个 MC 版本的 NeoForge 列表时需要访问的 maven artifact。
pub(super) fn neoforge_maven_artifacts(mc_version: &str) -> &'static [&'static str] {
    if is_legacy_neoforge_mc(mc_version) {
        &["forge"]
    } else {
        &["neoforge"]
    }
}

/// 获取 NeoForge 版本列表失败的原因，用来给出准确的提示。
#[derive(Debug)]
pub enum NeoForgeVersionListError {
    /// 查询源正常返回了，但其中没有适用于该 MC 版本的 NeoForge。
    NoVersionsForMc { mc_version: String },
    /// 权威查询源（官方 maven）请求失败、返回错误状态或响应无法解析。
    SourcesUnavailable {
        mc_version: String,
        details: Vec<String>,
    },
}

impl fmt::Display for NeoForgeVersionListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoVersionsForMc { mc_version } => write!(
                f,
                "NeoForge 官方仓库中没有适用于 Minecraft {} 的版本。\
                 NeoForge 最早支持 1.20.1，较新的 Minecraft 版本也可能还没有发布对应的 NeoForge。",
                mc_version
            ),
            Self::SourcesUnavailable {
                mc_version,
                details,
            } => write!(
                f,
                "无法连接 NeoForge 版本查询源（Minecraft {}），请检查网络连接后重试。详情：{}",
                mc_version,
                details.join("；")
            ),
        }
    }
}

impl std::error::Error for NeoForgeVersionListError {}

#[derive(Debug, Deserialize, Clone)]
struct NeoForgeBmclEntry {
    #[serde(default)]
    version: String,
    #[serde(default)]
    build: Option<String>,
}
async fn fetch_bmcl_neoforge_versions(mc_version: &str) -> Option<Vec<String>> {
    let client = shared_client().await;
    let url = format!(
        "https://bmclapi2.bangbang93.com/forge/neo/{}/versions",
        mc_version
    );
    let text = client.get(&url).send().await.ok()?.text().await.ok()?;
    let list = serde_json::from_str::<Vec<NeoForgeBmclEntry>>(&text).ok()?;
    let versions = filter_and_sort_neoforge_versions(
        mc_version,
        list.into_iter().map(|e| e.build.unwrap_or(e.version)),
    );
    if versions.is_empty() {
        None
    } else {
        Some(versions)
    }
}
/// NeoForge meta v2 返回的单条版本记录
#[derive(Debug, Deserialize, Clone)]
#[allow(non_snake_case, dead_code)]
struct NeoForgeMetaV2Entry {
    #[serde(default)]
    mc_version: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    neoforgeVersion: Option<String>,
    #[serde(default)]
    recommended: Option<bool>,
    #[serde(default)]
    latest: Option<bool>,
}
#[derive(Debug, Deserialize, Clone)]
struct NeoForgeMetaV2Response {
    #[serde(default)]
    versions: Option<Vec<NeoForgeMetaV2Entry>>,
    #[serde(default)]
    latest: Option<serde_json::Value>,
}
/// NeoForge meta v1 回退结构
#[derive(Debug, Deserialize, Clone)]
struct NeoForgeMetaV1Response {
    #[serde(default)]
    latest: Option<serde_json::Value>,
}
/// NeoForge maven 版本查询返回的结构
#[derive(Debug, Deserialize, Clone)]
struct NeoForgeMavenVersions {
    #[serde(default)]
    versions: Option<Vec<String>>,
}

/// 计算新版 NeoForge 版本号对应某个 MC 版本时的前缀：
/// - MC 1.x.y：NeoForge 版本为 `x.y.build`，如 1.21.1 → `21.1.`，1.21 → `21.0.`；
/// - MC 26.x 起：NeoForge 版本为 MC 版本补齐三段再加构建号，如 26.1 → `26.1.0.`，
///   26.1.2 → `26.1.2.`（这样 26.1 不会混入 26.1.1 / 26.1.2 的版本）。
fn neoforge_modern_prefix(mc_version: &str) -> Option<String> {
    let parts: Vec<&str> = mc_version.split('.').collect();
    if parts.first() == Some(&"1") {
        let minor = parts.get(1)?;
        let patch = parts.get(2).copied().unwrap_or("0");
        Some(format!("{}.{}.", minor, patch))
    } else {
        let major = parts.first().filter(|s| !s.is_empty())?;
        let minor = parts.get(1).copied().unwrap_or("0");
        let patch = parts.get(2).copied().unwrap_or("0");
        Some(format!("{}.{}.{}.", major, minor, patch))
    }
}

pub(super) fn neoforge_version_matches_mc(mc_version: &str, neoforge_version: &str) -> bool {
    // 1.20.1 旧坐标：`1.20.1-47.1.106`
    let legacy_prefix = format!("{}-", mc_version);
    if neoforge_version.starts_with(&legacy_prefix) {
        return true;
    }
    // 前缀都以 "." 结尾，1.21.1 的 `21.1.` 不会匹配 1.21.10 / 1.21.11 的 `21.10.x` / `21.11.x`
    neoforge_modern_prefix(mc_version)
        .map(|prefix| neoforge_version.starts_with(&prefix))
        .unwrap_or(false)
}

/// 只保留属于该 MC 版本的条目，按版本号从新到旧排序并去重。不截断，保证最新版本可选。
pub(super) fn filter_and_sort_neoforge_versions<I>(mc_version: &str, versions: I) -> Vec<String>
where
    I: IntoIterator<Item = String>,
{
    let mut out: Vec<String> = versions
        .into_iter()
        .filter(|v| neoforge_version_matches_mc(mc_version, v))
        .collect();
    sort_loader_versions_desc(&mut out);
    out
}

/// 解析 meta.neoforged.net 的响应（v2 带过滤 / v2 全量 / v1）。返回空表示没解析到可用版本。
pub(super) fn parse_neoforge_meta_versions(
    mc_version: &str,
    text: &str,
    filtered_by_mc: bool,
) -> Vec<String> {
    let mut versions: Vec<String> = Vec::new();
    if let Ok(v2) = serde_json::from_str::<NeoForgeMetaV2Response>(text) {
        if let Some(list) = &v2.versions {
            for entry in list {
                let matches = match &entry.mc_version {
                    Some(v) => v == mc_version,
                    None => filtered_by_mc,
                };
                if !matches {
                    continue;
                }
                if let Some(v) = entry.neoforgeVersion.as_ref().or(entry.version.as_ref()) {
                    versions.push(v.clone());
                }
            }
        }
        // 回退：从 latest 字段取，只认与 MC 版本完全相同的键（1.21.1 不能取到 1.21.11 的值）
        if versions.is_empty() {
            if let Some(v) = v2
                .latest
                .as_ref()
                .and_then(|obj| obj.get(mc_version))
                .and_then(|v| v.as_str())
            {
                versions.push(v.to_string());
            }
        }
    }
    if versions.is_empty() {
        if let Ok(v1) = serde_json::from_str::<NeoForgeMetaV1Response>(text) {
            if let Some(v) = v1
                .latest
                .as_ref()
                .and_then(|obj| obj.get(mc_version))
                .and_then(|v| v.as_str())
            {
                versions.push(v.to_string());
            }
        }
    }
    // 老格式：直接是版本号数组（不区分 MC 版本，靠下面的过滤）
    if versions.is_empty() {
        if let Ok(list) = serde_json::from_str::<Vec<String>>(text) {
            versions = list;
        }
    }
    filter_and_sort_neoforge_versions(mc_version, versions)
}

/// 尽力而为地查询 meta.neoforged.net；任何失败都返回 None，交给 maven 兜底。
async fn fetch_neoforge_meta_versions(mc_version: &str) -> Option<Vec<String>> {
    let client = shared_client().await;
    let urls = [
        (
            format!(
                "https://meta.neoforged.net/v2/versions/neo-forge?gameVersion={}",
                mc_version
            ),
            true,
        ),
        (
            "https://meta.neoforged.net/v2/versions/neo-forge".to_string(),
            false,
        ),
        (
            "https://meta.neoforged.net/v1/versions/neo-forge".to_string(),
            false,
        ),
    ];
    for (url, filtered_by_mc) in urls.iter() {
        let resp = match client.get(url).send().await {
            Ok(r) if r.status().is_success() => r,
            _ => continue,
        };
        let text = match resp.text().await {
            Ok(t) => t,
            Err(_) => continue,
        };
        let versions = parse_neoforge_meta_versions(mc_version, &text, *filtered_by_mc);
        if !versions.is_empty() {
            return Some(versions);
        }
    }
    None
}

pub(super) fn parse_neoforge_maven_versions(text: &str) -> Result<Vec<String>> {
    let parsed: NeoForgeMavenVersions =
        serde_json::from_str(text).context("响应不是有效的版本列表 JSON")?;
    parsed
        .versions
        .ok_or_else(|| anyhow!("响应中缺少 versions 字段"))
}

/// 查询官方 maven 上某个 artifact（neoforge / forge）的全部版本号。
async fn fetch_neoforge_maven_versions(artifact: &str) -> Result<Vec<String>> {
    let client = shared_client().await;
    let url = format!("{}/{}", NEOFORGE_MAVEN_VERSIONS_API, artifact);
    let resp = client
        .get(&url)
        .send()
        .await
        .with_context(|| format!("请求 {} 失败", url))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(anyhow!("{} 返回 HTTP {}", url, status));
    }
    let text = resp
        .text()
        .await
        .with_context(|| format!("读取 {} 响应失败", url))?;
    parse_neoforge_maven_versions(&text).with_context(|| format!("解析 {} 失败", url))
}

/// 根据官方 maven 的查询结果得出最终列表或准确的错误：
/// - 有匹配版本 → 返回（即使另一个 artifact 查询失败）；
/// - 所有 artifact 都正常返回但没有匹配版本 → `NoVersionsForMc`；
/// - 有查询失败且没有拿到版本 → `SourcesUnavailable`（才提示检查网络）。
pub(super) fn neoforge_versions_from_maven_results(
    mc_version: &str,
    results: Vec<(String, Result<Vec<String>>)>,
) -> Result<Vec<String>> {
    let mut all: Vec<String> = Vec::new();
    let mut failures: Vec<String> = Vec::new();
    for (artifact, result) in results {
        match result {
            Ok(list) => all.extend(list),
            Err(e) => failures.push(format!("net.neoforged:{}: {:#}", artifact, e)),
        }
    }
    let versions = filter_and_sort_neoforge_versions(mc_version, all);
    if !versions.is_empty() {
        return Ok(versions);
    }
    let err = if failures.is_empty() {
        NeoForgeVersionListError::NoVersionsForMc {
            mc_version: mc_version.to_string(),
        }
    } else {
        NeoForgeVersionListError::SourcesUnavailable {
            mc_version: mc_version.to_string(),
            details: failures,
        }
    };
    Err(err.into())
}

pub async fn get_neoforge_versions(mc_version: &str) -> Result<Vec<String>> {
    if let Some(v) = fetch_bmcl_neoforge_versions(mc_version).await {
        println!("[NeoForge] BMCLAPI: {} 个版本", v.len());
        return Ok(v);
    }
    if let Some(v) = fetch_neoforge_meta_versions(mc_version).await {
        println!("[NeoForge] meta: {} 个版本", v.len());
        return Ok(v);
    }
    // 官方 maven 是权威来源：它正常返回但没有匹配版本时，说明该 MC 版本确实没有 NeoForge
    let mut results: Vec<(String, Result<Vec<String>>)> = Vec::new();
    for artifact in neoforge_maven_artifacts(mc_version) {
        let result = fetch_neoforge_maven_versions(artifact).await;
        results.push((artifact.to_string(), result));
    }
    let versions = neoforge_versions_from_maven_results(mc_version, results)?;
    println!("[NeoForge] Maven: {} 个版本", versions.len());
    Ok(versions)
}
