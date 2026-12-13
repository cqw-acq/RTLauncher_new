use anyhow::{anyhow, bail, Result};
use serde::{Deserialize, Serialize};

use crate::http_client::shared_client;

const BMCL_API_ROOT: &str = "https://bmclapi2.bangbang93.com";

#[derive(Debug, Deserialize, Clone)]
struct OptiFineBmclEntry {
    #[serde(default)]
    pub dl: String,
    #[serde(default)]
    pub ver: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    #[serde(rename = "type")]
    pub type_: String,
    #[serde(default)]
    pub patch: String,
    #[serde(default)]
    pub mirror: String,
    #[serde(default)]
    pub mcversion: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OptiFineVersionInfo {
    pub game_version: String,
    pub self_version: String,
    pub full_version: String,
    pub download_url: String,
    pub official_url: String,
    pub is_pre: bool,
}

fn lookup_version_normalize(version: &str) -> String {
    match version {
        "1.8" => "1.8.0".to_string(),
        "1.9" => "1.9.0".to_string(),
        v => v.to_string(),
    }
}

fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let parse = |v: &str| -> Vec<i32> {
        v.split(|c: char| !c.is_ascii_digit())
            .filter(|s| !s.is_empty())
            .filter_map(|s| s.parse::<i32>().ok())
            .collect()
    };
    parse(a).cmp(&parse(b))
}

/// OptiFine 官网。官网的 adloadx 页面里带有 downloadx 直链（含 token），HMCL、PCL 也是这样解析的。
pub(super) const OPTIFINE_OFFICIAL_ROOT: &str = "https://optifine.net";
/// 版本列表 / 官网页面请求的单次超时，避免源挂起时等满共享客户端的 600 秒总超时
const OPTIFINE_REQUEST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// 一个 OptiFine 构建。mcversion / type / patch 的含义与 BMCLAPI 一致：
/// 正式版是 `HD_U` + `G5`，预览版是 `HD_U_J1` + `pre13`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct OptiFineBuild {
    mcversion: String,
    type_: String,
    patch: String,
}

/// 只允许出现在版本号 / 文件名里的字符，防止拼进 URL 时混入 `&`、`/` 等
fn is_safe_optifine_token(s: &str) -> bool {
    !s.is_empty()
        && s
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_' || c == '-')
}

impl OptiFineBuild {
    pub(super) fn new_checked(mcversion: &str, type_: &str, patch: &str) -> Option<Self> {
        if [mcversion, type_, patch].iter().all(|s| is_safe_optifine_token(s)) {
            Some(Self {
                mcversion: mcversion.to_string(),
                type_: type_.to_string(),
                patch: patch.to_string(),
            })
        } else {
            None
        }
    }

    fn is_pre(&self) -> bool {
        self.patch.starts_with("pre") || self.patch.starts_with("alpha")
    }

    fn self_version(&self) -> String {
        format!("{}_{}", self.type_, self.patch)
    }

    pub(super) fn bmcl_url(&self) -> String {
        format!(
            "{}/optifine/{}/{}/{}",
            BMCL_API_ROOT,
            lookup_version_normalize(&self.mcversion),
            self.type_,
            self.patch
        )
    }

    /// optifine.net 上的文件名：正式版 `OptiFine_1.12.2_HD_U_G5.jar`，
    /// 预览版 `preview_OptiFine_1.21.1_HD_U_J1_pre13.jar`（与 BMCLAPI 列表里的 filename 一致）
    pub(super) fn official_filename(&self) -> String {
        format!(
            "{}OptiFine_{}_{}_{}.jar",
            if self.is_pre() { "preview_" } else { "" },
            lookup_version_normalize(&self.mcversion),
            self.type_,
            self.patch
        )
    }

    pub(super) fn official_page_url(&self) -> String {
        format!(
            "{}/adloadx?f={}",
            OPTIFINE_OFFICIAL_ROOT,
            self.official_filename()
        )
    }

    /// 从 BMCLAPI 下载链接 `.../optifine/{mc}/{type}/{patch}` 解析
    pub(super) fn from_bmcl_url(url: &str) -> Option<Self> {
        let path = url.split(|c| c == '?' || c == '#').next()?;
        let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
        let idx = segments.iter().position(|s| *s == "optifine")?;
        match &segments[idx + 1..] {
            [mc, type_, patch, ..] => Self::new_checked(mc, type_, patch),
            _ => None,
        }
    }

    /// 从官网文件名 `(preview_)OptiFine_{mc}_{type}_{patch}.jar` 解析
    pub(super) fn from_official_filename(name: &str) -> Option<Self> {
        let stem = name.strip_prefix("preview_").unwrap_or(name);
        let stem = stem.strip_prefix("OptiFine_")?.strip_suffix(".jar")?;
        let (mc, rest) = stem.split_once('_')?;
        let (type_, patch) = rest.rsplit_once('_')?;
        if !mc.starts_with(|c: char| c.is_ascii_digit()) {
            return None;
        }
        Self::new_checked(mc, type_, patch)
    }
}

