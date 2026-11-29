//! Reconnecting a Workspace whose file system identity changed (ADR 0008).

use std::cell::Cell;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Result;
use temari_core::classify::{Classifier, ItemFacts, Judgement, Thresholds};
use temari_core::drift::{self, DriftKind, DriftOutcome};
use temari_core::plan::make_plan;
use temari_core::run::{apply, continue_run, undo_move, undo_run};
use temari_core::store::{MoveState, Store, WorkspaceRecord};
use temari_core::structure::{Destination, Structure};
use temari_core::workspace::{self, Readiness, ScannedItem, State};

/// Sends every Item to the first Destination with full confidence.
struct AlwaysSure;

impl Classifier for AlwaysSure {
    fn judge(&self, items: &[ItemFacts], destinations: &[Destination]) -> Result<Vec<Judgement>> {
        Ok(items
            .iter()
            .map(|_| Judgement {
                choice: destinations[0].name.clone(),
                confidence: 1.0,
                scope: 1.0,
            })
            .collect())
    }
}

const NOW: Readiness = Readiness {
    wait_secs: 0,
    stable_secs: 0,
};

struct Fixture {
    tmp: tempfile::TempDir,
    root: PathBuf,
    store: Store,
    ws: WorkspaceRecord,
}

/// A Workspace with a Pre-existing Folder, `files` loose in it, and one
/// Destination, "書類".
fn fixture(files: &[&str]) -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Downloads");
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("My Projects")).unwrap();
    fs::write(root.join("My Projects/plan.txt"), "plan").unwrap();
    for f in files {
        fs::write(root.join(f), f.as_bytes()).unwrap();
    }
    let mut store = Store::open(&tmp.path().join("state")).unwrap();
    let ws = workspace::hand_over(&mut store, &root).unwrap();
    store
        .set_structure(
            ws.id,
            &Structure {
                destinations: vec![Destination {
                    name: "書類".into(),
                    description: "書類の説明".into(),
                }],
            },
        )
        .unwrap();
    Fixture {
        tmp,
        root,
        store,
        ws,
    }
}

/// Organizes every eligible Item and returns the Run id.
fn organize(store: &Store, ws: &WorkspaceRecord) -> i64 {
    let plan = make_plan(store, ws, &AlwaysSure, Thresholds::MANUAL, NOW).unwrap();
    apply(store, ws, &plan.moves, &|| false).unwrap().run_id
}

/// Lets `k` moves happen, then asks the Run to stop.
fn stop_after(k: usize) -> impl Fn() -> bool {
    let asked = Cell::new(0);
    move || {
        let n = asked.get();
        asked.set(n + 1);
        n >= k
    }
}

