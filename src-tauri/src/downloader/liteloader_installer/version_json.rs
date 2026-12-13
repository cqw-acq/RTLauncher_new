//! 生成 LiteLoader 版本的 version.json

use super::libraries::ResolvedLibrary;
use super::manifest::LiteLoaderInfo;
use serde_json::{json, Value};

/// 构造 version.json（inheritsFrom + launchwrapper + tweaker + 所有库）
/// 每个库都带 downloads.artifact.path，使用解析后的实际文件名
pub(super) fn build_version_json(
    mc_version: &str,
    lite_version: &str,
    info: &LiteLoaderInfo,
    resolved_libs: &[ResolvedLibrary],
) -> Value {
    let mut libraries: Vec<Value> = Vec::new();

    for r in resolved_libs {
        let rel_path = r.relative_path();

        // 构造下载 URL 列表（fallback 多源，供下载模块使用）
        // 但 version.json 中只写主 URL 和 path
        libraries.push(json!({
            "name": r.name,
            "url": r.repo_url,
            "downloads": {
                "artifact": {
                    "path": rel_path,
                    "url": r.jar_url
                }
            }
        }));
    }

    json!({
        "id": format!("{}-{}-liteloader", mc_version, lite_version),
        "time": "2024-01-01T00:00:00+0000",
        "releaseTime": "2017-11-28T12:00:00+0000",
        "type": "release",
        "mainClass": "net.minecraft.launchwrapper.Launch",
        "inheritsFrom": mc_version,
        "arguments": {
            "game": [
                "--tweakClass", info.tweak_class
            ],
            "jvm": []
        },
        "libraries": libraries
    })
}
