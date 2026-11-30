use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::Result;
use temari_core::classify::{Classifier, ItemFacts, Judgement};
use temari_core::plan::{RunKind, make_plan};
use temari_core::run::{apply, continue_run, latest_run_with_moves, undo_move, undo_run};
use temari_core::store::{MoveState, Store};
use temari_core::structure::{Destination, Structure};
use temari_core::workspace::{self, LIBRARY, Readiness, State};

/// Sends known extensions to fixed Destinations and is unsure about the rest.
struct ByExtension;

impl Classifier for ByExtension {
    fn judge(&self, items: &[ItemFacts], _: &[Destination]) -> Result<Vec<Judgement>> {
        Ok(items
            .iter()
            .map(|i| {
                let (choice, sure) = match i.extension.as_str() {
                    "pdf" => ("書類", true),
                    "jpg" => ("写真", true),
                    _ => ("書類", false),
                };
                Judgement {
                    choice: choice.into(),
                    confidence: if sure { 0.99 } else { 0.4 },
                    scope: if sure { 0.95 } else { 0.1 },
                }
            })
            .collect())
    }
}

const NOW: Readiness = Readiness {
    wait_secs: 0,
    stable_secs: 0,
};

fn structure() -> Structure {
    Structure {
        destinations: ["書類", "写真"]
            .into_iter()
            .map(|n| Destination::new(n, format!("{n}の説明")))
            .collect(),
    }
}

struct Fixture {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    store: Store,
}

fn fixture(files: &[&str]) -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Downloads");
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("My Projects")).unwrap();
    for f in files {
        fs::write(root.join(f), f.as_bytes()).unwrap();
    }
    let store = Store::open(&tmp.path().join("state")).unwrap();
    Fixture {
        root,
        store,
        _tmp: tmp,
    }
}

fn exists(root: &Path, rel: &str) -> bool {
    root.join(rel).exists()
}

#[test]
fn manual_run_moves_settled_items_holds_the_rest_and_undoes() {
    let mut fx = fixture(&["invoice.pdf", "trip.jpg", "notes.xyz"]);
    let ws = workspace::hand_over(&mut fx.store, &fx.root).unwrap();
    fx.store.set_structure(ws.id, &structure()).unwrap();

    let plan = make_plan(&fx.store, &ws, &ByExtension, RunKind::Manual, NOW).unwrap();
    assert_eq!(plan.moves.len(), 2);
    assert_eq!(plan.held.len(), 1, "an unsettled name is held");
    assert_eq!(plan.held[0].item.name, "notes.xyz");
    let order: Vec<String> = structure()
        .destinations
        .into_iter()
        .map(|d| d.name)
        .collect();
    let groups = plan.groups(&order);
    assert_eq!(
        groups.iter().map(|g| g.destination).collect::<Vec<_>>(),
        ["書類", "写真"]
    );

    let report = apply(&fx.store, &ws, &plan.moves, &|| false).unwrap();
    assert_eq!(report.done, 2);
    assert!(exists(&fx.root, &format!("{LIBRARY}/書類/invoice.pdf")));
    assert!(exists(&fx.root, &format!("{LIBRARY}/写真/trip.jpg")));
    assert!(exists(&fx.root, "notes.xyz"), "a Held Item stays in place");
    assert!(
        exists(&fx.root, "My Projects"),
        "a Pre-existing Folder is untouched"
    );

    let undo = undo_run(&fx.store, &ws, report.run_id).unwrap();
    assert_eq!(undo.returned, 2);
    assert!(exists(&fx.root, "invoice.pdf") && exists(&fx.root, "trip.jpg"));
    assert!(
        !exists(&fx.root, LIBRARY),
        "empty Destinations the Run created are removed"
    );
}

#[test]
fn changed_items_become_skipped_moves() {
    let mut fx = fixture(&["invoice.pdf"]);
    let ws = workspace::hand_over(&mut fx.store, &fx.root).unwrap();
    fx.store.set_structure(ws.id, &structure()).unwrap();
    let plan = make_plan(&fx.store, &ws, &ByExtension, RunKind::Manual, NOW).unwrap();

    fs::write(fx.root.join("invoice.pdf"), "edited after approval, longer").unwrap();
    let report = apply(&fx.store, &ws, &plan.moves, &|| false).unwrap();
    assert_eq!(report.done, 0);
    assert_eq!(report.skipped.len(), 1);
    assert!(exists(&fx.root, "invoice.pdf"));
}

