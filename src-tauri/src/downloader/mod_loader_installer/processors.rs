use super::data_map::{build_data_map, substitute};
use super::paths::{maven_to_path, normalize_path};
use super::InstallProfile;
use anyhow::{anyhow, Context, Result};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use zip::ZipArchive;

async fn ensure_library_async(
    coord: &str,
    libraries_dir: &Path,
    mirrors: &[&str],
) -> Result<PathBuf> {
    let rel = maven_to_path(coord);
    let target = libraries_dir.join(&rel);
    if target.exists() && fs::metadata(&target).map(|m| m.len() > 0).unwrap_or(false) {
        return Ok(target);
    }
    if coord.starts_with("net.minecraft:") {
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).ok();
        }
        return Ok(target);
    }
    let urls: Vec<String> = mirrors
        .iter()
        .map(|m| format!("{}/{}", m.trim_end_matches('/'), rel))
        .collect();
    let task = crate::downloader::concurrent_download::DownloadTask {
        file_name: target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default(),
        target_dir: target
            .parent()
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| libraries_dir.to_path_buf()),
        urls,
        sha1: None,
    };
    crate::downloader::concurrent_download::download_one(task)
        .await
        .with_context(|| format!("库 {} 下载失败（目标: {}）", coord, target.display()))
}
pub async fn run_processors_async(
    profile: &InstallProfile,
    libraries_dir: &Path,
    installer_path: &Path,
    mc_dir: &Path,
    java_bin: &str,
) -> Result<usize> {
    let data_map = build_data_map(profile, libraries_dir, installer_path, mc_dir)?;
    let mirrors: &[&str] = &[
        "https://bmclapi2.bangbang93.com/maven/",
        "https://files.minecraftforge.net/maven/",
        "https://libraries.minecraft.net/",
        "https://maven.aliyun.com/repository/public/",
        "https://repo.spongepowered.org/maven/",
        "https://repo1.maven.org/maven2/",
    ];
    let mut all_needed_coords: Vec<String> = Vec::new();
    for proc in &profile.processors {
        if let Some(sides) = &proc.sides {
            if !sides.iter().any(|s| s == "client") {
                continue;
            }
        }
        if let Some(jar) = &proc.jar {
            all_needed_coords.push(jar.clone());
        }
        for lib in &proc.classpath {
            all_needed_coords.push(lib.clone());
        }
    }
    all_needed_coords.sort();
    all_needed_coords.dedup();
    {
        let mut pre_tasks: Vec<crate::downloader::concurrent_download::DownloadTask> =
            Vec::with_capacity(all_needed_coords.len());
        for coord in &all_needed_coords {
            if coord.starts_with("net.minecraft:") {
                continue;
            }
            let rel = maven_to_path(coord);
            let target = libraries_dir.join(&rel);
            if target.exists() && fs::metadata(&target).map(|m| m.len() > 0).unwrap_or(false) {
                continue;
            }
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).ok();
            }
            let urls: Vec<String> = mirrors
                .iter()
                .map(|m| format!("{}/{}", m.trim_end_matches('/'), rel))
                .collect();
            pre_tasks.push(crate::downloader::concurrent_download::DownloadTask {
                file_name: target
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default(),
                target_dir: target
                    .parent()
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| libraries_dir.to_path_buf()),
                urls,
                sha1: None,
            });
        }
        if !pre_tasks.is_empty() {
            println!("  预热并行下载 {} 个 processor 依赖库", pre_tasks.len());
            let _ = crate::downloader::concurrent_download::download_all(pre_tasks, None).await;
        }
    }
    let mut ran = 0usize;
    for proc in &profile.processors {
        if let Some(sides) = &proc.sides {
            if !sides.iter().any(|s| s == "client") {
                continue;
            }
        }
        let mut needed: Vec<String> = Vec::new();
        if let Some(jar) = &proc.jar {
            needed.push(jar.clone());
        }
        for lib in &proc.classpath {
            needed.push(lib.clone());
        }
        needed.dedup();
        let mut local_paths: Vec<String> = Vec::new();
        for coord in &needed {
            match ensure_library_async(coord, libraries_dir, mirrors).await {
                Ok(p) => local_paths.push(normalize_path(&p.to_string_lossy())),
                Err(e) => println!("    警告：库 {} 下载警告：{}", coord, e),
            }
        }
        if local_paths.is_empty() {
            println!("    跳过 processor：没有可执行的 jar");
            continue;
        }
        let main_class = if let Some(jar_name) = &proc.jar {
            let rel = maven_to_path(jar_name);
            let jar_path = libraries_dir.join(&rel);
            match read_manifest_main_class(&jar_path) {
                Ok(Some(cls)) => Some(cls),
                _ => None,
            }
        } else {
            None
        };
        let args: Vec<String> = proc.args.iter().map(|a| substitute(a, &data_map)).collect();
        let mut cmd = Command::new(java_bin);
        if let Some(cls) = &main_class {
            cmd.arg("-cp");
            cmd.arg(local_paths.join(if cfg!(windows) { ";" } else { ":" }));
            cmd.arg(cls);
        } else if let Some(jar_name) = &proc.jar {
            let rel = maven_to_path(jar_name);
            cmd.arg("-jar");
            cmd.arg(normalize_path(&libraries_dir.join(rel).to_string_lossy()));
        } else {
            continue;
        }
        for a in &args {
            cmd.arg(a);
        }
        let display_args: Vec<String> = cmd
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        println!("  运行 processor: java {}", display_args.join(" "));
        let status = cmd.status().with_context(|| {
            format!(
                "运行 processor {} 失败",
                proc.jar.clone().unwrap_or_default()
            )
        })?;
        if !status.success() {
            return Err(anyhow!(
                "processor 执行失败（退出码 {:?}）：java {}",
                status.code(),
                display_args.join(" ")
            ));
        }
        ran += 1;
    }
    Ok(ran)
}
fn read_manifest_main_class(jar_path: &Path) -> Result<Option<String>> {
    let file = File::open(jar_path).with_context(|| format!("读取 {} 失败", jar_path.display()))?;
    let mut zip = ZipArchive::new(file)
        .with_context(|| format!("解析 {} 为 zip 失败", jar_path.display()))?;
    let mut manifest = String::new();
    for i in 0..zip.len() {
        let mut entry = match zip.by_index(i) {
            Ok(e) => e,
            Err(_) => continue,
        };
        let name = entry.name().to_string();
        if name.ends_with("META-INF/MANIFEST.MF") {
            entry.read_to_string(&mut manifest)?;
            break;
        }
    }
    if manifest.is_empty() {
        return Ok(None);
    }
    let mut joined = String::new();
    for line in manifest.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            joined.push_str(line.trim_start());
        } else {
            joined.push('\n');
            joined.push_str(line);
        }
    }
    for line in joined.lines() {
        if let Some(rest) = line.strip_prefix("Main-Class:") {
            return Ok(Some(rest.trim().to_string()));
        }
    }
    Ok(None)
}
