use regex::Regex;
use std::{io::Read, sync::OnceLock};

/// 运行 java -version 并提取大版本号（第一个 . 之前的数字）
pub(super) fn get_java_major_version(java_path: &str) -> String {
    let output = std::process::Command::new(java_path)
        .arg("-version")
        // 清除可能注入 --add-opens 等参数的全局 JAVA_* 选项环境变量：
        // 这些选项会让部分 JVM（尤其是 Java 8，不识别 --add-opens）在
        // `java -version` 时直接启动失败，导致 JVM 识别不可靠。
        .env_remove("JAVA_TOOL_OPTIONS")
        .env_remove("_JAVA_OPTIONS")
        .env_remove("JDK_JAVA_OPTIONS")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .output();

    match output {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stderr);
            let text = text.trim();
            // 典型输出: openjdk version "17.0.9" 或 java version "1.8.0_301"
            for line in text.lines() {
                let lower = line.to_lowercase();
                if let Some(ver_start) = lower.find("version") {
                    let after = &line[ver_start + "version".len()..].trim();
                    let after = after.trim_matches(|c: char| c == '"' || c == ' ');
                    if let Some(legacy) = after.strip_prefix("1.") {
                        let major = legacy.split(['.', '_']).next().unwrap_or_default();
                        if major.chars().all(|c| c.is_ascii_digit()) {
                            return major.to_string();
                        }
                    }
                    // 提取第一个 . 之前的数字
                    if let Some(dot) = after.find('.') {
                        let major = &after[..dot];
                        if major.chars().all(|c| c.is_ascii_digit()) {
                            return major.to_string();
                        }
                    }
                    // 没有 . 的情况，整段作为版本号
                    if after.chars().all(|c| c.is_ascii_digit()) {
                        return after.to_string();
                    }
                }
            }
            "未知".to_string()
        }
        Err(e) => format!("获取失败: {}", e),
    }
}

/// Java 大版本对应的 Mojang 运行时组件名（见 Mojang java-runtime 清单：
/// jre-legacy = 8，java-runtime-alpha = 16）。
pub(super) fn major_version_to_runtime_name(major: u32) -> Option<&'static str> {
    match major {
        8 => Some("jre-legacy"),
        11 => Some("java-runtime-beta"),
        16 => Some("java-runtime-alpha"),
        17 => Some("java-runtime-gamma"),
        21 => Some("java-runtime-delta"),
        _ => None,
    }
}

/// 从游戏 JAR 的 class 文件推断真实 Java 需求，避免整合包中过期的
/// `javaVersion` 导致启动器选择过旧的 Java。
pub(super) fn required_java_major_from_jar(jar_path: &std::path::Path) -> Option<u32> {
    let file = std::fs::File::open(jar_path).ok()?;
    let mut archive = zip::ZipArchive::new(file).ok()?;
    // 扫描整个 JAR 取最大字节码版本：整合包 JAR 可能混有不同 javac 编译的类，
    // 只读第一个类文件会低估所需 Java 版本（如先扫到 Java 25 的类、后遇到 Java 26 的类）。
    let mut max_major = 0_u32;
    for index in 0..archive.len() {
        let mut entry = match archive.by_index(index) {
            Ok(e) => e,
            Err(_) => continue,
        };
        if !entry.name().ends_with(".class") || entry.name().starts_with("META-INF/versions/") {
            continue;
        }
        let mut header = [0_u8; 8];
        if entry.read_exact(&mut header).is_err() || header[..4] != [0xCA, 0xFE, 0xBA, 0xBE] {
            continue;
        }
        let major = (u16::from_be_bytes([header[6], header[7]]) as u32).checked_sub(44);
        if let Some(m) = major {
            max_major = max_major.max(m);
        }
    }
    (max_major > 0).then_some(max_major)
}

pub(super) fn is_plausible_minecraft_version(version: &str) -> bool {
    static VERSION_PATTERN: OnceLock<Regex> = OnceLock::new();
    VERSION_PATTERN
        .get_or_init(|| {
            Regex::new(
                r"^(?:\d+\.\d+(?:\.\d+)?(?:-(?:pre|rc)\d+)?|\d{2}w\d{2}[a-z]|\d{2,}(?:\.\d+)?(?:-snapshot(?:-\d+)?)?)$",
            )
            .expect("valid Minecraft version regex")
        })
        .is_match(version)
}

