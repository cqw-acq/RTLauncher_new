//! 官方 versions.json：子版本列表与指定版本的文件、tweakClass、依赖库信息

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;

const LITELOADER_VERSIONS_URL: &str = "https://dl.liteloader.com/versions/versions.json";

/// 单个库的定义
#[derive(Debug, Clone)]
pub(super) struct LibraryDef {
    pub(super) name: String,             // maven 格式：group:artifact:version
    pub(super) repo_url: Option<String>, // 自定义仓库 URL（空 = 用默认）
}

#[derive(Debug, Clone)]
pub(super) struct LiteLoaderInfo {
    pub(super) file: String,        // e.g. "liteloader-1.12.2-SNAPSHOT.jar"
    pub(super) version: String,     // e.g. "1.12.2-SNAPSHOT"
    pub(super) tweak_class: String, // e.g. "com.mumfrey.liteloader.launch.LiteLoaderTweaker"
    pub(super) libraries: Vec<LibraryDef>, // 依赖的库，包含 section 级和 artifact 级
    pub(super) repo_url: String,    // 主 Maven repo URL
}

/// 从官方 versions.json 获取指定 MC 版本可用的 LiteLoader 子版本列表
pub(super) async fn fetch_versions_from_json(mc_version: &str) -> Result<Vec<String>> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .context("构造 reqwest 客户端失败")?;
    println!("[LiteLoader] 获取版本列表: GET {}", LITELOADER_VERSIONS_URL);
    let resp = client
        .get(LITELOADER_VERSIONS_URL)
        .send()
        .await
        .context("请求 LiteLoader versions.json 失败")?;
    if !resp.status().is_success() {
        bail!(
            "请求 LiteLoader versions.json 失败，状态码: {}",
            resp.status()
        );
    }
    let text = resp.text().await.context("读取 versions.json 失败")?;
    let root: Value = serde_json::from_str(&text).context("解析 versions.json 失败")?;

    let sub = root
        .get("versions")
        .ok_or_else(|| anyhow!("JSON 中未找到 'versions' 字段"))?;

    let sub_obj = sub
        .get(mc_version)
        .ok_or_else(|| anyhow!("未找到大版本 {} 的配置", mc_version))?;

    let mut results: Vec<String> = Vec::new();

    // Release 版本: 从 artefacts 中拉取
    if let Some(artefacts_val) = sub_obj.get("artefacts") {
        if let Some(artefacts_map) = artefacts_val.as_object() {
            for (_, artifact_val) in artefacts_map {
                if let Some(item_map) = artifact_val.as_object() {
                    for (_, item_val) in item_map {
                        if let Some(obj) = item_val.as_object() {
                            if let Some(ver_val) = obj.get("version") {
                                if let Some(ver_str) = ver_val.as_str() {
                                    results.push(ver_str.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // Snapshot 版本: 从 snapshots 中拉取
    if let Some(snap_val) = sub_obj.get("snapshots") {
        if let Some(snap_obj) = snap_val.as_object() {
            if let Some(lite_obj) = snap_obj.get("com.mumfrey:liteloader") {
                if let Some(lite_map) = lite_obj.as_object() {
                    for (_, v) in lite_map {
                        if let Some(item) = v.as_object() {
                            if let Some(ver_val) = item.get("version") {
                                if let Some(ver_str) = ver_val.as_str() {
                                    results.push(ver_str.to_string());
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    results.sort_by(|a, b| b.cmp(a));
    results.dedup();
    if results.is_empty() {
        bail!("未在 {} 中找到任何可用子版本", mc_version);
    }
    Ok(results)
}

/// 从 library 数组的 JSON 元素中解析 LibraryDef
fn parse_library_entries(libs_arr: &[Value]) -> Vec<LibraryDef> {
    let mut result: Vec<LibraryDef> = Vec::new();
    for lib in libs_arr {
        if let Some(name) = lib.get("name").and_then(|v| v.as_str()) {
            let url = lib
                .get("url")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            result.push(LibraryDef {
                name: name.to_string(),
                repo_url: url,
            });
        }
    }
    result
}

/// 从 versions.json 解析 LiteLoader 的详细信息（文件、tweak 类、库依赖）
pub(super) async fn fetch_liteloader_info(
    mc_version: &str,
    lite_version: &str,
) -> Result<LiteLoaderInfo> {
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .context("构造 reqwest 客户端失败")?;
    let resp = client
        .get(LITELOADER_VERSIONS_URL)
        .send()
        .await
        .context("请求 LiteLoader versions.json 失败")?;
    if !resp.status().is_success() {
        bail!(
            "请求 LiteLoader versions.json 失败，状态码: {}",
            resp.status()
        );
    }
    let text = resp.text().await.context("读取 versions.json 失败")?;
    let root: Value = serde_json::from_str(&text).context("解析 versions.json 失败")?;

    let sub_obj = root
        .get("versions")
        .and_then(|v| v.get(mc_version))
        .ok_or_else(|| anyhow!("versions.json 中未找到 MC 版本 {}", mc_version))?;

    // repo URL
    let repo_url = sub_obj
        .get("repo")
        .and_then(|v| v.get("url"))
        .and_then(|v| v.as_str())
        .unwrap_or("http://dl.liteloader.com/versions/")
        .to_string();

    // 先尝试在 artefacts (release) 中查找
    let mut info_obj: Option<&Value> = None;
    let mut section_key: Option<String> = None; // 记录是在 "artefacts" 还是 "snapshots" 中找到的

    if let Some(artefacts_val) = sub_obj.get("artefacts") {
        if let Some(artefacts_map) = artefacts_val.as_object() {
            for (_, artifact_val) in artefacts_map {
                if let Some(item_map) = artifact_val.as_object() {
                    for (_, item_val) in item_map {
                        if let Some(obj) = item_val.as_object() {
                            if let Some(v) = obj.get("version") {
                                if v.as_str() == Some(lite_version) {
                                    info_obj = Some(item_val);
                                    section_key = Some("artefacts".to_string());
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 再尝试在 snapshots 中查找
    if info_obj.is_none() {
        if let Some(snap_val) = sub_obj.get("snapshots") {
            if let Some(snap_obj) = snap_val.as_object() {
                if let Some(lite_obj) = snap_obj.get("com.mumfrey:liteloader") {
                    if let Some(lite_map) = lite_obj.as_object() {
                        for (_, v) in lite_map {
                            if let Some(obj) = v.as_object() {
                                if let Some(vv) = obj.get("version") {
                                    if vv.as_str() == Some(lite_version) {
                                        info_obj = Some(v);
                                        section_key = Some("snapshots".to_string());
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    let info_obj = info_obj
        .ok_or_else(|| anyhow!("versions.json 中未找到 LiteLoader 版本 {}", lite_version))?;

    // 解析 tweakClass
    let tweak_class = info_obj
        .get("tweakClass")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("未找到 tweakClass"))?
        .to_string();

    // 解析 file
    let file = info_obj
        .get("file")
        .and_then(|v| v.as_str())
        .ok_or_else(|| anyhow!("未找到 file"))?
        .to_string();

    // 收集 libraries：先 section 级，再 artifact 级，去重
    let mut libraries: Vec<LibraryDef> = Vec::new();
    let mut seen_names: Vec<String> = Vec::new();

    // 1. section 级 libraries (snapshots.libraries 或 artefacts.libraries)
    if let Some(sec_key) = &section_key {
        if let Some(sec_val) = sub_obj.get(sec_key) {
            if let Some(libs_val) = sec_val.get("libraries") {
                if let Some(libs_arr) = libs_val.as_array() {
                    for def in parse_library_entries(libs_arr) {
                        if !seen_names.contains(&def.name) {
                            seen_names.push(def.name.clone());
                            libraries.push(def);
                        }
                    }
                }
            }
        }
    }

    // 2. artifact 级 libraries (每个具体版本内的 libraries)
    if let Some(libs_val) = info_obj.get("libraries") {
        if let Some(libs_arr) = libs_val.as_array() {
            for def in parse_library_entries(libs_arr) {
                if !seen_names.contains(&def.name) {
                    seen_names.push(def.name.clone());
                    libraries.push(def);
                }
            }
        }
    }

    println!(
        "[LiteLoader] 解析到 {} 个依赖库: {:?}",
        libraries.len(),
        libraries.iter().map(|l| l.name.clone()).collect::<Vec<_>>()
    );

    Ok(LiteLoaderInfo {
        file,
        version: lite_version.to_string(),
        tweak_class,
        libraries,
        repo_url,
    })
}
