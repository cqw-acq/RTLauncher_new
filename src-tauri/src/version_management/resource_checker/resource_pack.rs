use std::fs;
use std::path::Path;

pub type PackInfo = (String, String, String);

/// 解析单个光影包/材质包信息
fn parse_resource_pack(folder_abs_path: &str) -> Option<PackInfo> {
    let path = Path::new(folder_abs_path);

    // 1. 获取材质包文件夹名称
    let folder_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("Unknown_Pack")
        .to_string();

    // 2. 查找 pack.png
    let pack_png_path = path.join("pack.png");
    let pack_png_str = if pack_png_path.exists() && pack_png_path.is_file() {
        pack_png_path.to_string_lossy().replace(r"\", "/")
    } else {
        String::new()
    };

    // 3. 解析 pack.mcmeta 获取版本号
    let version_string = get_mc_version(path);

    Some((folder_name, pack_png_str, version_string))
}

/// 遍历文件夹中的所有子文件夹，解析每个光影包/材质包信息
pub fn find_resource_packs(root_path: &str) -> Vec<PackInfo> {
    let root = Path::new(root_path).join("resourcepacks");
    let mut packs = Vec::new();

    // 读取根目录下的所有条目
    if let Ok(entries) = fs::read_dir(root) {
        for entry in entries.flatten() {
            let path = entry.path();

            // 只处理目录
            if path.is_dir() {
                // 尝试解析每个子文件夹
                if let Some(pack_info) =
                    parse_resource_pack(&path.to_string_lossy().replace(r"\", "/"))
                {
                    packs.push(pack_info);
                }
            }
        }
    }

    packs
}

/// 辅助函数：从 pack.mcmeta 中解析版本号
pub fn get_mc_version(folder_path: &Path) -> String {
    let mcmeta_path = folder_path.join("pack.mcmeta");

    // 如果文件不存在，返回空字符串
    if !mcmeta_path.exists() {
        return String::new();
    }

    // 读取文件内容
    let content = match fs::read_to_string(&mcmeta_path) {
        Ok(c) => c,
        Err(_) => return String::new(),
    };

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.contains(r#""pack_format":"#) {
            // 找到包含 "pack_format": 的行
            // 提取冒号后面的数字部分
            if let Some(colon_pos) = trimmed.find(':') {
                let after_colon = &trimmed[colon_pos + 1..];
                // 提取数字（跳过可能的空格）
                let num_str: String = after_colon
                    .trim()
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();

                if let Ok(format_num) = num_str.parse::<u64>() {
                    return translate_pack_format_to_version(format_num);
                }
            }
        }
    }

    String::new()
}

fn translate_pack_format_to_version(format: u64) -> String {
    match format {
        1 => "1.6.1 ~ 1.8.9".to_string(),
        2 => "1.9 ~ 1.10.2".to_string(),
        3 => "1.11 ~ 1.12.2".to_string(),
        4 => "1.13 ~ 1.14.4".to_string(),
        5 => "1.15 ~ 1.16.1".to_string(),
        6 => "1.16.2 ~ 1.16.5".to_string(),
        7 => "1.17 ~ 1.17.1".to_string(),
        8 => "1.18 ~ 1.18.2".to_string(),
        9 => "1.19 ~ 1.19.2".to_string(),
        11 => "1.19.3".to_string(),
        12 => "1.19.4".to_string(),
        15 => "1.20 ~ 1.20.1".to_string(),
        18 => "1.20.2".to_string(),
        22 => "1.20.3~1.20.4".to_string(),
        32 => "1.20.5".to_string(),
        34 => "1.21".to_string(),
        46 => "1.21.4".to_string(),
        55 => "1.21.5".to_string(),
        63 => "1.21.6".to_string(),
        64 => "1.21.7~1.21.8".to_string(),
        // 如果遇到未知的版本号，返回数字本身或特定提示
        _ => format!("版本位置, 格式为 {}", format),
    }
}
