//! Applying approved moves, recovering interrupted Runs, and Undo (ADR 0002, 0003).

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};

use crate::drift;
use crate::identity::{FileId, Stamp, fingerprint};
use crate::plan::PlannedMove;
use crate::rename::rename_noreplace;
use crate::store::{MoveRecord, MoveState, Store, WorkspaceRecord};
use crate::time::now_secs;

#[derive(Debug, Default)]
pub struct RunReport {
    pub run_id: i64,
    pub done: usize,
    /// Skipped Moves with their reasons.
    pub skipped: Vec<(String, String)>,
    pub stopped: bool,
}

/// Applies approved moves in one manual Run. Every approved move is recorded
/// as planned before the first one happens, so a Stopped Run knows what is
/// left. `stop` is asked before each move; when set, the Run becomes a Stopped
/// Run. With no approved moves, the Run is still recorded as finished: the
/// user has seen the Plan and decided on it, which is what a finished manual
/// Run means for Automatic Organization (ADR 0002).
pub fn apply(
    store: &Store,
    ws: &WorkspaceRecord,
    approved: &[PlannedMove],
    stop: &dyn Fn() -> bool,
) -> Result<RunReport> {
    apply_as(store, ws, approved, stop, "manual")
}

/// Applies moves the way [`apply`] does, recording the Run as `kind`.
pub(crate) fn apply_as(
    store: &Store,
    ws: &WorkspaceRecord,
    approved: &[PlannedMove],
    stop: &dyn Fn() -> bool,
    kind: &str,
) -> Result<RunReport> {
    let _lock = store.lock(ws)?;
    recover_locked(store, ws)?;
    apply_locked(store, ws, approved, stop, kind)
}

/// [`apply_as`] for a caller that already holds the Run lock and has
/// recovered interrupted Runs.
pub(crate) fn apply_locked(
    store: &Store,
    ws: &WorkspaceRecord,
    approved: &[PlannedMove],
    stop: &dyn Fn() -> bool,
    kind: &str,
) -> Result<RunReport> {
    let run_id = store.begin_run(ws.id, kind, now_secs())?;
    let planned: Vec<MoveRecord> = approved
        .iter()
        .map(|m| MoveRecord {
            id: 0,
            run_id,
            file: m.item.file,
            stamp: m.item.stamp,
            src: m.item.name.clone(),
            dst: m.dst.clone(),
            destination: m.destination.clone(),
            state: MoveState::Planned,
            reason: None,
            fingerprint: None,
        })
        .collect();
    store.record_planned(&planned)?;
    execute(store, ws, run_id, stop)
}

/// Continues a Stopped Run (the latest one with moves left, or `run`) by
/// performing its remaining planned moves.
pub fn continue_run(
    store: &Store,
    ws: &WorkspaceRecord,
    run: Option<i64>,
    stop: &dyn Fn() -> bool,
) -> Result<RunReport> {
    let _lock = store.lock(ws)?;
    recover_locked(store, ws)?;
    let has_planned = |id: i64| -> Result<bool> {
        Ok(store
            .moves_of_run(id)?
            .iter()
            .any(|m| m.state == MoveState::Planned))
    };
    let runs = store.runs(ws.id)?;
    let run_id = match run {
        Some(id) => {
            let Some(r) = runs.iter().find(|r| r.id == id) else {
                bail!("Run {id} does not belong to this Workspace");
            };
            if r.state != "stopped" || !has_planned(id)? {
                bail!("Run {id} is not a Stopped Run with moves left");
            }
            id
        }
        None => {
            let mut found = None;
            for r in runs.iter().rev().filter(|r| r.state == "stopped") {
                if has_planned(r.id)? {
                    found = Some(r.id);
                    break;
                }
            }
            found.context("there is no Stopped Run with moves left")?
        }
    };
    store.set_run_state(run_id, "running")?;
    execute(store, ws, run_id, stop)
}

/// Performs the planned moves of a Run in order. Each move is checked just
/// before it happens, recorded as intended, performed, and recorded as done.
fn execute(
    store: &Store,
    ws: &WorkspaceRecord,
    run_id: i64,
    stop: &dyn Fn() -> bool,
) -> Result<RunReport> {
    let mut report = RunReport {
        run_id,
        ..Default::default()
    };
    let planned: Vec<MoveRecord> = store
        .moves_of_run(run_id)?
        .into_iter()
        .filter(|m| m.state == MoveState::Planned)
        .collect();
    for rec in planned {
        if stop() {
            report.stopped = true;
            break;
        }
        let reason = match revalidate(store, ws, &rec)? {
            Some(reason) => Some(reason.to_string()),
            None => drift::blocked(store, ws, &rec.destination)?,
        };
        if let Some(reason) = reason {
            store.set_move_state(rec.id, MoveState::Skipped, Some(&reason))?;
            report.skipped.push((rec.src, reason));
            continue;
        }
        let src = ws.path.join(&rec.src);
        let dst = ws.path.join(&rec.dst);
        ensure_dirs(store, ws, run_id, &rec.dst)?;
        drift::remember(store, ws, &rec.destination)?;
        store.mark_intended(rec.id, fingerprint(&src)?)?;
        match rename_noreplace(&src, &dst) {
            Ok(()) => {
                store.set_move_state(rec.id, MoveState::Done, None)?;
                store.close_question(ws.id, rec.file, "the Item was moved", now_secs())?;
                report.done += 1;
            }
            Err(e) => {
                let reason = format!("move failed: {e}");
                store.set_move_state(rec.id, MoveState::Skipped, Some(&reason))?;
                report.skipped.push((rec.src, reason));
            }
        }
    }
    let state = if report.stopped {
        "stopped"
    } else {
        "finished"
    };
    store.finish_run(run_id, state, now_secs())?;
    Ok(report)
}