/// Copies a folder tree; every copied entry gets a new identity.
fn copy_tree(from: &Path, to: &Path) {
    fs::create_dir(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn state_of(items: &[ScannedItem], name: &str) -> Option<State> {
    items.iter().find(|i| i.name == name).map(|i| i.state)
}

#[test]
fn a_copied_workspace_keeps_its_structure_and_runs_after_reconnecting() {
    let mut fx = fixture(&["invoice.pdf"]);
    let first = organize(&fx.store, &fx.ws);
    let copy = fx.tmp.path().join("Copy");
    copy_tree(&fx.root, &copy);

    let err = workspace::open(&fx.store, &copy).unwrap_err().to_string();
    assert!(err.contains("temari reconnect"), "{err}");

    let r = workspace::prepare_reconnect(&fx.store, &copy, &fx.root).unwrap();
    assert_eq!(r.ws.path, fx.root.canonicalize().unwrap());
    assert_eq!((r.runs, r.moves_in_effect), (1, 1));
    assert!(r.old_folder_remains);
    let ws = workspace::reconnect(&mut fx.store, r).unwrap();

    assert_eq!(ws.id, fx.ws.id);
    assert_eq!(workspace::open(&fx.store, &copy).unwrap().id, ws.id);
    assert!(
        workspace::open(&fx.store, &fx.root).is_err(),
        "the original folder is no longer the Workspace"
    );
    assert_eq!(
        fx.store.structure(ws.id).unwrap().destinations[0].name,
        "書類"
    );
    let runs: Vec<i64> = fx.store.runs(ws.id).unwrap().iter().map(|r| r.id).collect();
    assert_eq!(runs, [first]);

    // A Run from before cannot be undone, and nothing in the copy moves.
    let err = undo_run(&fx.store, &ws, first).unwrap_err().to_string();
    assert!(err.contains("reconnected"), "{err}");
    assert!(copy.join("Temari Library/書類/invoice.pdf").exists());
    assert!(!copy.join("invoice.pdf").exists());

    // Runs after reconnecting work and can be undone as usual.
    fs::write(copy.join("receipt.pdf"), "receipt").unwrap();
    let second = organize(&fx.store, &ws);
    assert!(copy.join("Temari Library/書類/receipt.pdf").exists());
    let undone = undo_run(&fx.store, &ws, second).unwrap();
    assert_eq!(undone.returned, 1);
    assert!(copy.join("receipt.pdf").exists());
}

#[test]
fn a_stopped_run_from_before_reconnecting_can_be_neither_continued_nor_undone() {
    let mut fx = fixture(&["invoice.pdf", "receipt.pdf"]);
    let plan = make_plan(&fx.store, &fx.ws, &AlwaysSure, Thresholds::MANUAL, NOW).unwrap();
    let report = apply(&fx.store, &fx.ws, &plan.moves, &stop_after(1)).unwrap();
    assert!(report.stopped);
    let copy = fx.tmp.path().join("Copy");
    copy_tree(&fx.root, &copy);
    let r = workspace::prepare_reconnect(&fx.store, &copy, &fx.root).unwrap();
    let ws = workspace::reconnect(&mut fx.store, r).unwrap();

    assert!(continue_run(&fx.store, &ws, None, &|| false).is_err());
    assert!(continue_run(&fx.store, &ws, Some(report.run_id), &|| false).is_err());
    let done = fx
        .store
        .moves_of_run(report.run_id)
        .unwrap()
        .into_iter()
        .find(|m| m.state == MoveState::Done)
        .unwrap();
    let err = undo_move(&fx.store, &ws, done.id).unwrap_err().to_string();
    assert!(err.contains("reconnected"), "{err}");
    assert!(copy.join(&done.dst).exists(), "nothing moved back");
    assert_eq!(
        fs::read_dir(&copy).unwrap().count(),
        3,
        "the copy still holds the Library, My Projects, and the Item left loose"
    );
}

#[test]
fn identities_of_the_old_folder_do_not_make_items_moved_back_or_pre_existing() {
    let mut fx = fixture(&["invoice.pdf", "receipt.pdf"]);
    organize(&fx.store, &fx.ws);
    let copy = fx.tmp.path().join("Copy");
    copy_tree(&fx.root, &copy);
    let r = workspace::prepare_reconnect(&fx.store, &copy, &fx.root).unwrap();
    let ws = workspace::reconnect(&mut fx.store, r).unwrap();

    // Bring Items that keep identities recorded for the old folder into the
    // copy. A rename keeps the device and inode numbers, standing in for an
    // unrelated Item that happens to get the same numbers.
    let reused_file = copy.join("invoice.pdf");
    fs::rename(
        fx.root.join("Temari Library/書類/invoice.pdf"),
        &reused_file,
    )
    .unwrap();
    let mut f = OpenOptions::new().write(true).open(&reused_file).unwrap();
    f.write_all(b"edited, so no longer an exact copy").unwrap();
    drop(f);
    fs::rename(fx.root.join("My Projects"), copy.join("Old Projects")).unwrap();
    // An exact copy of a moved Item returned to where it was.
    fs::rename(
        copy.join("Temari Library/書類/receipt.pdf"),
        copy.join("receipt.pdf"),
    )
    .unwrap();

    let items = workspace::scan(&fx.store, &ws, NOW).unwrap();
    assert_eq!(state_of(&items, "invoice.pdf"), Some(State::Eligible));
    assert_eq!(
        state_of(&items, "Old Projects"),
        Some(State::Eligible),
        "the old Pre-existing Folder's identity no longer counts"
    );
    assert_eq!(
        state_of(&items, "receipt.pdf"),
        Some(State::MovedBack),
        "an exact copy is still recognized by its fingerprint"
    );
    assert_eq!(
        state_of(&items, "My Projects"),
        None,
        "folders present at reconnection are Pre-existing Folders"
    );
}

#[test]
fn loose_files_wait_again_and_exclusions_carry_over_by_name() {
    let mut fx = fixture(&["notes.txt", "keep.pdf"]);
    workspace::exclude(&fx.store, &fx.ws, "keep.pdf").unwrap();
    let copy = fx.tmp.path().join("Copy");
    copy_tree(&fx.root, &copy);

    let r = workspace::prepare_reconnect(&fx.store, &copy, &fx.root).unwrap();
    assert_eq!((r.exclusions, r.exclusions_carried), (1, 1));
    let ws = workspace::reconnect(&mut fx.store, r).unwrap();

    let items = workspace::scan(&fx.store, &ws, Readiness::default()).unwrap();
    assert_eq!(state_of(&items, "keep.pdf"), Some(State::Excluded));
    assert_eq!(
        state_of(&items, "notes.txt"),
        Some(State::Waiting),
        "a file loose at handover is treated as newly seen"
    );
}

#[test]
fn exclusions_are_dropped_when_the_old_folder_is_gone() {
    let mut fx = fixture(&["keep.pdf"]);
    workspace::exclude(&fx.store, &fx.ws, "keep.pdf").unwrap();
    let moved = fx.tmp.path().join("Moved");
    copy_tree(&fx.root, &moved);
    fs::remove_dir_all(&fx.root).unwrap();

    let r = workspace::prepare_reconnect(&fx.store, &moved, &fx.root).unwrap();
    assert!(!r.old_folder_remains);
    assert_eq!((r.exclusions, r.exclusions_carried), (1, 0));
    let ws = workspace::reconnect(&mut fx.store, r).unwrap();
    let items = workspace::scan(&fx.store, &ws, NOW).unwrap();
    assert_eq!(state_of(&items, "keep.pdf"), Some(State::Eligible));
}

#[test]
fn reconnecting_needs_a_recorded_old_path_and_a_folder_that_is_not_a_workspace() {
    let fx = fixture(&[]);
    let copy = fx.tmp.path().join("Copy");
    copy_tree(&fx.root, &copy);

    let err = workspace::prepare_reconnect(&fx.store, &copy, &fx.tmp.path().join("Nowhere"))
        .unwrap_err()
        .to_string();
    assert!(err.contains("no Workspace was recorded"), "{err}");
    let err = workspace::prepare_reconnect(&fx.store, &fx.root, &fx.root)
        .unwrap_err()
        .to_string();
    assert!(err.contains("already a Workspace"), "{err}");
}

#[test]
fn destination_folders_are_found_by_name_after_reconnecting() {
    let mut fx = fixture(&["invoice.pdf"]);
    organize(&fx.store, &fx.ws);
    let copy = fx.tmp.path().join("Copy");
    copy_tree(&fx.root, &copy);
    let r = workspace::prepare_reconnect(&fx.store, &copy, &fx.root).unwrap();
    let ws = workspace::reconnect(&mut fx.store, r).unwrap();

    assert!(drift::detect(&fx.store, &ws).unwrap().is_empty());

    // The copied folder is the Destination's folder now, so renaming it is Drift.
    fs::rename(
        copy.join("Temari Library/書類"),
        copy.join("Temari Library/紙"),
    )
    .unwrap();
    let drifts = drift::detect(&fx.store, &ws).unwrap();
    assert_eq!(drifts[0].kind, DriftKind::Renamed { to: "紙".into() });
}

#[test]
fn a_destination_renamed_before_reconnecting_stays_in_drift() {
    let mut fx = fixture(&["invoice.pdf"]);
    organize(&fx.store, &fx.ws);
    fs::rename(
        fx.root.join("Temari Library/書類"),
        fx.root.join("Temari Library/紙"),
    )
    .unwrap();
    assert_eq!(drift::open(&fx.store, &fx.ws).unwrap().len(), 1);
    let copy = fx.tmp.path().join("Copy");
    copy_tree(&fx.root, &copy);
    let r = workspace::prepare_reconnect(&fx.store, &copy, &fx.root).unwrap();
    let ws = workspace::reconnect(&mut fx.store, r).unwrap();

    // The old identity is not searched for, and nothing makes the old name again.
    let open = drift::open(&fx.store, &ws).unwrap();
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].1.kind, DriftKind::Missing);
    fs::write(copy.join("receipt.pdf"), "receipt").unwrap();
    let plan = make_plan(&fx.store, &ws, &AlwaysSure, Thresholds::MANUAL, NOW).unwrap();
    assert!(plan.moves.is_empty());
    assert!(!copy.join("Temari Library/書類").exists());

    // Recreating resolves it with a new folder under the old name.
    assert_eq!(
        drift::recreate(&fx.store, &ws, &open[0].0).unwrap(),
        DriftOutcome::Resolved
    );
    assert!(drift::detect(&fx.store, &ws).unwrap().is_empty());
    organize(&fx.store, &ws);
    assert!(copy.join("Temari Library/書類/receipt.pdf").exists());
    assert!(copy.join("Temari Library/紙/invoice.pdf").exists());
}

