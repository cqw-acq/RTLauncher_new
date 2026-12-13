use serde::{Deserialize, Serialize};

pub const THEME_SCHEMA_VERSION: &str = "1.0";

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeManifest {
    pub schema_version: String,
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: Option<String>,
    pub author: ThemeAuthor,
    pub license: Option<String>,
    pub homepage: Option<String>,
    pub icon: Option<String>,
    #[serde(default)]
    pub previews: Vec<String>,
    pub engines: ThemeEngines,
    pub entry: ThemeEntry,
    pub supports: ThemeSupports,
    pub contributes: Option<serde_json::Value>,
    #[serde(default)]
    pub disclosures: Vec<String>,
    pub permissions: Option<ThemePermissions>,
    pub integrity: Option<ThemeIntegrity>,
    pub extensions: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ThemeAuthor {
    pub name: String,
    pub url: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemePermissions {
    #[serde(default)]
    pub unsafe_commands: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeEngines {
    pub rtlauncher: String,
    pub theme_api: String,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ThemeEntry {
    pub script: String,
    pub style: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThemeSupports {
    pub color_schemes: Vec<String>,
    #[serde(default)]
    pub locales: Vec<String>,
    #[serde(default)]
    pub user_overrides: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ThemeIntegrity {
    pub algorithm: String,
    pub files: std::collections::HashMap<String, String>,
}