// ===== Apple Silicon 上运行只有 x86_64 natives 的旧版本 =====
//
// 1.18.2 及更早的版本只提供 x86_64 的 LWJGL natives（判定见
// downloader::original_dwl::macos_natives_lack_arm64）。与官方启动器一致，
// 这类版本在 Apple Silicon 上用 x86_64 Java 经 Rosetta 2 运行：Mojang 的
// `mac-os-arm64` 平台没有 jre-legacy，只能用 `mac-os`（x86_64）平台的运行时。

/// 没装 Rosetta 2 时 launch_game 返回的错误前缀，前端据此显示本地化提示。
pub(super) const ROSETTA_REQUIRED_ERROR: &str = "ROSETTA_REQUIRED";
/// 准备不了 x86_64 Java（无可下载的运行时、下载失败）时的错误前缀。
pub(super) const X86_64_JAVA_UNAVAILABLE_ERROR: &str = "X86_64_JAVA_UNAVAILABLE";

const CPU_TYPE_X86_64: u32 = 0x0100_0007;
#[cfg(test)]
const CPU_TYPE_ARM64: u32 = 0x0100_000C;
const ROSETTA_RUNTIME: &str = "/Library/Apple/usr/libexec/oah/libRosettaRuntime";

/// 读取 Mach-O（含 universal）可执行文件头里声明的 CPU 类型；不是 Mach-O 时为空。
fn macho_cpu_types(header: &[u8]) -> Vec<u32> {
    let word = |offset: usize, big_endian: bool| -> Option<u32> {
        let bytes: [u8; 4] = header.get(offset..offset + 4)?.try_into().ok()?;
        Some(if big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        })
    };
    match word(0, true) {
        // universal 二进制：fat_header 后跟 fat_arch（20 字节）或 fat_arch_64（32 字节）
        Some(magic @ (0xCAFE_BABE | 0xCAFE_BABF)) => {
            let entry_size = if magic == 0xCAFE_BABF { 32 } else { 20 };
            let count = word(4, true).unwrap_or(0).min(8) as usize;
            (0..count)
                .filter_map(|i| word(8 + i * entry_size, true))
                .collect()
        }
        _ => match word(0, false) {
            Some(0xFEED_FACF | 0xFEED_FACE) => word(4, false).into_iter().collect(),
            _ => Vec::new(),
        },
    }
}

/// 只含 x86_64 的可执行文件：在 Apple Silicon 上一定经 Rosetta 2 运行。
/// universal（含 arm64）的 java 会以 arm64 运行，不算。
fn is_x86_64_only_executable(path: &std::path::Path) -> bool {
    let mut header = [0_u8; 512];
    let read = std::fs::File::open(path).and_then(|mut f| f.read(&mut header));
    let types = read
        .map(|n| macho_cpu_types(&header[..n]))
        .unwrap_or_default();
    !types.is_empty() && types.iter().all(|&t| t == CPU_TYPE_X86_64)
}

