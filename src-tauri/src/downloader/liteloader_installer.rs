//! LiteLoader 加载器：版本列表 + 下载 + 安装
//!
//! 依赖库（1.12.2-SNAPSHOT 版本）：
//!   - net.minecraft:launchwrapper:1.12
//!   - org.spongepowered:mixin:0.7.4-SNAPSHOT  (从 https://repo.spongepowered.org/maven/)
//!   - org.ow2.asm:asm-all:5.2
//!   - com.mumfrey:liteloader:1.12.2-SNAPSHOT    (Jenkins runtime jar)

mod download;
mod libraries;
mod manifest;
mod version_json;

use anyhow::{Context, Result};
use download::download_all_libraries;
use libraries::resolve_all_library_filenames;
use manifest::{fetch_liteloader_info, fetch_versions_from_json};
use std::fs;
use std::path::PathBuf;
use version_json::build_version_json;

pub async fn get_liteloader_versions(mc_version: &str) -> Result<Vec<String>> {
    fetch_versions_from_json(mc_version).await
}

fn parse_mc_prefix(ver: &str) -> String {
    let mut prefix = String::new();
    for c in ver.chars() {
        if c == '-' || c == '_' {
            break;
        }
        prefix.push(c);
    }
    prefix
}

/// 安装 LiteLoader（主函数，供 Tauri handler 调用）
/// 流程: 解析库信息 -> 解析 SNAPSHOT 实际文件名 -> 生成 version.json (含正确 path) -> 下载
pub async fn install_liteloader(
    mc_version: &str,
    lite_version: &str,
    mc_dir: &str,
    _java_path: &str,
    progress_tx: Option<tokio::sync::mpsc::Sender<f64>>,
) -> Result<String> {
    let mc_path = PathBuf::from(mc_dir);

    println!(
        "[LiteLoader] 开始安装: MC={}, LiteLoader={}",
        mc_version, lite_version
    );

    // 阶段 1: 从 versions.json 获取 LiteLoader 信息
    if let Some(tx) = progress_tx.as_ref() {
        let _ = tx.try_send(0.05);
    }
    let info = fetch_liteloader_info(mc_version, lite_version)
        .await
        .with_context(|| format!("获取 LiteLoader {} 信息失败", lite_version))?;
    println!(
        "[LiteLoader] 信息: file={}, version={}, tweakClass={}",
        info.file, info.version, info.tweak_class
    );

    // 阶段 2: 解析所有库的实际文件名（重点: SNAPSHOT 版本需要解析 maven-metadata.xml）
    // 这是 PCL/HMCL 等标准启动器的做法: 先搞清楚文件到底叫什么，再写 version.json，再下载
    if let Some(tx) = progress_tx.as_ref() {
        let _ = tx.try_send(0.1);
    }
    let resolved_libs = resolve_all_library_filenames(&info, mc_version)
        .await
        .context("解析 SNAPSHOT 库文件名失败")?;

    // 阶段 3: 生成版本目录 + version.json（每个库包含 downloads.artifact.path，使用解析后的文件名）
    if let Some(tx) = progress_tx.as_ref() {
        let _ = tx.try_send(0.15);
    }
    let version_id = format!("{}-{}-liteloader", mc_version, lite_version);
    let versions_dir = mc_path.join("versions").join(&version_id);
    fs::create_dir_all(&versions_dir)
        .with_context(|| format!("创建版本目录失败: {:?}", versions_dir))?;

    let version_json = build_version_json(mc_version, lite_version, &info, &resolved_libs);
    let json_path = versions_dir.join(format!("{}.json", version_id));
    let json_str =
        serde_json::to_string_pretty(&version_json).context("序列化 version.json 失败")?;
    fs::write(&json_path, &json_str)
        .with_context(|| format!("写入 version.json 失败: {:?}", json_path))?;
    println!("[LiteLoader] version.json 已生成: {:?}", json_path);

    // 阶段 4: 并发下载所有 libraries（使用解析后的文件名，与 version.json 中的 path 完全一致）
    if let Some(tx) = progress_tx.as_ref() {
        let _ = tx.try_send(0.2);
    }
    download_all_libraries(&resolved_libs, mc_version, &mc_path).await?;

    if let Some(tx) = progress_tx.as_ref() {
        let _ = tx.try_send(1.0);
    }

    println!("[LiteLoader] 安装完成: {}", version_id);
    Ok(version_id)
}

#[cfg(test)]
mod tests {
    use super::libraries::join_url;
    use super::manifest::{LibraryDef, LiteLoaderInfo};
    use super::*;

    #[test]
    fn join_url_keeps_exactly_one_separator() {
        assert_eq!(
            join_url("https://libraries.minecraft.net/", "net/minecraft/a.jar"),
            "https://libraries.minecraft.net/net/minecraft/a.jar"
        );
        assert_eq!(
            join_url("https://libraries.minecraft.net", "net/minecraft/a.jar"),
            "https://libraries.minecraft.net/net/minecraft/a.jar"
        );
        assert_eq!(
            join_url("https://repo.example/maven//", "/org/a.jar"),
            "https://repo.example/maven/org/a.jar"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 1)]
    async fn resolved_library_urls_have_a_separator_between_repo_and_path() {
        // 本地 E2E 装出来的 json 里 url 是 https://libraries.minecraft.netnet/minecraft/...、
        // .../build/libsliteloader-1.12.2-SNAPSHOT.jar 这种少了一个斜杠的地址。
        // 这里只用非 SNAPSHOT 依赖，避免测试访问网络。
        let info = LiteLoaderInfo {
            file: "liteloader-1.12.2-SNAPSHOT.jar".to_string(),
            version: "1.12.2-SNAPSHOT".to_string(),
            tweak_class: "com.mumfrey.liteloader.launch.LiteLoaderTweaker".to_string(),
            libraries: vec![
                LibraryDef {
                    name: "net.minecraft:launchwrapper:1.12".to_string(),
                    repo_url: Some("https://libraries.minecraft.net/".to_string()),
                },
                LibraryDef {
                    name: "org.ow2.asm:asm-all:5.2".to_string(),
                    repo_url: None,
                },
            ],
            repo_url: "http://dl.liteloader.com/versions/".to_string(),
        };

        let resolved = resolve_all_library_filenames(&info, "1.12.2")
            .await
            .unwrap();
        let urls: Vec<&str> = resolved.iter().map(|r| r.jar_url.as_str()).collect();
        assert_eq!(
            urls,
            vec![
                "https://libraries.minecraft.net/net/minecraft/launchwrapper/1.12/launchwrapper-1.12.jar",
                "https://maven.aliyun.com/repository/public/org/ow2/asm/asm-all/5.2/asm-all-5.2.jar",
                "https://jenkins.liteloader.com/job/LiteLoader%201.12.2/lastSuccessfulBuild/artifact/build/libs/liteloader-1.12.2-SNAPSHOT.jar",
            ]
        );

        let json = build_version_json("1.12.2", "1.12.2-SNAPSHOT", &info, &resolved);
        let libs = json["libraries"].as_array().unwrap();
        assert_eq!(libs.len(), urls.len());
        for (lib, expected) in libs.iter().zip(&urls) {
            assert_eq!(
                lib["downloads"]["artifact"]["url"].as_str(),
                Some(*expected)
            );
        }
        assert_eq!(
            libs[2]["downloads"]["artifact"]["path"].as_str(),
            Some("com/mumfrey/liteloader/1.12.2-SNAPSHOT/liteloader-1.12.2-SNAPSHOT.jar")
        );
    }
}