#[test]
fn a_stop_request_leaves_a_stopped_run() {
    let mut fx = fixture(&["invoice.pdf"]);
    let ws = workspace::hand_over(&mut fx.store, &fx.root).unwrap();
    fx.store.set_structure(ws.id, &structure()).unwrap();
    let plan = make_plan(&fx.store, &ws, &ByExtension, RunKind::Manual, NOW).unwrap();
    let report = apply(&fx.store, &ws, &plan.moves, &|| true).unwrap();
    assert!(report.stopped);
    assert_eq!(report.done, 0);
    assert_eq!(fx.store.runs(ws.id).unwrap()[0].state, "stopped");
}

#[test]
fn items_returned_by_the_user_are_not_moved_again() {
    let mut fx = fixture(&["invoice.pdf", "scan.pdf"]);
    let ws = workspace::hand_over(&mut fx.store, &fx.root).unwrap();
    fx.store.set_structure(ws.id, &structure()).unwrap();
    let plan = make_plan(&fx.store, &ws, &ByExtension, RunKind::Manual, NOW).unwrap();
    apply(&fx.store, &ws, &plan.moves, &|| false).unwrap();

    // The user moves one back, and returns an exact copy of the other.
    let lib = fx.root.join(LIBRARY).join("書類");
    fs::rename(lib.join("invoice.pdf"), fx.root.join("invoice.pdf")).unwrap();
    fs::copy(lib.join("scan.pdf"), fx.root.join("scan.pdf")).unwrap();

    let items = workspace::scan(&fx.store, &ws, NOW).unwrap();
    assert!(
        items.iter().all(|i| i.state == State::MovedBack),
        "{items:?}"
    );
    let plan = make_plan(&fx.store, &ws, &ByExtension, RunKind::Manual, NOW).unwrap();
    assert!(plan.moves.is_empty());
}

#[test]
fn new_items_wait_until_they_have_been_seen_long_enough() {
    let mut fx = fixture(&[]);
    let ws = workspace::hand_over(&mut fx.store, &fx.root).unwrap();
    fs::write(fx.root.join("fresh.pdf"), "new").unwrap();
    let items = workspace::scan(&fx.store, &ws, Readiness::default()).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].state, State::Waiting);
}

#[test]
fn only_one_run_per_workspace_at_a_time() {
    let mut fx = fixture(&[]);
    let ws = workspace::hand_over(&mut fx.store, &fx.root).unwrap();
    let _held = fx.store.lock(&ws).unwrap();
    assert!(fx.store.lock(&ws).is_err());
}

#[test]
fn a_moved_workspace_is_followed() {
    let mut fx = fixture(&[]);
    let ws = workspace::hand_over(&mut fx.store, &fx.root).unwrap();
    let moved = fx.root.with_file_name("Renamed");
    fs::rename(&fx.root, &moved).unwrap();
    let again = workspace::open(&fx.store, &moved).unwrap();
    assert_eq!(again.id, ws.id);
    assert_eq!(again.path, moved.canonicalize().unwrap());
}

/// Allows `k` moves, then asks the Run to stop before the next one.
fn stop_after(k: usize) -> impl Fn() -> bool {
    let asked = Cell::new(0);
    move || {
        asked.set(asked.get() + 1);
        asked.get() > k
    }
}

#[test]
fn continuing_a_stopped_run_performs_only_the_remaining_moves() {
    let names = ["a.pdf", "b.pdf", "c.jpg", "d.jpg", "e.pdf"];
    let mut fx = fixture(&names);
    let ws = workspace::hand_over(&mut fx.store, &fx.root).unwrap();
    fx.store.set_structure(ws.id, &structure()).unwrap();
    let plan = make_plan(&fx.store, &ws, &ByExtension, RunKind::Manual, NOW).unwrap();
    assert_eq!(plan.moves.len(), 5);

    let first = apply(&fx.store, &ws, &plan.moves, &stop_after(2)).unwrap();
    assert!(first.stopped);
    assert_eq!(first.done, 2);
    let moves = fx.store.moves_of_run(first.run_id).unwrap();
    assert_eq!(moves.len(), 5, "every approved move is recorded up front");
    let planned = moves
        .iter()
        .filter(|m| m.state == MoveState::Planned)
        .count();
    assert_eq!(planned, 3);
    let loose = names.iter().filter(|n| exists(&fx.root, n)).count();
    assert_eq!(loose, 3);

    let second = continue_run(&fx.store, &ws, None, &|| false).unwrap();
    assert_eq!(second.run_id, first.run_id);
    assert!(!second.stopped);
    assert_eq!(second.done, 3, "only the n - k remaining moves run");
    assert!(second.skipped.is_empty());
    assert!(names.iter().all(|n| !exists(&fx.root, n)));
    let moves = fx.store.moves_of_run(first.run_id).unwrap();
    assert!(moves.iter().all(|m| m.state == MoveState::Done));
    assert_eq!(fx.store.runs(ws.id).unwrap()[0].state, "finished");
    assert!(
        continue_run(&fx.store, &ws, None, &|| false).is_err(),
        "a finished Run has nothing to continue"
    );
}