#[derive(Debug, Clone)]
struct JavaCandidate {
    path: String,
    major: u32,
    x86_64_only: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum LegacyJavaPlan {
    /// 版本自带 arm64 natives：按原流程选 Java
    NotNeeded,
    /// 使用这个已安装的 x86_64 Java
    Use(String),
    /// 从 Mojang `mac-os`（x86_64）平台下载该运行时
    Download(&'static str),
    RosettaMissing,
    /// 该大版本没有可下载的运行时
    NoRuntime,
}

fn plan_legacy_java(
    needs_x86_64: bool,
    rosetta_installed: bool,
    major: u32,
    candidates: &[JavaCandidate],
) -> LegacyJavaPlan {
    if !needs_x86_64 {
        return LegacyJavaPlan::NotNeeded;
    }
    if !rosetta_installed {
        return LegacyJavaPlan::RosettaMissing;
    }
    if let Some(found) = candidates
        .iter()
        .find(|c| c.major == major && c.x86_64_only)
    {
        return LegacyJavaPlan::Use(found.path.clone());
    }
    match major_version_to_runtime_name(major) {
        Some(runtime_name) => LegacyJavaPlan::Download(runtime_name),
        None => LegacyJavaPlan::NoRuntime,
    }
}

/// 当前配置的 Java 排在最前；它不合适时再附上本机扫描到的 Java（含启动器下载目录）。
fn collect_java_candidates(java_path: &str, major: u32) -> Vec<JavaCandidate> {
    let to_candidate = |inst: crate::handler::java_scanner::JavaInstallation| JavaCandidate {
        x86_64_only: is_x86_64_only_executable(std::path::Path::new(&inst.path)),
        major: u32::try_from(inst.major_version).unwrap_or(0),
        path: inst.path,
    };
    let mut candidates: Vec<JavaCandidate> =
        crate::handler::java_scanner::validate_java_path(java_path.to_string())
            .into_iter()
            .map(to_candidate)
            .collect();
    if candidates.iter().any(|c| c.major == major && c.x86_64_only) {
        return candidates;
    }
    // 本函数在 spawn_blocking 线程中执行，可以阻塞等待扫描结果。
    if let Ok(found) =
        tauri::async_runtime::block_on(crate::handler::java_scanner::search_java_installations())
    {
        candidates.extend(found.into_iter().map(to_candidate));
    }
    candidates
}

/// Apple Silicon 上，版本只有 x86_64 natives 时选择 x86_64 Java（经 Rosetta 2 运行），
/// 保证 natives 与实际使用的 Java 架构一致。其它情况返回 None，沿用原有选择流程。
pub(super) fn select_x86_64_java_if_needed(
    version_json_path: &std::path::Path,
    java_path: &str,
    major: u32,
) -> Option<super::JavaSelection> {
    if !(cfg!(target_os = "macos") && std::env::consts::ARCH == "aarch64") {
        return None;
    }
    let needs_x86_64 = std::fs::read_to_string(version_json_path)
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|v| v.get("libraries").and_then(|l| l.as_array()).cloned())
        .is_some_and(|libs| crate::downloader::original_dwl::macos_natives_lack_arm64(&libs));
    if !needs_x86_64 {
        return None;
    }
    println!(
        "[启动器] 该版本只有 x86_64 natives，Apple Silicon 上需要 x86_64 Java {} 经 Rosetta 2 运行",
        major
    );
    let rosetta_installed = std::path::Path::new(ROSETTA_RUNTIME).exists();
    let candidates = if rosetta_installed {
        collect_java_candidates(java_path, major)
    } else {
        Vec::new()
    };
    match plan_legacy_java(true, rosetta_installed, major, &candidates) {
        LegacyJavaPlan::NotNeeded => None,
        LegacyJavaPlan::Use(path) => {
            println!("[启动器] 使用 x86_64 Java: {}", path);
            Some(super::JavaSelection::Ready(path))
        }
        LegacyJavaPlan::Download(runtime_name) => Some(super::JavaSelection::NeedsDownload {
            major,
            runtime_name,
            platform: Some(crate::handler::java_downloader::MAC_X86_64_PLATFORM),
        }),
        LegacyJavaPlan::RosettaMissing => Some(super::JavaSelection::Unavailable(format!(
            "{}: 该版本只有 x86_64 原生库，需要 Rosetta 2 才能在 Apple Silicon 上运行",
            ROSETTA_REQUIRED_ERROR
        ))),
        LegacyJavaPlan::NoRuntime => Some(super::JavaSelection::Unavailable(format!(
            "{}: 没有可下载的 x86_64 Java {} 运行时",
            X86_64_JAVA_UNAVAILABLE_ERROR, major
        ))),
    }
}

/// 自动切换 Java 时是否跳过只含 x86_64 的 Java：只在 Apple Silicon 上跳过，
/// 否则带 arm64 natives 的版本（1.19+）会被悄悄放到 Rosetta 2 下运行。
fn skips_x86_64_only_java(os: &str, arch: &str) -> bool {
    os == "macos" && arch == "aarch64"
}

/// 第一个大版本匹配的候选；`skip_x86_64_only` 时跳过只含 x86_64 的 Java。
fn pick_auto_switch_java(
    candidates: &[JavaCandidate],
    major: u32,
    skip_x86_64_only: bool,
) -> Option<usize> {
    candidates
        .iter()
        .position(|c| c.major == major && !(skip_x86_64_only && c.x86_64_only))
}

/// 版本 Java 不匹配时自动切换到的已安装 Java（替代直接调用
/// `java_scanner::find_java_by_major_version`）。
///
/// Apple Silicon 上不会选中只含 x86_64 的 Java（例如为旧版本下载的
/// `<runtime>-mac-os`）；找不到合适的就返回 None，由原流程下载本机架构的运行时。
/// 其它平台与 `find_java_by_major_version` 完全相同。用户在设置里配置的 Java
/// 大版本匹配时根本不会走到这里，因此不受影响。
pub(super) fn find_java_for_auto_switch(
    major: u32,
) -> Option<crate::handler::java_scanner::JavaInstallation> {
    let first = crate::handler::java_scanner::find_java_by_major_version(major);
    if !skips_x86_64_only_java(std::env::consts::OS, std::env::consts::ARCH) {
        return first;
    }
    let mut installations = vec![first?];
    let to_candidate = |inst: &crate::handler::java_scanner::JavaInstallation| JavaCandidate {
        path: inst.path.clone(),
        major: u32::try_from(inst.major_version).unwrap_or(0),
        x86_64_only: is_x86_64_only_executable(std::path::Path::new(&inst.path)),
    };
    if to_candidate(&installations[0]).x86_64_only {
        println!(
            "[启动器] 跳过只含 x86_64 的 Java: {}，继续查找本机架构的 Java {}",
            installations[0].path, major
        );
        // 本函数在 spawn_blocking 线程中执行，可以阻塞等待扫描结果。
        if let Ok(found) = tauri::async_runtime::block_on(
            crate::handler::java_scanner::search_java_installations(),
        ) {
            installations.extend(found);
        }
    }
    let candidates: Vec<JavaCandidate> = installations.iter().map(to_candidate).collect();
    pick_auto_switch_java(&candidates, major, true).map(|i| installations.swap_remove(i))
}

#[cfg(test)]
mod tests {
    use super::{
        get_java_major_version, is_x86_64_only_executable, macho_cpu_types,
        major_version_to_runtime_name, pick_auto_switch_java, plan_legacy_java,
        skips_x86_64_only_java, JavaCandidate, LegacyJavaPlan, CPU_TYPE_ARM64, CPU_TYPE_X86_64,
    };

