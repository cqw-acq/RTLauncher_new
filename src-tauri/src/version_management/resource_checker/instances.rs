use std::fs;
use std::path::Path;

/// 扫描根路径下的 instance 文件夹，返回所有文件夹的名称数组
pub fn scan_instances(instances_path: &Path) -> Vec<String> {
    let mut instance_names = Vec::new();

    // 检查 instances 文件夹是否存在
    if !instances_path.exists() || !instances_path.is_dir() {
        return instance_names;
    }

    // 读取 instances 文件夹下的所有条目
    if let Ok(entries) = fs::read_dir(instances_path) {
        for entry in entries.flatten() {
            let path = entry.path();
            // 只处理目录
            if path.is_dir() {
                // 获取路径的最后一部分（文件夹名称）
                let folder_name = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("Unknown_Instance")
                    .to_string();
                instance_names.push(folder_name);
            }
        }
    }

    instance_names
}
