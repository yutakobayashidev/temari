//! Structure Drift: Destination folders renamed, moved, or removed outside
//! Temari, and the Questions that let the user resolve them (ADR 0002).
//!
//! Temari remembers the identity of each Destination folder it uses (ADR
//! 0004). Before a Plan is made, every remembered folder is looked up under
//! its Destination's name in the Library. A folder that is not there is in
//! Structure Drift: nothing moves into that Destination, and one Question per
//! Destination asks the user how to resolve it.

use std::collections::HashSet;
use std::fs;
use std::path::Path;

use anyhow::Result;

use crate::identity::FileId;
use crate::store::{DriftAnswer, DriftQuestionRecord, Store, WorkspaceRecord};
use crate::time::now_secs;

/// Where a drifted Destination's folder went.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DriftKind {
    /// The folder is still directly under the Library, under another name.
    Renamed { to: String },
    /// The folder is now directly under the Workspace, outside the Library.
    MovedOut { to: String },
    /// The folder is not directly under the Library or the Workspace.
    Missing,
}

/// A Destination whose folder is not where the Structure says it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drift {
    pub destination: String,
    pub kind: DriftKind,
}

impl Drift {
    /// One line saying what happened, for the user.
    pub fn describe(&self) -> String {
        match &self.kind {
            DriftKind::Renamed { to } => format!("its folder was renamed to {to:?} outside Temari"),
            DriftKind::MovedOut { to } => {
                format!("its folder was moved out of the Library to {to:?} outside Temari")
            }
            DriftKind::Missing => "its folder was removed or moved away outside Temari".into(),
        }
    }
}

/// What happened when the user answered a Question about Structure Drift.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DriftOutcome {
    /// The Drift is resolved and the answer is kept.
    Resolved,
    /// Nothing changed and the Question stays open, for the given reason.
    NotResolved(String),
    /// The Drift is gone, so the Question was closed unanswered.
    Closed(String),
}

/// Compares the Structure with the Library on disk.
pub fn detect(store: &Store, ws: &WorkspaceRecord) -> Result<Vec<Drift>> {
    let structure = store.structure(ws.id)?;
    let library = ws.path.join(&ws.library);
    let mut lib_entries = None;
    let mut top_entries = None;
    let mut drifts = Vec::new();
    for (name, id) in store.destination_folders(ws.id)? {
        if structure.get(&name).is_none() || id.is_some() && folder_id(&library.join(&name)) == id {
            continue;
        }
        // An identity lost at reconnection cannot be searched for (ADR 0008).
        let Some(id) = id else {
            drifts.push(Drift {
                destination: name,
                kind: DriftKind::Missing,
            });
            continue;
        };
        let in_library = lib_entries.get_or_insert_with(|| folders(&library));
        let kind = if let Some(to) = find(in_library, id) {
            DriftKind::Renamed { to }
        } else if let Some(to) = find(top_entries.get_or_insert_with(|| folders(&ws.path)), id) {
            DriftKind::MovedOut { to }
        } else {
            DriftKind::Missing
        };
        drifts.push(Drift {
            destination: name,
            kind,
        });
    }
    // Structure order, so the Questions come in the order the user knows.
    drifts.sort_by_key(|d| {
        structure
            .destinations
            .iter()
            .position(|x| x.name == d.destination)
    });
    Ok(drifts)
}

/// Detects Structure Drift, opens a Question for each drifted Destination
/// that has none open, and closes Questions whose Drift is gone. Drift
/// withdraws the permission for Automatic Organization until a manual Run
/// finishes after it is gone (ADR 0002).
pub fn sync(store: &Store, ws: &WorkspaceRecord) -> Result<Vec<Drift>> {
    let drifts = detect(store, ws)?;
    if !drifts.is_empty() {
        let names: Vec<&str> = drifts.iter().map(|d| d.destination.as_str()).collect();
        store.withdraw_automatic(
            ws.id,
            &format!("Structure Drift in {}", names.join(", ")),
            true,
        )?;
    }
    let now = now_secs();
    for d in &drifts {
        store.open_drift_question(ws.id, &d.destination, now)?;
    }
    let drifted: HashSet<&str> = drifts.iter().map(|d| d.destination.as_str()).collect();
    let structure = store.structure(ws.id)?;
    for q in store.open_drift_questions(ws.id)? {
        if drifted.contains(q.destination.as_str()) {
            continue;
        }
        let reason = if structure.get(&q.destination).is_none() {
            "the Destination is no longer in the Structure"
        } else {
            "the Destination's folder is back under its name"
        };
        store.close_drift_question(ws.id, &q.destination, reason, now)?;
    }
    Ok(drifts)
}

/// Open Questions about Structure Drift with what happened, oldest first,
/// after syncing them with the disk.
pub fn open(store: &Store, ws: &WorkspaceRecord) -> Result<Vec<(DriftQuestionRecord, Drift)>> {
    let drifts = sync(store, ws)?;
    Ok(store
        .open_drift_questions(ws.id)?
        .into_iter()
        .filter_map(|q| {
            let d = drifts.iter().find(|d| d.destination == q.destination)?;
            Some((q, d.clone()))
        })
        .collect())
}

/// Why nothing may move into `destination` now, if nothing may.
pub(crate) fn blocked(
    store: &Store,
    ws: &WorkspaceRecord,
    destination: &str,
) -> Result<Option<String>> {
    let at = folder_id(&ws.path.join(&ws.library).join(destination));
    match store.destination_folder(ws.id, destination)? {
        Some(Some(id)) if at == Some(id) => Ok(None),
        Some(_) => Ok(Some(
            "the Destination's folder was renamed, moved, or removed outside Temari".into(),
        )),
        None => match at
            .map(|id| store.destination_of_folder(ws.id, id))
            .transpose()?
        {
            Some(Some(other)) => Ok(Some(format!(
                "the folder named after this Destination belongs to Destination {other:?}"
            ))),
            _ => Ok(None),
        },
    }
}

