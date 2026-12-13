//! 依赖库解析：maven 坐标、SNAPSHOT 实际文件名、完整下载地址

use super::manifest::LiteLoaderInfo;
use anyhow::{bail, Context, Result};

/// 拼接仓库地址与相对路径，保证两者之间恰好一个 `/`。
/// 以前直接 `trim_end_matches('/')` 后拼接，丢了分隔符，写进 version.json 的
/// 地址变成 `https://libraries.minecraft.netnet/minecraft/...`。
pub(super) fn join_url(base: &str, relative: &str) -> String {
    format!(
        "{}/{}",
        base.trim_end_matches('/'),
        relative.trim_start_matches('/')
    )
}

/// 将 maven 坐标 (group:artifact:version) 解析为文件路径和 jar 名
pub(super) fn parse_maven_coords(name: &str) -> Result<(String, String, String, String)> {
    let parts: Vec<&str> = name.split(':').collect();
    if parts.len() != 3 {
        bail!("无效的 maven 坐标: {}", name);
    }
    let group = parts[0].replace('.', "/");
    let artifact = parts[1].to_string();
    let version = parts[2].to_string();
    let sub_path = format!("{}/{}/{}", group, artifact, version);
    Ok((group, artifact, version, sub_path))
}

/// 获取 snapshot jar 实际文件名（通过 maven-metadata.xml）
async fn resolve_snapshot_jar_name(
    repo_url: &str,
    group: &str,
    artifact: &str,
    version: &str,
) -> Result<Option<String>> {
    let metadata_url = format!(
        "{}/{}/{}/{}/maven-metadata.xml",
        repo_url.trim_end_matches('/'),
        group,
        artifact,
        version
    );

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .context("构造 reqwest 客户端失败")?;

    println!("[LiteLoader] 解析 snapshot: {}", metadata_url);
    match client.get(&metadata_url).send().await {
        Ok(resp) => {
            if !resp.status().is_success() {
                return Ok(None);
            }
            let text = match resp.text().await {
                Ok(t) => t,
                Err(_) => return Ok(None),
            };
            // 查找 <timestamp> 和 <buildNumber>
            let ts = text.find("<timestamp>").and_then(|i| {
                text[i + 11..]
                    .find("</timestamp>")
                    .map(|j| text[i + 11..i + 11 + j].trim().to_string())
            });
            let bn = text.find("<buildNumber>").and_then(|i| {
                text[i + 13..]
                    .find("</buildNumber>")
                    .map(|j| text[i + 13..i + 13 + j].trim().to_string())
            });

            match (ts, bn) {
                (Some(ts_val), Some(bn_val)) => {
                    let base = version.trim_end_matches("-SNAPSHOT");
                    let full_jar = format!("{}-{}-{}-{}.jar", artifact, base, ts_val, bn_val);
                    println!(
                        "[LiteLoader] snapshot 解析: timestamp={}, buildNumber={}",
                        ts_val, bn_val
                    );
                    return Ok(Some(full_jar));
                }
                _ => {}
            }
            Ok(None)
        }
        Err(_) => Ok(None),
    }
}

/// 单个库的实际文件信息（用于生成 version.json 的 downloads.artifact）
#[derive(Debug, Clone)]
pub(super) struct ResolvedLibrary {
    pub(super) name: String,          // maven 坐标
    pub(super) repo_url: String,      // 下载仓库 URL
    pub(super) jar_file_name: String, // 实际 jar 文件名（SNAPSHOT 已解析为实际文件名）
    pub(super) jar_url: String,       // 完整下载 URL
}

impl ResolvedLibrary {
    pub(super) fn relative_path(&self) -> String {
        let parts: Vec<&str> = self.name.split(':').collect();
        let group = parts[0].replace('.', "/");
        let artifact = parts[1];
        let version = parts[2];
        format!("{}/{}/{}/{}", group, artifact, version, self.jar_file_name)
    }
}

/// 解析所有依赖库的实际文件名（SNAPSHOT 版本需要动态解析）
pub(super) async fn resolve_all_library_filenames(
    info: &LiteLoaderInfo,
    mc_version: &str,
) -> Result<Vec<ResolvedLibrary>> {
    let mut resolved: Vec<ResolvedLibrary> = Vec::new();

    // 1. 依赖库
    for lib in &info.libraries {
        let (group, artifact, version, _) = parse_maven_coords(&lib.name)?;

        // 确定主 repo URL
        let repo_url = if let Some(url) = &lib.repo_url {
            if url.trim().is_empty() {
                if lib.name.starts_with("net.minecraft") {
                    "https://libraries.minecraft.net/".to_string()
                } else {
                    "https://maven.aliyun.com/repository/public/".to_string()
                }
            } else {
                url.clone()
            }
        } else if lib.name.starts_with("net.minecraft") {
            "https://libraries.minecraft.net/".to_string()
        } else if lib.name.starts_with("org.spongepowered") {
            "https://repo.spongepowered.org/maven/".to_string()
        } else {
            "https://maven.aliyun.com/repository/public/".to_string()
        };

        // 如果是 SNAPSHOT 版本，解析实际文件名
        let jar_file_name = if version.contains("SNAPSHOT") {
            // 先尝试通过 maven-metadata.xml 解析
            let mut resolved_name = None;
            if lib.name.starts_with("org.spongepowered") {
                if let Ok(Some(name)) = resolve_snapshot_jar_name(
                    "https://repo.spongepowered.org/maven",
                    &group,
                    &artifact,
                    &version,
                )
                .await
                {
                    resolved_name = Some(name);
                }
            }
            // fallback: 尝试 lite 主 repo
            if resolved_name.is_none() {
                if let Ok(Some(name)) =
                    resolve_snapshot_jar_name(&info.repo_url, &group, &artifact, &version).await
                {
                    resolved_name = Some(name);
                }
            }
            // 最终 fallback: 使用一个已知的常见 SNAPSHOT 文件名
            match resolved_name {
                Some(n) => n,
                None => {
                    // 用已知的常见 fallback
                    let base = version.trim_end_matches("-SNAPSHOT");
                    if lib.name.starts_with("org.spongepowered") {
                        format!("{}-{}-20171010.121826-8.jar", artifact, base)
                    } else {
                        format!("{}-{}.jar", artifact, version)
                    }
                }
            }
        } else {
            format!("{}-{}.jar", artifact, version)
        };

        // 构造完整下载 URL（repo_url + maven 路径 + 文件名）
        let jar_url = join_url(
            &repo_url,
            &format!("{}/{}/{}/{}", group, artifact, version, jar_file_name),
        );

        resolved.push(ResolvedLibrary {
            name: lib.name.clone(),
            repo_url,
            jar_file_name,
            jar_url,
        });
    }

    // 2. LiteLoader 自身 runtime jar
    {
        let name = format!("com.mumfrey:liteloader:{}", info.version);
        let lite_repo_url = format!(
            "https://jenkins.liteloader.com/job/LiteLoader%20{}/lastSuccessfulBuild/artifact/build/libs/",
            mc_version
        );
        // LiteLoader 的 file 字段已经是实际文件名
        let jar_file_name = info.file.clone();
        let jar_url = join_url(&lite_repo_url, &jar_file_name);
        resolved.push(ResolvedLibrary {
            name,
            repo_url: lite_repo_url,
            jar_file_name,
            jar_url,
        });
    }

    println!("[LiteLoader] 已解析 {} 个库的实际文件名:", resolved.len());
    for r in &resolved {
        println!("  - {} -> {}", r.name, r.jar_file_name);
    }
    Ok(resolved)
}