/// Why a move must not happen now, if it must not (ADR 0002).
fn revalidate(store: &Store, ws: &WorkspaceRecord, m: &MoveRecord) -> Result<Option<&'static str>> {
    // A Stopped Run can be continued long after approval, so the user may
    // have excluded the Item in the meantime.
    if store.is_excluded(ws.id, m.file)? {
        return Ok(Some("the Item was excluded after approval"));
    }
    Ok(check_disk(&ws.path, m))
}

fn check_disk(root: &Path, m: &MoveRecord) -> Option<&'static str> {
    let Ok(meta) = fs::symlink_metadata(root.join(&m.src)) else {
        return Some("the Item is no longer where it was");
    };
    if FileId::of(&meta) != m.file {
        return Some("a different Item is now at that place");
    }
    if Stamp::of(&meta) != m.stamp {
        return Some("the Item changed after the Plan was made");
    }
    if root.join(&m.dst).exists() {
        return Some("the target name is already taken");
    }
    let Some(parent) = root.join(&m.dst).parent().map(Path::to_path_buf) else {
        return Some("invalid target");
    };
    // The Library must be on the same file system so identity survives the move.
    let existing = parent
        .ancestors()
        .find(|p| p.exists())
        .map(Path::to_path_buf);
    match existing.and_then(|p| fs::metadata(p).ok()) {
        Some(lib) if FileId::of(&lib).dev == m.file.dev => None,
        _ => Some("the Library is on a different file system"),
    }
}

fn ensure_dirs(store: &Store, ws: &WorkspaceRecord, run: i64, dst_rel: &str) -> Result<()> {
    let Some(parent) = Path::new(dst_rel).parent() else {
        return Ok(());
    };
    let mut missing = Vec::new();
    for dir in parent.ancestors().filter(|p| !p.as_os_str().is_empty()) {
        if ws.path.join(dir).exists() {
            break;
        }
        missing.push(dir.to_path_buf());
    }
    for dir in missing.into_iter().rev() {
        fs::create_dir(ws.path.join(&dir))?;
        store.add_run_dir(run, &dir.to_string_lossy())?;
    }
    Ok(())
}

/// Settles moves left `intended` by an interrupted Run by checking the disk,
/// and marks interrupted Runs as stopped if they still have planned moves.
pub fn recover(store: &Store, ws: &WorkspaceRecord) -> Result<usize> {
    let _lock = store.lock(ws)?;
    recover_locked(store, ws)
}

/// [`recover`] for a caller that already holds the Run lock.
pub(crate) fn recover_locked(store: &Store, ws: &WorkspaceRecord) -> Result<usize> {
    let pending = store.intended_moves(ws.id)?;
    for m in &pending {
        let at = |rel: &str| {
            fs::symlink_metadata(ws.path.join(rel))
                .ok()
                .map(|x| FileId::of(&x))
        };
        if at(&m.dst) == Some(m.file) {
            store.set_move_state(
                m.id,
                MoveState::Done,
                Some("confirmed on disk after interruption"),
            )?;
        } else {
            store.set_move_state(
                m.id,
                MoveState::Skipped,
                Some("interrupted before the move"),
            )?;
        }
    }
    for run in store.running_runs(ws.id)? {
        let left = store
            .moves_of_run(run)?
            .iter()
            .any(|m| m.state == MoveState::Planned);
        let state = if left { "stopped" } else { "finished" };
        store.finish_run(run, state, now_secs())?;
    }
    Ok(pending.len())
}

#[derive(Debug, Default)]
pub struct UndoReport {
    pub returned: usize,
    /// Moves that could not be undone, with reasons.
    pub kept: Vec<(String, String)>,
    pub removed_dirs: usize,
}

