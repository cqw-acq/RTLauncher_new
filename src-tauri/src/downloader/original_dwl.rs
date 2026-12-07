use super::decompression::extract_library_paths;
use crate::http_client::shared_client;
use futures::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::fs::File;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, Semaphore};
const MOJANG_MANIFEST: &str = "https://launchermeta.mojang.com/mc/game/version_manifest.json";
const MIRROR_URL: &str = "https://bmclapi2.bangbang93.com";

// 过高的文件级并发会争用 Tokio 线程、文件描述符和磁盘，拖慢整个启动器。
const MAX_CONCURRENT_DOWNLOADS: usize = 16;
#[derive(Debug)]
struct DownloadTask {
    urls: Vec<String>,
    target_path: PathBuf,
    sha1: String,
    size: u64,
}
struct DownloadProgress {
    done: Arc<AtomicUsize>, 
}
impl DownloadProgress {
    fn new() -> Self {
        Self {
            done: Arc::new(AtomicUsize::new(0)),
        }
    }
}
#[derive(Debug, Deserialize, Serialize)]
struct VersionManifest {
    versions: Vec<VersionEntry>,
}
#[derive(Debug, Deserialize, Serialize)]
struct VersionEntry {
    id: String,
    url: String,
}
#[derive(Debug, Deserialize, Serialize)]
struct VersionJson {
    downloads: Downloads,
    #[serde(default)]
    logging: Option<Logging>,
    #[serde(rename = "assetIndex")]
    asset_index: AssetIndex,
    libraries: Vec<Library>,
    #[serde(flatten)]
    other: serde_json::Value,
}
#[derive(Debug, Deserialize, Serialize)]
struct AssetIndex {
    url: String,
    id: String,
}
#[derive(Debug, Deserialize, Serialize)]
struct AssetsJson {
    objects: HashMap<String, AssetObject>,
}
#[derive(Debug, Deserialize, Serialize)]
struct AssetObject {
    hash: String,
}
#[derive(Debug, Deserialize, Serialize)]
struct Downloads {
    client: ClientDownload,
}
#[derive(Debug, Deserialize, Serialize)]
struct ClientDownload {
    url: String,
    sha1: String,
    size: u64,
}
#[derive(Debug, Deserialize, Serialize)]
struct Logging {
    client: LoggingClient,
}
#[derive(Debug, Deserialize, Serialize)]
struct LoggingClient {
    file: LogFile,
}
#[derive(Debug, Deserialize, Serialize)]
struct LogFile {
    url: String,
    sha1: String,
}
#[derive(Debug, Deserialize, Serialize)]
struct Library {
    name: String,
    downloads: LibraryDownloads,
    #[serde(default)]
    rules: Vec<Rule>,
}
#[derive(Debug, Deserialize, Serialize)]
struct LibraryDownloads {
    artifact: Option<Artifact>,
    #[serde(default)]
    classifiers: HashMap<String, Artifact>,
}
#[derive(Debug, Deserialize, Serialize)]
struct Artifact {
    path: String,
    sha1: String,
    size: u64,
}
#[derive(Debug, Deserialize, Serialize)]
struct Rule {
    action: String,
    #[serde(default)]
    os: Option<OsRule>,
}
#[derive(Debug, Deserialize, Serialize)]
struct OsRule {
    name: Option<String>,
}
async fn download_task(
    task: DownloadTask,
    client: Arc<reqwest::Client>,
    semaphore: Arc<Semaphore>,
    progress: Option<Arc<DownloadProgress>>,
    cancel: Arc<AtomicBool>,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let _permit = semaphore.acquire().await?;
    if cancel.load(Ordering::SeqCst) {
        if let Some(p) = &progress {
            p.done.fetch_add(1, Ordering::SeqCst);
        }
        return Err("已取消".into());
    }
    const MAX_RETRIES: u8 = 5;
    let mut retry_count = 0;
    let mut used_urls: Vec<String> = Vec::new();
    if let Ok(mut file) = File::open(&task.target_path).await {
        match check_sha1(&mut file, &task.sha1).await {
            Ok(true) => {
                if let Some(p) = &progress {
                    p.done.fetch_add(1, Ordering::SeqCst);
                }
                return Ok(());
            }
            _ => {
                let _ = fs::remove_file(&task.target_path);
            }
        }
    }
    if let Some(parent) = task.target_path.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    for url in &task.urls {
        if cancel.load(Ordering::SeqCst) {
            break;
        }
        if used_urls.contains(url) {
            continue;
        }
        let result = download_with_url(url, &task, &client).await;
        used_urls.push(url.clone());
        match result {
            Ok(true) => {
                if let Some(p) = &progress {
                    p.done.fetch_add(1, Ordering::SeqCst);
                }
                return Ok(());
            }
            Ok(false) => {
                let _ = fs::remove_file(&task.target_path);
            }
            Err(e) => {
                eprintln!("下载失败 [{}]: {}", url, e);
            }
        }
        retry_count += 1;
        if retry_count >= MAX_RETRIES {
            break;
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    if let Some(p) = &progress {
        p.done.fetch_add(1, Ordering::SeqCst);
    }
    Err(format!("文件 {} 下载失败，已尝试所有源", task.target_path.display()).into())
}
async fn download_with_url(
    url: &str,
    task: &DownloadTask,
    client: &reqwest::Client,
) -> Result<bool, Box<dyn Error + Send + Sync>> {
    let response = client.get(url).send().await?.error_for_status()?;
    let content_length = response.content_length().unwrap_or(0);
    if task.size > 0 && content_length != task.size {
        return Err(format!("文件大小不匹配: 预期{} 实际{}", task.size, content_length).into());
    }
    let mut file = tokio::fs::File::create(&task.target_path).await?;
    let mut stream = response.bytes_stream();
    let mut hasher = Sha1::new();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        hasher.update(&chunk);
        file.write_all(&chunk).await?;
    }
    file.sync_all().await?;
    let computed = format!("{:x}", hasher.finalize());
    Ok(computed == task.sha1)
}
async fn check_sha1(file: &mut File, expected: &str) -> Result<bool, Box<dyn Error + Send + Sync>> {
    let mut hasher = Sha1::new();
    let mut buf = vec![0u8; 8192];
    let mut reader = tokio::io::BufReader::new(file);
    loop {
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()) == expected)
}
pub async fn process_version(
    version: &str,
    minecraft_path: &Path,
    progress_tx: mpsc::Sender<f64>,
    cancel: Arc<AtomicBool>,
) -> Result<Vec<String>, Box<dyn Error + Send + Sync>> {
    let version_dir = minecraft_path.join("versions").join(version);
    fs::create_dir_all(&version_dir)?;
    let natives_dir = &version_dir.join(format!("{}-natives", version));
    fs::create_dir_all(&natives_dir)?;
    let json_url = fetch_version_url(version).await?;
    let json_content = reqwest::get(&json_url).await?.text().await?;
    fs::write(version_dir.join(format!("{}.json", version)), &json_content)?;
    let version_data: VersionJson = serde_json::from_str(&json_content)?;
    let assets_content = reqwest::get(&version_data.asset_index.url)
        .await?
        .text()
        .await?;
    let indexes_dir = minecraft_path.join("assets").join("indexes");
    fs::create_dir_all(&indexes_dir)?;
    let index_path = indexes_dir.join(format!("{}.json", version_data.asset_index.id));
    fs::write(index_path, &assets_content)?;
    let assets_data: AssetsJson = serde_json::from_str(&assets_content)?;
    let mut tasks: Vec<DownloadTask> = Vec::new();
    let client_download = &version_data.downloads.client;
    tasks.push(DownloadTask {
        urls: vec![
            client_download.url.clone(),
            format!("{}/version/{}/client", MIRROR_URL, version),
        ],
        target_path: version_dir.join(format!("{}.jar", version)),
        sha1: client_download.sha1.clone(),
        size: client_download.size,
    });
    if let Some(logging) = &version_data.logging {
        tasks.push(DownloadTask {
            urls: vec![logging.client.file.url.clone()],
            target_path: version_dir.join(
                &logging
                    .client
                    .file
                    .url
                    .split('/')
                    .last()
                    .unwrap_or("log_config.xml")
                    .to_string(),
            ),
            sha1: logging.client.file.sha1.clone(),
            size: 0,
        });
    }
    let os_type = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "osx"
    } else {
        "linux"
    };
    let x86_64_fallback = serde_json::from_str::<serde_json::Value>(&json_content)
        .ok()
        .and_then(|v| v.get("libraries").and_then(|l| l.as_array()).cloned())
        .is_some_and(|libs| macos_natives_lack_arm64(&libs));
    for lib in version_data.libraries {
        if check_rules(&lib.rules, os_type) {
            if let Some(artifact) = lib.downloads.artifact {
                let official_url = format!("https://libraries.minecraft.net/{}", artifact.path);
                let mirror_url = format!("{}/maven/{}", MIRROR_URL, artifact.path);
                tasks.push(DownloadTask {
                    urls: vec![official_url, mirror_url],
                    target_path: minecraft_path.join("libraries").join(&artifact.path),
                    sha1: artifact.sha1,
                    size: artifact.size,
                });
            }
        }
        for native in lib.downloads.classifiers.values() {
            if should_download_native(&native.path, x86_64_fallback) {
                let official_url = format!("https://libraries.minecraft.net/{}", native.path);
                let mirror_url = format!("{}/maven/{}", MIRROR_URL, native.path);
                tasks.push(DownloadTask {
                    urls: vec![official_url, mirror_url],
                    target_path: minecraft_path.join("libraries").join(&native.path),
                    sha1: native.sha1.clone(),
                    size: native.size,
                });
            }
        }
    }
    for (_, obj) in assets_data.objects {
        let prefix = &obj.hash[0..2];
        let official_url = format!(
            "https://resources.download.minecraft.net/{}/{}",
            prefix, obj.hash
        );
        let mirror_url = format!("{}/assets/{}/{}", MIRROR_URL, prefix, obj.hash);
        tasks.push(DownloadTask {
            urls: vec![official_url, mirror_url],
            target_path: minecraft_path
                .join("assets")
                .join("objects")
                .join(prefix)
                .join(&obj.hash),
            sha1: obj.hash,
            size: 0,
        });
    }
    let total = tasks.len();
    let progress = Arc::new(DownloadProgress::new());
    let semaphore = Arc::new(Semaphore::new(MAX_CONCURRENT_DOWNLOADS));
    let client = shared_client().await;
    let progress_reporter = {
        let done_counter = progress.done.clone();
        let tx = progress_tx.clone();
        tokio::spawn(async move {
            loop {
                let done = done_counter.load(Ordering::SeqCst);
                let percent = if total > 0 {
                    (done as f64 / total as f64) * 100.0
                } else {
                    100.0
                };
                if tx.send(percent).await.is_err() {
                    break;
                }
                if done >= total {
                    break;
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        })
    };
    let mut futures = Vec::new();
    for task in tasks {
        let semaphore = semaphore.clone();
        let progress = progress.clone();
        let client = client.clone();
        let cancel = cancel.clone();
        futures.push(download_task(
            task,
            client,
            semaphore,
            Some(progress),
            cancel,
        ));
    }
    let results = stream::iter(futures)
        .buffer_unordered(MAX_CONCURRENT_DOWNLOADS)
        .collect::<Vec<_>>()
        .await;
    progress_reporter.abort();
    let _ = progress_tx.send(100.0).await;
    drop(progress_tx);
    let mut errors = Vec::new();
    for result in results {
        if let Err(e) = result {
            errors.push(e.to_string());
        }
    }
    let done = progress.done.load(Ordering::SeqCst);
    let failed = errors.len();
    println!(
        "下载完成: {}/{} ({:.1}%), 失败: {}",
        done,
        total,
        (done as f64 / total as f64) * 100.0,
        failed
    );
    let extract_result = extract_library_paths(
        minecraft_path.to_string_lossy().to_string(),
        version.to_string(),
    )
    .await;
    match extract_result {
        Ok(paths) => {
            println!("成功解压 {} 个原生库", paths.len());
        }
        Err(e) => {
            println!("解压原生库失败: {}", e);
        }
    }
    ensure_options_lang(&version_dir).await?;
    Ok(errors)
}

async fn ensure_options_lang(version_dir: &Path) -> Result<(), Box<dyn Error + Send + Sync>> {
    let options_path = version_dir.join("options.txt");
    if options_path.exists() {
        let content = fs::read_to_string(&options_path)?;
        if content.contains("lang:") {
            let new_content = content
                .lines()
                .map(|line| {
                    if line.trim().starts_with("lang:") {
                        "lang:zh_cn"
                    } else {
                        line
                    }
                })
                .collect::<Vec<_>>()
                .join("\n");
            fs::write(&options_path, new_content)?;
        } else {
            fs::write(&options_path, format!("{}\nlang:zh_cn", content))?;
        }
    } else {
        fs::write(&options_path, "lang:zh_cn")?;
    }
    Ok(())
}
fn check_rules(rules: &[Rule], os_type: &str) -> bool {
    let mut allowed = true;
    for rule in rules {
        let os_match = rule
            .os
            .as_ref()
            .map_or(true, |os| os.name.as_deref() == Some(os_type));
        match rule.action.as_str() {
            "allow" => allowed = os_match,
            "disallow" => allowed = !os_match,
            _ => (),
        }
    }
    allowed
}
fn get_system_tags(os: &str) -> Vec<&'static str> {
    match os {
        "windows" => vec!["-windows"],
        "linux" => vec!["-linux"],
        "macos" => vec!["-macos", "-osx"],
        _ => vec![],
    }
}
fn match_native_system(path: &str, os: &str) -> bool {
    let system_tags = get_system_tags(os);
    if system_tags.is_empty() {
        return false;
    }
    let parts: Vec<&str> = path.split("-natives").collect();
    if parts.len() < 2 {
        return false;
    }
    let post_native = parts[1];
    system_tags.iter().any(|&tag| post_native.starts_with(tag))
}
fn extract_arch_info(path: &str) -> (Option<String>, bool) {
    const OS_NAMES: [&str; 4] = ["windows", "linux", "macos", "osx"];
    let segments: Vec<&str> = path.split('-').collect();
    let (arch_part, has_arch) = segments
        .iter()
        .rev()
        .find(|s| !s.is_empty())
        .and_then(|s| s.split('.').next())
        .map(|s| {
            let is_os = OS_NAMES.contains(&s);
            (s, !is_os)
        })
        .unwrap_or(("", false));
    (
        if has_arch {
            Some(arch_part.to_lowercase())
        } else {
            None
        },
        !has_arch,
    )
}
fn should_download_native(path: &str, x86_64_fallback: bool) -> bool {
    native_matches_platform(path, env::consts::OS, env::consts::ARCH, x86_64_fallback)
}
/// natives 路径是否属于当前平台。
///
/// `x86_64_fallback` 由 [`macos_natives_lack_arm64`] 按整个版本计算：版本在 macOS
/// 上没有任何 arm64 natives 时为 true，此时 Apple Silicon 也选用未标架构的
/// （x86_64）natives，启动时配套使用 x86_64 Java（见 launcher/java_runtime.rs）。
pub(crate) fn native_matches_platform(
    path: &str,
    os: &str,
    current_arch: &str,
    x86_64_fallback: bool,
) -> bool {
    if !path.contains("-natives") {
        return false;
    }
    let is_windows = os == "windows";
    let is_win64_case = is_windows && path.contains("natives-windows-64");
    if !match_native_system(path, os) && !is_win64_case {
        return false;
    }
    let (arch_opt, is_implicit) = extract_arch_info(path);
    is_win64_case
        || match (arch_opt.as_deref(), is_implicit) {
            // 未标架构的 natives 是 x86_64 构建
            (_, true) => current_arch == "x86_64" || (x86_64_fallback && os == "macos"),
            (Some(arch), false) => match current_arch {
                "x86_64" => arch == "x86_64",
                "x86" => arch == "x86",
                "aarch64" => arch == "arm64" || arch == "aarch_64",
                _ => false,
            },
            _ => false,
        }
}
/// 按官方规则判断库在某个系统上是否启用（只看 `os.name`）。
fn json_rules_allow_os(rules: Option<&serde_json::Value>, os_name: &str) -> bool {
    let Some(rules) = rules.and_then(|r| r.as_array()).filter(|r| !r.is_empty()) else {
        return true;
    };
    let mut allowed = false;
    for rule in rules {
        let os_match = rule
            .get("os")
            .and_then(|os| os.get("name"))
            .and_then(|n| n.as_str())
            .map_or(true, |name| name == os_name);
        if os_match {
            allowed = rule.get("action").and_then(|a| a.as_str()) == Some("allow");
        }
    }
    allowed
}

