//! Multi-workspace registry (Hippocodex v1 pattern): a data root holds
//! `workspaces.json` plus one library per workspace. The default workspace
//! lives under `<root>/workspaces/default`; older flat libraries are migrated
//! there when the registry is loaded. Each workspace is a separate library.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::store::{Store, StoreError};

/// Default data root: `$HIPPO_WORKSPACE`, else a legacy `./.hippo-workspace`
/// dev directory if one already exists, else
/// `$XDG_DATA_HOME/hippocodex` or `~/.local/share/hippocodex`. The default
/// workspace library lives under `workspaces/default` within this root.
/// (Distinct from v1's Tauri `app.hippocodex.desktop` data dir.)
pub fn data_root() -> PathBuf {
    if let Ok(w) = std::env::var("HIPPO_WORKSPACE")
        && !w.is_empty()
    {
        return PathBuf::from(w);
    }
    let legacy = PathBuf::from(".hippo-workspace");
    if legacy.exists() {
        return legacy;
    }
    data_root_with(
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
}

fn data_root_with(xdg_data_home: Option<PathBuf>, home: Option<PathBuf>) -> PathBuf {
    if let Some(x) = xdg_data_home.filter(|p| p.is_absolute()) {
        return x.join("hippocodex");
    }
    if let Some(h) = home {
        return h.join(".local").join("share").join("hippocodex");
    }
    PathBuf::from(".hippo-workspace")
}

/// Cache dir (`$XDG_CACHE_HOME/hippocodex` or `~/.cache/hippocodex`).
/// Reserved for a future on-disk page cache; currently unused.
pub fn cache_dir() -> PathBuf {
    if let Ok(c) = std::env::var("HIPPO_CACHE_DIR")
        && !c.is_empty()
    {
        return PathBuf::from(c);
    }
    if let Some(x) = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    {
        return x.join("hippocodex");
    }
    if let Some(h) = std::env::var_os("HOME").map(PathBuf::from) {
        return h.join(".cache").join("hippocodex");
    }
    PathBuf::from(".hippocodex-cache")
}

pub const DEFAULT_WORKSPACE_ID: &str = "default";
pub const DEFAULT_WORKSPACE_NAME: &str = "Personal";
const DEFAULT_WORKSPACE_PATH: &str = "workspaces/default";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceInfo {
    pub id: String,
    pub name: String,
    pub is_default: bool,
    /// Path relative to the data root.
    pub path: String,
    #[serde(skip)]
    pub dir: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct Persisted {
    workspaces: Vec<PersistedWs>,
    active_id: String,
}

#[derive(Serialize, Deserialize)]
struct PersistedWs {
    id: String,
    name: String,
    is_default: bool,
    path: String,
}

pub struct WorkspaceRegistry {
    root: PathBuf,
    workspaces: Vec<WorkspaceInfo>,
    active_id: String,
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn slugify(name: &str) -> String {
    let mut slug = String::new();
    let mut pending_sep = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            if pending_sep && !slug.is_empty() {
                slug.push('-');
            }
            pending_sep = false;
            slug.push(ch.to_ascii_lowercase());
        } else {
            pending_sep = true;
        }
    }
    let slug = slug.trim_matches('-');
    let slug = if slug.is_empty() { "workspace" } else { slug };
    slug.chars().take(48).collect()
}

fn normalize_name(name: &str) -> String {
    let cleaned = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let cleaned = if cleaned.is_empty() {
        "Untitled workspace".to_string()
    } else {
        cleaned
    };
    cleaned.chars().take(40).collect()
}

impl WorkspaceRegistry {
    /// Load (or initialise) the registry at `root`, migrating a legacy flat
    /// default workspace and adopting orphan `workspaces/<id>` directories.
    pub fn load(root: &Path) -> Result<Self, StoreError> {
        fs::create_dir_all(root)?;
        let file = root.join("workspaces.json");
        let mut workspaces: Vec<WorkspaceInfo> = Vec::new();
        let mut active_id: Option<String> = None;
        if file.is_file() {
            let text = fs::read_to_string(&file)?;
            let persisted: Persisted =
                serde_json::from_str(&text).map_err(|e| StoreError::InvalidBody(e.to_string()))?;
            let mut seen = HashSet::new();
            for w in persisted.workspaces {
                if valid_id(&w.id) && seen.insert(w.id.clone()) {
                    let path = if w.is_default && w.path == "." {
                        migrate_flat_default(root)?;
                        DEFAULT_WORKSPACE_PATH.to_owned()
                    } else {
                        w.path
                    };
                    workspaces.push(WorkspaceInfo {
                        dir: root.join(&path),
                        id: w.id,
                        name: normalize_name(&w.name),
                        is_default: w.is_default,
                        path,
                    });
                }
            }
            active_id = Some(persisted.active_id);
        }
        if workspaces.is_empty() {
            migrate_flat_default(root)?;
            workspaces.push(WorkspaceInfo {
                id: DEFAULT_WORKSPACE_ID.into(),
                name: DEFAULT_WORKSPACE_NAME.into(),
                is_default: true,
                path: DEFAULT_WORKSPACE_PATH.into(),
                dir: root.join(DEFAULT_WORKSPACE_PATH),
            });
        }
        if !workspaces.iter().any(|w| w.is_default) {
            workspaces[0].is_default = true;
        }
        // Adopt orphan workspace directories not in the registry.
        let known: HashSet<String> = workspaces.iter().map(|w| w.id.clone()).collect();
        let ws_root = root.join("workspaces");
        if ws_root.is_dir()
            && let Ok(entries) = fs::read_dir(&ws_root)
        {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if valid_id(&name)
                    && !known.contains(&name)
                    && entry.path().join("hippo.db").is_file()
                {
                    workspaces.push(WorkspaceInfo {
                        id: name.clone(),
                        name: name.clone(),
                        is_default: false,
                        path: format!("workspaces/{name}"),
                        dir: entry.path(),
                    });
                }
            }
        }
        let active_id = active_id
            .filter(|id| workspaces.iter().any(|w| &w.id == id))
            .unwrap_or_else(|| {
                workspaces
                    .iter()
                    .find(|w| w.is_default)
                    .map(|w| w.id.clone())
                    .unwrap_or_else(|| workspaces[0].id.clone())
            });
        let registry = Self {
            root: root.to_path_buf(),
            workspaces,
            active_id,
        };
        registry.save()?;
        Ok(registry)
    }

    fn save(&self) -> Result<(), StoreError> {
        let persisted = Persisted {
            workspaces: self
                .workspaces
                .iter()
                .map(|w| PersistedWs {
                    id: w.id.clone(),
                    name: w.name.clone(),
                    is_default: w.is_default,
                    path: w.path.clone(),
                })
                .collect(),
            active_id: self.active_id.clone(),
        };
        let text = serde_json::to_string_pretty(&persisted)?;
        fs::write(self.root.join("workspaces.json"), text)?;
        Ok(())
    }

    pub fn list(&self) -> &[WorkspaceInfo] {
        &self.workspaces
    }

    pub fn active_id(&self) -> &str {
        &self.active_id
    }

    pub fn active(&self) -> &WorkspaceInfo {
        self.workspaces
            .iter()
            .find(|w| w.id == self.active_id)
            .unwrap_or(&self.workspaces[0])
    }

    pub fn get(&self, id: &str) -> Option<&WorkspaceInfo> {
        self.workspaces.iter().find(|w| w.id == id)
    }

    /// Create a new workspace (initialising its store), without switching.
    pub fn create(&mut self, name: &str) -> Result<WorkspaceInfo, StoreError> {
        let name = normalize_name(name);
        let base = slugify(&name);
        let mut id = base.clone();
        let mut n = 2;
        while self.workspaces.iter().any(|w| w.id == id) {
            id = format!("{base}-{n}");
            n += 1;
        }
        let path = format!("workspaces/{id}");
        let dir = self.root.join(&path);
        fs::create_dir_all(&dir)?;
        // Initialise schema eagerly so the workspace is usable immediately.
        drop(Store::open(&dir)?);
        let info = WorkspaceInfo {
            id: id.clone(),
            name,
            is_default: false,
            path,
            dir,
        };
        self.workspaces.push(info.clone());
        self.save()?;
        Ok(info)
    }

    pub fn switch(&mut self, id: &str) -> Result<WorkspaceInfo, StoreError> {
        let info = self
            .get(id)
            .cloned()
            .ok_or_else(|| StoreError::WorkspaceNotFound(id.to_string()))?;
        self.active_id = id.to_string();
        self.save()?;
        Ok(info)
    }

    pub fn open_active_store(&self) -> Result<Store, StoreError> {
        Store::open(&self.active().dir)
    }

    pub fn open_store(&self, id: &str) -> Result<Store, StoreError> {
        let info = self
            .get(id)
            .ok_or_else(|| StoreError::WorkspaceNotFound(id.to_string()))?;
        Store::open(&info.dir)
    }
}

