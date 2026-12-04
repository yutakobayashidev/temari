//! Handing a folder over and scanning its top level (ADR 0001).

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

use crate::classify::ItemFacts;
use crate::identity::{self, FileId, Stamp, fingerprint};
use crate::store::{MoveState, RebuiltRecords, Store, WorkspaceRecord};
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
    /// Path relative to the Workspace: a name directly under it, or for an
    /// Item in the Library, a path inside a Destination.
    pub name: String,
    pub file: FileId,
    pub stamp: Stamp,
    pub is_dir: bool,
    pub state: State,
}

impl ScannedItem {
    /// The Item's own name, without the folders it is in.
    pub fn file_name(&self) -> &str {
        self.name.rsplit('/').next().unwrap_or(&self.name)
    }

    pub fn facts(&self) -> ItemFacts {
        let name = self.file_name();
        let extension = if self.is_dir {
            String::new()
        } else {
            Path::new(name)
                .extension()
                .map(|e| e.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        };
        ItemFacts {
            name: name.to_string(),
            extension,
            size: self.stamp.size,
            modified: time::date(self.stamp.mtime_ns.div_euclid(1_000_000_000)),
            excerpt: None,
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
    if find(store, &path, id)?.is_some() {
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
    let ws = store.add_workspace(&path, id, identity::volume_of(&path), LIBRARY, now)?;
    store.add_baseline(ws, &baseline)?;
    open(store, &path)
}

/// Opens the Workspace at `path`, following it if it was moved within its file system.
pub fn open(store: &Store, path: &Path) -> Result<WorkspaceRecord> {
    let path = path
        .canonicalize()
        .with_context(|| format!("cannot open {}", path.display()))?;
    let id = FileId::of(&fs::metadata(&path)?);
    let mut ws = find(store, &path, id)?.with_context(|| {
        format!(
            "{} is not a Workspace; run `temari init` to hand it over, or, if it was \
             copied or moved from another disk, `temari reconnect {} --from <old path>`",
            path.display(),
            path.display()
        )
    })?;
    if ws.path != path {
        store.update_workspace_path(ws.id, &path)?;
        ws.path = path;
    }
    Ok(ws)
}

/// The Workspace whose folder is at `path` with the identity `id`.
///
/// A device number is not stable: btrfs, LVM, and network file systems may
/// give the same file system another one after a restart. So if no Workspace
/// has this identity, one recorded with the same inode number on the same
/// file system (by [`identity::volume_of`]) is this folder under a new device
/// number, and its records are renumbered to match (ADR 0004). It is not, if
/// the folder it was recorded at still has the recorded identity; that is a
/// second mount or a clone of the file system.
fn find(store: &Store, path: &Path, id: FileId) -> Result<Option<WorkspaceRecord>> {
    let volume = identity::volume_of(path);
    if let Some(mut ws) = store.workspace_by_id(id)? {
        if let (None, Some(v)) = (ws.volume, volume) {
            store.set_workspace_volume(ws.id, v)?;
            ws.volume = Some(v);
        }
        return Ok(Some(ws));
    }
    let Some(volume) = volume else {
        return Ok(None);
    };
    let mut recorded = store.workspaces_on_volume(volume, id.ino)?;
    if recorded.len() != 1 {
        return Ok(None);
    }
    let ws = recorded.remove(0);
    let still_there = fs::metadata(&ws.path)
        .map(|m| FileId::of(&m) == ws.id_on_disk)
        .unwrap_or(false);
    if still_there {
        return Ok(None);
    }
    store.renumber_device(ws.id, ws.id_on_disk.dev, id.dev)?;
    store.workspace_by_id(id)
}

/// A reconnection checked and ready to confirm: an existing Workspace's
/// records and the folder they will be attached to (ADR 0008).
#[derive(Debug)]
pub struct Reconnection {
    /// The Workspace as it is recorded now, at its old path.
    pub ws: WorkspaceRecord,
    /// The folder to attach the records to.
    pub path: PathBuf,
    pub runs: usize,
    /// Moves recorded as done and not undone.
    pub moves_in_effect: usize,
    pub exclusions: usize,
    /// Exclusions found by name in the new folder; the rest are dropped.
    pub exclusions_carried: usize,
    /// The old folder still exists with its recorded identity, as after a copy.
    pub old_folder_remains: bool,
    id: FileId,
    carried: Vec<FileId>,
}

/// Finds the Workspace recorded at `from` and checks that `path` can take
/// over its records. Nothing changes until [`reconnect`] is called.
///
/// When more than one Workspace was recorded at `from`, `candidate` picks one
/// by its number among them, counted from 1 in the order they were handed
/// over. Without it, the call fails and lists the candidates (ADR 0008).
pub fn prepare_reconnect(
    store: &Store,
    path: &Path,
    from: &Path,
    candidate: Option<usize>,
) -> Result<Reconnection> {
    let path = path
        .canonicalize()
        .with_context(|| format!("cannot open {}", path.display()))?;
    let meta = fs::metadata(&path)?;
    if !meta.is_dir() {
        bail!("{} is not a folder", path.display());
    }
    let id = FileId::of(&meta);
    if let Some(other) = find(store, &path, id)? {
        bail!(
            "{} is already a Workspace (recorded at {})",
            path.display(),
            other.path.display()
        );
    }
    let from = from
        .canonicalize()
        .or_else(|_| std::path::absolute(from))
        .with_context(|| format!("cannot resolve {}", from.display()))?;
    let ws = choose_recorded(store, &from, candidate)?;
    let old_folder_remains = fs::metadata(&ws.path)
        .map(|m| FileId::of(&m) == ws.id_on_disk)
        .unwrap_or(false);
    let carried = if old_folder_remains {
        carry_exclusions(store, &ws, &path)?
    } else {
        Vec::new()
    };
    let runs = store.runs(ws.id)?;
    let mut moves_in_effect = 0;
    let mut moves_into_library = 0;
    for r in &runs {
        for m in store.moves_of_run(r.id)? {
            match m.state {
                MoveState::Done => {
                    moves_in_effect += 1;
                    moves_into_library += 1;
                }
                MoveState::Intended => moves_into_library += 1,
                _ => {}
            }
        }
    }
    // The Library is made by the first move, so a folder without one cannot
    // hold Items the Workspace moved; it is most likely the wrong folder.
    let has_library = fs::symlink_metadata(path.join(&ws.library))
        .map(|m| m.is_dir())
        .unwrap_or(false);
    if moves_into_library > 0 && !has_library {
        bail!(
            "{} has no {:?}, but {} Items were moved into the Library of the Workspace \
             recorded at {}; check that {} is a copy of that Workspace or the folder it was \
             moved to",
            path.display(),
            ws.library,
            moves_into_library,
            ws.path.display(),
            path.display()
        );
    }
    Ok(Reconnection {
        runs: runs.len(),
        moves_in_effect,
        exclusions: store.exclusions(ws.id)?.len(),
        exclusions_carried: carried.len(),
        old_folder_remains,
        ws,
        path,
        id,
        carried,
    })
}

/// Picks the Workspace recorded at `from`: the only one, or the `candidate`-th
/// when there are several.
fn choose_recorded(
    store: &Store,
    from: &Path,
    candidate: Option<usize>,
) -> Result<WorkspaceRecord> {
    let mut recorded = store.workspaces_by_path(from)?;
    if recorded.is_empty() {
        bail!(
            "no Workspace was recorded at {}; give the path the Workspace had before it was copied or moved",
            from.display()
        );
    }
    let n = recorded.len();
    match candidate {
        Some(k) if (1..=n).contains(&k) => Ok(recorded.swap_remove(k - 1)),
        None if n == 1 => Ok(recorded.swap_remove(0)),
        _ => {
            let mut msg = if n == 1 {
                format!("only one Workspace was recorded at {}:", from.display())
            } else if candidate.is_some() {
                format!(
                    "{n} Workspaces were recorded at {}; choose one of them by its number with --candidate:",
                    from.display()
                )
            } else {
                format!(
                    "{n} Workspaces were recorded at {}; choose the one to reconnect with --candidate <number>:",
                    from.display()
                )
            };
            for (k, ws) in recorded.iter().enumerate() {
                msg.push_str(&format!(
                    "\n  {}. {}",
                    k + 1,
                    describe_candidate(store, ws)?
                ));
            }
            bail!(msg)
        }
    }
}

/// What tells one candidate from another: when it was handed over, its Runs,
/// and whether the folder now at its recorded path is still this Workspace.
fn describe_candidate(store: &Store, ws: &WorkspaceRecord) -> Result<String> {
    let runs = store.runs(ws.id)?;
    let mut s = format!("handed over {}, ", time::date_time(ws.handed_over_at));
    match runs.last() {
        None => s.push_str("no Runs"),
        Some(last) => s.push_str(&format!(
            "{} Run{}, last on {}",
            runs.len(),
            if runs.len() == 1 { "" } else { "s" },
            time::date_time(last.started_at)
        )),
    }
    let structure = store.structure(ws.id)?;
    if !structure.destinations.is_empty() {
        let names: Vec<&str> = structure
            .destinations
            .iter()
            .map(|d| d.name.as_str())
            .collect();
        s.push_str(&format!(", Destinations: {}", names.join(", ")));
    }
    let here = fs::metadata(&ws.path)
        .map(|m| FileId::of(&m) == ws.id_on_disk)
        .unwrap_or(false);
    if here {
        s.push_str("; the folder at this path now is this Workspace");
    }
    Ok(s)
}

/// Attaches the Workspace's records to the new folder (ADR 0008). Structure,
/// Runs, and moves are kept. Records of the old identity that could match
/// unrelated Items are rebuilt: every folder now directly under the Workspace
/// becomes a Pre-existing Folder, every loose file waits again as if it had
/// just appeared, and Runs from before cannot be undone.
pub fn reconnect(store: &mut Store, r: Reconnection) -> Result<WorkspaceRecord> {
    let _lock = store.lock(&r.ws)?;
    if r.old_folder_remains {
        // Settle interrupted moves against the folder they happened in.
        crate::run::recover_locked(store, &r.ws)?;
    }
    let mut folders = Vec::new();
    for (name, meta) in top_level(&r.path)? {
        if meta.is_dir() && name != r.ws.library {
            folders.push(FileId::of(&meta));
        }
    }
    // Destination folders are found by name in the new Library. One that is
    // not there keeps a lost identity, so its Destination is in Structure
    // Drift instead of getting a new folder under the old name.
    let library = r.path.join(&r.ws.library);
    let destination_folders: Vec<(String, Option<FileId>)> = store
        .destination_folders(r.ws.id)?
        .into_iter()
        .map(|(name, _)| {
            let id = fs::symlink_metadata(library.join(&name))
                .ok()
                .filter(|m| m.is_dir())
                .map(|m| FileId::of(&m));
            (name, id)
        })
        .collect();
    store.reconnect(
        &r.ws,
        &r.path,
        r.id,
        &RebuiltRecords {
            folders: &folders,
            exclusions: &r.carried,
            destination_folders: &destination_folders,
        },
        now_secs(),
    )?;
    open(store, &r.path)
}

/// Translates Exclusions by name: an Item excluded in the old folder is
/// excluded in the new one if an entry of the same name is there.
fn carry_exclusions(store: &Store, ws: &WorkspaceRecord, path: &Path) -> Result<Vec<FileId>> {
    let excluded = store.exclusions(ws.id)?;
    let new_entries = top_level(path)?;
    let mut carried = Vec::new();
    for (name, meta) in top_level(&ws.path)? {
        if !excluded.contains(&FileId::of(&meta)) {
            continue;
        }
        if let Some((_, m)) = new_entries.iter().find(|(n, _)| *n == name) {
            carried.push(FileId::of(m));
        }
    }
    Ok(carried)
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

/// Allows or forbids Content Reading in the Workspace (ADR 0010). Returns
/// whether the setting changed.
pub fn set_content_reading(store: &Store, ws: &WorkspaceRecord, enabled: bool) -> Result<bool> {
    store.set_content_reading(ws.id, enabled, now_secs())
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
/// the same object, or an exact copy of what was moved (ADR 0003, ADR 0004,
/// ADR 0008).
fn is_moved_back(store: &Store, ws: &WorkspaceRecord, name: &str, file: FileId) -> Result<bool> {
    let moves = store.done_moves_from(ws.id, name)?;
    if moves.is_empty() {
        return Ok(false);
    }
    // Identities recorded before a reconnection belong to the old folder and
    // may now name unrelated Items; only their fingerprints still count.
    let reconnected_after = store.reconnected_after_run(ws.id)?.unwrap_or(0);
    if moves
        .iter()
        .any(|m| m.run_id > reconnected_after && m.file == file)
    {
        return Ok(true);
    }
    let fp = fingerprint(&ws.path.join(name))?;
    Ok(moves.iter().any(|m| m.fingerprint == Some(fp)))
}

/// Entries directly in `path` that Temari may treat as Items: not hidden,
/// not symbolic links, and named in UTF-8.
pub(crate) fn top_level(path: &Path) -> Result<Vec<(String, fs::Metadata)>> {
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