#[test]
fn items_changed_while_a_run_was_stopped_become_skipped_moves() {
    let mut fx = fixture(&["a.pdf", "b.pdf", "c.pdf"]);
    let ws = workspace::hand_over(&mut fx.store, &fx.root).unwrap();
    fx.store.set_structure(ws.id, &structure()).unwrap();
    let plan = make_plan(&fx.store, &ws, &ByExtension, RunKind::Manual, NOW).unwrap();
    let first = apply(&fx.store, &ws, &plan.moves, &stop_after(1)).unwrap();
    assert_eq!(first.done, 1);
    let left: Vec<String> = fx
        .store
        .moves_of_run(first.run_id)
        .unwrap()
        .into_iter()
        .filter(|m| m.state == MoveState::Planned)
        .map(|m| m.src)
        .collect();
    assert_eq!(left.len(), 2);

    fs::write(fx.root.join(&left[0]), "edited while the Run was stopped").unwrap();
    let second = continue_run(&fx.store, &ws, Some(first.run_id), &|| false).unwrap();
    assert_eq!(second.done, 1);
    assert_eq!(second.skipped.len(), 1);
    assert_eq!(second.skipped[0].0, left[0]);
    assert!(exists(&fx.root, &left[0]), "a changed Item stays in place");
    assert!(!exists(&fx.root, &left[1]));
    let skipped = fx
        .store
        .moves_of_run(first.run_id)
        .unwrap()
        .into_iter()
        .find(|m| m.src == left[0])
        .unwrap();
    assert_eq!(skipped.state, MoveState::Skipped);
    assert!(skipped.reason.is_some());
}

#[test]
fn items_excluded_while_a_run_was_stopped_become_skipped_moves() {
    let mut fx = fixture(&["a.pdf", "b.pdf"]);
    let ws = workspace::hand_over(&mut fx.store, &fx.root).unwrap();
    fx.store.set_structure(ws.id, &structure()).unwrap();
    let plan = make_plan(&fx.store, &ws, &ByExtension, RunKind::Manual, NOW).unwrap();
    let first = apply(&fx.store, &ws, &plan.moves, &stop_after(1)).unwrap();
    assert_eq!(first.done, 1);
    let left = fx
        .store
        .moves_of_run(first.run_id)
        .unwrap()
        .into_iter()
        .find(|m| m.state == MoveState::Planned)
        .unwrap();

    assert!(workspace::exclude(&fx.store, &ws, &left.src).unwrap());
    let second = continue_run(&fx.store, &ws, Some(first.run_id), &|| false).unwrap();
    assert_eq!(second.done, 0);
    assert_eq!(second.skipped.len(), 1);
    assert_eq!(second.skipped[0].0, left.src);
    assert!(
        exists(&fx.root, &left.src),
        "an excluded Item stays in place"
    );
    assert!(!exists(&fx.root, &left.dst));
    let skipped = fx
        .store
        .moves_of_run(first.run_id)
        .unwrap()
        .into_iter()
        .find(|m| m.id == left.id)
        .unwrap();
    assert_eq!(skipped.state, MoveState::Skipped);
    assert_eq!(
        skipped.reason.as_deref(),
        Some("the Item was excluded after approval")
    );
}