fn migrate_flat_default(root: &Path) -> Result<(), StoreError> {
    let target = root.join(DEFAULT_WORKSPACE_PATH);
    let entries = [
        "blobs",
        "hippo.db-journal",
        "hippo.db-wal",
        "hippo.db-shm",
        "hippo.db",
    ];
    let sources: Vec<_> = entries
        .iter()
        .map(|name| (root.join(name), target.join(name)))
        .filter(|(source, _)| source.exists())
        .collect();
    if sources.is_empty() {
        return Ok(());
    }

    fs::create_dir_all(&target)?;
    for (_, destination) in &sources {
        if destination.exists() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!(
                    "cannot migrate legacy workspace: {} already exists",
                    destination.display()
                ),
            )
            .into());
        }
    }

    let mut moved = Vec::new();
    for (source, destination) in sources {
        if let Err(error) = fs::rename(&source, &destination) {
            let rollback_errors: Vec<_> = moved
                .iter()
                .rev()
                .filter_map(|(source, destination)| {
                    fs::rename(destination, source)
                        .err()
                        .map(|error| error.to_string())
                })
                .collect();
            if !rollback_errors.is_empty() {
                return Err(std::io::Error::other(format!(
                    "workspace migration failed ({error}) and rollback failed: {}",
                    rollback_errors.join("; ")
                ))
                .into());
            }
            return Err(error.into());
        }
        moved.push((source, destination));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hippo-ws-test-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn data_root_resolution() {
        assert_eq!(
            data_root_with(Some(PathBuf::from("/xdg")), Some(PathBuf::from("/home/u"))),
            PathBuf::from("/xdg/hippocodex")
        );
        assert_eq!(
            data_root_with(None, Some(PathBuf::from("/home/u"))),
            PathBuf::from("/home/u/.local/share/hippocodex")
        );
        // Relative XDG values are ignored (spec: must be absolute).
        assert_eq!(
            data_root_with(Some(PathBuf::from("rel")), Some(PathBuf::from("/home/u"))),
            PathBuf::from("/home/u/.local/share/hippocodex")
        );
        assert_eq!(
            data_root_with(None, None),
            PathBuf::from(".hippo-workspace")
        );
    }

    #[test]
    fn fresh_root_has_default_personal() {
        let root = temp_root("fresh");
        let reg = WorkspaceRegistry::load(&root).unwrap();
        assert_eq!(reg.active().id, "default");
        assert_eq!(reg.active().name, "Personal");
        assert_eq!(reg.active().dir, root.join("workspaces/default"));
        drop(reg.open_active_store().unwrap());
        assert!(root.join("workspaces/default/hippo.db").is_file());
        assert!(!root.join("hippo.db").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn create_and_switch_persist() {
        let root = temp_root("create");
        let mut reg = WorkspaceRegistry::load(&root).unwrap();
        let created = reg.create("Research Papers").unwrap();
        assert_eq!(created.id, "research-papers");
        assert!(created.dir.join("hippo.db").is_file());

        let second = reg.create("Research Papers").unwrap();
        assert_eq!(second.id, "research-papers-2");

        reg.switch(&second.id).unwrap();
        let mut reloaded = WorkspaceRegistry::load(&root).unwrap();
        assert_eq!(reloaded.active_id(), "research-papers-2");
        assert_eq!(reloaded.list().len(), 3);
        assert!(matches!(
            reloaded.switch("nope"),
            Err(StoreError::WorkspaceNotFound(_))
        ));
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn legacy_flat_workspace_is_moved_into_default_directory() {
        let root = temp_root("legacy");
        {
            let mut store = Store::open(&root).unwrap();
            store
                .import_bytes(
                    b"legacy",
                    crate::store::ImportMeta {
                        display_name: "old.pdf".into(),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        let reg = WorkspaceRegistry::load(&root).unwrap();
        assert_eq!(reg.active().dir, root.join("workspaces/default"));
        assert!(!root.join("hippo.db").exists());
        assert!(reg.active().dir.join("blobs").is_dir());
        let store = reg.open_active_store().unwrap();
        assert_eq!(store.list_documents(false).unwrap().len(), 1);
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn persisted_flat_default_is_migrated_to_default_directory() {
        let root = temp_root("persisted-legacy");
        {
            let mut store = Store::open(&root).unwrap();
            store
                .import_bytes(
                    b"persisted-legacy",
                    crate::store::ImportMeta {
                        display_name: "old.pdf".into(),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        fs::write(
            root.join("workspaces.json"),
            r#"{"workspaces":[{"id":"default","name":"Personal","is_default":true,"path":"."}],"active_id":"default"}"#,
        )
        .unwrap();

        let registry = WorkspaceRegistry::load(&root).unwrap();
        assert_eq!(registry.active().path, DEFAULT_WORKSPACE_PATH);
        assert_eq!(
            registry
                .open_active_store()
                .unwrap()
                .list_documents(false)
                .unwrap()
                .len(),
            1
        );
        let _ = fs::remove_dir_all(&root);
    }
}
