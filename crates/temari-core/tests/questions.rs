use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use temari_core::classify::{Classifier, ItemFacts, Judgement};
use temari_core::plan::{RunKind, make_plan, preview_plan};
use temari_core::questions::{self, Outcome};
use temari_core::run::{apply, undo_run};
use temari_core::store::{QuestionRecord, Store, WorkspaceRecord};
use temari_core::structure::{Destination, Structure};
use temari_core::workspace::{self, LIBRARY, Readiness};

/// Settles `.pdf` on "書類", and `.txt` on "メモ" when that Destination is
/// offered. Everything else is held.
struct Fake;

impl Classifier for Fake {
    fn judge(&self, items: &[ItemFacts], destinations: &[Destination]) -> Result<Vec<Judgement>> {
        let has_memo = destinations.iter().any(|d| d.name == "メモ");
        Ok(items
            .iter()
            .map(|i| {
                let sure = i.extension == "pdf" || (has_memo && i.extension == "txt");
                Judgement {
                    choice: if i.extension == "txt" && has_memo {
                        "メモ"
                    } else {
                        "書類"
                    }
                    .into(),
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
    Destination::new(name, format!("{name}の説明"))
}

struct Fixture {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    store: Store,
    ws: WorkspaceRecord,
}

impl Fixture {
    fn new(files: &[&str]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Downloads");
        fs::create_dir(&root).unwrap();
        for f in files {
            fs::write(root.join(f), f.as_bytes()).unwrap();
        }
        let mut store = Store::open(&tmp.path().join("state")).unwrap();
        let ws = workspace::hand_over(&mut store, &root).unwrap();
        store
            .set_structure(
                ws.id,
                &Structure {
                    destinations: vec![destination("書類"), destination("写真")],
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

    fn plan(&self) -> temari_core::plan::Plan {
        make_plan(&self.store, &self.ws, &Fake, RunKind::Manual, NOW).unwrap()
    }

    fn open(&self) -> Vec<QuestionRecord> {
        questions::open(&self.store, &self.ws, NOW).unwrap()
    }

    fn open_names(&self) -> Vec<String> {
        self.open().into_iter().map(|q| q.name).collect()
    }

    fn exists(&self, rel: &str) -> bool {
        self.root.join(rel).exists()
    }
}

#[test]
fn previewing_held_items_keeps_the_question_count_until_a_manual_run() {
    let fx = Fixture::new(&["blob.bin"]);
    fx.plan();
    assert_eq!(fx.open_names(), ["blob.bin"]);

    fs::write(fx.root.join("notes.txt"), b"notes").unwrap();
    let before = fx.open();
    let count = fx.store.open_question_count(fx.ws.id).unwrap();
    let preview = preview_plan(&fx.store, &fx.ws, &Fake, RunKind::Manual, NOW).unwrap();
    assert!(preview.held.iter().any(|h| h.item.name == "notes.txt"));
    assert_eq!(fx.store.open_question_count(fx.ws.id).unwrap(), count);
    assert_eq!(fx.open()[0].id, before[0].id);

    let plan = fx.plan();
    apply(&fx.store, &fx.ws, &plan.moves, &|| false).unwrap();
    assert_eq!(fx.open_names(), ["blob.bin", "notes.txt"]);
    assert!(fx.exists("notes.txt"));
}

#[test]
fn making_plans_opens_one_question_per_held_item() {
    let fx = Fixture::new(&["invoice.pdf", "notes.txt", "blob.bin"]);
    fx.plan();
    assert_eq!(fx.open_names(), ["blob.bin", "notes.txt"]);

    fx.plan();
    assert_eq!(
        fx.store.open_question_count(fx.ws.id).unwrap(),
        2,
        "a second Plan does not open a second Question for the same Item"
    );

    fs::rename(fx.root.join("blob.bin"), fx.root.join("renamed.bin")).unwrap();
    fx.plan();
    assert_eq!(
        fx.open_names(),
        ["renamed.bin", "notes.txt"],
        "a renamed Item keeps its Question"
    );
}

#[test]
fn moving_to_an_existing_destination_is_kept_and_can_be_undone() {
    let fx = Fixture::new(&["blob.bin"]);
    fx.plan();
    let q = &fx.open()[0];

    let outcome = questions::move_to(&fx.store, &fx.ws, q, "写真", NOW).unwrap();
    let Outcome::Moved { run_id, dst } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(dst, format!("{LIBRARY}/写真/blob.bin"));
    assert!(fx.exists(&dst) && !fx.exists("blob.bin"));
    assert!(
        fx.open().is_empty(),
        "an answered Question is not asked again"
    );

    let moves = fx.store.moves_of_run(run_id).unwrap();
    assert_eq!(moves.len(), 1, "the move is recorded like any other");

    let undo = undo_run(&fx.store, &fx.ws, run_id).unwrap();
    assert_eq!(undo.returned, 1);
    assert!(fx.exists("blob.bin") && !fx.exists(LIBRARY));

    // Undo takes the answer back, like any undone move: the Item is held
    // again and gets a new Question, while the answered one stays answered.
    fx.plan();
    let again = fx.open();
    assert_eq!(again.len(), 1);
    assert_ne!(again[0].id, q.id);
}

#[test]
fn moving_to_an_unknown_destination_is_refused() {
    let fx = Fixture::new(&["blob.bin"]);
    fx.plan();
    let q = &fx.open()[0];
    assert!(questions::move_to(&fx.store, &fx.ws, q, "存在しない", NOW).is_err());
    assert!(fx.exists("blob.bin"));
    assert_eq!(fx.open().len(), 1);
}

#[test]
fn excluding_keeps_the_item_out_of_later_plans() {
    let fx = Fixture::new(&["blob.bin"]);
    fx.plan();
    let q = &fx.open()[0];

    assert_eq!(
        questions::exclude(&fx.store, &fx.ws, q).unwrap(),
        Outcome::Excluded
    );
    assert!(fx.exists("blob.bin"));
    assert!(fx.open().is_empty());

    let plan = fx.plan();
    assert_eq!(plan.excluded.len(), 1);
    assert!(plan.held.is_empty());
    assert!(fx.open().is_empty());
}

#[test]
fn adding_a_destination_for_the_item_moves_it_there_and_can_be_undone() {
    let mut fx = Fixture::new(&["blob.bin"]);
    fx.plan();
    let q = fx.open().remove(0);

    let outcome =
        questions::add_destination_and_move(&mut fx.store, &fx.ws, &q, destination("資料"), NOW)
            .unwrap();
    let Outcome::Moved { run_id, dst } = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(dst, format!("{LIBRARY}/資料/blob.bin"));
    assert!(fx.exists(&dst));
    assert!(fx.store.structure(fx.ws.id).unwrap().get("資料").is_some());
    assert!(fx.open().is_empty());

    let undo = undo_run(&fx.store, &fx.ws, run_id).unwrap();
    assert_eq!(undo.returned, 1);
    assert!(fx.exists("blob.bin"));
    assert!(
        !fx.exists(&format!("{LIBRARY}/資料")),
        "the empty folder made for the move is removed"
    );
}

#[test]
fn an_invalid_new_destination_changes_nothing() {
    let mut fx = Fixture::new(&["blob.bin"]);
    fx.plan();
    let q = fx.open().remove(0);
    for bad in ["書類", "a/b", ""] {
        assert!(
            questions::add_destination_and_move(&mut fx.store, &fx.ws, &q, destination(bad), NOW)
                .is_err(),
            "{bad:?}"
        );
    }
    assert_eq!(fx.store.structure(fx.ws.id).unwrap().destinations.len(), 2);
    assert!(fx.exists("blob.bin"));
    assert_eq!(fx.open().len(), 1);
}

#[test]
fn later_leaves_the_question_open_without_a_second_one() {
    let fx = Fixture::new(&["blob.bin"]);
    fx.plan();
    let before = fx.open();
    // "Later" stores nothing; the next Plan finds the same open Question.
    fx.plan();
    let after = fx.open();
    assert_eq!(after.len(), 1);
    assert_eq!(after[0].id, before[0].id);
}

#[test]
fn an_item_that_is_still_changing_is_not_moved() {
    let fx = Fixture::new(&["blob.bin"]);
    fx.plan();
    let q = &fx.open()[0];
    let strict = Readiness {
        wait_secs: 0,
        stable_secs: 3600,
    };
    let outcome = questions::move_to(&fx.store, &fx.ws, q, "書類", strict).unwrap();
    assert!(matches!(outcome, Outcome::NotMoved(_)), "{outcome:?}");
    assert!(fx.exists("blob.bin"));
    assert_eq!(fx.open().len(), 1, "the Question stays open");
}

#[test]
fn questions_close_when_items_leave_or_are_excluded() {
    let mut fx = Fixture::new(&["gone.bin", "kept.bin", "notes.txt"]);
    fx.plan();
    assert_eq!(fx.open().len(), 3);

    fs::remove_file(fx.root.join("gone.bin")).unwrap();
    workspace::exclude(&fx.store, &fx.ws, "kept.bin").unwrap();
    assert_eq!(fx.open_names(), ["notes.txt"]);

    // A Destination added later settles the Item; moving it closes its Question.
    fx.store
        .add_destination(fx.ws.id, destination("メモ"))
        .unwrap();
    let plan = fx.plan();
    assert_eq!(plan.moves.len(), 1);
    assert_eq!(
        fx.open_names(),
        ["notes.txt"],
        "a planned move alone closes nothing"
    );
    apply(&fx.store, &fx.ws, &plan.moves, &|| false).unwrap();
    assert_eq!(fx.store.open_question_count(fx.ws.id).unwrap(), 0);
}

#[test]
fn answering_a_question_about_a_vanished_item_closes_it() {
    let fx = Fixture::new(&["blob.bin"]);
    fx.plan();
    let q = &fx.open()[0];
    fs::remove_file(fx.root.join("blob.bin")).unwrap();
    let outcome = questions::move_to(&fx.store, &fx.ws, q, "書類", NOW).unwrap();
    assert!(matches!(outcome, Outcome::Closed(_)), "{outcome:?}");
    assert_eq!(fx.store.open_question_count(fx.ws.id).unwrap(), 0);
}
