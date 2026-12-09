use anyhow::{anyhow, bail, Result};
use std::fs;
use std::path::{Path, PathBuf};
use zip::ZipArchive;

use crate::downloader::concurrent_download;

use super::version_list::{fetch_optifine_text, OptiFineBuild, OPTIFINE_OFFICIAL_ROOT};

/// 小于这个大小的"安装器"一定不完整（正常的 OptiFine 安装器在 1MB 以上）
const OPTIFINE_INSTALLER_MIN_SIZE: u64 = 100_000;

fn derive_filename_from_url(url: &str) -> String {
    let path = url.split('?').next().unwrap_or(url);
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();

    if let Some(idx) = segments.iter().position(|s| *s == "optifine") {
        let after = &segments[idx + 1..];
        if after.len() >= 3 {
            return format!(
                "OptiFine_{}_{}_{}.jar",
                after[0], after[1], after[2]
            );
        }
    }

    if let Some(last) = segments.last() {
        if !last.is_empty() && last.contains('.') {
            return last.to_string();
        }
    }

    if let Some(query_part) = url.split('?').nth(1) {
        for param in query_part.split('&') {
            if let Some(val) = param.strip_prefix("f=") {
                let decoded = val.replace("%2F", "/").replace("%20", " ");
                if !decoded.is_empty() {
                    return decoded;
                }
            }
        }
    }

    format!("optifine-installer.jar")
}

/// OptiFine 安装器的一个候选下载源
#[derive(Debug, Clone, PartialEq, Eq)]
enum InstallerSource {
    /// 可以直接下载的链接（BMCLAPI 等）
    Direct(String),
    /// optifine.net 的 adloadx 页面，需要先从页面里解析出带 token 的 downloadx 直链
    OfficialPage { page_url: String, filename: String },
}

impl InstallerSource {
    fn from_url(url: &str) -> Option<Self> {
        let url = url.trim();
        if url.is_empty() {
            return None;
        }
        Some(match official_page_filename(url) {
            Some(filename) => InstallerSource::OfficialPage {
                page_url: url.to_string(),
                filename,
            },
            None => InstallerSource::Direct(url.to_string()),
        })
    }

    fn official_for(build: &OptiFineBuild) -> Self {
        InstallerSource::OfficialPage {
            page_url: build.official_page_url(),
            filename: build.official_filename(),
        }
    }

    fn label(&self) -> String {
        match self {
            InstallerSource::Direct(url) if url.contains("bmclapi") => {
                format!("BMCLAPI 镜像 ({})", url)
            }
            InstallerSource::Direct(url) => format!("备用源 ({})", url),
            InstallerSource::OfficialPage { page_url, .. } => {
                format!("OptiFine 官网 ({})", page_url)
            }
        }
    }
}

/// 若 `url` 是 optifine.net 的 adloadx 页面，返回其中的安装器文件名
fn official_page_filename(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?;
    if host != "optifine.net" && host != "www.optifine.net" {
        return None;
    }
    if parsed.path() != "/adloadx" {
        return None;
    }
    let filename = parsed
        .query_pairs()
        .find(|(k, _)| k == "f")
        .map(|(_, v)| v.into_owned())?;
    OptiFineBuild::from_official_filename(&filename)?;
    Some(filename)
}

/// 安装器下载源的尝试顺序：调用方给的主链接 → 调用方给的备用链接（为空或与主链接相同则忽略）
/// → 由 BMCLAPI 链接推导出的 optifine.net 官网下载页。
fn installer_sources(download_url: &str, fallback_url: &str) -> Vec<InstallerSource> {
    let derived_official =
        OptiFineBuild::from_bmcl_url(download_url).map(|b| InstallerSource::official_for(&b));
    let mut sources: Vec<InstallerSource> = Vec::new();
    for source in [
        InstallerSource::from_url(download_url),
        InstallerSource::from_url(fallback_url),
        derived_official,
    ]
    .into_iter()
    .flatten()
    {
        if !sources.contains(&source) {
            sources.push(source);
        }
    }
    sources
}

/// 从 adloadx 页面里找出指定文件的 downloadx 直链
fn extract_official_download_link(html: &str, filename: &str) -> Option<String> {
    let re = regex::Regex::new(r"downloadx\?f=([A-Za-z0-9._\-]+)(?:&amp;|&)x=([0-9A-Za-z]+)")
        .expect("OptiFine downloadx 正则无效");
    let link = re
        .captures_iter(html)
        .find(|cap| &cap[1] == filename)
        .map(|cap| {
            format!(
                "{}/downloadx?f={}&x={}",
                OPTIFINE_OFFICIAL_ROOT, &cap[1], &cap[2]
            )
        });
    link
}

