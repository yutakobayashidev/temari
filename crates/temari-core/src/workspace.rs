//! Handing a folder over and scanning its top level (ADR 0001).

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::classify::ItemFacts;
use crate::identity::{FileId, Stamp, fingerprint};
use crate::store::{Store, WorkspaceRecord};
use crate::time::{self, now_secs};

/// Name of the Library folder created inside each Workspace.
pub const LIBRARY: &str = "Temari Library";

/// How long an Item must be known and unchanged before it becomes eligible.
#[derive(Clone, Copy, Debug)]
pub struct Readiness {
    /// Seconds an Item that appeared after handover must have been seen.
    pub wait_secs: i64,
    /// Seconds an Item must have gone without modification.
    pub stable_secs: i64,
}

impl Default for Readiness {
    fn default() -> Self {
        Self {
            wait_secs: 24 * 3600,
            stable_secs: 10 * 60,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Waiting,
    Eligible,
    MovedBack,
    /// The user excluded this Item; Temari never organizes it.
    Excluded,
}

#[derive(Clone, Debug)]
pub struct ScannedItem {
    /// Name directly under the Workspace.
    pub name: String,
    pub file: FileId,
    pub stamp: Stamp,
    pub is_dir: bool,
    pub state: State,
}

impl ScannedItem {
    pub fn facts(&self) -> ItemFacts {
        let extension = if self.is_dir {
            String::new()
        } else {
            Path::new(&self.name)
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        };
        ItemFacts {
            name: self.name.clone(),
            extension,
            size: self.stamp.size,
            modified: time::date(self.stamp.mtime_ns.div_euclid(1_000_000_000)),
        }
    }
}

/// Hands a folder over to Temari, recording what was already there.
pub fn hand_over(store: &mut Store, path: &Path) -> Result<WorkspaceRecord> {
    let path = path
        .canonicalize()
        .with_context(|| format!("cannot open {}", path.display()))?;
    let meta = fs::metadata(&path)?;
    if !meta.is_dir() {
        bail!("{} is not a folder", path.display());
    }
    let id = FileId::of(&meta);
    if store.workspace_by_id(id)?.is_some() {
        bail!("{} is already a Workspace", path.display());
    }
    if path.join(LIBRARY).exists() {
        bail!(
            "{} already contains {LIBRARY:?}; rename it before handing the folder over",
            path.display()
        );
    }
    let mut baseline = Vec::new();
    for (_, meta) in top_level(&path)? {
        baseline.push((FileId::of(&meta), meta.is_dir()));
    }
    let now = now_secs();
    let ws = store.add_workspace(&path, id, LIBRARY, now)?;
    store.add_baseline(ws, &baseline)?;
    open(store, &path)
}

/// Opens the Workspace at `path`, following it if it was moved within its file system.
pub fn open(store: &Store, path: &Path) -> Result<WorkspaceRecord> {
    let path = path
        .canonicalize()
        .with_context(|| format!("cannot open {}", path.display()))?;
    let id = FileId::of(&fs::metadata(&path)?);
    let mut ws = store.workspace_by_id(id)?.with_context(|| {
        format!(
            "{} is not a Workspace; run `temari init` first",
            path.display()
        )
    })?;
    if ws.path != path {
        store.update_workspace_path(ws.id, &path)?;
        ws.path = path;
    }
    Ok(ws)
}

/// Lists Items directly under the Workspace. Pre-existing Folders, the
/// Library, Destination folders moved out of it, hidden entries, and
/// symbolic links are left out.
pub fn scan(store: &Store, ws: &WorkspaceRecord, readiness: Readiness) -> Result<Vec<ScannedItem>> {
    let now = now_secs();
    let mut items = Vec::new();
    for (name, meta) in top_level(&ws.path)? {
        if name == ws.library {
            continue;
        }
        let file = FileId::of(&meta);
        let stamp = Stamp::of(&meta);
        let baseline = store.baseline_kind(ws.id, file)?;
        if baseline == Some(true) {
            continue;
        }
        // A Destination folder moved out of the Library is Structure Drift,
        // not an Item to organize.
        if store.destination_of_folder(ws.id, file)?.is_some() {
            continue;
        }
        let first_seen = store.first_seen(ws.id, file, now)?;
        let stable = now - stamp.mtime_ns.div_euclid(1_000_000_000) >= readiness.stable_secs;
        let known = baseline == Some(false) || now - first_seen >= readiness.wait_secs;
        let state = if store.is_excluded(ws.id, file)? {
            State::Excluded
        } else if is_moved_back(store, ws, &name, file)? {
            State::MovedBack
        } else if stable && known {
            State::Eligible
        } else {
            State::Waiting
        };
        items.push(ScannedItem {
            name,
            file,
            stamp,
            is_dir: meta.is_dir(),
            state,
        });
    }
    items.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(items)
}

/// Adds an Exclusion for the Item called `name` directly under the Workspace.
/// The Exclusion follows the Item's identity, so it survives renames within
/// the Workspace (ADR 0004). Returns `false` if it was already excluded.
pub fn exclude(store: &Store, ws: &WorkspaceRecord, name: &str) -> Result<bool> {
    let file = item_named(store, ws, name)?;
    store.close_question(ws.id, file, "the Item was excluded", now_secs())?;
    store.add_exclusion(ws.id, file)
}

/// Removes the Exclusion for the Item called `name` directly under the Workspace.
pub fn include(store: &Store, ws: &WorkspaceRecord, name: &str) -> Result<()> {
    let file = item_named(store, ws, name)?;
    if !store.remove_exclusion(ws.id, file)? {
        bail!("{name:?} is not excluded");
    }
    Ok(())
}

/// Resolves `name` to an Item that `scan` would report.
fn item_named(store: &Store, ws: &WorkspaceRecord, name: &str) -> Result<FileId> {
    if name == ws.library {
        bail!("{name:?} is the Library");
    }
    let meta = top_level(&ws.path)?
        .into_iter()
        .find_map(|(n, meta)| (n == name).then_some(meta))
        .with_context(|| format!("{name:?} is not an Item directly under the Workspace"))?;
    let file = FileId::of(&meta);
    if store.baseline_kind(ws.id, file)? == Some(true) {
        bail!("{name:?} is a Pre-existing Folder, which Temari never organizes");
    }
    Ok(file)
}

/// An Item at a place Temari once moved something from is moved back if it is
/// the same object, or an exact copy of what was moved (ADR 0003, ADR 0004).
fn is_moved_back(store: &Store, ws: &WorkspaceRecord, name: &str, file: FileId) -> Result<bool> {
    let moves = store.done_moves_from(ws.id, name)?;
    if moves.is_empty() {
        return Ok(false);
    }
    if moves.iter().any(|m| m.file == file) {
        return Ok(true);
    }
    let fp = fingerprint(&ws.path.join(name))?;
    Ok(moves.iter().any(|m| m.fingerprint == Some(fp)))
}

fn top_level(path: &PathBuf) -> Result<Vec<(String, fs::Metadata)>> {
    let mut out = Vec::new();
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue; // Names that are not UTF-8 are left alone.
        };
        if name.starts_with('.') {
            continue;
        }
        let meta = fs::symlink_metadata(entry.path())?;
        if meta.file_type().is_symlink() || !(meta.is_file() || meta.is_dir()) {
            continue;
        }
        out.push((name, meta));
    }
    Ok(out)
}
