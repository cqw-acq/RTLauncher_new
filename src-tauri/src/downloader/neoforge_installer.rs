use crate::downloader::mod_loader_installer_shared as shared;
use anyhow::Result;
use std::path::PathBuf;

mod installer_download;
mod version_list;

use installer_download::download_installer;
pub use version_list::get_neoforge_versions;

/// NeoForge 在 Minecraft 1.20.1 上沿用 Forge 的坐标 `net.neoforged:forge`，
/// 版本号形如 `1.20.1-47.1.106`；从 1.20.2 起才改为 `net.neoforged:neoforge`（如 `20.2.86`）。
const LEGACY_NEOFORGE_MC_VERSIONS: &[&str] = &["1.20.1"];

fn is_legacy_neoforge_mc(mc_version: &str) -> bool {
    LEGACY_NEOFORGE_MC_VERSIONS.contains(&mc_version)
}

pub async fn install_neoforge(
    mc_version: &str,
    neoforge_version: &str,
    mc_dir: &str,
    java_path: &str,
    progress_tx: Option<tokio::sync::mpsc::Sender<f64>>,
    wait_for_original: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
) -> Result<String> {
    let mc_path = PathBuf::from(mc_dir);
    let installer_jar = download_installer(mc_version, neoforge_version, &mc_path).await?;
    let java_executable = if java_path.is_empty() {
        let auto = shared::pick_java_executable(mc_version);
        println!("[NeoForge] 自动探测 Java: {} (java_path 为空)", auto);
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
            "https://maven.neoforged.net/releases/".to_string(),
            "https://bmclapi2.bangbang93.com/maven/".to_string(),
            "https://files.minecraftforge.net/maven/".to_string(),
            "https://libraries.minecraft.net/".to_string(),
        ],
    };
    shared::install(&cfg, &mc_path, progress_tx, wait_for_original).await
}

#[cfg(test)]
mod tests {
    use super::installer_download::neoforge_installer_urls;
    use super::version_list::{
        filter_and_sort_neoforge_versions, neoforge_maven_artifacts, neoforge_version_matches_mc,
        neoforge_versions_from_maven_results, parse_neoforge_maven_versions,
        parse_neoforge_meta_versions, NeoForgeVersionListError,
    };
    use anyhow::anyhow;