    #[test]
    fn maps_java_majors_to_mojang_runtime_components() {
        // 与 Mojang 运行时清单一致：jre-legacy = 8，java-runtime-alpha = 16
        assert_eq!(major_version_to_runtime_name(8), Some("jre-legacy"));
        assert_eq!(
            major_version_to_runtime_name(16),
            Some("java-runtime-alpha")
        );
        assert_eq!(
            major_version_to_runtime_name(17),
            Some("java-runtime-gamma")
        );
        assert_eq!(
            major_version_to_runtime_name(21),
            Some("java-runtime-delta")
        );
    }

    fn thin_macho(cpu: u32) -> Vec<u8> {
        let mut h = 0xFEED_FACF_u32.to_le_bytes().to_vec();
        h.extend_from_slice(&cpu.to_le_bytes());
        h.extend_from_slice(&[0; 24]);
        h
    }

    fn fat_macho(cpus: &[u32]) -> Vec<u8> {
        let mut h = 0xCAFE_BABE_u32.to_be_bytes().to_vec();
        h.extend_from_slice(&(cpus.len() as u32).to_be_bytes());
        for cpu in cpus {
            h.extend_from_slice(&cpu.to_be_bytes());
            h.extend_from_slice(&[0; 16]);
        }
        h
    }

    #[test]
    fn reads_architectures_from_macho_headers() {
        assert_eq!(
            macho_cpu_types(&thin_macho(CPU_TYPE_X86_64)),
            vec![CPU_TYPE_X86_64]
        );
        assert_eq!(
            macho_cpu_types(&thin_macho(CPU_TYPE_ARM64)),
            vec![CPU_TYPE_ARM64]
        );
        assert_eq!(
            macho_cpu_types(&fat_macho(&[CPU_TYPE_X86_64, CPU_TYPE_ARM64])),
            vec![CPU_TYPE_X86_64, CPU_TYPE_ARM64]
        );
        assert!(macho_cpu_types(b"#!/bin/sh\n").is_empty());
    }

    #[test]
    fn only_thin_x86_64_java_counts_as_rosetta_java() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, bytes: Vec<u8>| {
            let path = dir.path().join(name);
            std::fs::write(&path, bytes).unwrap();
            path
        };
        let x64 = write("x64", thin_macho(CPU_TYPE_X86_64));
        let arm64 = write("arm64", thin_macho(CPU_TYPE_ARM64));
        // /usr/bin/java 这类 universal 二进制在 Apple Silicon 上以 arm64 运行
        let universal = write("universal", fat_macho(&[CPU_TYPE_X86_64, CPU_TYPE_ARM64]));
        assert!(is_x86_64_only_executable(&x64));
        assert!(!is_x86_64_only_executable(&arm64));
        assert!(!is_x86_64_only_executable(&universal));
        assert!(!is_x86_64_only_executable(&dir.path().join("missing")));
    }