/// 版本在 macOS 上的 natives 是否全都没有 arm64 构建。
///
/// 1.18.2 及更早的版本（LWJGL 2 / LWJGL 3.2）只提供未标架构的 `natives-osx` /
/// `natives-macos`，里面只有 x86_64（及 i386）库；Apple Silicon 上只能用 x86_64
/// Java 经 Rosetta 2 加载它们，与官方启动器一致（Mojang 的 `mac-os-arm64` 平台
/// 没有 `jre-legacy` 运行时）。1.19 起提供 `natives-macos-arm64`，不受影响。
pub(crate) fn macos_natives_lack_arm64(libraries: &[serde_json::Value]) -> bool {
    let is_arm64 = |classifier: &str| {
        let c = classifier.to_ascii_lowercase();
        c.ends_with("-arm64") || c.ends_with("-aarch64") || c.ends_with("-aarch_64")
    };
    let mut has_macos_natives = false;
    for lib in libraries {
        if !json_rules_allow_os(lib.get("rules"), "osx") {
            continue;
        }
        let classifier = if let Some(c) = lib
            .get("natives")
            .and_then(|n| n.get("osx"))
            .and_then(|c| c.as_str())
        {
            c.replace("${arch}", "64")
        } else {
            match lib
                .get("name")
                .and_then(|n| n.as_str())
                .and_then(|n| n.split(':').nth(3))
            {
                Some(c) if c.starts_with("natives-macos") || c.starts_with("natives-osx") => {
                    c.to_string()
                }
                _ => continue,
            }
        };
        if is_arm64(&classifier) {
            return false;
        }
        has_macos_natives = true;
    }
    has_macos_natives
}
async fn fetch_version_url(version: &str) -> Result<String, Box<dyn Error + Send + Sync>> {
    let client = shared_client().await;
    let response = match client.get(MOJANG_MANIFEST).send().await {
        Ok(res) if res.status().is_success() => res,
        _ => {
            return Ok(format!("{}/mc/game/version_manifest.json", MIRROR_URL));
        }
    };
    let manifest = response
        .json::<VersionManifest>()
        .await
        .map_err(|_| "Failed to parse version manifest")?;
    manifest
        .versions
        .iter()
        .find(|v| v.id == version)
        .map(|e| e.url.clone())
        .or_else(|| {
            manifest
                .versions
                .iter()
                .find(|v| v.id.replace(".", "") == version.replace(".", ""))
                .map(|e| e.url.clone())
        })
        .map(Ok)
        .unwrap_or_else(|| Ok(format!("{}/version/{}/json", MIRROR_URL, version)))
}

