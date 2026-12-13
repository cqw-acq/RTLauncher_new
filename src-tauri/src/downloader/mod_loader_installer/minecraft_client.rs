use super::paths::maven_to_path;
use anyhow::{anyhow, Context, Result};
use std::fs;
use std::path::{Path, PathBuf};

async fn fetch_minecraft_version_package(mc_version: &str) -> Result<serde_json::Value> {
    let client = crate::http_client::shared_client().await;
    let manifest_url = "https://launchermeta.mojang.com/mc/game/version_manifest.json";
    let manifest: serde_json::Value = client
        .get(manifest_url)
        .send()
        .await
        .with_context(|| format!("请求 {} 失败", manifest_url))?
        .json()
        .await
        .context("解析 version_manifest.json 失败")?;
    let versions = manifest["versions"]
        .as_array()
        .ok_or_else(|| anyhow!("缺少 versions 数组"))?;
    let package_url = versions
        .iter()
        .find(|v| v["id"].as_str() == Some(mc_version))
        .and_then(|v| v["url"].as_str().map(|s| s.to_string()))
        .ok_or_else(|| anyhow!("未在 Mojang 版本清单中找到 Minecraft {}", mc_version))?;
    let package: serde_json::Value = client
        .get(&package_url)
        .send()
        .await
        .with_context(|| format!("请求 {} 失败", package_url))?
        .json()
        .await
        .context("解析 Minecraft package.json 失败")?;
    Ok(package)
}
pub async fn ensure_minecraft_client_jar_async(
    mc_version: &str,
    libraries_dir: &Path,
) -> Result<PathBuf> {
    let rel = maven_to_path(&format!("net.minecraft:client:{}@jar", mc_version));
    let target = libraries_dir.join(&rel);
    if target.exists() && fs::metadata(&target).map(|m| m.len() > 0).unwrap_or(false) {
        return Ok(target);
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).ok();
    }
    let package = fetch_minecraft_version_package(mc_version).await?;
    let client_url = package["downloads"]["client"]["url"]
        .as_str()
        .ok_or_else(|| anyhow!("package.json 缺少 downloads.client.url"))?
        .to_string();
    println!(
        "  下载原版 Minecraft {} client jar → {}",
        mc_version,
        target.display()
    );
    let task = crate::downloader::concurrent_download::DownloadTask {
        file_name: target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
        target_dir: target
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| libraries_dir.to_path_buf()),
        urls: vec![client_url],
        sha1: package["downloads"]["client"]["sha1"]
            .as_str()
            .map(|s| s.to_string()),
    };
    crate::downloader::concurrent_download::download_one(task)
        .await
        .map(|_| target)
}
pub async fn ensure_minecraft_client_mappings_async(
    mc_version: &str,
    libraries_dir: &Path,
) -> Result<PathBuf> {
    let rel = maven_to_path(&format!("net.minecraft:client:{}:mappings@txt", mc_version));
    let target = libraries_dir.join(&rel);
    if target.exists() && fs::metadata(&target).map(|m| m.len() > 0).unwrap_or(false) {
        return Ok(target);
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).ok();
    }
    let package = fetch_minecraft_version_package(mc_version).await?;
    let mapping_url = package["downloads"]["client_mappings"]["url"]
        .as_str()
        .or_else(|| package["downloads"]["server_mappings"]["url"].as_str())
        .ok_or_else(|| anyhow!("package.json 缺少 client_mappings"))?
        .to_string();
    println!(
        "  下载原版 Minecraft {} client mappings → {}",
        mc_version,
        target.display()
    );
    let task = crate::downloader::concurrent_download::DownloadTask {
        file_name: target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
        target_dir: target
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| libraries_dir.to_path_buf()),
        urls: vec![mapping_url],
        sha1: None,
    };
    crate::downloader::concurrent_download::download_one(task)
        .await
        .map(|_| target)
}
