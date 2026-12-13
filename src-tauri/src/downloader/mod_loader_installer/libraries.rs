use super::download::download_if_missing;
use super::paths::maven_to_path;
use super::{InstallProfile, ProfileLibrary};
use anyhow::Result;
use std::fs;
use std::path::{Path, PathBuf};

pub struct LibraryDownloadPlan<'a> {
    pub name: String,
    pub path: PathBuf,
    pub url: String,
    pub _lib: &'a ProfileLibrary,
}
pub fn collect_library_plan<'a>(
    profile: &'a InstallProfile,
    libraries_dir: &Path,
    default_mirrors: &[&str],
) -> Vec<LibraryDownloadPlan<'a>> {
    let mut plans = Vec::new();
    for lib in &profile.libraries {
        if let Some(false) = lib.clientreq {
            continue;
        }
        if lib.name.contains(":natives-") || lib.name.contains(":natives-") {}
        let (path, url) = if let Some(dl) = &lib.downloads {
            if let Some(artifact) = &dl.artifact {
                let path = libraries_dir.join(&artifact.path);
                let url = artifact.url.clone();
                (path, url)
            } else {
                let rel = maven_to_path(&lib.name);
                let base = lib
                    .url
                    .as_deref()
                    .unwrap_or(default_mirrors[0].trim_end_matches('/'));
                (libraries_dir.join(&rel), format!("{}/{}", base, rel))
            }
        } else {
            let rel = maven_to_path(&lib.name);
            let base = lib
                .url
                .as_deref()
                .unwrap_or(default_mirrors[0].trim_end_matches('/'));
            (libraries_dir.join(&rel), format!("{}/{}", base, rel))
        };
        plans.push(LibraryDownloadPlan {
            name: lib.name.clone(),
            path,
            url,
            _lib: lib,
        });
    }
    plans
}
pub async fn download_libraries_async(
    profile: &InstallProfile,
    libraries_dir: &Path,
    default_mirrors: &[&str],
) -> Result<usize> {
    let plans = collect_library_plan(profile, libraries_dir, default_mirrors);
    let mut tasks: Vec<crate::downloader::concurrent_download::DownloadTask> =
        Vec::with_capacity(plans.len());
    let mut already_existing = 0usize;
    for plan in &plans {
        if plan.path.exists()
            && fs::metadata(&plan.path)
                .map(|m| m.len() > 0)
                .unwrap_or(false)
        {
            already_existing += 1;
            continue;
        }
        let mut urls: Vec<String> = Vec::with_capacity(1 + default_mirrors.len());
        urls.push(plan.url.clone());
        for mirror in default_mirrors {
            let rel = maven_to_path(&plan.name);
            urls.push(format!("{}/{}", mirror.trim_end_matches('/'), rel));
        }
        let target_dir = plan
            .path
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| libraries_dir.to_path_buf());
        let file_name = plan
            .path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        tasks.push(crate::downloader::concurrent_download::DownloadTask {
            file_name,
            target_dir,
            urls,
            sha1: None,
        });
    }
    if tasks.is_empty() {
        return Ok(already_existing);
    }
    println!(
        "  并行下载 {} 个库文件（已有 {} 个跳过）",
        tasks.len(),
        already_existing
    );
    let result = crate::downloader::concurrent_download::download_all(tasks, None).await;
    for failure in &result.failures {
        println!(
            "  警告：库 {} 下载失败：{}",
            failure.file_name, failure.error
        );
    }
    Ok(already_existing + result.success_count)
}
#[allow(dead_code)]
pub fn download_libraries(
    profile: &InstallProfile,
    libraries_dir: &Path,
    default_mirrors: &[&str],
) -> Result<usize> {
    let plans = collect_library_plan(profile, libraries_dir, default_mirrors);
    let mut downloaded = 0usize;
    for plan in &plans {
        let mut last_err = None;
        let mut tried_main = false;
        for mirror in default_mirrors {
            let url = if !tried_main {
                tried_main = true;
                plan.url.clone()
            } else {
                let rel = maven_to_path(&plan.name);
                format!("{}/{}", mirror.trim_end_matches('/'), rel)
            };
            match download_if_missing(&url, &plan.path) {
                Ok(_) => {
                    downloaded += 1;
                    last_err = None;
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                }
            }
        }
        if let Some(e) = last_err {
            println!("  警告：库 {} 下载失败：{}", plan.name, e);
        }
    }
    Ok(downloaded)
}
