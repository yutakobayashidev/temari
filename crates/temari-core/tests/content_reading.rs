//! Content Reading in Plans (ADR 0010): which Items are read, and when.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use temari_core::automatic::{self, Notifier, Outcome};
use temari_core::classify::{Classifier, ItemFacts, Judgement};
use temari_core::content::MAX_FILE_BYTES;
use temari_core::plan::{HoldReason, Plan, RunKind, make_plan};
use temari_core::run::apply;
use temari_core::store::{Store, WorkspaceRecord};
use temari_core::structure::{Destination, Structure};
use temari_core::workspace::{self, Readiness};

/// Settles `*.pdf` by name, and anything whose excerpt mentions an invoice.
/// Records every Item it is asked about, with the excerpt it received.
#[derive(Default)]
struct Recording {
    asked: RefCell<Vec<(String, Option<String>)>>,
}

impl Recording {
    fn asked_with_excerpt(&self) -> Vec<String> {
        self.asked
            .borrow()
            .iter()
            .filter(|(_, e)| e.is_some())
            .map(|(n, _)| n.clone())
            .collect()
    }
}

impl Classifier for Recording {
    fn judge(&self, items: &[ItemFacts], _: &[Destination]) -> Result<Vec<Judgement>> {
        Ok(items
            .iter()
            .map(|i| {
                self.asked
                    .borrow_mut()
                    .push((i.name.clone(), i.excerpt.clone()));
                let sure = i.extension == "pdf"
                    || i.excerpt.as_deref().is_some_and(|e| e.contains("請求書"));
                Judgement {
                    choice: "書類".into(),
                    confidence: if sure { 0.99 } else { 0.3 },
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

struct Fixture {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    store: Store,
    ws: WorkspaceRecord,
}

/// A Workspace with an invoice settled by name, an invoice whose name says
/// nothing, a file too large to read, a file that cannot be read, an image
/// with only its size, and a folder.
fn fixture() -> Fixture {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("Downloads");
    fs::create_dir(&root).unwrap();
    fs::write(root.join("invoice.pdf"), "請求書").unwrap();
    fs::write(
        root.join("document (3).txt"),
        "請求書\n株式会社サンプル 御中",
    )
    .unwrap();
    fs::write(root.join("huge.txt"), "請求書").unwrap();
    fs::OpenOptions::new()
        .write(true)
        .open(root.join("huge.txt"))
        .unwrap()
        .set_len(MAX_FILE_BYTES + 1)
        .unwrap();
    fs::write(root.join("blob.txt"), "\0\u{1}請求書").unwrap();
    fs::write(root.join("image (1).png"), png_with_only_its_size()).unwrap();
    let mut store = Store::open(&tmp.path().join("state")).unwrap();
    let ws = workspace::hand_over(&mut store, &root).unwrap();
    // A folder that appears after handover is an Item, but has no contents to read.
    fs::create_dir(root.join("請求書")).unwrap();
    store
        .set_structure(
            ws.id,
            &Structure {
                destinations: vec![Destination {
                    name: "書類".into(),
                    description: "請求書や契約書".into(),
                }],
            },
        )
        .unwrap();
    Fixture {
        root,
        store,
        ws,
        _tmp: tmp,
    }
}

fn png_with_only_its_size() -> Vec<u8> {
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    out.extend_from_slice(&13u32.to_be_bytes());
    out.extend_from_slice(b"IHDR");
    out.extend_from_slice(&640u32.to_be_bytes());
    out.extend_from_slice(&480u32.to_be_bytes());
    out.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0]);
    out.extend_from_slice(&0u32.to_be_bytes());
    out.extend_from_slice(b"IEND");
    out.extend_from_slice(&[0, 0, 0, 0]);
    out
}

fn moved(plan: &Plan) -> Vec<(&str, bool)> {
    let mut m: Vec<_> = plan
        .moves
        .iter()
        .map(|m| (m.item.name.as_str(), m.by_content))
        .collect();
    m.sort();
    m
}

fn held(plan: &Plan) -> Vec<&str> {
    let mut h: Vec<_> = plan
        .held
        .iter()
        .filter(|h| h.reason == HoldReason::Unclear)
        .map(|h| h.item.name.as_str())
        .collect();
    h.sort();
    h
}

#[test]
fn without_consent_no_excerpt_reaches_the_classifier() {
    let fx = fixture();
    assert!(!fx.store.content_reading(fx.ws.id).unwrap());
    let classifier = Recording::default();
    let plan = make_plan(&fx.store, &fx.ws, &classifier, RunKind::Manual, NOW).unwrap();
    assert!(classifier.asked_with_excerpt().is_empty());
    assert_eq!(moved(&plan), [("invoice.pdf", false)]);
    assert!(held(&plan).contains(&"document (3).txt"));
}

#[test]
fn with_consent_only_items_the_name_leaves_unclear_are_read() {
    let fx = fixture();
    assert!(workspace::set_content_reading(&fx.store, &fx.ws, true).unwrap());
    let classifier = Recording::default();
    let plan = make_plan(&fx.store, &fx.ws, &classifier, RunKind::Manual, NOW).unwrap();

    assert_eq!(
        classifier.asked_with_excerpt(),
        ["document (3).txt"],
        "a name that settles is not read, and empty excerpts are not sent"
    );
    let excerpt = classifier
        .asked
        .borrow()
        .iter()
        .find_map(|(n, e)| (n == "document (3).txt").then(|| e.clone()).flatten());
    assert_eq!(excerpt.as_deref(), Some("請求書\n株式会社サンプル 御中"));

    assert_eq!(
        moved(&plan),
        [("document (3).txt", true), ("invoice.pdf", false)]
    );
    assert_eq!(
        held(&plan),
        ["blob.txt", "huge.txt", "image (1).png", "請求書"],
        "too large, unreadable, size-only images, and folders stay held"
    );
    assert!(
        fx.root.join("document (3).txt").exists(),
        "a Plan moves nothing"
    );
}

#[test]
fn automatic_runs_never_read_contents() {
    let fx = fixture();
    workspace::set_content_reading(&fx.store, &fx.ws, true).unwrap();
    let classifier = Recording::default();
    let plan = make_plan(&fx.store, &fx.ws, &classifier, RunKind::Automatic, NOW).unwrap();
    assert!(classifier.asked_with_excerpt().is_empty());
    assert_eq!(moved(&plan), [("invoice.pdf", false)]);
}

#[test]
fn disabling_stops_reading_again() {
    let fx = fixture();
    workspace::set_content_reading(&fx.store, &fx.ws, true).unwrap();
    assert!(fx.store.content_reading(fx.ws.id).unwrap());
    assert!(workspace::set_content_reading(&fx.store, &fx.ws, false).unwrap());
    assert!(!workspace::set_content_reading(&fx.store, &fx.ws, false).unwrap());
    let classifier = Recording::default();
    make_plan(&fx.store, &fx.ws, &classifier, RunKind::Manual, NOW).unwrap();
    assert!(classifier.asked_with_excerpt().is_empty());
}

#[test]
fn scheduled_automatic_runs_never_read_contents() {
    let fx = fixture();
    let plan = make_plan(
        &fx.store,
        &fx.ws,
        &Recording::default(),
        RunKind::Manual,
        NOW,
    )
    .unwrap();
    apply(&fx.store, &fx.ws, &plan.moves, &|| false).unwrap();
    automatic::enable(&fx.store, &fx.ws).unwrap();
    workspace::set_content_reading(&fx.store, &fx.ws, true).unwrap();

    let classifier = Recording::default();
    let outcome =
        automatic::run(&fx.store, &fx.ws, &classifier, NOW, &Notifier::new(None)).unwrap();
    assert!(matches!(outcome, Outcome::Ran(_)), "{outcome:?}");
    assert!(!classifier.asked.borrow().is_empty());
    assert!(classifier.asked_with_excerpt().is_empty());
    assert!(
        fx.root.join("document (3).txt").exists(),
        "its name alone does not settle it"
    );
}