async fn resolve_official_download_url(page_url: &str, filename: &str) -> Result<String> {
    let html = fetch_optifine_text(page_url).await?;
    extract_official_download_link(&html, filename)
        .ok_or_else(|| anyhow!("OptiFine 官网页面中没有找到 {} 的下载链接", filename))
}

/// 下载内容是否像一个完整的 OptiFine 安装器（能作为 zip 打开）。
/// optifine.net 对不存在的文件会返回 200 + "File not found." 的 HTML，必须靠这一步识别。
fn is_valid_installer_jar(path: &Path) -> bool {
    let big_enough = fs::metadata(path)
        .map(|m| m.len() >= OPTIFINE_INSTALLER_MIN_SIZE)
        .unwrap_or(false);
    big_enough
        && fs::File::open(path)
            .ok()
            .and_then(|f| ZipArchive::new(f).ok())
            .map(|zip| zip.len() > 0)
            .unwrap_or(false)
}

async fn download_installer_from(
    source: &InstallerSource,
    target: &Path,
) -> Result<PathBuf> {
    let url = match source {
        InstallerSource::Direct(url) => url.clone(),
        InstallerSource::OfficialPage { page_url, filename } => {
            resolve_official_download_url(page_url, filename).await?
        }
    };
    let file_name = target
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .ok_or_else(|| anyhow!("无效的安装器缓存路径: {}", target.display()))?;
    let target_dir = target
        .parent()
        .map(|p| p.to_path_buf())
        .ok_or_else(|| anyhow!("无效的安装器缓存路径: {}", target.display()))?;
    let task = concurrent_download::DownloadTask {
        file_name,
        target_dir,
        urls: vec![url],
        sha1: None,
    };
    let path = concurrent_download::download_one(task).await?;
    if !is_valid_installer_jar(&path) {
        let _ = fs::remove_file(&path);
        bail!("下载到的文件不是有效的 OptiFine 安装器（可能是错误页面）");
    }
    Ok(path)
}

/// 下载 OptiFine 安装器。依次尝试 `download_url`、`fallback_url`（可为空，或与主链接相同）
/// 和 optifine.net 官网，每个源下载完都会校验是不是有效的 jar。
pub async fn download_optifine_installer_with_fallback(
    download_url: &str,
    fallback_url: &str,
    mc_dir: &Path,
) -> Result<PathBuf> {
    let cache_dir = mc_dir.join("cache").join("optifine_installer");
    fs::create_dir_all(&cache_dir).ok();

    let filename = derive_filename_from_url(download_url);
    let target = cache_dir.join(&filename);

    if target.exists() {
        if is_valid_installer_jar(&target) {
            println!("[OptiFine] 使用缓存安装器: {}", target.display());
            return Ok(target);
        }
        // 下载器看到目标文件已存在会直接当作成功，残缺的缓存必须先删掉
        println!(
            "[OptiFine] 缓存的安装器不完整或已损坏，删除后重新下载: {}",
            target.display()
        );
        let _ = fs::remove_file(&target);
    }

    let sources = installer_sources(download_url, fallback_url);
    let mut errors: Vec<String> = Vec::new();
    for source in &sources {
        let label = source.label();
        println!("[OptiFine] 下载安装器: {}", label);
        match download_installer_from(source, &target).await {
            Ok(path) => {
                if !errors.is_empty() {
                    println!("[OptiFine] 已回退到 {} 并下载成功", label);
                }
                return Ok(path);
            }
            Err(e) => {
                eprintln!("[OptiFine] {} 下载失败: {}", label, e);
                errors.push(format!("{}: {}", label, e));
                let _ = fs::remove_file(&target);
            }
        }
    }

    if errors.is_empty() {
        bail!("下载 OptiFine 安装器失败: 无效的下载链接 {}", download_url);
    }
    bail!(
        "下载 OptiFine 安装器失败，所有下载源均不可用（{}）。请检查网络连接后重试。",
        errors.join("；")
    )
}

#[cfg(test)]
mod download_source_tests {
    // 放在下载相关函数旁边，而不是文件末尾，避免和同文件其他部分的改动冲突
    use super::*;
    use super::super::version_list::{build_optifine_version_infos, parse_official_downloads_page};

