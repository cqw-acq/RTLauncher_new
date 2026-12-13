use anyhow::{Context, Result};
use serde_json::Value;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

async fn ensure_options_lang(
    version_dir: &Path,
) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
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
pub fn write_version_json(
    version_id: &str,
    version_json: &Value,
    mc_dir: &Path,
) -> Result<PathBuf> {
    let version_dir = mc_dir.join("versions").join(version_id);
    fs::create_dir_all(&version_dir)
        .with_context(|| format!("创建 {} 失败", version_dir.display()))?;
    let out_path = version_dir.join(format!("{}.json", version_id));
    let text = serde_json::to_string_pretty(version_json).context("序列化 version.json 失败")?;
    let mut f =
        File::create(&out_path).with_context(|| format!("创建 {} 失败", out_path.display()))?;
    f.write_all(text.as_bytes())?;
    Ok(out_path)
}