    fn candidate(path: &str, major: u32, x86_64_only: bool) -> JavaCandidate {
        JavaCandidate {
            path: path.to_string(),
            major,
            x86_64_only,
        }
    }

    #[test]
    fn apple_silicon_legacy_versions_require_rosetta() {
        let x64_java8 = [candidate("/x64/java8", 8, true)];
        assert_eq!(
            plan_legacy_java(true, false, 8, &x64_java8),
            LegacyJavaPlan::RosettaMissing
        );
        assert_eq!(
            plan_legacy_java(false, false, 8, &x64_java8),
            LegacyJavaPlan::NotNeeded
        );
    }

    #[test]
    fn apple_silicon_legacy_versions_use_an_x86_64_java_of_the_right_major() {
        // E2E 中自动选中的是 arm64 的 Zulu 8：natives 是 x86_64，不能用它
        let candidates = [
            candidate("/arm64/zulu-8/bin/java", 8, false),
            candidate("/x64/temurin-17/bin/java", 17, true),
            candidate("/x64/temurin-8/bin/java", 8, true),
        ];
        assert_eq!(
            plan_legacy_java(true, true, 8, &candidates),
            LegacyJavaPlan::Use("/x64/temurin-8/bin/java".to_string())
        );
    }

    #[test]
    fn apple_silicon_legacy_versions_download_mojang_x86_64_runtime_when_missing() {
        let arm64_only = [candidate("/arm64/zulu-8/bin/java", 8, false)];
        assert_eq!(
            plan_legacy_java(true, true, 8, &arm64_only),
            LegacyJavaPlan::Download("jre-legacy")
        );
        assert_eq!(
            plan_legacy_java(true, true, 17, &[]),
            LegacyJavaPlan::Download("java-runtime-gamma")
        );
        assert_eq!(
            plan_legacy_java(true, true, 12, &[]),
            LegacyJavaPlan::NoRuntime
        );
    }

    #[test]
    fn apple_silicon_auto_switch_skips_x86_64_only_java() {
        assert!(skips_x86_64_only_java("macos", "aarch64"));
        // 启动器下载目录里为旧版本准备的 x86_64 Java 17 排在前面
        let candidates = [
            candidate(
                "/RTLauncher/java/java-runtime-gamma-mac-os/bin/java",
                17,
                true,
            ),
            candidate(
                "/Library/Java/JavaVirtualMachines/zulu-17/bin/java",
                17,
                false,
            ),
        ];
        assert_eq!(pick_auto_switch_java(&candidates, 17, true), Some(1));
        // universal（含 arm64）的 Java 以 arm64 运行，照常可用
        let universal = [candidate("/usr/bin/java", 17, false)];
        assert_eq!(pick_auto_switch_java(&universal, 17, true), Some(0));
    }

    #[test]
    fn apple_silicon_auto_switch_falls_back_to_native_download() {
        // 只有 x86_64 的 Java 17：不自动切换，交给原流程下载本机架构的运行时
        let x64_only = [candidate("/x64/java-17/bin/java", 17, true)];
        assert_eq!(pick_auto_switch_java(&x64_only, 17, true), None);
    }

    #[test]
    fn auto_switch_is_unchanged_on_other_platforms() {
        for (os, arch) in [
            ("macos", "x86_64"),
            ("windows", "x86_64"),
            ("windows", "aarch64"),
            ("linux", "x86_64"),
            ("linux", "aarch64"),
        ] {
            assert!(!skips_x86_64_only_java(os, arch), "{} {}", os, arch);
        }
        let candidates = [
            candidate("/x64/java-17/bin/java", 17, true),
            candidate("/arm64/java-17/bin/java", 17, false),
        ];
        assert_eq!(pick_auto_switch_java(&candidates, 17, false), Some(0));
        assert_eq!(pick_auto_switch_java(&candidates, 21, false), None);
    }

    #[test]
    #[cfg(unix)]
    fn reads_java_8_from_the_legacy_version_format() {
        use std::os::unix::fs::PermissionsExt;

        let path = std::env::temp_dir().join(format!(
            "rtlauncher-java-version-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("test")
        ));
        std::fs::write(&path, "#!/bin/sh\necho 'java version \"1.8.0_301\"' >&2\n")
            .expect("write Java version fixture");
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
            .expect("make Java version fixture executable");

        let major = get_java_major_version(path.to_str().expect("UTF-8 fixture path"));
        let _ = std::fs::remove_file(&path);

        assert_eq!(major, "8");
    }
}
