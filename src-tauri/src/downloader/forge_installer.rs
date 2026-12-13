use crate::downloader::mod_loader_installer_shared as shared;
use anyhow::Result;
use std::path::PathBuf;

mod installer_download;
mod versions;

use installer_download::download_installer;
pub use versions::get_forge_versions;
pub(crate) use versions::sort_loader_versions_desc;

pub async fn install_forge(
    mc_version: &str,
    forge_version: &str,
    mc_dir: &str,
    java_path: &str,
    progress_tx: Option<tokio::sync::mpsc::Sender<f64>>,
    wait_for_original: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> Result<String> {
    let mc_path = PathBuf::from(mc_dir);
    let normalized_version = if forge_version.contains('-') {
        forge_version.to_string()
    } else {
        format!("{}-{}", mc_version, forge_version)
    };
    println!(
        "[Forge] 版本号归一化: {} -> {}",
        forge_version, normalized_version
    );
    let installer_jar = download_installer(mc_version, &normalized_version, &mc_path).await?;
    let java_executable = if java_path.is_empty() {
        let auto = shared::pick_java_executable(mc_version);
        println!("[Forge] 自动探测 Java: {} (java_path 为空)", auto);
        auto
    } else {
        java_path.to_string()
    };
    let cfg = shared::LoaderInstallerConfig {
        installer_jar_path: installer_jar,
        java_executable_path: PathBuf::from(java_executable),
        mc_version: mc_version.to_string(),
        mc_version_id: mc_version.to_string(),
        library_mirrors: vec![
            "https://bmclapi2.bangbang93.com/maven/".to_string(),
            "https://files.minecraftforge.net/maven/".to_string(),
            "https://libraries.minecraft.net/".to_string(),
            "https://maven.aliyun.com/repository/public/".to_string(),
            "https://repo.spongepowered.org/maven/".to_string(),
            "https://maven.fabricmc.net/".to_string(),
            "https://repo1.maven.org/maven2/".to_string(),
        ],
    };
    shared::install(&cfg, &mc_path, progress_tx, wait_for_original).await
}
