//! Applying approved moves, recovering interrupted Runs, and Undo (ADR 0002, 0003).

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Result, bail};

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

/// Applies approved moves in one Run. Each move is checked just before it
/// happens, recorded as intended, performed, and recorded as done. `stop` is
/// checked before each move; when set, the Run becomes a Stopped Run.
pub fn apply(
    store: &Store,
    ws: &WorkspaceRecord,
    approved: &[PlannedMove],
    stop: &AtomicBool,
) -> Result<RunReport> {
    apply_as(store, ws, approved, stop, "manual")
}

/// Applies moves the way [`apply`] does, recording the Run as `kind`.
pub(crate) fn apply_as(
    store: &Store,
    ws: &WorkspaceRecord,
    approved: &[PlannedMove],
    stop: &AtomicBool,
    kind: &str,
) -> Result<RunReport> {
    let _lock = store.lock(ws)?;
    recover_locked(store, ws)?;
    let run_id = store.begin_run(ws.id, kind, now_secs())?;
    let mut report = RunReport {
        run_id,
        ..Default::default()
    };
    for m in approved {
        if stop.load(Ordering::SeqCst) {
            report.stopped = true;
            break;
        }
        let mut rec = MoveRecord {
            id: 0,
            run_id,
            file: m.item.file,
            stamp: m.item.stamp,
            src: m.item.name.clone(),
            dst: m.dst.clone(),
            destination: m.destination.clone(),
            state: MoveState::Intended,
            reason: None,
            fingerprint: None,
        };
        let reason = match revalidate(&ws.path, &rec) {
            Some(reason) => Some(reason.to_string()),
            None => drift::blocked(store, ws, &rec.destination)?,
        };
        if let Some(reason) = reason {
            store.record_skipped(&rec, &reason)?;
            report.skipped.push((rec.src, reason));
            continue;
        }
        let src = ws.path.join(&rec.src);
        let dst = ws.path.join(&rec.dst);
        rec.fingerprint = Some(fingerprint(&src)?);
        ensure_dirs(store, ws, run_id, &rec.dst)?;
        drift::remember(store, ws, &rec.destination)?;
        let id = store.record_intended(&rec)?;
        match rename_noreplace(&src, &dst) {
            Ok(()) => {
                store.set_move_state(id, MoveState::Done, None)?;
                store.close_question(ws.id, rec.file, "the Item was moved", now_secs())?;
                report.done += 1;
            }
            Err(e) => {
                let reason = format!("move failed: {e}");
                store.set_move_state(id, MoveState::Skipped, Some(&reason))?;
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
fn revalidate(root: &Path, m: &MoveRecord) -> Option<&'static str> {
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
/// and marks interrupted Runs as stopped.
pub fn recover(store: &Store, ws: &WorkspaceRecord) -> Result<usize> {
    let _lock = store.lock(ws)?;
    recover_locked(store, ws)
}

fn recover_locked(store: &Store, ws: &WorkspaceRecord) -> Result<usize> {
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
        store.finish_run(run, "stopped", now_secs())?;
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
/// created if they are left empty.
pub fn undo_run(store: &Store, ws: &WorkspaceRecord, run: i64) -> Result<UndoReport> {
    let _lock = store.lock(ws)?;
    recover_locked(store, ws)?;
    let moves = store.moves_of_run(run)?;
    if moves.is_empty() && store.run_dirs(run)?.is_empty() {
        bail!("Run {run} has no moves");
    }
    let mut report = UndoReport::default();
    for m in moves.iter().rev().filter(|m| m.state == MoveState::Done) {
        let dst = ws.path.join(&m.dst);
        let src = ws.path.join(&m.src);
        let here = fs::symlink_metadata(&dst).ok().map(|x| FileId::of(&x));
        if here != Some(m.file) {
            report.kept.push((
                m.src.clone(),
                "the Item is no longer where Temari put it".into(),
            ));
            continue;
        }
        if fs::symlink_metadata(&src).is_ok() {
            report.kept.push((
                m.src.clone(),
                "something else now occupies the original place".into(),
            ));
            continue;
        }
        if let Err(e) = rename_noreplace(&dst, &src) {
            report
                .kept
                .push((m.src.clone(), format!("could not move back: {e}")));
            continue;
        }
        store.set_move_state(m.id, MoveState::Undone, None)?;
        report.returned += 1;
    }
    for dir in store.run_dirs(run)? {
        let path = ws.path.join(&dir);
        let here = fs::symlink_metadata(&path).ok().map(|x| FileId::of(&x));
        if fs::remove_dir(&path).is_ok() {
            report.removed_dirs += 1;
            // Temari removed this Destination's folder, so it is not Drift.
            if let Some(name) = here
                .map(|id| store.destination_of_folder(ws.id, id))
                .transpose()?
                .flatten()
            {
                store.forget_destination_folder(ws.id, &name)?;
            }
        }
    }
    Ok(report)
}
