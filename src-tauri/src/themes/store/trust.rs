use super::ThemeStore;
use crate::themes::ThemeStoreError;
use serde::{Deserialize, Deserializer};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredTrustedPackages {
    Current(BTreeMap<String, BTreeSet<String>>),
    Legacy(BTreeMap<String, String>),
}

pub(super) fn deserialize_trusted_packages<'de, D>(
    deserializer: D,
) -> Result<BTreeMap<String, BTreeSet<String>>, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(match StoredTrustedPackages::deserialize(deserializer)? {
        StoredTrustedPackages::Current(packages) => packages,
        StoredTrustedPackages::Legacy(packages) => packages
            .into_iter()
            .map(|(theme_id, version)| (theme_id, BTreeSet::from([version])))
            .collect(),
    })
}

impl ThemeStore {
    pub fn is_trusted(&self, theme_id: &str, version: &str) -> bool {
        self.state
            .trusted_packages
            .get(theme_id)
            .is_some_and(|trusted_versions| trusted_versions.contains(version))
    }

    pub fn set_trusted(
        &mut self,
        theme_id: &str,
        version: &str,
        trusted: bool,
    ) -> Result<(), ThemeStoreError> {
        if trusted
            && !self.state.packages.iter().any(|package| {
                package.manifest.id == theme_id && package.manifest.version == version
            })
        {
            return Err(ThemeStoreError::new(
                "THEME_NOT_FOUND",
                format!("Theme is not installed: {theme_id} {version}"),
            ));
        }
        if trusted {
            self.state
                .trusted_packages
                .entry(theme_id.into())
                .or_default()
                .insert(version.into());
        } else {
            let remove_trust_entry =
                self.state
                    .trusted_packages
                    .get_mut(theme_id)
                    .is_some_and(|trusted_versions| {
                        trusted_versions.remove(version);
                        trusted_versions.is_empty()
                    });
            if remove_trust_entry {
                self.state.trusted_packages.remove(theme_id);
            }
        }
        self.save()
    }
}
