use super::InstanceData;
use std::path::Path;

// ── 辅助工具 ─────────────────────────────────────────────────

/// 根据 mainClass 推断加载器类型
fn detect_loader_from_main_class(main_class: &str) -> &'static str {
    let mc = main_class.to_lowercase();
    if mc.contains("optifine") {
        "OptiFine"
    } else if mc.contains("quiltmc") || mc.contains("quilt") {
        "Quilt"
    } else if mc.contains("fabricmc") || mc.contains("knot") {
        "Fabric"
    } else if mc.contains("neoforged") {
        "NeoForge"
    } else if mc.contains("bootstraplauncher")
        || mc.contains("modlauncher")
        || mc.contains("minecraftforge")
    {
        "Forge"
    } else if mc.contains("liteloader") {
        "LiteLoader"
    } else {
        "Vanilla"
    }
}

/// 从加载器库坐标推断加载器类型（比 mainClass 更可靠）。
///
/// NeoForge 与 Forge 的 mainClass 同为 `cpw.mods.bootstraplauncher.BootstrapLauncher`，
/// 无法区分；而库坐标是各自独占的：
/// - NeoForge: `net.neoforged:fancymodloader:*` / `net.neoforged:neoforge:*` /
///             `net.neoforged:fmlloader:*` / `net.neoforged:forge:*`（早期版本）
/// - Forge: `net.minecraftforge:forge:*` / `net.minecraftforge:fmlloader:*`
///
/// 注意：
/// - `net.minecraftforge:srgutils`、`cpw.mods:modlauncher`、
///   `cpw.mods:bootstraplauncher` 是两者共用库，不能作为 Forge 判据。
/// - 只要出现任何 net.neoforged:* loader 坐标就直接返回 NeoForge，
///   比 Forge 的 net.minecraftforge:forge/fmlloader 判据优先级更高。
fn detect_loader_from_libraries(json: &serde_json::Value) -> Option<&'static str> {
    let mut has_forge_fml = false;

    let mut scan_libraries = |libs: &[serde_json::Value]| -> Option<&'static str> {
        for library in libs {
            let Some(name) = library.get("name").and_then(|v| v.as_str()) else {
                continue;
            };
            let name = name.to_lowercase();
            if name.starts_with("net.neoforged:fancymodloader:")
                || name.starts_with("net.neoforged:neoforge:")
                || name.starts_with("net.neoforged:fmlloader:")
                || name.starts_with("net.neoforged:forge:")
                || name.starts_with("net.neoforged:fml:")
            {
                return Some("NeoForge");
            }
            if name.starts_with("net.minecraftforge:forge:")
                || name.starts_with("net.minecraftforge:fmlloader:")
            {
                has_forge_fml = true;
            }
            if name.starts_with("net.fabricmc:loader:")
                || name.starts_with("net.fabricmc:fabric-loader:")
            {
                return Some("Fabric");
            }
            if name.starts_with("org.quiltmc:quilt-loader:") {
                return Some("Quilt");
            }
            if name.starts_with("com.mumfrey:liteloader:") {
                return Some("LiteLoader");
            }
        }
        None
    };

    if let Some(libs) = json.get("libraries").and_then(|v| v.as_array()) {
        if let Some(result) = scan_libraries(libs) {
            return Some(result);
        }
    }

    if let Some(patches) = json.get("patches").and_then(|v| v.as_array()) {
        for patch in patches {
            if let Some(libs) = patch.get("libraries").and_then(|v| v.as_array()) {
                if let Some(result) = scan_libraries(libs) {
                    return Some(result);
                }
            }
        }
    }

    if has_forge_fml {
        Some("Forge")
    } else {
        None
    }
}