#[cfg(test)]
mod tests {
    use super::{macos_natives_lack_arm64, native_matches_platform};
    use serde_json::{json, Value};

    fn fixture_libraries(text: &str) -> Vec<Value> {
        let v: Value = serde_json::from_str(text).unwrap();
        v["libraries"].as_array().unwrap().clone()
    }

    fn natives_osx_paths(libs: &[Value]) -> Vec<String> {
        libs.iter()
            .filter_map(|l| l["downloads"]["classifiers"]["natives-osx"]["path"].as_str())
            .map(str::to_string)
            .collect()
    }

    const LWJGL2_OSX: &str = "org/lwjgl/lwjgl/lwjgl-platform/2.9.2-nightly-20140822/lwjgl-platform-2.9.2-nightly-20140822-natives-osx.jar";

    #[test]
    fn legacy_versions_have_no_arm64_natives_on_macos() {
        // 1.12.2：LWJGL 2.9.2 / jinput / java-objc-bridge 只有 natives-osx（x86_64）
        let v1_12_2 = fixture_libraries(include_str!("testdata/1.12.2.json"));
        assert!(macos_natives_lack_arm64(&v1_12_2));
        // 1.16.5：LWJGL 3.2.1 只有 natives-macos（x86_64）
        let v1_16_5 = fixture_libraries(include_str!("testdata/1.16.5.json"));
        assert!(macos_natives_lack_arm64(&v1_16_5));
    }

