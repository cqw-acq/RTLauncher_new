use anyhow::{anyhow, Context, Result};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

async fn http_client_async() -> Result<reqwest::Client> {
    Ok(crate::http_client::shared_client().await.as_ref().clone())
}
async fn download_if_missing_async(url: &str, target: &Path) -> Result<()> {
    if target.exists() && fs::metadata(target).map(|m| m.len() > 0).unwrap_or(false) {
        return Ok(());
    }
    let url_str = url.to_string();
    let target_buf = target.to_path_buf();
    crate::downloader::concurrent_download::download_one(
        crate::downloader::concurrent_download::DownloadTask {
            file_name: target_buf
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default(),
            target_dir: target_buf
                .parent()
                .map(|p| p.to_path_buf())
                .unwrap_or_else(|| PathBuf::from(".")),
            urls: vec![url_str],
            sha1: None,
        },
    )
    .await
    .map(|_| ())
    .with_context(|| format!("下载 {} 失败", url))
}
#[allow(dead_code)]
pub(super) fn download_if_missing(url: &str, target: &Path) -> Result<()> {
    use reqwest::blocking::Client as BClient;
    if target.exists() && fs::metadata(target).map(|m| m.len() > 0).unwrap_or(false) {
        return Ok(());
    }
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).ok();
    }
    let client = BClient::builder()
        .user_agent("RTLauncher/1.0")
        .build()
        .context("Failed to build reqwest blocking client ")?;
    let mut resp = client
        .get(url)
        .send()
        .with_context(|| format!("请求下载 {} 失败", url))?;
    if !resp.status().is_success() {
        return Err(anyhow!("下载 {} 失败，HTTP 状态码: {}", url, resp.status()));
    }
    let mut bytes = Vec::new();
    resp.read_to_end(&mut bytes)
        .with_context(|| format!("读取 {} 响应体失败", url))?;
    let mut file =
        File::create(target).with_context(|| format!("创建文件 {} 失败", target.display()))?;
    file.write_all(&bytes)?;
    drop(file);
    Ok(())
}
#[allow(dead_code)]
async fn download_url_async(url: &str, target: &Path) -> Result<()> {
    let task = crate::downloader::concurrent_download::DownloadTask {
        file_name: target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
        target_dir: target
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| PathBuf::from(".")),
        urls: vec![url.to_string()],
        sha1: None,
    };
    crate::downloader::concurrent_download::download_one(task)
        .await
        .map(|_| ())
}