/// 从 version.json 的 arguments.game 参数中推断加载器类型。
///
/// NeoForge 会在 game 参数里携带 Forge 没有的专属键：
/// - `--fml.neoForgeVersion`
/// - `--fml.neoFormVersion`
/// - `--fml.neoForge`（NeoForge 1.20.2+）
///
/// 此外也扫描 json 其他顶层字段中是否出现 `neoforge` / `neoforged` 关键词，
/// 以覆盖某些启动器改写 arguments 后把 NeoForge 痕迹藏在别处的情况。
fn detect_loader_from_arguments(json: &serde_json::Value) -> Option<&'static str> {
    let check_game_args = |args: &[serde_json::Value]| -> Option<&'static str> {
        let mut iter = args.iter().peekable();
        while let Some(arg) = iter.next() {
            let Some(s) = arg.as_str() else { continue };
            let lower = s.to_lowercase();
            if lower == "--fml.neoforgeversion"
                || lower == "--fml.neoformversion"
                || lower == "--fml.neoforge"
            {
                return Some("NeoForge");
            }
            if lower == "--launchtarget" {
                if let Some(next) = iter.peek() {
                    if let Some(target) = next.as_str() {
                        let t = target.to_lowercase();
                        if matches!(
                            t.as_str(),
                            "forgeclient" | "neoforgeclient" | "forgeserver" | "neoforgeserver"
                        ) {
                            return Some("NeoForge");
                        }
                    }
                }
            }
        }
        None
    };

    if let Some(game_args) = json
        .get("arguments")
        .and_then(|v| v.get("game"))
        .and_then(|v| v.as_array())
    {
        if let Some(result) = check_game_args(game_args) {
            return Some(result);
        }
    }

    if let Some(patches) = json.get("patches").and_then(|v| v.as_array()) {
        for patch in patches {
            if let Some(game_args) = patch
                .get("arguments")
                .and_then(|v| v.get("game"))
                .and_then(|v| v.as_array())
            {
                if let Some(result) = check_game_args(game_args) {
                    return Some(result);
                }
            }
        }
    }

    let scan_str = |key: &str| -> Option<&'static str> {
        let v = json.get(key)?.as_str()?.to_lowercase();
        if v.contains("neoforge") || v.contains("neoforged") {
            Some("NeoForge")
        } else {
            None
        }
    };
    if let Some(r) = scan_str("id") {
        return Some(r);
    }
    if let Some(r) = scan_str("inheritsFrom") {
        return Some(r);
    }
    if let Some(r) = scan_str("type") {
        return Some(r);
    }
    if let Some(r) = json
        .get("downloads")
        .and_then(|d| d.get("installer"))
        .and_then(|u| u.get("url"))
        .and_then(|s| s.as_str())
        .and_then(|s| {
            let lower = s.to_lowercase();
            (lower.contains("neoforge") || lower.contains("neoforged")).then_some("NeoForge")
        })
    {
        return Some(r);
    }

    fn deep_scan_for_neoforge(v: &serde_json::Value) -> bool {
        match v {
            serde_json::Value::String(s) => {
                let lower = s.to_lowercase();
                lower.contains("neoforge") || lower.contains("neoforged")
            }
            serde_json::Value::Array(arr) => arr.iter().any(deep_scan_for_neoforge),
            serde_json::Value::Object(map) => {
                for (k, val) in map {
                    let lower = k.to_lowercase();
                    if lower.contains("neoforge") || lower.contains("neoforged") {
                        return true;
                    }
                    if deep_scan_for_neoforge(val) {
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }
    if deep_scan_for_neoforge(json) {
        return Some("NeoForge");
    }

    None
}

/// 从版本文件夹名中快速推断加载器（备用方案）
fn detect_loader_from_name(name: &str) -> &'static str {
    let lower = name.to_lowercase();
    let starts_with_mc_version = regex::Regex::new(r"^\d+\.\d+(?:\.\d+)?[-_]")
        .map(|re| re.is_match(&lower))
        .unwrap_or(false);
    // 使用更精确的匹配模式，避免误报
    // 例如： "-fabric-", "_fabric_", "-fabric", "fabric-", "fabric_" 等模式
    if lower.contains("optifine") {
        "OptiFine"
    } else if lower.contains("neoforge") {
        "NeoForge"
    } else if (starts_with_mc_version && (lower.contains("-fabric-") || lower.contains("_fabric_"))) ||
              lower.ends_with("-fabric") || lower.ends_with("_fabric") ||
              lower.starts_with("fabric-loader-") || lower.starts_with("fabric_loader_") ||
              lower.contains("-fabricloader-") || lower.contains("_fabricloader_") {
        "Fabric"
    } else if lower.contains("-quilt-") || lower.contains("_quilt_") ||
              lower.ends_with("-quilt") || lower.ends_with("_quilt") ||
              lower.starts_with("quilt-") || lower.starts_with("quilt_") ||
              lower.contains("-quiltloader-") || lower.contains("_quiltloader_") {
        "Quilt"
    } else if lower.contains("-forge-") || lower.contains("_forge_") ||
              lower.ends_with("-forge") || lower.ends_with("_forge") ||
              lower.starts_with("forge-") || lower.starts_with("forge_") {
        "Forge"
    } else if lower.contains("liteloader") {
        "LiteLoader"
    } else {
        "Vanilla"
    }
}

/// 从版本文件夹名称中提取原始 Minecraft 版本号
///
/// 支持的常见格式：
/// - "1.21.1" -> "1.21.1"
/// - "1.21.1-neoforge-4.0.1.20" -> "1.21.1"
/// - "1.21.1-forge-52.0.0" -> "1.21.1"
/// - "fabric-loader-0.15.0-1.21.1" -> "1.21.1"
/// - "quilt-loader-0.25.0-1.21.1" -> "1.21.1"
/// - "1.21.1-OptiFine_HD_U_I7_pre1" -> "1.21.1"
/// - "26.3-snapshot-5" -> "26.3"
/// - "25w42a" -> "25w42a"
fn extract_minecraft_version(name: &str) -> String {
    // 模式 1：快照版本格式，如 25w42a, 24w12a
    let snapshot_re = regex::Regex::new(r"^\d{2}w\d{2}[a-z]$").unwrap();
    if snapshot_re.is_match(name) {
        return name.to_string();
    }
    
    // 模式 2：以数字开头，后面跟 . 和数字，即 "x.y.z" 或 "x.y" 格式
    // 匹配 "1.21.1"、"1.21" 等开头的部分
    let standard_re = regex::Regex::new(r"^(\d+\.\d+(?:\.\d+)?)").unwrap();
    if let Some(caps) = standard_re.captures(name) {
        return caps.get(1).unwrap().as_str().to_string();
    }
    
    // 模式 3：版本号在字符串中间。一个名称可能同时包含加载器版本和
    // Minecraft 版本（如 fabric-loader-0.15.0-1.21.1），优先选 1.x，
    // 否则选日历版本中最后一个主版本 >= 20 的候选。
    let middle_re = regex::Regex::new(r"\d+\.\d+(?:\.\d+)?").unwrap();
    let candidates: Vec<&str> = middle_re.find_iter(name).map(|m| m.as_str()).collect();
    if let Some(version) = candidates.iter().find(|v| v.starts_with("1.")) {
        return (*version).to_string();
    }
    if let Some(version) = candidates.iter().rev().find(|v| {
        v.split('.').next().and_then(|n| n.parse::<u32>().ok()).unwrap_or(0) >= 20
    }) {
        return (*version).to_string();
    }
    
    // 模式 4：处理类似 "26.3-snapshot-5" 的格式
    let snapshot_ver_re = regex::Regex::new(r"^(\d+\.\d+)-snapshot").unwrap();
    if let Some(caps) = snapshot_ver_re.captures(name) {
        return caps.get(1).unwrap().as_str().to_string();
    }
    
    // 模式 5：处理单个数字版本，如 "26" (用于新的快照格式)
    let single_ver_re = regex::Regex::new(r"^(\d+)(?:[-_.]|$)").unwrap();
    if let Some(caps) = single_ver_re.captures(name) {
        let ver = caps.get(1).unwrap().as_str();
        // 只有当数字大于等于 20 时才认为是版本号（避免误判其他数字）
        if let Ok(num) = ver.parse::<u32>() {
            if num >= 20 {
                return ver.to_string();
            }
        }
    }
    
    // fallback：原样返回
    name.to_string()
}

/// 判断目录名本身是否是可识别的 Minecraft 版本标识。
///
/// assetIndex.id 是资源索引代号（例如 32），不是 Minecraft 版本；只有目录名
/// 确实像正式版或周快照时，才把它作为分组版本使用。
fn version_from_instance_name(name: &str) -> Option<String> {
    let release = regex::Regex::new(r"^\d+\.\d+(?:\.\d+)?(?:-.+)?$").ok()?;
    let weekly_snapshot = regex::Regex::new(r"^\d{2}w\d{2}[a-z]$").ok()?;
    // 新的快照格式，如 26, 26.3, 26.3-snapshot-5
    let new_snapshot = regex::Regex::new(r"^\d+(\.\d+)?(?:-snapshot)?$").ok()?;

    if release.is_match(name) {
        Some(extract_minecraft_version(name))
    } else if weekly_snapshot.is_match(name) {
        Some(name.to_string())
    } else if new_snapshot.is_match(name) {
        // 检查是否为合理的版本号（主版本号 >= 20）
        let extracted = extract_minecraft_version(name);
        if let Ok(num) = extracted.parse::<f32>() {
            if num >= 20.0 {
                Some(extracted)
            } else {
                None
            }
        } else {
            None
        }
    } else {
        None
    }
}

/// 合并型整合包实例没有 inheritsFrom，目录名也不一定带加载器名称。
/// 优先从加载器库坐标中读取真实 Minecraft 版本。
fn detect_minecraft_version_from_libraries(json: &serde_json::Value) -> Option<String> {
    let libraries = json.get("libraries")?.as_array()?;
    for library in libraries {
        let name = library.get("name")?.as_str()?;
        let parts: Vec<&str> = name.split(':').collect();
        if parts.len() < 3 {
            continue;
        }

        let group = parts[0];
        let artifact = parts[1];
        let version = parts[2];
        let carries_mc_version = (group == "net.minecraftforge"
            && (artifact == "forge" || artifact == "fmlloader"))
            || (group == "net.fabricmc" && artifact == "intermediary");
        if carries_mc_version {
            let detected = extract_minecraft_version(version);
            // 合并型整合包里 fabric 的 intermediary 会被改写成占位符 "0.0.0"，
            // 它不含真实版本信息，直接跳过，留给后续的 patches 检测。
            if detected != "0.0.0" && (detected != version || version.contains('.')) {
                return Some(detected);
            }
        }
    }
    None
}

/// 从合并型整合包 version.json 的 `patches` 字段读取真实 Minecraft 版本。
///
/// 合并型整合包的 JSON 会把补丁列表写入 `patches`，例如：
/// ```json
/// { "patches": [ { "id": "game", "version": "26.1.2", "priority": 0 } ] }
/// ```
/// 其中 `id == "game"` 的补丁携带的是真实的 Minecraft 版本号。
fn detect_minecraft_version_from_patches(json: &serde_json::Value) -> Option<String> {
    json.get("patches")?
        .as_array()?
        .iter()
        .find_map(|patch| {
            if patch.get("id").and_then(|v| v.as_str()) != Some("game") {
                return None;
            }
            let ver = patch.get("version").and_then(|v| v.as_str())?;
            let detected = extract_minecraft_version(ver);
            if version_from_instance_name(&detected).is_some() {
                Some(detected)
            } else {
                None
            }
        })
}

/// 扫描单个实例目录，构建 InstanceData
pub(super) fn build_instance_data(instance_dir: &Path, minecraft_path: &Path) -> Option<InstanceData> {
    let name = instance_dir
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Unknown")
        .to_string();

    // 跳过 HMCL 特有的目录
    if name == ".hmcl" || name == "hmcl" {
        return None;
    }

    // 计算 mods 数量
    let mods_dir = instance_dir.join("mods");
    let mods_count = if mods_dir.is_dir() {
        std::fs::read_dir(&mods_dir)
            .map(|entries| entries.flatten().filter(|e| e.path().is_file()).count())
            .unwrap_or(0)
    } else {
        0
    };

    // 尝试从 versions/<name>/<name>.json 推断加载器与真实 MC 版本
    let version_json_path = minecraft_path
        .join("versions")
        .join(&name)
        .join(format!("{}.json", name));
    let (minecraft_version, loader) = if version_json_path.is_file() {
        match std::fs::read_to_string(&version_json_path) {
            Ok(content) => {
                match serde_json::from_str::<serde_json::Value>(&content) {
                    Ok(json) => {
                        // assetIndex.id 是资源索引代号，不是 Minecraft 版本。
                        // 合并型实例优先读补丁列表里的真实版本，其次读加载器库坐标，普通实例再读版本目录名。
                        let raw_ver = json
                            .get("inheritsFrom")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_string())
                            .or_else(|| detect_minecraft_version_from_patches(&json))
                            .or_else(|| detect_minecraft_version_from_libraries(&json))
                            .or_else(|| version_from_instance_name(&name))
                            .or_else(|| {
                                // 从 downloads.client.url 中匹配版本号
                                json.get("downloads")
                                    .and_then(|v| v.get("client"))
                                    .and_then(|v| v.get("url"))
                                    .and_then(|v| v.as_str())
                                    .and_then(|url| {
                                        let re = regex::Regex::new(
                                            r"/(\d+\.\d+(\.\d+)?(-pre\d+)?(-rc\d+)?(-snapshot)?)/",
                                        )
                                        .ok()?;
                                        re.captures(url)
                                            .and_then(|c| c.get(1))
                                            .map(|m| m.as_str().to_string())
                                    })
                            })
                            .unwrap_or(name.clone());
                        // 进一步提取纯版本号（防止 inheritsFrom 也包含加载器信息）
                        let mut mc_ver = extract_minecraft_version(&raw_ver);
                        // 如果提取到的版本看起来不合理（例如 "0.0.0" 或等于原始目录名），
                        // 那么尝试从目录名中再次提取一个更可信的版本号。
                        let is_plausible = version_from_instance_name(&mc_ver).is_some();
                        if !is_plausible || mc_ver == "0.0.0" || mc_ver == name {
                            let alt = extract_minecraft_version(&name);
                            if version_from_instance_name(&alt).is_some() {
                                mc_ver = alt;
                            }
                        }
                        // 从 mainClass 推断加载器，但用库坐标 / arguments / 文件夹名交叉验证
                        // （NeoForge 与 Forge 的 mainClass 同为 BootstrapLauncher，无法直接区分）
                        let from_main = json
                            .get("mainClass")
                            .and_then(|v| v.as_str())
                            .map(detect_loader_from_main_class)
                            .unwrap_or("Vanilla");
                        let from_name = detect_loader_from_name(&name);
                        let from_libs = detect_loader_from_libraries(&json);
                        let from_args = detect_loader_from_arguments(&json);
                        let loader = if from_name == "OptiFine"
                            && (from_main == "Forge"
                                || from_libs == Some("Forge")
                                || from_args == Some("Forge"))
                        {
                            // OptiFine 继承 Forge 的 mainClass 和库，但文件夹名明确是 OptiFine
                            "OptiFine"
                        } else if let Some(l) = from_libs {
                            // 1. 库坐标是最可靠的判据
                            l
                        } else if let Some(l) = from_args {
                            // 2. arguments.game 里的 NeoForge 专属参数是第二可靠的判据
                            //    （合并型整合包可能丢失 loader 库坐标，但 arguments 通常保留）
                            l
                        } else if from_main == "Forge" && from_name == "NeoForge" {
                            // 3. 无任何 loader 专属信号时，用文件夹名兜底区分
                            "NeoForge"
                        } else if from_main == "Vanilla" {
                            // mainClass 无法判断 → 用文件夹名
                            from_name
                        } else {
                            from_main
                        }
                        .to_string();
                        (mc_ver, loader)
                    }
                    Err(_) => (
                        extract_minecraft_version(&name),
                        detect_loader_from_name(&name).to_string(),
                    ),
                }
            }
            Err(_) => (
                extract_minecraft_version(&name),
                detect_loader_from_name(&name).to_string(),
            ),
        }
    } else {
        (
            extract_minecraft_version(&name),
            detect_loader_from_name(&name).to_string(),
        )
    };

    Some(InstanceData {
        name,
        minecraft_version,
        loader,
        mods_count,
    })
}

#[cfg(test)]
mod tests {
    use super::{
        detect_loader_from_arguments, detect_loader_from_libraries,
        detect_loader_from_main_class, detect_loader_from_name,
        detect_minecraft_version_from_libraries, detect_minecraft_version_from_patches,
        extract_minecraft_version, version_from_instance_name,
    };
    use serde_json::json;

    #[test]
    fn extracts_version_from_named_modpack_instance() {
        assert_eq!(extract_minecraft_version("1-1.20.1"), "1.20.1");
    }

    #[test]
    fn extracts_version_from_standard_format() {
        assert_eq!(extract_minecraft_version("1.21.1"), "1.21.1");
        assert_eq!(extract_minecraft_version("1.20.4"), "1.20.4");
        assert_eq!(extract_minecraft_version("1.21"), "1.21");
    }

    #[test]
    fn extracts_version_from_loader_format() {
        assert_eq!(extract_minecraft_version("1.21.1-neoforge-4.0.1.20"), "1.21.1");
        assert_eq!(extract_minecraft_version("1.21.1-forge-52.0.0"), "1.21.1");
        assert_eq!(extract_minecraft_version("fabric-loader-0.15.0-1.21.1"), "1.21.1");
        assert_eq!(extract_minecraft_version("quilt-loader-0.25.0-1.21.1"), "1.21.1");
        assert_eq!(extract_minecraft_version("1.21.1-OptiFine_HD_U_I7_pre1"), "1.21.1");
    }

    #[test]
    fn extracts_version_from_snapshot_format() {
        assert_eq!(extract_minecraft_version("25w42a"), "25w42a");
        assert_eq!(extract_minecraft_version("24w12a"), "24w12a");
        assert_eq!(extract_minecraft_version("26.3-snapshot-5"), "26.3");
        assert_eq!(extract_minecraft_version("26"), "26");
    }

    #[test]
    fn extracts_version_from_complex_format() {
        assert_eq!(extract_minecraft_version("1.20.1-fabric-0.15.11"), "1.20.1");
        assert_eq!(extract_minecraft_version("1.19.4-forge-45.2.0"), "1.19.4");
    }

    #[test]
    fn handles_edge_cases() {
        // 低版本号不应被误判为版本号
        assert_eq!(extract_minecraft_version("5-something"), "5-something");
        // 高版本号应该被正确识别
        assert_eq!(extract_minecraft_version("20"), "20");
        assert_eq!(extract_minecraft_version("21"), "21");
    }

    #[test]
    fn detects_forge_mc_version_from_merged_libraries() {
        let version = json!({
            "libraries": [
                { "name": "net.minecraftforge:fmlloader:1.20.1-47.4.9" }
            ]
        });

        assert_eq!(
            detect_minecraft_version_from_libraries(&version).as_deref(),
            Some("1.20.1")
        );
    }

    #[test]
    fn skips_zeroed_fabric_intermediary_placeholder() {
        // 合并型整合包中 fabric 的 intermediary 会被置为 "0.0.0"，
        // 它不含真实版本信息，不应被当作 Minecraft 版本。
        let version = json!({
            "libraries": [
                { "name": "net.fabricmc:intermediary:0.0.0" }
            ]
        });

        assert_eq!(detect_minecraft_version_from_libraries(&version), None);
    }

    #[test]
    fn detects_mc_version_from_merged_modpack_patches() {
        // PVZ_Survive 这类合并型整合包：没有 inheritsFrom，
        // 但 patches 里 id == "game" 的补丁携带真实版本号。
        let version = json!({
            "patches": [
                { "id": "game", "version": "26.1.2", "priority": 0 },
                { "id": "fabric", "version": "0.19.3", "priority": 1 }
            ]
        });

        assert_eq!(
            detect_minecraft_version_from_patches(&version).as_deref(),
            Some("26.1.2")
        );
    }

    #[test]
    fn igores_patches_without_game_entry() {
        let version = json!({
            "patches": [
                { "id": "fabric", "version": "0.19.3", "priority": 1 }
            ]
        });

        assert_eq!(detect_minecraft_version_from_patches(&version), None);
    }

    #[test]
    fn keeps_release_and_snapshot_versions_instead_of_asset_index_ids() {
        assert_eq!(version_from_instance_name("26.2").as_deref(), Some("26.2"));
        assert_eq!(
            version_from_instance_name("26.3-snapshot-5").as_deref(),
            Some("26.3")
        );
        assert_eq!(
            version_from_instance_name("25w42a").as_deref(),
            Some("25w42a")
        );
        assert_eq!(version_from_instance_name("custom-profile"), None);
    }

    #[test]
    fn detects_new_snapshot_format() {
        assert_eq!(version_from_instance_name("26").as_deref(), Some("26"));
        assert_eq!(version_from_instance_name("26.3").as_deref(), Some("26.3"));
        assert_eq!(version_from_instance_name("27").as_deref(), Some("27"));
        // 低版本号不应被识别
        assert_eq!(version_from_instance_name("5"), None);
    }

    #[test]
    fn detects_quilt_before_generic_knot_main_class() {
        assert_eq!(
            detect_loader_from_main_class("org.quiltmc.loader.impl.launch.knot.KnotClient"),
            "Quilt"
        );
        assert_eq!(
            detect_loader_from_main_class("net.fabricmc.loader.impl.launch.knot.KnotClient"),
            "Fabric"
        );
    }

    #[test]
    fn detects_optifine_loader() {
        assert_eq!(
            detect_loader_from_name("26.1.2-OptiFine-HD_U_K1_pre2"),
            "OptiFine"
        );
        assert_eq!(
            detect_loader_from_name("1.21.1-OptiFine-HD_U_I7"),
            "OptiFine"
        );
    }

    #[test]
    fn detects_pcl_style_neoforge_from_fancymodloader_libraries() {
        // PCL 安装的 NeoForge 1.21.1 实例：mainClass 与 Forge 相同，
        // 没有 net.neoforged:neoforge 坐标，只有 fancymodloader 库。
        let version = json!({
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
            "libraries": [
                { "name": "net.neoforged:fancymodloader:loader:4.0.43" },
                { "name": "net.neoforged:fancymodloader:earlydisplay:4.0.43" },
                { "name": "net.minecraftforge:srgutils:0.4.15" }
            ]
        });
        assert_eq!(
            detect_loader_from_libraries(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn detects_older_neoforge_from_neoforge_artifact() {
        // NeoForge 1.20.2-1.20.4 的用户加载器坐标是 net.neoforged:neoforge
        let version = json!({
            "libraries": [
                { "name": "net.neoforged:neoforge:1.20.4-21.0.14" }
            ]
        });
        assert_eq!(
            detect_loader_from_libraries(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn detects_forge_from_net_minecraftforge_coordinates() {
        let version = json!({
            "libraries": [
                { "name": "net.minecraftforge:forge:1.20.1-47.4.9" },
                { "name": "net.minecraftforge:fmlloader:1.20.1-47.4.9" }
            ]
        });
        assert_eq!(
            detect_loader_from_libraries(&version),
            Some("Forge")
        );
    }

    #[test]
    fn srgutils_alone_is_not_forge() {
        // srgutils 是 Forge/NeoForge 共用库，单独出现不能当作 Forge 判据
        let version = json!({
            "libraries": [
                { "name": "net.minecraftforge:srgutils:0.4.15" },
                { "name": "cpw.mods:modlauncher:11.0.5" }
            ]
        });
        assert_eq!(detect_loader_from_libraries(&version), None);
    }

    #[test]
    fn detects_fabric_and_quilt_from_loader_coordinates() {
        let fabric = json!({
            "libraries": [
                { "name": "net.fabricmc:loader:0.15.11" },
                { "name": "net.fabricmc:intermediary:1.21.1" }
            ]
        });
        assert_eq!(
            detect_loader_from_libraries(&fabric),
            Some("Fabric")
        );
        let quilt = json!({
            "libraries": [
                { "name": "org.quiltmc:quilt-loader:0.25.0" }
            ]
        });
        assert_eq!(
            detect_loader_from_libraries(&quilt),
            Some("Quilt")
        );
    }

    #[test]
    fn no_loader_libraries_means_unknown() {
        let version = json!({
            "libraries": [
                { "name": "com.mojang:minecraft:1.21.1" },
                { "name": "org.lwjgl:lwjgl:3.3.3" }
            ]
        });
        assert_eq!(detect_loader_from_libraries(&version), None);
    }

    #[test]
    fn avoids_fabric_false_positive() {
        // 测试包含 "fabric" 但不是加载器的名称不会被误判
        assert_eq!(
            detect_loader_from_name("SHser-Basic-Package Edit by Meversation"),
            "Vanilla"
        );
        assert_eq!(
            detect_loader_from_name("some-fabric-name-not-loader"),
            "Vanilla"
        );
        // 但实际的 Fabric 加载器格式应该被正确识别
        assert_eq!(
            detect_loader_from_name("fabric-loader-0.15.0-1.21.1"),
            "Fabric"
        );
        assert_eq!(
            detect_loader_from_name("1.21.1-fabric-0.15.11"),
            "Fabric"
        );
    }

    // ==== 以下是本次修复新增的 NeoForge 识别测试 ====

    #[test]
    fn detects_neoforge_from_net_neoforged_forge_coordinate() {
        // NeoForge 1.20.1 及早期版本 groupId 是 net.neoforged 但 artifactId 仍叫 forge
        let version = json!({
            "libraries": [
                { "name": "net.neoforged:forge:1.20.1-47.3.0" }
            ]
        });
        assert_eq!(
            detect_loader_from_libraries(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn detects_neoforge_from_net_neoforged_fml_coordinate() {
        let version = json!({
            "libraries": [
                { "name": "net.neoforged:fml:1.20.1-47.3.0" }
            ]
        });
        assert_eq!(
            detect_loader_from_libraries(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn neoforged_wins_over_forge_when_both_present() {
        // 合并型整合包可能同时残留 net.minecraftforge:fmlloader（共用库）
        // 和 net.neoforged:fancymodloader，应优先返回 NeoForge
        let version = json!({
            "libraries": [
                { "name": "net.minecraftforge:fmlloader:1.20.1-47.4.9" },
                { "name": "net.neoforged:fancymodloader:loader:4.0.43" }
            ]
        });
        assert_eq!(
            detect_loader_from_libraries(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn detects_neoforge_from_arguments_neo_forge_version() {
        // 合并型整合包 version.json 没有 loader 库坐标，
        // 但 arguments.game 保留了 NeoForge 专属参数
        let version = json!({
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
            "arguments": {
                "game": [
                    "--fml.forgeVersion", "21.1.238",
                    "--fml.fmlVersion", "4.0.43",
                    "--fml.mcVersion", "1.21.1",
                    "--fml.neoFormVersion", "20240808.144430"
                ]
            },
            "libraries": [
                { "name": "cpw.mods:modlauncher:11.0.5" },
                { "name": "cpw.mods:bootstraplauncher:2.1.4" },
                { "name": "net.minecraftforge:srgutils:0.4.15" }
            ]
        });
        assert_eq!(
            detect_loader_from_arguments(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn arguments_detects_neoforge_from_neo_forge_flag() {
        let version = json!({
            "arguments": {
                "game": [
                    "--fml.neoForge", "1.20.2"
                ]
            }
        });
        assert_eq!(
            detect_loader_from_arguments(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn forge_arguments_does_not_trigger_neoforge() {
        let version = json!({
            "arguments": {
                "game": [
                    "--fml.forgeVersion", "47.4.9",
                    "--fml.mcVersion", "1.20.1"
                ]
            }
        });
        assert_eq!(detect_loader_from_arguments(&version), None);
    }

    #[test]
    fn no_arguments_returns_none() {
        let version = json!({
            "libraries": [
                { "name": "com.mojang:minecraft:1.21.1" }
            ]
        });
        assert_eq!(detect_loader_from_arguments(&version), None);
    }

    #[test]
    fn detects_neoforge_from_id_field() {
        // 某些启动器改写了 arguments 和 libraries，
        // 但 id 字段仍保留 "neoforge" 字样
        let version = json!({
            "id": "1.21.1-neoforge-52.0.0",
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher"
        });
        assert_eq!(
            detect_loader_from_arguments(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn detects_neoforge_from_inherits_from() {
        let version = json!({
            "inheritsFrom": "1.20.1-neoforge-47.3.0"
        });
        assert_eq!(
            detect_loader_from_arguments(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn detects_neoforge_from_inherits_from_netneoforged() {
        let version = json!({
            "inheritsFrom": "net.neoforged:forge:1.20.1-47.3.0"
        });
        assert_eq!(
            detect_loader_from_arguments(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn detects_neoforge_from_installer_url() {
        let version = json!({
            "downloads": {
                "installer": {
                    "url": "https://maven.neoforged.net/releases/net/neoforged/forge/installer/1.20.1-47.3.0/installer-1.20.1-47.3.0.jar"
                }
            }
        });
        assert_eq!(
            detect_loader_from_arguments(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn forge_id_and_inherits_from_do_not_trigger_neoforge() {
        let version = json!({
            "id": "1.20.1-forge-47.4.9",
            "inheritsFrom": "1.20.1-forge-47.4.9"
        });
        assert_eq!(detect_loader_from_arguments(&version), None);
    }

    #[test]
    fn empty_id_does_not_panic() {
        let version = json!({});
        assert_eq!(detect_loader_from_arguments(&version), None);
    }

    // ==== 以下是本次修复新增的测试：patches 扫描、launchTarget、全量深搜 ====

    #[test]
    fn detects_neoforge_from_patches_libraries() {
        // 合并型整合包：顶层 libraries 被改写，但 patches[*].libraries 还留着 NeoForge 坐标
        let version = json!({
            "patches": [
                {
                    "id": "forge",
                    "version": "21.1.228",
                    "libraries": [
                        { "name": "net.neoforged:neoforge:21.1.228" }
                    ]
                }
            ]
        });
        assert_eq!(
            detect_loader_from_libraries(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn detects_neoforge_from_patches_libraries_fancymodloader() {
        let version = json!({
            "patches": [
                {
                    "id": "forge",
                    "libraries": [
                        { "name": "net.neoforged:fancymodloader:loader:4.0.43" },
                        { "name": "cpw.mods:bootstraplauncher:2.1.4" }
                    ]
                }
            ]
        });
        assert_eq!(
            detect_loader_from_libraries(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn detects_forge_from_patches_libraries() {
        let version = json!({
            "patches": [
                {
                    "id": "forge",
                    "libraries": [
                        { "name": "net.minecraftforge:fmlloader:1.20.1-47.4.9" }
                    ]
                }
            ]
        });
        assert_eq!(
            detect_loader_from_libraries(&version),
            Some("Forge")
        );
    }

    #[test]
    fn neoforge_in_patches_wins_over_forge_in_top() {
        // 顶层被改写成 Forge，patches 里是 NeoForge，应优先返回 NeoForge
        let version = json!({
            "libraries": [
                { "name": "net.minecraftforge:fmlloader:1.20.1-47.4.9" }
            ],
            "patches": [
                {
                    "id": "forge",
                    "libraries": [
                        { "name": "net.neoforged:neoforge:21.1.228" }
                    ]
                }
            ]
        });
        assert_eq!(
            detect_loader_from_libraries(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn detects_neoforge_from_launch_target_forgeclient() {
        // NeoForge 1.20.x 用 --launchTarget forgeclient
        let version = json!({
            "arguments": {
                "game": [
                    "--launchTarget", "forgeclient",
                    "--fml.forgeVersion", "47.3.0"
                ]
            }
        });
        assert_eq!(
            detect_loader_from_arguments(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn detects_neoforge_from_launch_target_neoforgeclient() {
        // NeoForge 1.21.5+ 用 --launchTarget neoforgeclient
        let version = json!({
            "arguments": {
                "game": [
                    "--launchTarget", "neoforgeclient"
                ]
            }
        });
        assert_eq!(
            detect_loader_from_arguments(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn forge_launch_target_fmlclient_does_not_trigger_neoforge() {
        // Forge 用 --launchTarget fmlclient，不应触发 NeoForge
        let version = json!({
            "arguments": {
                "game": [
                    "--launchTarget", "fmlclient",
                    "--fml.forgeVersion", "47.4.9"
                ]
            }
        });
        assert_eq!(detect_loader_from_arguments(&version), None);
    }

    #[test]
    fn detects_neoforge_from_patches_arguments_game() {
        let version = json!({
            "patches": [
                {
                    "id": "forge",
                    "arguments": {
                        "game": [
                            "--fml.neoForgeVersion", "21.1.228",
                            "--fml.neoFormVersion", "20240808.144430",
                            "--fml.mcVersion", "1.21.1"
                        ]
                    }
                }
            ]
        });
        assert_eq!(
            detect_loader_from_arguments(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn detects_neoforge_from_patches_launch_target() {
        let version = json!({
            "patches": [
                {
                    "id": "forge",
                    "arguments": {
                        "game": [
                            "--launchTarget", "forgeclient"
                        ]
                    }
                }
            ]
        });
        assert_eq!(
            detect_loader_from_arguments(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn deep_scan_finds_neoforge_in_unusual_field() {
        // 启动器改写了所有常规字段，但 neoforge 被藏在 comment / note 这类非常规字段
        let version = json!({
            "id": "MyCustomPack-1.21.1",
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
            "comment": "Built with neoforge 21.1.228",
            "data": {
                "installer": {
                    "artifact": "net.neoforged:neoforge:21.1.228"
                }
            }
        });
        assert_eq!(
            detect_loader_from_arguments(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn deep_scan_does_not_false_positive_forge() {
        let version = json!({
            "id": "MyCustomPack-1.21.1",
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
            "comment": "Built with forge 47.4.9",
            "data": {
                "installer": {
                    "artifact": "net.minecraftforge:forge:1.20.1-47.4.9"
                }
            }
        });
        assert_eq!(detect_loader_from_arguments(&version), None);
    }

    #[test]
    fn custom_neoforge_modpack_everything_rewritten() {
        // 自定义包名的 NeoForge 整合包：所有常规识别信号都被启动器改写了，
        // 只剩 patches 里的 launchTarget
        let version = json!({
            "id": "My Awesome Pack v3.0",
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
            "arguments": {
                "game": []
            },
            "patches": [
                {
                    "id": "forge",
                    "version": "21.1.228",
                    "arguments": {
                        "game": [
                            "--launchTarget", "forgeclient",
                            "--fml.forgeVersion", "21.1.228",
                            "--fml.mcVersion", "1.21.1"
                        ]
                    },
                    "libraries": []
                }
            ]
        });
        assert_eq!(
            detect_loader_from_arguments(&version),
            Some("NeoForge")
        );
    }

    #[test]
    fn custom_neoforge_modpack_deep_scan() {
        // 更极端的场景：launchTarget 也被改写了，但 data 里有 neoforged 线索
        let version = json!({
            "id": "My Awesome Pack v3.0",
            "mainClass": "cpw.mods.bootstraplauncher.BootstrapLauncher",
            "patches": [
                {
                    "id": "forge",
                    "version": "21.1.228",
                    "data": {
                        "neoforgeJar": {
                            "client": "clients/1.21.1-20240808.144430-srg.jar"
                        }
                    }
                }
            ]
        });
        assert_eq!(
            detect_loader_from_arguments(&version),
            Some("NeoForge")
        );
    }
}