#[test]
fn undoing_one_move_leaves_the_rest_of_its_run() {
    let mut fx = fixture(&["invoice.pdf", "scan.pdf", "trip.jpg"]);
    let ws = workspace::hand_over(&mut fx.store, &fx.root).unwrap();
    fx.store.set_structure(ws.id, &structure()).unwrap();
    let plan = make_plan(&fx.store, &ws, &ByExtension, RunKind::Manual, NOW).unwrap();
    let report = apply(&fx.store, &ws, &plan.moves, &|| false).unwrap();
    assert_eq!(report.done, 3);
    let moves = fx.store.moves_of_run(report.run_id).unwrap();
    let id_of = |src: &str| moves.iter().find(|m| m.src == src).unwrap().id;

    let undo = undo_move(&fx.store, &ws, id_of("invoice.pdf")).unwrap();
    assert_eq!(undo.returned, 1);
    assert_eq!(undo.removed_dirs, 0, "書類 still holds scan.pdf");
    assert!(exists(&fx.root, "invoice.pdf"));
    assert!(exists(&fx.root, &format!("{LIBRARY}/書類/scan.pdf")));
    assert!(exists(&fx.root, &format!("{LIBRARY}/写真/trip.jpg")));

    let undo = undo_move(&fx.store, &ws, id_of("trip.jpg")).unwrap();
    assert_eq!(undo.returned, 1);
    assert_eq!(undo.removed_dirs, 1, "the emptied 写真 is removed");
    assert!(!exists(&fx.root, &format!("{LIBRARY}/写真")));
    assert!(exists(&fx.root, &format!("{LIBRARY}/書類/scan.pdf")));

    assert!(
        undo_move(&fx.store, &ws, id_of("trip.jpg")).is_err(),
        "an undone move cannot be undone again"
    );
    let states: Vec<_> = fx
        .store
        .moves_of_run(report.run_id)
        .unwrap()
        .into_iter()
        .map(|m| (m.src, m.state))
        .collect();
    assert!(states.contains(&("scan.pdf".into(), MoveState::Done)));
}

#[test]
fn undoing_a_stopped_run_drops_its_remaining_moves() {
    let mut fx = fixture(&["a.pdf", "b.pdf"]);
    let ws = workspace::hand_over(&mut fx.store, &fx.root).unwrap();
    fx.store.set_structure(ws.id, &structure()).unwrap();
    let plan = make_plan(&fx.store, &ws, &ByExtension, RunKind::Manual, NOW).unwrap();
    let first = apply(&fx.store, &ws, &plan.moves, &stop_after(1)).unwrap();
    let undo = undo_run(&fx.store, &ws, first.run_id).unwrap();
    assert_eq!(undo.returned, 1);
    assert!(exists(&fx.root, "a.pdf") && exists(&fx.root, "b.pdf"));
    assert!(continue_run(&fx.store, &ws, Some(first.run_id), &|| false).is_err());
}

#[test]
fn a_run_without_moves_is_recorded_and_undoing_it_does_nothing() {
    let mut fx = fixture(&["invoice.pdf"]);
    let ws = workspace::hand_over(&mut fx.store, &fx.root).unwrap();
    fx.store.set_structure(ws.id, &structure()).unwrap();
    let plan = make_plan(&fx.store, &ws, &ByExtension, RunKind::Manual, NOW).unwrap();
    let first = apply(&fx.store, &ws, &plan.moves, &|| false).unwrap();
    assert_eq!(first.done, 1);

    let empty = apply(&fx.store, &ws, &[], &|| false).unwrap();
    let runs = fx.store.runs(ws.id).unwrap();
    assert_eq!(runs.last().map(|r| r.id), Some(empty.run_id));
    assert_eq!(runs.last().unwrap().state, "finished");

    let undo = undo_run(&fx.store, &ws, empty.run_id).unwrap();
    assert_eq!((undo.returned, undo.removed_dirs), (0, 0));
    assert!(undo.kept.is_empty());
    assert!(exists(&fx.root, &format!("{LIBRARY}/書類/invoice.pdf")));
    assert!(continue_run(&fx.store, &ws, Some(empty.run_id), &|| false).is_err());

    // `undo` without a Run still returns the latest moves.
    assert_eq!(
        latest_run_with_moves(&fx.store, &ws).unwrap(),
        Some(first.run_id)
    );
}

#[test]
fn undoing_a_run_of_another_workspace_fails() {
    let mut fx = fixture(&[]);
    let ws = workspace::hand_over(&mut fx.store, &fx.root).unwrap();
    assert!(undo_run(&fx.store, &ws, 42).is_err());
}