/// OptiFine 版本排序键：`HD_U_G5` → (G, 5, 正式版, 0)，`HD_U_J1_pre13` → (J, 1, 预览版, 13)。
/// 只比较数字会把 `HD_U_C9` 排到 `HD_U_G5` 前面、把 `J1_pre15` 排到正式版 `J1` 前面。
fn optifine_release_key(self_version: &str) -> (char, u32, bool, u32) {
    let mut letter = '\0';
    let mut number = 0u32;
    let mut pre: Option<u32> = None;
    for token in self_version.split('_') {
        if let Some(n) = token.strip_prefix("pre").or_else(|| token.strip_prefix("alpha")) {
            pre = Some(n.parse().unwrap_or(0));
            continue;
        }
        let mut chars = token.chars();
        if let Some(first) = chars.next() {
            let rest = chars.as_str();
            if first.is_ascii_uppercase()
                && !rest.is_empty()
                && rest.chars().all(|c| c.is_ascii_digit())
            {
                letter = first;
                number = rest.parse().unwrap_or(0);
            }
        }
    }
    (letter, number, pre.is_none(), pre.unwrap_or(0))
}

fn compare_optifine_self_versions(a: &str, b: &str) -> std::cmp::Ordering {
    optifine_release_key(a)
        .cmp(&optifine_release_key(b))
        .then_with(|| compare_versions(a, b))
}

/// 把构建列表转换成指定 MC 版本的 OptiFineVersionInfo（新版本在前）
pub(super) fn build_optifine_version_infos(
    builds: Vec<OptiFineBuild>,
    mc_version: &str,
) -> Vec<OptiFineVersionInfo> {
    // BMCLAPI 与官网都把 1.8 / 1.9 写成 1.8.0 / 1.9.0，两边都规范化后再比较
    let target_mc = lookup_version_normalize(mc_version);
    let mut seen = std::collections::HashSet::new();
    let mut results = Vec::new();

    for build in builds {
        let game_version = lookup_version_normalize(&build.mcversion);
        if game_version != target_mc {
            continue;
        }
        let download_url = build.bmcl_url();
        if !seen.insert(download_url.clone()) {
            continue;
        }
        let self_version = build.self_version();
        results.push(OptiFineVersionInfo {
            full_version: format!("{}_{}", game_version, self_version),
            game_version,
            self_version,
            download_url,
            official_url: build.official_page_url(),
            is_pre: build.is_pre(),
        });
    }

    results.sort_by(|a, b| compare_optifine_self_versions(&b.self_version, &a.self_version));
    results
}

pub(super) async fn fetch_optifine_text(url: &str) -> Result<String> {
    let client = shared_client().await;
    let resp = client
        .get(url)
        .timeout(OPTIFINE_REQUEST_TIMEOUT)
        .send()
        .await
        .map_err(|e| anyhow!("请求 {} 失败: {}", url, e))?;
    let status = resp.status();
    if !status.is_success() {
        bail!("请求 {} 失败, HTTP 状态码: {}", url, status);
    }
    resp.text()
        .await
        .map_err(|e| anyhow!("读取 {} 失败: {}", url, e))
}

async fn fetch_bmcl_optifine_builds() -> Result<Vec<OptiFineBuild>> {
    let url = format!("{}/optifine/versionlist", BMCL_API_ROOT);
    let text = fetch_optifine_text(&url).await?;
    let list: Vec<OptiFineBmclEntry> = serde_json::from_str(&text).map_err(|e| {
        let preview: String = text.chars().take(200).collect();
        anyhow!("解析 BMCLAPI OptiFine 版本列表失败: {} (内容开头: {})", e, preview)
    })?;
    Ok(list
        .into_iter()
        .filter_map(|e| OptiFineBuild::new_checked(&e.mcversion, &e.type_, &e.patch))
        .collect())
}

/// 从 optifine.net/downloads 页面里的 `adloadx?f=<文件名>` 链接解析出所有构建
pub(super) fn parse_official_downloads_page(html: &str) -> Vec<OptiFineBuild> {
    let re = regex::Regex::new(r"adloadx\?f=((?:preview_)?OptiFine_[A-Za-z0-9._\-]+?\.jar)")
        .expect("OptiFine 官网文件名正则无效");
    let mut seen = std::collections::HashSet::new();
    re.captures_iter(html)
        .filter_map(|cap| {
            let filename = cap.get(1)?.as_str();
            if !seen.insert(filename.to_string()) {
                return None;
            }
            OptiFineBuild::from_official_filename(filename)
        })
        .collect()
}

async fn fetch_official_optifine_builds() -> Result<Vec<OptiFineBuild>> {
    let url = format!("{}/downloads", OPTIFINE_OFFICIAL_ROOT);
    let html = fetch_optifine_text(&url).await?;
    let builds = parse_official_downloads_page(&html);
    if builds.is_empty() {
        bail!("未能从 OptiFine 官网下载页解析出任何版本");
    }
    Ok(builds)
}

/// 获取 OptiFine 版本列表：优先 BMCLAPI，BMCLAPI 不可用时回退到 optifine.net 下载页。
/// `download_url` 始终是 BMCLAPI 格式（安装时据此解析版本号），`official_url` 是官网下载页。
pub async fn get_optifine_versions(mc_version: &str) -> Result<Vec<OptiFineVersionInfo>> {
    let builds = match fetch_bmcl_optifine_builds().await {
        Ok(builds) => builds,
        Err(bmcl_err) => {
            eprintln!(
                "[OptiFine] BMCLAPI 版本列表不可用，回退到 OptiFine 官网: {}",
                bmcl_err
            );
            let builds = fetch_official_optifine_builds().await.map_err(|official_err| {
                anyhow!(
                    "BMCLAPI 镜像与 OptiFine 官网均不可用（BMCLAPI 镜像: {}；OptiFine 官网: {}）",
                    bmcl_err,
                    official_err
                )
            })?;
            println!("[OptiFine] 已从 OptiFine 官网获取 {} 个构建", builds.len());
            builds
        }
    };
    Ok(build_optifine_version_infos(builds, mc_version))
}
