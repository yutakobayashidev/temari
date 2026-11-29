use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use anyhow::Result;
use temari_core::classify::{Classifier, ItemFacts, Judgement, Thresholds};
use temari_core::plan::make_plan;
use temari_core::run::{apply, undo_run};
use temari_core::store::Store;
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
            .map(|n| Destination {
                name: n.into(),
                description: format!("{n}の説明"),
            })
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

    let plan = make_plan(&fx.store, &ws, &ByExtension, Thresholds::MANUAL, NOW).unwrap();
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

    let report = apply(&fx.store, &ws, &plan.moves, &AtomicBool::new(false)).unwrap();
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
    let plan = make_plan(&fx.store, &ws, &ByExtension, Thresholds::MANUAL, NOW).unwrap();

    fs::write(fx.root.join("invoice.pdf"), "edited after approval, longer").unwrap();
    let report = apply(&fx.store, &ws, &plan.moves, &AtomicBool::new(false)).unwrap();
    assert_eq!(report.done, 0);
    assert_eq!(report.skipped.len(), 1);
    assert!(exists(&fx.root, "invoice.pdf"));
}

#[test]
fn a_stop_request_leaves_a_stopped_run() {
    let mut fx = fixture(&["invoice.pdf"]);
    let ws = workspace::hand_over(&mut fx.store, &fx.root).unwrap();
    fx.store.set_structure(ws.id, &structure()).unwrap();
    let plan = make_plan(&fx.store, &ws, &ByExtension, Thresholds::MANUAL, NOW).unwrap();
    let report = apply(&fx.store, &ws, &plan.moves, &AtomicBool::new(true)).unwrap();
    assert!(report.stopped);
    assert_eq!(report.done, 0);
    assert_eq!(fx.store.runs(ws.id).unwrap()[0].state, "stopped");
}

#[test]
fn items_returned_by_the_user_are_not_moved_again() {
    let mut fx = fixture(&["invoice.pdf", "scan.pdf"]);
    let ws = workspace::hand_over(&mut fx.store, &fx.root).unwrap();
    fx.store.set_structure(ws.id, &structure()).unwrap();
    let plan = make_plan(&fx.store, &ws, &ByExtension, Thresholds::MANUAL, NOW).unwrap();
    apply(&fx.store, &ws, &plan.moves, &AtomicBool::new(false)).unwrap();

    // The user moves one back, and returns an exact copy of the other.
    let lib = fx.root.join(LIBRARY).join("書類");
    fs::rename(lib.join("invoice.pdf"), fx.root.join("invoice.pdf")).unwrap();
    fs::copy(lib.join("scan.pdf"), fx.root.join("scan.pdf")).unwrap();

    let items = workspace::scan(&fx.store, &ws, NOW).unwrap();
    assert!(
        items.iter().all(|i| i.state == State::MovedBack),
        "{items:?}"
    );
    let plan = make_plan(&fx.store, &ws, &ByExtension, Thresholds::MANUAL, NOW).unwrap();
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
