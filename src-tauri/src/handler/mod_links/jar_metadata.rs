use super::json_string;
use std::collections::HashSet;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use zip::ZipArchive;

pub(crate) fn file_sha1(path: &Path) -> Option<String> {
    use sha1::{Digest, Sha1};
    use std::io::Read;

    let mut file = File::open(path).ok()?;
    let mut hasher = Sha1::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).ok()?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Some(hex::encode(hasher.finalize()))
}

/// Mod ids a jar declares in its metadata: fabric.mod.json, quilt.mod.json
/// (with `provides`), every `[[mods]]` entry of a mods.toml and every `modid` of
/// an mcmod.info. Where a jar declares no id, `mod_parser` makes one up from the
/// file name; only what the metadata itself states is returned, so such an id
/// is left out.
pub(crate) fn jar_mod_ids(path: &Path) -> Vec<String> {
    let mut ids = Vec::new();
    if let Ok(file) = File::open(path) {
        if let Ok(mut archive) = ZipArchive::new(BufReader::new(file)) {
            for (name, content) in mod_metadata_files(&mut archive) {
                match name.as_str() {
                    "fabric.mod.json" => ids.extend(fabric_mod_json_ids(&content)),
                    "quilt.mod.json" => ids.extend(quilt_mod_json_ids(&content)),
                    "mcmod.info" => ids.extend(mcmod_info_ids(&content)),
                    _ => ids.extend(mods_toml_mod_ids(&content)),
                }
            }
        }
    }
    let mut seen = HashSet::new();
    ids.retain(|id| !id.trim().is_empty() && seen.insert(id.trim().to_ascii_lowercase()));
    ids
}

/// The metadata files mods declare their ids in, as (lowercase name, content).
fn mod_metadata_files<R: std::io::Read + std::io::Seek>(archive: &mut ZipArchive<R>) -> Vec<(String, String)> {
    let names: Vec<String> = archive
        .file_names()
        .filter(|name| {
            matches!(
                name.to_ascii_lowercase().as_str(),
                "meta-inf/mods.toml"
                    | "meta-inf/neoforge.mods.toml"
                    | "meta-inf/forge.mods.toml"
                    | "fabric.mod.json"
                    | "quilt.mod.json"
                    | "mcmod.info"
            )
        })
        .map(str::to_owned)
        .collect();
    names
        .iter()
        .filter_map(|name| Some((name.to_ascii_lowercase(), read_zip_text(archive, name)?)))
        .collect()
}

fn read_zip_text<R: std::io::Read + std::io::Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
) -> Option<String> {
    let mut entry = archive.by_name(name).ok()?;
    let mut content = String::new();
    std::io::Read::read_to_string(&mut entry, &mut content).ok()?;
    Some(content)
}

fn fabric_mod_json_ids(content: &str) -> Vec<String> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(content.trim_start_matches('\u{feff}')) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = json_string(&json, "id").into_iter().collect();
    if let Some(provides) = json.get("provides").and_then(|provides| provides.as_array()) {
        ids.extend(provides.iter().filter_map(|id| id.as_str()).map(str::to_owned));
    }
    ids
}

/// `modid` of every entry of an mcmod.info, a list or `{"modList": [...]}`.
fn mcmod_info_ids(content: &str) -> Vec<String> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(content.trim_start_matches('\u{feff}')) else {
        return Vec::new();
    };
    let entries = json.as_array().or_else(|| json.get("modList").and_then(|list| list.as_array()));
    entries
        .into_iter()
        .flatten()
        .filter_map(|entry| json_string(entry, "modid"))
        .collect()
}

fn quilt_mod_json_ids(content: &str) -> Vec<String> {
    let Ok(json) = serde_json::from_str::<serde_json::Value>(content.trim_start_matches('\u{feff}')) else {
        return Vec::new();
    };
    let Some(loader) = json.get("quilt_loader") else {
        return Vec::new();
    };
    let mut ids: Vec<String> = json_string(loader, "id").into_iter().collect();
    if let Some(provides) = loader.get("provides").and_then(|provides| provides.as_array()) {
        ids.extend(provides.iter().filter_map(|provided| {
            provided
                .as_str()
                .map(str::to_owned)
                .or_else(|| json_string(provided, "id"))
        }));
    }
    ids
}

/// `content` without the text of TOML multi-line strings (`"""` and `'''`), so
/// that a line scan does not mistake a description for tables and keys. Comments
/// and single-line strings are kept and never open a multi-line string.
fn strip_toml_multiline_strings(content: &str) -> String {
    let mut output = String::with_capacity(content.len());
    let mut rest = content;
    let mut in_comment = false;
    // Quote of the single-line string being read, if any.
    let mut in_string: Option<char> = None;
    while let Some(current) = rest.chars().next() {
        if current == '\n' {
            in_comment = false;
            in_string = None;
        } else if !in_comment {
            match in_string {
                Some('"') if current == '\\' => {
                    // Keep the escaped character from closing the string.
                    let escaped = rest[1..].chars().next().filter(|next| *next != '\n');
                    let end = 1 + escaped.map(char::len_utf8).unwrap_or(0);
                    output.push_str(&rest[..end]);
                    rest = &rest[end..];
                    continue;
                }
                Some(quote) if current == quote => in_string = None,
                Some(_) => {}
                None if current == '#' => in_comment = true,
                None if current == '"' || current == '\'' => {
                    let delimiter = if current == '"' { "\"\"\"" } else { "'''" };
                    if let Some(body) = rest.strip_prefix(delimiter) {
                        rest = skip_toml_multiline_body(body, current);
                        continue;
                    }
                    in_string = Some(current);
                }
                None => {}
            }
        }
        output.push(current);
        rest = &rest[current.len_utf8()..];
    }
    output
}

/// What follows a multi-line string, given its text after the opening quotes.
/// Empty when the string is never closed.
fn skip_toml_multiline_body(body: &str, quote: char) -> &str {
    let mut quotes = 0;
    let mut escaped = false;
    for (index, current) in body.char_indices() {
        if escaped {
            escaped = false;
            quotes = 0;
            continue;
        }
        if current == quote {
            quotes += 1;
            continue;
        }
        // Up to two quotes may directly precede the closing three.
        if quotes >= 3 {
            return &body[index..];
        }
        quotes = 0;
        escaped = quote == '"' && current == '\\';
    }
    ""
}

/// `modId` of every `[[mods]]` table. `modId` keys inside `[[dependencies.*]]`
/// name required mods, not this jar, and are ignored.
pub(super) fn mods_toml_mod_ids(content: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut in_mods_table = false;
    for raw_line in strip_toml_multiline_strings(content).lines() {
        let line = raw_line.trim();
        if line.starts_with('[') {
            let header: String = line
                .split('#')
                .next()
                .unwrap_or("")
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect();
            in_mods_table = header == "[[mods]]";
            continue;
        }
        if !in_mods_table {
            continue;
        }
        let Some(rest) = line.strip_prefix("modId") else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(quote) = rest.chars().next().filter(|c| *c == '"' || *c == '\'') else {
            continue;
        };
        if let Some(end) = rest[1..].find(quote) {
            ids.push(rest[1..1 + end].to_string());
        }
    }
    ids
}