    fn strings(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn matches_short_neoforge_versions_to_minecraft() {
        assert!(neoforge_version_matches_mc("1.20.2", "20.2.93"));
        assert!(neoforge_version_matches_mc("1.21", "21.0.167"));
        assert!(neoforge_version_matches_mc("1.21.1", "21.1.215"));
        assert!(neoforge_version_matches_mc("26.2", "26.2.0.40-beta"));
        assert!(neoforge_version_matches_mc("26.1.2", "26.1.2.93"));
    }

    #[test]
    fn rejects_versions_for_other_minecraft_releases() {
        assert!(!neoforge_version_matches_mc("1.20.2", "26.2.0.40-beta"));
        assert!(!neoforge_version_matches_mc("1.21.1", "21.0.167"));
    }

    #[test]
    fn keeps_legacy_minecraft_prefixed_versions() {
        assert!(neoforge_version_matches_mc("1.20.1", "1.20.1-47.1.106"));
        // 旧坐标里混进来的无前缀条目没有对应的安装器，不能出现在 1.20.1 列表里
        assert!(!neoforge_version_matches_mc("1.20.1", "47.1.82"));
    }

    #[test]
    fn similar_minecraft_versions_do_not_bleed_into_each_other() {
        // 1.21.1 ↔ 1.21.10 / 1.21.11
        assert!(!neoforge_version_matches_mc("1.21.1", "21.11.5"));
        assert!(!neoforge_version_matches_mc("1.21.1", "21.10.0-beta"));
        assert!(neoforge_version_matches_mc("1.21.11", "21.11.5"));
        assert!(!neoforge_version_matches_mc("1.21.11", "21.1.99"));
        assert!(neoforge_version_matches_mc("1.21.10", "21.10.0-beta"));
        // 1.20.1 ↔ 1.20.10（假想）
        assert!(!neoforge_version_matches_mc("1.20.1", "1.20.10-47.1.1"));
        // 26.1 ↔ 26.1.1 / 26.1.2
        assert!(neoforge_version_matches_mc("26.1", "26.1.0.33"));
        assert!(!neoforge_version_matches_mc("26.1", "26.1.1.5"));
        assert!(!neoforge_version_matches_mc("26.1", "26.1.2.130"));
        assert!(!neoforge_version_matches_mc("26.1.1", "26.1.0.33"));
        assert!(neoforge_version_matches_mc("26.1.1", "26.1.1.5"));
    }

    #[test]
    fn full_list_is_sorted_numerically_and_not_truncated() {
        // 模拟 maven 的原始顺序（按发布顺序，字符串序会把 21.1.99 排到 21.1.267 前面）
        let mut raw: Vec<String> = (1..=267).map(|b| format!("21.1.{}", b)).collect();
        raw.extend(strings(&[
            "21.0.167",
            "21.10.0-beta",
            "21.10.64",
            "21.11.5",
            "20.2.93",
            "26.1.0.33",
        ]));
        let v = filter_and_sort_neoforge_versions("1.21.1", raw);
        assert_eq!(v.len(), 267, "1.21.1 的版本不应被截断，也不应混入其他 MC 版本");
        assert_eq!(v.first().map(String::as_str), Some("21.1.267"));
        assert_eq!(v.last().map(String::as_str), Some("21.1.1"));
        assert!(v.contains(&"21.1.100".to_string()));
        let pos = |s: &str| v.iter().position(|x| x == s).unwrap();
        assert!(pos("21.1.100") < pos("21.1.99"));
        assert!(pos("21.1.267") < pos("21.1.100"));
    }

    #[test]
    fn legacy_1_20_1_list_comes_from_forge_coordinate() {
        assert_eq!(neoforge_maven_artifacts("1.20.1"), &["forge"]);
        assert_eq!(neoforge_maven_artifacts("1.20.2"), &["neoforge"]);
        assert_eq!(neoforge_maven_artifacts("1.21.1"), &["neoforge"]);

        let raw = strings(&[
            "1.20.1-47.1.5",
            "1.20.1-47.1.99",
            "1.20.1-47.1.100",
            "1.20.1-47.1.106",
            "47.1.82",
        ]);
        let v = filter_and_sort_neoforge_versions("1.20.1", raw);
        assert_eq!(
            v,
            strings(&["1.20.1-47.1.106", "1.20.1-47.1.100", "1.20.1-47.1.99", "1.20.1-47.1.5"])
        );
    }

    #[test]
    fn parses_maven_version_api_response() {
        let text = r#"{"isSnapshot":false,"versions":["21.1.1","21.1.10","21.1.2"]}"#;
        assert_eq!(
            parse_neoforge_maven_versions(text).unwrap(),
            strings(&["21.1.1", "21.1.10", "21.1.2"])
        );
        assert!(parse_neoforge_maven_versions("Not Found").is_err());
        assert!(parse_neoforge_maven_versions(r#"{"isSnapshot":false}"#).is_err());
    }

    #[test]
    fn no_matching_version_is_not_reported_as_network_error() {
        let results = vec![(
            "neoforge".to_string(),
            Ok(strings(&["20.2.93", "21.1.267"])),
        )];
        let err = neoforge_versions_from_maven_results("1.12.2", results).unwrap_err();
        match err.downcast_ref::<NeoForgeVersionListError>() {
            Some(NeoForgeVersionListError::NoVersionsForMc { mc_version }) => {
                assert_eq!(mc_version, "1.12.2")
            }
            other => panic!("期望 NoVersionsForMc，实际 {:?}", other),
        }
        let msg = err.to_string();
        assert!(msg.contains("1.12.2"));
        assert!(!msg.contains("网络"), "没有版本时不应提示检查网络: {}", msg);
    }

    #[test]
    fn failed_source_is_reported_as_network_error() {
        let results = vec![(
            "neoforge".to_string(),
            Err(anyhow!("error sending request")),
        )];
        let err = neoforge_versions_from_maven_results("1.21.1", results).unwrap_err();
        assert!(matches!(
            err.downcast_ref::<NeoForgeVersionListError>(),
            Some(NeoForgeVersionListError::SourcesUnavailable { .. })
        ));
        let msg = err.to_string();
        assert!(msg.contains("网络"));
        assert!(msg.contains("error sending request"));
    }

    #[test]
    fn partial_failure_still_returns_found_versions() {
        let results = vec![
            ("forge".to_string(), Ok(strings(&["1.20.1-47.1.106", "1.20.1-47.1.5"]))),
            ("neoforge".to_string(), Err(anyhow!("timeout"))),
        ];
        assert_eq!(
            neoforge_versions_from_maven_results("1.20.1", results).unwrap(),
            strings(&["1.20.1-47.1.106", "1.20.1-47.1.5"])
        );
    }

    #[test]
    fn meta_latest_map_uses_exact_mc_key() {
        let text = r#"{"latest":{"1.21.11":"21.11.5","1.21.10":"21.10.64","1.21.1":"21.1.267"}}"#;
        assert_eq!(
            parse_neoforge_meta_versions("1.21.1", text, false),
            strings(&["21.1.267"])
        );
        let only_newer = r#"{"latest":{"1.21.11":"21.11.5"}}"#;
        assert!(parse_neoforge_meta_versions("1.21.1", only_newer, false).is_empty());
        // 老格式数组也要按 MC 版本过滤
        let array = r#"["21.11.5","21.1.99","21.1.100"]"#;
        assert_eq!(
            parse_neoforge_meta_versions("1.21.1", array, false),
            strings(&["21.1.100", "21.1.99"])
        );
    }

    #[test]
    fn installer_urls_prefer_legacy_coordinate_for_1_20_1() {
        let urls = neoforge_installer_urls("1.20.1", "1.20.1-47.1.106");
        assert_eq!(
            urls[0],
            "https://maven.neoforged.net/releases/net/neoforged/forge/1.20.1-47.1.106/forge-1.20.1-47.1.106-installer.jar"
        );
        assert!(urls.contains(
            &"https://bmclapi2.bangbang93.com/maven/net/neoforged/forge/1.20.1-47.1.106/forge-1.20.1-47.1.106-installer.jar"
                .to_string()
        ));

        // 只给出 47.1.106（如整合包清单）时也能拼出旧坐标
        let urls = neoforge_installer_urls("1.20.1", "47.1.106");
        assert_eq!(
            urls[0],
            "https://maven.neoforged.net/releases/net/neoforged/forge/1.20.1-47.1.106/forge-1.20.1-47.1.106-installer.jar"
        );
    }

    #[test]
    fn installer_urls_use_neoforge_coordinate_for_modern_versions() {
        let urls = neoforge_installer_urls("1.21.1", "21.1.267");
        assert_eq!(
            urls[0],
            "https://maven.neoforged.net/releases/net/neoforged/neoforge/21.1.267/neoforge-21.1.267-installer.jar"
        );
        assert!(urls.contains(
            &"https://bmclapi2.bangbang93.com/maven/net/neoforged/neoforge/21.1.267/neoforge-21.1.267-installer.jar"
                .to_string()
        ));
        assert!(urls.iter().all(|u| !u.contains("1.21.1-")));
    }
}