    #[test]
    fn versions_shipping_arm64_natives_do_not_need_rosetta() {
        // 1.19+ 的形状：natives-macos 与 natives-macos-arm64 并列，规则只限定 osx
        let osx = json!([{ "action": "allow", "os": { "name": "osx" } }]);
        let v1_19 = vec![
            json!({ "name": "org.lwjgl:lwjgl:3.3.1" }),
            json!({ "name": "org.lwjgl:lwjgl:3.3.1:natives-macos", "rules": osx }),
            json!({ "name": "org.lwjgl:lwjgl:3.3.1:natives-macos-arm64", "rules": osx }),
        ];
        assert!(!macos_natives_lack_arm64(&v1_19));
        // 没有任何 macOS natives 的版本也不需要 Rosetta
        assert!(!macos_natives_lack_arm64(&[
            json!({ "name": "com.google.guava:guava:21.0" })
        ]));
    }

    #[test]
    fn apple_silicon_selects_x86_64_natives_when_version_has_no_arm64_build() {
        let libs = fixture_libraries(include_str!("testdata/1.12.2.json"));
        let fallback = macos_natives_lack_arm64(&libs);
        let paths = natives_osx_paths(&libs);
        assert!(paths.iter().any(|p| p == LWJGL2_OSX));
        for path in &paths {
            assert!(
                native_matches_platform(path, "macos", "aarch64", fallback),
                "Apple Silicon 上应下载/解压供 Rosetta 使用的 x86_64 natives: {}",
                path
            );
        }
    }

