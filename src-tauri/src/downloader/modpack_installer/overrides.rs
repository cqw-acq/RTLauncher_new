//! 把整合包内置的 overrides 文件写入实例目录。
use std::fs;
use std::path::{Path, PathBuf};

pub(super) fn write_extracted_files(
    instance_root: &Path,
    extracted_files: &[(PathBuf, Vec<u8>)],
) {
    for (relative, content) in extracted_files {
        let rel_str = relative.to_string_lossy();
        if rel_str.is_empty()
            || rel_str.contains("..")
            || rel_str.starts_with('/')
            || rel_str.starts_with('\\')
        {
            continue;
        }
        let target = instance_root.join(relative);
        let canonical = target.canonicalize().unwrap_or_else(|_| target.clone());
        if !canonical.starts_with(&instance_root) && !target.starts_with(&instance_root) {
            continue;
        }
        if let Some(parent) = target.parent() {
            let _ = fs::create_dir_all(parent);
        }
        let _ = fs::write(&target, content);
    }
}
