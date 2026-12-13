//! 并发下载 LiteLoader runtime jar 与依赖库（多源 fallback）

use super::libraries::{parse_maven_coords, ResolvedLibrary};
use crate::downloader::concurrent_download::{self, DownloadTask};
use anyhow::Result;
use std::path::Path;

/// 构造 LiteLoader runtime jar 的下载 URL 列表
fn get_runtime_jar_urls(mc_version: &str, file_name: &str) -> Vec<String> {
    let mut urls = Vec::new();
    // 1. Jenkins 官方 build (支持 Range，可分块下载)
    urls.push(format!(
        "https://jenkins.liteloader.com/job/LiteLoader%20{}/lastSuccessfulBuild/artifact/build/libs/{}",
        mc_version, file_name
    ));
    // 2. dl.liteloader.com 官方 maven 路径作为 fallback
    urls.push(format!(
        "http://dl.liteloader.com/versions/com/mumfrey/liteloader/{}/{}",
        mc_version, file_name
    ));
    urls
}

/// 并发下载 LiteLoader runtime jar 和 所有依赖库
/// 使用解析后的 ResolvedLibrary 列表，确保下载文件名与 version.json 中的 path 一致
pub(super) async fn download_all_libraries(
    resolved_libs: &[ResolvedLibrary],
    mc_version: &str,
    mc_dir: &Path,
) -> Result<()> {
    let mut tasks: Vec<DownloadTask> = Vec::new();

    for r in resolved_libs {
        let (_, _, _, sub_path) = parse_maven_coords(&r.name)?;
        let library_dir = mc_dir.join("libraries").join(&sub_path);

        // 为每个库构造多源 fallback URL
        let mut urls: Vec<String> = Vec::new();
        urls.push(r.jar_url.clone()); // 主 URL（解析后的准确 URL）

        // 添加 fallback 源
        let (group, artifact, version, _) = parse_maven_coords(&r.name)?;
        if r.name.starts_with("net.minecraft") {
            let jar_name = format!("{}-{}.jar", artifact, version);
            urls.push(format!(
                "https://libraries.minecraft.net/{}/{}/{}/{}",
                group, artifact, version, jar_name
            ));
            urls.push(format!(
                "https://bmclapi2.bangbang93.com/maven/{}/{}/{}/{}",
                group, artifact, version, jar_name
            ));
        } else if r.name.starts_with("org.spongepowered") && version.contains("SNAPSHOT") {
            // SNAPSHOT: 添加常见 fallback timestamps
            let base = version.trim_end_matches("-SNAPSHOT");
            let known_fallbacks = [
                ("20171010.121826", "8"),
                ("20170527.013711", "1"),
                ("20170914.181344", "1"),
            ];
            for (ts, bn) in &known_fallbacks {
                let jar = format!("{}-{}-{}-{}.jar", artifact, base, ts, bn);
                let url = format!(
                    "https://repo.spongepowered.org/maven/{}/{}/{}/{}",
                    group, artifact, version, jar
                );
                if !urls.contains(&url) {
                    urls.push(url);
                }
            }
        } else if !r.name.starts_with("com.mumfrey") {
            // 标准 Maven 库
            let jar_name = format!("{}-{}.jar", artifact, version);
            urls.push(format!(
                "https://maven.aliyun.com/repository/public/{}/{}/{}/{}",
                group, artifact, version, jar_name
            ));
            urls.push(format!(
                "https://repo1.maven.org/maven2/{}/{}/{}/{}",
                group, artifact, version, jar_name
            ));
        } else {
            // LiteLoader runtime jar: 添加 Jenkins fallback
            let runtime_urls = get_runtime_jar_urls(mc_version, &r.jar_file_name);
            for u in runtime_urls {
                if !urls.contains(&u) {
                    urls.push(u);
                }
            }
        }

        println!(
            "[LiteLoader] 下载: {} -> {} ({} 个源)",
            r.name,
            r.jar_file_name,
            urls.len()
        );
        for (i, url) in urls.iter().enumerate() {
            println!("  [{}/{}] {}", i + 1, urls.len(), url);
        }
        tasks.push(DownloadTask {
            file_name: r.jar_file_name.clone(),
            target_dir: library_dir,
            urls,
            sha1: None,
        });
    }

    println!("[LiteLoader] 总共需要下载 {} 个文件", tasks.len());

    let res = concurrent_download::download_all(tasks, None).await;
    println!(
        "[LiteLoader] 库下载完成: 成功 {} 个, 失败 {} 个",
        res.success_count,
        res.failures.len()
    );
    if !res.failures.is_empty() {
        for f in &res.failures {
            println!("  - 失败: {} ({})", f.file_name, f.error);
        }
    }
    Ok(())
}