/// Returns every move of a Run, newest first, and removes Destinations the Run
/// created if they are left empty. A Run without moves is left as it is. Moves a Stopped Run still had planned are
/// dropped, so the Run can no longer be continued.
pub fn undo_run(store: &Store, ws: &WorkspaceRecord, run: i64) -> Result<UndoReport> {
    if !store.runs(ws.id)?.iter().any(|r| r.id == run) {
        bail!("Run {run} does not belong to this Workspace");
    }
    refuse_before_reconnect(store, ws, run)?;
    let _lock = store.lock(ws)?;
    recover_locked(store, ws)?;
    let moves = store.moves_of_run(run)?;
    let mut report = UndoReport::default();
    for m in moves.iter().filter(|m| m.state == MoveState::Planned) {
        store.set_move_state(
            m.id,
            MoveState::Skipped,
            Some("the Run was undone before this move"),
        )?;
    }
    for m in moves.iter().rev().filter(|m| m.state == MoveState::Done) {
        undo_one(store, ws, m, &mut report)?;
    }
    for dir in store.run_dirs(run)? {
        if remove_run_dir(store, ws, &dir)? {
            report.removed_dirs += 1;
        }
    }
    Ok(report)
}

/// The latest Run of `ws` with moves or created folders, which is what
/// `undo` returns by default. Runs where nothing was approved are skipped,
/// since undoing them would do nothing.
pub fn latest_run_with_moves(store: &Store, ws: &WorkspaceRecord) -> Result<Option<i64>> {
    for r in store.runs(ws.id)?.iter().rev() {
        if !store.moves_of_run(r.id)?.is_empty() || !store.run_dirs(r.id)?.is_empty() {
            return Ok(Some(r.id));
        }
    }
    Ok(None)
}

/// Removes a folder a Run created if it is empty, and reports whether it did.
fn remove_run_dir(store: &Store, ws: &WorkspaceRecord, dir: &str) -> Result<bool> {
    let path = ws.path.join(dir);
    let here = fs::symlink_metadata(&path).ok().map(|x| FileId::of(&x));
    if fs::remove_dir(&path).is_err() {
        return Ok(false);
    }
    // Temari removed this Destination's folder, so it is not Drift.
    if let Some(name) = here
        .map(|id| store.destination_of_folder(ws.id, id))
        .transpose()?
        .flatten()
    {
        store.forget_destination_folder(ws.id, &name)?;
    }
    Ok(true)
}

/// Returns a single move, leaving the other moves of its Run in place, and
/// removes Destinations its Run created that this leaves empty.
pub fn undo_move(store: &Store, ws: &WorkspaceRecord, id: i64) -> Result<UndoReport> {
    let _lock = store.lock(ws)?;
    recover_locked(store, ws)?;
    let m = store
        .move_by_id(ws.id, id)?
        .with_context(|| format!("move {id} does not belong to this Workspace"))?;
    if m.state != MoveState::Done {
        bail!("move {id} is not in effect");
    }
    refuse_before_reconnect(store, ws, m.run_id)?;
    let mut report = UndoReport::default();
    undo_one(store, ws, &m, &mut report)?;
    if report.returned == 1 {
        let parents: Vec<&Path> = Path::new(&m.dst).ancestors().skip(1).collect();
        for dir in store.run_dirs(m.run_id)? {
            if parents.contains(&Path::new(&dir)) && remove_run_dir(store, ws, &dir)? {
                report.removed_dirs += 1;
            }
        }
    }
    Ok(report)
}

/// Moves recorded before the Workspace was reconnected name Items by the old
/// folder's identities, so they cannot be undone (ADR 0008).
fn refuse_before_reconnect(store: &Store, ws: &WorkspaceRecord, run: i64) -> Result<()> {
    if store
        .reconnected_after_run(ws.id)?
        .is_some_and(|last| run <= last)
    {
        bail!(
            "Run {run} happened before the Workspace was reconnected, so its moves cannot be \
             undone; move its Items back by hand if needed"
        );
    }
    Ok(())
}

/// Moves one Item back if it is still where Temari put it and its original
/// place is free.
fn undo_one(
    store: &Store,
    ws: &WorkspaceRecord,
    m: &MoveRecord,
    report: &mut UndoReport,
) -> Result<()> {
    let dst = ws.path.join(&m.dst);
    let src = ws.path.join(&m.src);
    let here = fs::symlink_metadata(&dst).ok().map(|x| FileId::of(&x));
    if here != Some(m.file) {
        report.kept.push((
            m.src.clone(),
            "the Item is no longer where Temari put it".into(),
        ));
        return Ok(());
    }
    if fs::symlink_metadata(&src).is_ok() {
        report.kept.push((
            m.src.clone(),
            "something else now occupies the original place".into(),
        ));
        return Ok(());
    }
    if let Err(e) = rename_noreplace(&dst, &src) {
        report
            .kept
            .push((m.src.clone(), format!("could not move back: {e}")));
        return Ok(());
    }
    store.set_move_state(m.id, MoveState::Undone, None)?;
    report.returned += 1;
    Ok(())
}
