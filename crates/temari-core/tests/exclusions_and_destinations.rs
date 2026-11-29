use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use temari_core::classify::{Classifier, ItemFacts, Judgement, Thresholds};
use temari_core::plan::make_plan;
use temari_core::store::Store;
use temari_core::structure::{Destination, MAX_DESTINATIONS, Structure};
use temari_core::workspace::{self, Readiness, State};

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

/// Settles `.txt` files on "メモ" only when that Destination is offered.
struct NeedsMemo;

impl Classifier for NeedsMemo {
    fn judge(&self, items: &[ItemFacts], destinations: &[Destination]) -> Result<Vec<Judgement>> {
        let has_memo = destinations.iter().any(|d| d.name == "メモ");
        Ok(items
            .iter()
            .map(|i| {
                let sure = has_memo && i.extension == "txt";
                Judgement {
                    choice: if sure { "メモ" } else { "書類" }.into(),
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

fn destination(name: &str) -> Destination {
    Destination {
        name: name.into(),
        description: format!("{name}の説明"),
    }
}

fn structure(names: &[&str]) -> Structure {
    Structure {
        destinations: names.iter().map(|n| destination(n)).collect(),
    }
}

struct Fixture {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    store: Store,
    ws: temari_core::store::WorkspaceRecord,
}

fn fixture(files: &[&str], names: &[&str]) -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Downloads");
    fs::create_dir(&root).unwrap();
    fs::create_dir(root.join("My Projects")).unwrap();
    for f in files {
        fs::write(root.join(f), f.as_bytes()).unwrap();
    }
    let mut store = Store::open(&tmp.path().join("state")).unwrap();
    let ws = workspace::hand_over(&mut store, &root).unwrap();
    store.set_structure(ws.id, &structure(names)).unwrap();
    Fixture {
        root,
        store,
        ws,
        _tmp: tmp,
    }
}

fn names(items: &[temari_core::workspace::ScannedItem]) -> Vec<&str> {
    items.iter().map(|i| i.name.as_str()).collect()
}

#[test]
fn excluded_items_stay_out_of_the_plan_even_when_the_classifier_is_sure() {
    let fx = fixture(&["keep.pdf", "invoice.pdf"], &["書類"]);
    assert!(workspace::exclude(&fx.store, &fx.ws, "keep.pdf").unwrap());

    let plan = make_plan(&fx.store, &fx.ws, &AlwaysSure, Thresholds::MANUAL, NOW).unwrap();
    assert_eq!(
        plan.moves
            .iter()
            .map(|m| m.item.name.as_str())
            .collect::<Vec<_>>(),
        ["invoice.pdf"]
    );
    assert!(plan.held.is_empty(), "an excluded Item is not held either");
    assert_eq!(names(&plan.excluded), ["keep.pdf"]);
}

#[test]
fn an_exclusion_survives_renaming_the_item() {
    let fx = fixture(&["keep.pdf"], &["書類"]);
    workspace::exclude(&fx.store, &fx.ws, "keep.pdf").unwrap();
    fs::rename(fx.root.join("keep.pdf"), fx.root.join("renamed.pdf")).unwrap();

    let items = workspace::scan(&fx.store, &fx.ws, NOW).unwrap();
    assert_eq!(names(&items), ["renamed.pdf"]);
    assert_eq!(items[0].state, State::Excluded);
    let plan = make_plan(&fx.store, &fx.ws, &AlwaysSure, Thresholds::MANUAL, NOW).unwrap();
    assert!(plan.moves.is_empty());
}

#[test]
fn including_an_item_lets_it_be_planned_again() {
    let fx = fixture(&["keep.pdf"], &["書類"]);
    workspace::exclude(&fx.store, &fx.ws, "keep.pdf").unwrap();
    assert!(
        !workspace::exclude(&fx.store, &fx.ws, "keep.pdf").unwrap(),
        "excluding twice reports that it was already excluded"
    );
    workspace::include(&fx.store, &fx.ws, "keep.pdf").unwrap();
    assert!(workspace::include(&fx.store, &fx.ws, "keep.pdf").is_err());

    let plan = make_plan(&fx.store, &fx.ws, &AlwaysSure, Thresholds::MANUAL, NOW).unwrap();
    assert_eq!(plan.moves.len(), 1);
}

#[test]
fn only_items_directly_under_the_workspace_can_be_excluded() {
    let fx = fixture(&["keep.pdf"], &["書類"]);
    for name in [
        "missing.pdf",
        "My Projects",
        "Temari Library",
        "../keep.pdf",
    ] {
        assert!(
            workspace::exclude(&fx.store, &fx.ws, name).is_err(),
            "{name:?}"
        );
    }
}

#[test]
fn adding_a_destination_classifies_held_items_again() {
    let mut fx = fixture(&["notes.txt"], &["書類"]);
    let plan = make_plan(&fx.store, &fx.ws, &NeedsMemo, Thresholds::MANUAL, NOW).unwrap();
    assert_eq!(plan.held.len(), 1);
    assert_eq!(plan.held[0].item.name, "notes.txt");

    fx.store
        .add_destination(fx.ws.id, destination("メモ"))
        .unwrap();
    assert_eq!(
        fx.store.structure(fx.ws.id).unwrap(),
        structure(&["書類", "メモ"]),
        "the new Destination goes last and nothing else changes"
    );
    let plan = make_plan(&fx.store, &fx.ws, &NeedsMemo, Thresholds::MANUAL, NOW).unwrap();
    assert!(plan.held.is_empty());
    assert_eq!(plan.moves.len(), 1);
    assert_eq!(plan.moves[0].destination, "メモ");
}

#[test]
fn adding_a_destination_rejects_bad_names_duplicates_and_a_seventeenth() {
    let full: Vec<String> = (1..=MAX_DESTINATIONS).map(|i| format!("分類{i}")).collect();
    let full: Vec<&str> = full.iter().map(String::as_str).collect();
    let mut fx = fixture(&[], &full[..MAX_DESTINATIONS - 1]);

    for bad in ["", "..", "a/b", ".hidden", " pad"] {
        assert!(
            fx.store
                .add_destination(fx.ws.id, destination(bad))
                .is_err(),
            "{bad:?}"
        );
    }
    assert!(
        fx.store
            .add_destination(fx.ws.id, destination("分類1"))
            .is_err(),
        "a name already in the Structure"
    );
    fx.store
        .add_destination(fx.ws.id, destination(full[MAX_DESTINATIONS - 1]))
        .unwrap();
    assert!(
        fx.store
            .add_destination(fx.ws.id, destination("十七番目"))
            .is_err(),
        "the Structure is already at its limit"
    );
    assert_eq!(fx.store.structure(fx.ws.id).unwrap(), structure(&full));
}

#[test]
fn a_destination_cannot_be_added_before_a_structure_is_accepted() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Downloads");
    fs::create_dir(&root).unwrap();
    let mut store = Store::open(&tmp.path().join("state")).unwrap();
    let ws = workspace::hand_over(&mut store, &root).unwrap();
    assert!(store.add_destination(ws.id, destination("書類")).is_err());
}
