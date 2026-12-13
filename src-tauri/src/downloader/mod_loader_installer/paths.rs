pub fn maven_to_path(name: &str) -> String {
    if !name.contains(':') && !name.contains('@') {
        return name.to_string();
    }
    let (core, ext) = if let Some(idx) = name.rfind('@') {
        (&name[..idx], &name[idx + 1..])
    } else {
        (name, "jar")
    };
    let parts: Vec<&str> = core.split(':').collect();
    if parts.len() < 3 {
        return name.to_string();
    }
    let group = parts[0].replace('.', "/");
    let artifact = parts[1];
    let version = parts[2];
    let classifier = if parts.len() >= 4 && !parts[3].is_empty() {
        format!("-{}", parts[3])
    } else {
        String::new()
    };
    format!(
        "{}/{}/{}/{}-{}{}.{}",
        group, artifact, version, artifact, version, classifier, ext
    )
}
pub(super) fn normalize_path(p: &str) -> String {
    if cfg!(windows) {
        p.replace('/', "\\").replace("\\\\", "\\")
    } else {
        p.replace('\\', "/").replace("//", "/")
    }
}
fn default_maven_url(name: &str, base: &str) -> String {
    let path = maven_to_path(name);
    format!("{}/{}", base.trim_end_matches('/'), path)
}