    fn build(mc: &str, type_: &str, patch: &str) -> OptiFineBuild {
        OptiFineBuild::new_checked(mc, type_, patch).unwrap()
    }

    #[test]
    fn official_filename_matches_bmcl_naming() {
        assert_eq!(
            build("1.12.2", "HD_U", "G5").official_filename(),
            "OptiFine_1.12.2_HD_U_G5.jar"
        );
        assert_eq!(
            build("1.21.1", "HD_U_J1", "pre13").official_filename(),
            "preview_OptiFine_1.21.1_HD_U_J1_pre13.jar"
        );
        assert_eq!(
            build("1.8", "HD_U", "I7").official_filename(),
            "OptiFine_1.8.0_HD_U_I7.jar"
        );
    }

    #[test]
    fn official_filename_round_trips() {
        for name in [
            "OptiFine_1.12.2_HD_U_G5.jar",
            "preview_OptiFine_1.21.1_HD_U_J1_pre13.jar",
            "OptiFine_1.9.0_HD_U_E7.jar",
            "preview_OptiFine_1.12.2_HD_U_G6_pre1.jar",
        ] {
            let b = OptiFineBuild::from_official_filename(name).unwrap();
            assert_eq!(b.official_filename(), name);
        }
        assert!(OptiFineBuild::from_official_filename("OptiFine_x.jar").is_none());
        assert!(OptiFineBuild::from_official_filename("readme.txt").is_none());
    }

    #[test]
    fn bmcl_url_round_trips() {
        let url = "https://bmclapi2.bangbang93.com/optifine/1.20.1/HD_U/I5";
        let b = OptiFineBuild::from_bmcl_url(url).unwrap();
        assert_eq!(b, build("1.20.1", "HD_U", "I5"));
        assert_eq!(b.bmcl_url(), url);
        assert!(OptiFineBuild::from_bmcl_url("https://bmclapi2.bangbang93.com/optifine/1.20.1").is_none());
        assert!(OptiFineBuild::from_bmcl_url("https://example.com/x.jar").is_none());
    }

    #[test]
    fn sources_do_not_repeat_the_same_url_and_end_with_official_site() {
        let url = "https://bmclapi2.bangbang93.com/optifine/1.20.1/HD_U/I5";
        let official = InstallerSource::OfficialPage {
            page_url: "https://optifine.net/adloadx?f=OptiFine_1.20.1_HD_U_I5.jar".to_string(),
            filename: "OptiFine_1.20.1_HD_U_I5.jar".to_string(),
        };
        let expected = vec![InstallerSource::Direct(url.to_string()), official.clone()];

        // 以前组合安装把主链接当"备用源"再传一遍，等于没有备用源
        assert_eq!(installer_sources(url, url), expected);
        assert_eq!(installer_sources(url, ""), expected);
        // 前端传 get_optifine_versions 返回的 official_url 时也不会重复
        assert_eq!(
            installer_sources(url, "https://optifine.net/adloadx?f=OptiFine_1.20.1_HD_U_I5.jar"),
            expected
        );
        let custom = "https://example.com/OptiFine_1.20.1_HD_U_I5.jar";
        assert_eq!(
            installer_sources(url, custom),
            vec![
                InstallerSource::Direct(url.to_string()),
                InstallerSource::Direct(custom.to_string()),
                official,
            ]
        );
    }

    #[test]
    fn official_page_filename_only_accepts_optifine_net() {
        assert_eq!(
            official_page_filename("https://optifine.net/adloadx?f=OptiFine_1.12.2_HD_U_G5.jar"),
            Some("OptiFine_1.12.2_HD_U_G5.jar".to_string())
        );
        assert_eq!(
            official_page_filename("https://evil.example/adloadx?f=OptiFine_1.12.2_HD_U_G5.jar"),
            None
        );
        assert_eq!(
            official_page_filename("https://optifine.net/adloadx?f=OptiFine_1.12.2_HD_U_G5.jar%26x%3D1"),
            None
        );
    }

    #[test]
    fn extracts_downloadx_link_for_the_requested_file() {
        let html = r#"
            <a href='downloadx?f=OptiFine_1.12.2_HD_U_G5.jar&x=568d98ea1e45db75bca79de45b65a0b4' onclick='onDownload()'>OptiFine 1.12.2 HD U G5</a>
            <a href="downloadx?f=OptiFine_1.12.1_HD_U_G5.jar&amp;x=abc123">other</a>
        "#;
        assert_eq!(
            extract_official_download_link(html, "OptiFine_1.12.2_HD_U_G5.jar").as_deref(),
            Some("https://optifine.net/downloadx?f=OptiFine_1.12.2_HD_U_G5.jar&x=568d98ea1e45db75bca79de45b65a0b4")
        );
        assert_eq!(
            extract_official_download_link(html, "OptiFine_1.12.1_HD_U_G5.jar").as_deref(),
            Some("https://optifine.net/downloadx?f=OptiFine_1.12.1_HD_U_G5.jar&x=abc123")
        );
        assert_eq!(extract_official_download_link(html, "OptiFine_1.20.1_HD_U_I5.jar"), None);
    }

