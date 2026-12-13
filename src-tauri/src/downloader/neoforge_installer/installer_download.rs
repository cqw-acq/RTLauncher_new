use super::is_legacy_neoforge_mc;
use crate::downloader::concurrent_download::{self, DownloadTask};
use anyhow::{Context, Result};
use std::path::PathBuf;

/// 生成 NeoForge 安装器的候选下载地址：官方 maven 优先，BMCL 镜像兜底；
/// 1.20.1 的版本优先走旧坐标 `net.neoforged:forge`，减少一次必然 404 的请求。
pub(super) fn neoforge_installer_urls(mc_version: &str, neoforge_version: &str) -> Vec<String> {
    let legacy_prefix = format!("{}-", mc_version);
    let mut coords: Vec<(&str, String)> = Vec::new();
    if neoforge_version.starts_with(&legacy_prefix) {
        coords.push(("forge", neoforge_version.to_string()));
        coords.push(("neoforge", neoforge_version.to_string()));
    } else if is_legacy_neoforge_mc(mc_version) {
        // 整合包清单里可能只写 `47.1.106`，旧坐标上的真实版本号是 `1.20.1-47.1.106`
        coords.push(("forge", format!("{}{}", legacy_prefix, neoforge_version)));
        coords.push(("forge", neoforge_version.to_string()));
        coords.push(("neoforge", neoforge_version.to_string()));
    } else {
        coords.push(("neoforge", neoforge_version.to_string()));
        coords.push(("forge", neoforge_version.to_string()));
    }
    let hosts = [
        "https://maven.neoforged.net/releases",
        "https://bmclapi2.bangbang93.com/maven",
    ];
    let mut urls = Vec::new();
    for host in hosts {
        for (artifact, version) in &coords {
            urls.push(format!(
                "{}/net/neoforged/{}/{}/{}-{}-installer.jar",
                host, artifact, version, artifact, version
            ));
        }
    }
    urls
}

pub(super) async fn download_installer(
    mc_version: &str,
    neoforge_version: &str,
    mc_dir: &PathBuf,
) -> Result<PathBuf> {
    let cache_dir = mc_dir.join("cache").join("neoforge_installer");
    std::fs::create_dir_all(&cache_dir).ok();
    let file_name = format!("neoforge-{}-installer.jar", neoforge_version);
    let target_path = cache_dir.join(&file_name);
    if target_path.exists() {
        return Ok(target_path);
    }
    // NeoForge 有两种 Maven 路径格式：
    //   - 新版（简化版本号，如 20.x.x / 21.x.x / 26.x.x）：
    //     net/neoforged/neoforge/{version}/neoforge-{version}-installer.jar
    //   - 旧版（1.20.1 时代带 MC 前缀，如 1.20.1-47.x.x）：
    //     net/neoforged/forge/{version}/forge-{version}-installer.jar
    // 两个官方源 + 两个 BMCL 镜像都尝试，确保总有一个可用
    let urls = neoforge_installer_urls(mc_version, neoforge_version);
    let task = DownloadTask {
        file_name: file_name.clone(),
        target_dir: cache_dir,
        urls,
        sha1: None,
    };
    concurrent_download::download_one(task)
        .await
        .with_context(|| format!("下载 NeoForge Installer JAR 失败: {}", file_name))
}
