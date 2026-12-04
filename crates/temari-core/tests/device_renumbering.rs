//! A Workspace keeps its records when the file system's device number
//! changes, as it can after a restart on btrfs, LVM, or a network file system
//! (ADR 0004).

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use anyhow::Result;
use rusqlite::Connection;
use temari_core::classify::{Classifier, ItemFacts, Judgement};
use temari_core::identity::volume_of;
use temari_core::plan::{RunKind, make_plan};
use temari_core::run::{apply, undo_run};
use temari_core::store::Store;
use temari_core::structure::{Destination, Structure};
use temari_core::workspace::{self, Readiness, State};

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
    _tmp: tempfile::TempDir,
    root: PathBuf,
    state: PathBuf,
}

impl Fixture {
    /// A Workspace with a folder of the user's own, one Item moved into the
    /// Library by a Run, and one Item still loose.
    fn organized() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("ws");
        let state = tmp.path().join("state");
        fs::create_dir_all(root.join("mine")).unwrap();
        fs::write(root.join("a.txt"), "a").unwrap();
        let f = Self {
            _tmp: tmp,
            root,
            state,
        };
        let mut store = f.store();
        let ws = workspace::hand_over(&mut store, &f.root).unwrap();
        let structure = Structure {
            destinations: vec![Destination {
                name: "Docs".into(),
                description: "documents".into(),
                subdivisions: vec![],
            }],
        };
        store.set_structure(ws.id, &structure).unwrap();
        let plan = make_plan(&store, &ws, &AlwaysSure, RunKind::Manual, NOW).unwrap();
        apply(&store, &ws, &plan.moves, &|| false).unwrap();
        fs::write(f.root.join("b.txt"), "b").unwrap();
        f
    }

    fn store(&self) -> Store {
        Store::open(&self.state).unwrap()
    }

    fn db(&self) -> Connection {
        Connection::open(self.state.join("temari.db")).unwrap()
    }

    /// Rewrites the records as if they had been made while the file system
    /// had another device number.
    fn recorded_under_another_device(&self) -> i64 {
        let dev = fs::metadata(&self.root).unwrap().dev() as i64;
        let other = dev + 1;
        let db = self.db();
        for table in [
            "workspaces",
            "baseline",
            "sightings",
            "exclusions",
            "questions",
            "destination_folders",
            "moves",
        ] {
            db.execute(
                &format!("UPDATE {table} SET dev = ?2 WHERE dev = ?1"),
                [dev, other],
            )
            .unwrap();
        }
        other
    }
}

fn has_volume(path: &Path) -> bool {
    volume_of(path).is_some()
}

#[test]
fn a_workspace_is_recognized_after_its_device_number_changes() {
    let f = Fixture::organized();
    if !has_volume(&f.root) {
        return; // This file system has no identifier of its own.
    }
    f.recorded_under_another_device();

    let store = f.store();
    let ws = workspace::open(&store, &f.root).unwrap();

    assert_eq!(
        ws.id_on_disk.dev,
        fs::metadata(&f.root).unwrap().dev(),
        "the Workspace is recorded under the current device number"
    );
    // The user's own folder is still a Pre-existing Folder, not an Item.
    let items = workspace::scan(&store, &ws, NOW).unwrap();
    let names: Vec<&str> = items.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(names, ["b.txt"]);
    assert_eq!(items[0].state, State::Eligible);
    // The Run from before the change can still be undone.
    let run = store.runs(ws.id).unwrap()[0].id;
    let report = undo_run(&store, &ws, run).unwrap();
    assert_eq!(report.returned, 1);
    assert!(f.root.join("a.txt").exists());
}

#[test]
fn handing_the_folder_over_again_is_refused_after_its_device_number_changes() {
    let f = Fixture::organized();
    if !has_volume(&f.root) {
        return;
    }
    f.recorded_under_another_device();
    fs::remove_dir_all(f.root.join("Temari Library")).unwrap();

    let err = workspace::hand_over(&mut f.store(), &f.root).unwrap_err();

    assert!(err.to_string().contains("already a Workspace"), "{err}");
}

#[test]
fn a_folder_on_another_file_system_is_not_taken_for_the_workspace() {
    let f = Fixture::organized();
    if !has_volume(&f.root) {
        return;
    }
    f.recorded_under_another_device();
    f.db()
        .execute("UPDATE workspaces SET volume = volume + 1", [])
        .unwrap();

    let err = workspace::open(&f.store(), &f.root).unwrap_err();

    assert!(err.to_string().contains("is not a Workspace"), "{err}");
}

#[test]
fn records_without_a_volume_are_not_renumbered_and_gain_one_when_opened() {
    let f = Fixture::organized();
    if !has_volume(&f.root) {
        return;
    }
    f.db()
        .execute("UPDATE workspaces SET volume = NULL", [])
        .unwrap();

    // Opened under the recorded device number, the Workspace gains a volume.
    let ws = workspace::open(&f.store(), &f.root).unwrap();
    assert_eq!(ws.volume, volume_of(&f.root));

    // Without one, a changed device number cannot be told from another disk.
    f.db()
        .execute("UPDATE workspaces SET volume = NULL", [])
        .unwrap();
    f.recorded_under_another_device();
    let err = workspace::open(&f.store(), &f.root).unwrap_err();
    assert!(err.to_string().contains("is not a Workspace"), "{err}");
}