    #[test]
    fn rejects_error_pages_as_installer() {
        let dir = std::env::temp_dir().join(format!("rtl-of-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let html = dir.join("not-found.jar");
        fs::write(&html, b"File not found.\n").unwrap();
        assert!(!is_valid_installer_jar(&html));
        let big_html = dir.join("big.jar");
        fs::write(&big_html, vec![b'<'; (OPTIFINE_INSTALLER_MIN_SIZE + 1) as usize]).unwrap();
        assert!(!is_valid_installer_jar(&big_html));
        assert!(!is_valid_installer_jar(&dir.join("missing.jar")));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_official_downloads_page() {
        let html = r#"
            <td class='colMirror'><a href="http://optifine.net/adloadx?f=OptiFine_1.21.1_HD_U_J1.jar&x=ed92">(Mirror)</a></td>
            <td class='colDownload'><a href="https://optifine.net/adloadx?f=OptiFine_1.21.1_HD_U_J1.jar">Download</a></td>
            <a href="adloadx?f=preview_OptiFine_1.12.2_HD_U_G6_pre1.jar&x=ed92">Mirror</a>
            <a href="adloadx?f=OptiFine_1.12.2_HD_U_G5.jar">Download</a>
        "#;
        assert_eq!(
            parse_official_downloads_page(html),
            vec![
                build("1.21.1", "HD_U", "J1"),
                build("1.12.2", "HD_U_G6", "pre1"),
                build("1.12.2", "HD_U", "G5"),
            ]
        );
    }

    #[test]
    fn version_infos_are_sorted_newest_first_and_link_to_official_page() {
        let builds = vec![
            build("1.12.2", "HD_U", "C9"),
            build("1.12.2", "HD_U", "E3"),
            build("1.12.2", "HD_U", "G5"),
            build("1.12.2", "HD_U_G5", "pre1"),
            build("1.12.2", "HD_U_F6", "pre1"),
            build("1.12.2", "HD_U", "F5"),
            build("1.20.1", "HD_U", "I5"),
            build("1.12.2", "HD_U", "G5"),
        ];
        let infos = build_optifine_version_infos(builds, "1.12.2");
        let order: Vec<&str> = infos.iter().map(|i| i.self_version.as_str()).collect();
        assert_eq!(
            order,
            vec!["HD_U_G5", "HD_U_G5_pre1", "HD_U_F6_pre1", "HD_U_F5", "HD_U_E3", "HD_U_C9"]
        );
        let top = &infos[0];
        assert_eq!(top.download_url, "https://bmclapi2.bangbang93.com/optifine/1.12.2/HD_U/G5");
        assert_eq!(top.official_url, "https://optifine.net/adloadx?f=OptiFine_1.12.2_HD_U_G5.jar");
        assert_eq!(top.full_version, "1.12.2_HD_U_G5");
        assert!(!top.is_pre);
        assert!(infos[1].is_pre);
    }

    #[test]
    fn release_sorts_above_its_previews() {
        let builds = vec![
            build("1.21.1", "HD_U_J1", "pre9"),
            build("1.21.1", "HD_U_J1", "pre15"),
            build("1.21.1", "HD_U", "J1"),
            build("1.21.1", "HD_U_J1", "pre10"),
        ];
        let order: Vec<String> = build_optifine_version_infos(builds, "1.21.1")
            .into_iter()
            .map(|i| i.self_version)
            .collect();
        assert_eq!(order, vec!["HD_U_J1", "HD_U_J1_pre15", "HD_U_J1_pre10", "HD_U_J1_pre9"]);
    }

    #[test]
    fn legacy_mc_versions_match_normalized_names() {
        let infos = build_optifine_version_infos(vec![build("1.8.0", "HD_U", "I7")], "1.8");
        assert_eq!(infos.len(), 1);
        assert_eq!(infos[0].download_url, "https://bmclapi2.bangbang93.com/optifine/1.8.0/HD_U/I7");
    }
}
