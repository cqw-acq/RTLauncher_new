use super::{store_io, ThemeStore, ThemeStoreState, REGISTRY_FILE};
use crate::themes::ThemeStoreError;
use std::fs;
use std::path::PathBuf;

impl ThemeStore {
    pub fn open(root: impl Into<PathBuf>) -> Result<Self, ThemeStoreError> {
        let root = root.into();
        fs::create_dir_all(root.join("packages")).map_err(store_io)?;
        fs::create_dir_all(root.join(".staging")).map_err(store_io)?;
        let registry_path = root.join(REGISTRY_FILE);
        let registry_backup = root.join("registry.json.bak");
        if !registry_path.exists() && registry_backup.exists() {
            fs::rename(&registry_backup, &registry_path).map_err(store_io)?;
        }
        let state = if registry_path.exists() {
            let content = fs::read(&registry_path).map_err(store_io)?;
            serde_json::from_slice(&content).map_err(|error| {
                ThemeStoreError::new(
                    "THEME_STORE_INVALID",
                    format!("Cannot parse Theme registry: {error}"),
                )
            })?
        } else {
            ThemeStoreState::default()
        };
        let mut store = Self { root, state };
        if store.state.pending_theme_id.is_some() {
            store.state.active_theme_id = store.state.last_healthy_theme_id.clone();
            store.state.pending_theme_id = None;
        }
        store.save()?;
        Ok(store)
    }

    pub(super) fn save(&self) -> Result<(), ThemeStoreError> {
        let content = serde_json::to_vec_pretty(&self.state).map_err(|error| {
            ThemeStoreError::new(
                "THEME_STORE_INVALID",
                format!("Cannot serialize Theme registry: {error}"),
            )
        })?;
        let temporary = self.root.join("registry.json.tmp");
        let registry = self.root.join(REGISTRY_FILE);
        let backup = self.root.join("registry.json.bak");
        fs::write(&temporary, content).map_err(store_io)?;
        if registry.exists() {
            if backup.exists() {
                fs::remove_file(&backup).map_err(store_io)?;
            }
            fs::rename(&registry, &backup).map_err(store_io)?;
        }
        if let Err(error) = fs::rename(&temporary, &registry) {
            if backup.exists() {
                let _ = fs::rename(&backup, &registry);
            }
            return Err(store_io(error));
        }
        if backup.exists() {
            fs::remove_file(backup).map_err(store_io)?;
        }
        Ok(())
    }
}