/// Remembers the folder now holding `destination`, unless one is already
/// remembered. Called after Temari made or used the folder.
pub(crate) fn remember(store: &Store, ws: &WorkspaceRecord, destination: &str) -> Result<()> {
    if store.destination_folder(ws.id, destination)?.is_some() {
        return Ok(());
    }
    if let Some(id) = folder_id(&ws.path.join(&ws.library).join(destination)) {
        store.record_destination_folder(ws.id, destination, id)?;
    }
    Ok(())
}

/// Answers by making the folder's new name the Destination's name. Only a
/// folder renamed within the Library can be adopted.
pub fn adopt(
    store: &mut Store,
    ws: &WorkspaceRecord,
    q: &DriftQuestionRecord,
) -> Result<DriftOutcome> {
    let _lock = store.lock(ws)?;
    let drift = match current(store, ws, q)? {
        Ok(d) => d,
        Err(outcome) => return Ok(outcome),
    };
    let DriftKind::Renamed { to } = &drift.kind else {
        return Ok(DriftOutcome::NotResolved(
            "the folder is not in the Library under a new name".into(),
        ));
    };
    if let Err(e) = store.rename_destination(ws.id, &q.destination, to) {
        return Ok(DriftOutcome::NotResolved(format!(
            "{to:?} cannot be a Destination name: {e:#}"
        )));
    }
    store.answer_drift_question(q.id, DriftAnswer::Adopt, Some(to), now_secs())?;
    Ok(DriftOutcome::Resolved)
}

/// Answers by making a folder with the Destination's name again. A folder
/// already at that name, put there outside Temari, is used as it is. The old folder is left where
/// it is; if it is directly under the Workspace, it gets an Exclusion so the
/// Items Temari organized into it are not organized again.
pub fn recreate(
    store: &Store,
    ws: &WorkspaceRecord,
    q: &DriftQuestionRecord,
) -> Result<DriftOutcome> {
    let _lock = store.lock(ws)?;
    let drift = match current(store, ws, q)? {
        Ok(d) => d,
        Err(outcome) => return Ok(outcome),
    };
    let library = ws.path.join(&ws.library);
    let at = library.join(&q.destination);
    let id = match fs::symlink_metadata(&at) {
        Ok(meta) if meta.is_dir() => {
            let id = FileId::of(&meta);
            if let Some(other) = store.destination_of_folder(ws.id, id)? {
                return Ok(DriftOutcome::NotResolved(format!(
                    "the folder at that name belongs to Destination {other:?}"
                )));
            }
            id
        }
        Ok(_) => {
            return Ok(DriftOutcome::NotResolved(
                "something that is not a folder has the Destination's name".into(),
            ));
        }
        Err(_) => {
            fs::create_dir_all(&library)?;
            fs::create_dir(&at)?;
            FileId::of(&fs::symlink_metadata(&at)?)
        }
    };
    exclude_moved_out(store, ws, &drift)?;
    store.record_destination_folder(ws.id, &q.destination, id)?;
    store.answer_drift_question(q.id, DriftAnswer::Recreate, None, now_secs())?;
    Ok(DriftOutcome::Resolved)
}

/// Answers by removing the Destination from the Structure. Its folder and the
/// Items in it stay where they are; if the folder is directly under the
/// Workspace, it gets an Exclusion so those Items are not organized again.
pub fn remove(
    store: &mut Store,
    ws: &WorkspaceRecord,
    q: &DriftQuestionRecord,
) -> Result<DriftOutcome> {
    let _lock = store.lock(ws)?;
    let drift = match current(store, ws, q)? {
        Ok(d) => d,
        Err(outcome) => return Ok(outcome),
    };
    exclude_moved_out(store, ws, &drift)?;
    store.remove_destination(ws.id, &q.destination)?;
    store.answer_drift_question(q.id, DriftAnswer::Remove, None, now_secs())?;
    Ok(DriftOutcome::Resolved)
}

/// The Question's Drift as it is on disk now, or why it no longer applies.
fn current(
    store: &Store,
    ws: &WorkspaceRecord,
    q: &DriftQuestionRecord,
) -> Result<std::result::Result<Drift, DriftOutcome>> {
    let drift = sync(store, ws)?
        .into_iter()
        .find(|d| d.destination == q.destination);
    Ok(match drift {
        Some(d) => Ok(d),
        None => Err(DriftOutcome::Closed(
            "the Destination is no longer in Structure Drift".into(),
        )),
    })
}

fn exclude_moved_out(store: &Store, ws: &WorkspaceRecord, drift: &Drift) -> Result<()> {
    if let DriftKind::MovedOut { to } = &drift.kind
        && let Some(id) = folder_id(&ws.path.join(to))
    {
        store.add_exclusion(ws.id, id)?;
    }
    Ok(())
}

fn folder_id(path: &Path) -> Option<FileId> {
    fs::symlink_metadata(path)
        .ok()
        .filter(|m| m.is_dir())
        .map(|m| FileId::of(&m))
}

/// Folders directly inside `dir`, with their identities. Empty if `dir` is gone.
fn folders(dir: &Path) -> Vec<(String, FileId)> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .filter_map(|e| {
            let e = e.ok()?;
            let name = e.file_name().into_string().ok()?;
            Some((name, folder_id(&e.path())?))
        })
        .collect()
}

fn find(entries: &[(String, FileId)], id: FileId) -> Option<String> {
    entries
        .iter()
        .find_map(|(name, x)| (*x == id).then(|| name.clone()))
}