    #[test]
    fn apple_silicon_prefers_arm64_natives_when_available() {
        let x64 = "org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1-natives-macos.jar";
        let arm64 = "org/lwjgl/lwjgl/3.3.1/lwjgl-3.3.1-natives-macos-arm64.jar";
        assert!(native_matches_platform(arm64, "macos", "aarch64", false));
        assert!(!native_matches_platform(x64, "macos", "aarch64", false));
    }

    #[test]
    fn other_platforms_keep_previous_selection() {
        // Intel Mac：未标架构的 natives 一直视为 x86_64
        assert!(native_matches_platform(
            LWJGL2_OSX, "macos", "x86_64", false
        ));
        // Rosetta 兜底只用于 macOS：Linux / Windows on ARM 不变
        let linux = "org/lwjgl/lwjgl/lwjgl-platform/2.9.2-nightly-20140822/lwjgl-platform-2.9.2-nightly-20140822-natives-linux.jar";
        assert!(!native_matches_platform(linux, "linux", "aarch64", true));
        let windows = "org/lwjgl/lwjgl/lwjgl-platform/2.9.2-nightly-20140822/lwjgl-platform-2.9.2-nightly-20140822-natives-windows.jar";
        assert!(!native_matches_platform(
            windows, "windows", "aarch64", true
        ));
        assert!(native_matches_platform(windows, "windows", "x86_64", false));
        // 其它系统的 natives 永远不选
        assert!(!native_matches_platform(linux, "macos", "aarch64", true));
    }
}
