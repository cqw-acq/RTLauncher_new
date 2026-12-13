use crate::handler::config::{get_java_download_dir, get_launcher_paths_config};
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
/// 将 Java 解析为可执行文件的绝对路径，避免后续检查时把 PATH 中的命令名 `java` 误判为文件缺失。
fn is_executable_file(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        return fs::metadata(path)
            .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
            .unwrap_or(false);
    }
    #[cfg(not(unix))]
    {
        true
    }
}

fn find_system_java() -> Option<PathBuf> {
    let executable = if cfg!(target_os = "windows") {
        "java.exe"
    } else {
        "java"
    };

    if let Some(java_home) = env::var_os("JAVA_HOME") {
        let candidate = PathBuf::from(java_home).join("bin").join(executable);
        if is_executable_file(&candidate) {
            return Some(candidate);
        }
    }

    env::var_os("PATH").and_then(|path| {
        env::split_paths(&path)
            .map(|dir| dir.join(executable))
            .find(|candidate| is_executable_file(candidate))
    })
}

fn runtime_java_major(runtime_dir: &Path) -> Option<i32> {
    let release = [
        runtime_dir.join("release"),
        runtime_dir.join("Contents").join("Home").join("release"),
    ]
    .into_iter()
    .find_map(|path| fs::read_to_string(path).ok())?;
    let version = release
        .lines()
        .find_map(|line| line.strip_prefix("JAVA_VERSION="))?
        .trim_matches('"');
    let parts: Vec<&str> = version.split('.').collect();
    if parts.first().copied() == Some("1") {
        parts.get(1)?.parse().ok()
    } else {
        parts.first()?.parse().ok()
    }
}

fn runtime_java_executable(runtime_dir: &Path) -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    let candidates = vec![runtime_dir.join("bin").join("java.exe")];
    #[cfg(not(target_os = "windows"))]
    let candidates = vec![
        runtime_dir.join("bin").join("java"),
        runtime_dir
            .join("Contents")
            .join("Home")
            .join("bin")
            .join("java"),
    ];

    candidates
        .into_iter()
        .find(|candidate| is_executable_file(candidate))
}

fn required_java_major_for_mc(mc_version: &str) -> i32 {
    // 25w 快照仍使用 Java 21；26.x（以及 26w 快照）已切换到
    // java-runtime-epsilon / Java 25。
    if let Some(snapshot_year) = mc_version
        .split_once('w')
        .and_then(|(year, _)| year.parse::<i32>().ok())
    {
        return if snapshot_year >= 26 { 25 } else { 21 };
    }
    let parts: Vec<&str> = mc_version.split('.').collect();
    let major = parts
        .first()
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(1);
    // Minecraft 已改用以年份为基础的版本号（例如 26.2）。
    if major >= 26 {
        return 25;
    }
    if major >= 25 {
        return 21;
    }
    let minor = parts
        .get(1)
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(0);
    let patch = parts
        .get(2)
        .and_then(|s| s.parse::<i32>().ok())
        .unwrap_or(0);
    if minor <= 16 {
        8
    } else if minor == 17 {
        16
    } else if minor <= 20 && !(minor == 20 && patch >= 5) {
        17
    } else {
        21
    }
}
pub fn pick_java_executable(mc_version: &str) -> String {
    let required = required_java_major_for_mc(mc_version);
    println!(
        "[JavaPicker] MC {} 需要 Java {}+，正在从配置中查找...",
        mc_version, required
    );
    let launcher_config = get_launcher_paths_config();
    let java_paths = launcher_config.java_paths;
    let java_installations = launcher_config.java_installations;
    let selected_java = launcher_config.selected_java_path;
    if !java_installations.is_empty() {
        let exact_key = required.to_string();
        if let Some(info) = java_installations.get(&exact_key) {
            if is_executable_file(Path::new(&info.path)) {
                println!("[JavaPicker] 使用精确匹配 Java {}: {}", required, info.path);
                return info.path.clone();
            }
        }
        let mut best: Option<(i32, String)> = None;
        for info in java_installations.values() {
            if info.major_version >= required {
                if let Some((cur, _)) = best {
                    if info.major_version < cur {
                        best = Some((info.major_version, info.path.clone()));
                    }
                } else {
                    best = Some((info.major_version, info.path.clone()));
                }
            }
        }
        if let Some((v, p)) = best {
            if is_executable_file(Path::new(&p)) {
                println!("[JavaPicker] 使用兼容 Java {}: {}", v, p);
                return p;
            }
        }
        for info in java_installations.values() {
            if is_executable_file(Path::new(&info.path)) {
                println!(
                    "[JavaPicker] 回退到已安装 Java {}: {}",
                    info.major_version, info.path
                );
                return info.path.clone();
            }
        }
    }
    for p in &java_paths {
        if is_executable_file(Path::new(p)) {
            println!("[JavaPicker] 使用 java_paths 中的: {}", p);
            return p.clone();
        }
    }
    if !selected_java.is_empty() && is_executable_file(Path::new(&selected_java)) {
        println!("[JavaPicker] 使用 selected_java_path: {}", selected_java);
        return selected_java;
    }
    let java_download_dir = get_java_download_dir()
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("."));
    if java_download_dir.exists() {
        if let Ok(read_dir) = fs::read_dir(&java_download_dir) {
            let mut compatible = Vec::new();
            for entry in read_dir.flatten() {
                let dir = entry.path();
                if let Some(exe) = runtime_java_executable(&dir) {
                    if let Some(major) = runtime_java_major(&dir) {
                        if major >= required {
                            compatible.push((major, exe));
                        }
                    }
                }
            }
            compatible.sort_by_key(|(major, _)| *major);
            if let Some((major, exe)) = compatible.into_iter().next() {
                let java = exe.to_string_lossy().to_string();
                println!("[JavaPicker] 使用已下载的兼容 Java {}: {}", major, java);
                return java;
            }
        }
    }
    if let Some(java) = find_system_java() {
        let java = java.to_string_lossy().to_string();
        println!("[JavaPicker] 从系统 PATH 找到 Java: {}", java);
        return java;
    }
    println!("[JavaPicker] 未找到可用 Java，回退到系统默认 'java'");
    "java".to_string()
}