#[test]
fn a_workspace_with_moves_is_not_reconnected_to_a_folder_without_a_library() {
    let fx = fixture(&["invoice.pdf"]);
    organize(&fx.store, &fx.ws);
    let unrelated = fx.tmp.path().join("Photos");
    fs::create_dir(&unrelated).unwrap();
    fs::create_dir(unrelated.join("2026")).unwrap();
    fs::write(unrelated.join("beach.jpg"), "beach").unwrap();

    let err = workspace::prepare_reconnect(&fx.store, &unrelated, &fx.root)
        .unwrap_err()
        .to_string();
    assert!(err.contains("Temari Library"), "{err}");
    assert!(err.contains("a copy of that Workspace"), "{err}");

    // Nothing changed: the Workspace is still where it was.
    assert_eq!(workspace::open(&fx.store, &fx.root).unwrap().id, fx.ws.id);
    assert!(workspace::open(&fx.store, &unrelated).is_err());
    assert!(fx.root.join("Temari Library/書類/invoice.pdf").exists());
    assert_eq!(fs::read_dir(&unrelated).unwrap().count(), 2);
}

#[test]
fn a_workspace_without_moves_is_reconnected_to_a_folder_without_a_library() {
    let mut fx = fixture(&["invoice.pdf"]);
    let moved = fx.tmp.path().join("Moved");
    copy_tree(&fx.root, &moved);
    fs::remove_dir_all(&fx.root).unwrap();
    assert!(!moved.join("Temari Library").exists());

    let r = workspace::prepare_reconnect(&fx.store, &moved, &fx.root).unwrap();
    let ws = workspace::reconnect(&mut fx.store, r).unwrap();
    assert_eq!(ws.id, fx.ws.id);
    assert_eq!(workspace::open(&fx.store, &moved).unwrap().id, ws.id);
}

#[test]
fn a_workspace_whose_moves_were_all_undone_needs_no_library() {
    let mut fx = fixture(&["invoice.pdf"]);
    let run = organize(&fx.store, &fx.ws);
    undo_run(&fx.store, &fx.ws, run).unwrap();
    assert!(
        !fx.root.join("Temari Library").exists(),
        "undoing removed the empty Library"
    );
    let copy = fx.tmp.path().join("Copy");
    copy_tree(&fx.root, &copy);

    let r = workspace::prepare_reconnect(&fx.store, &copy, &fx.root).unwrap();
    let ws = workspace::reconnect(&mut fx.store, r).unwrap();
    assert_eq!(ws.id, fx.ws.id);
}
