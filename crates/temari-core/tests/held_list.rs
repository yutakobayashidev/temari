//! Suggestions for Held Items and the list that answers them in one edit
//! (ADR 0012).

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use rusqlite::Connection;
use temari_core::automatic::{self, Notifier, Outcome as AutoOutcome};
use temari_core::classify::{Classifier, ItemFacts, Judgement};
use temari_core::held_list::{self, Edited};
use temari_core::plan::{RunKind, make_plan};
use temari_core::questions;
use temari_core::run::{apply, undo_run};
use temari_core::store::{QuestionRecord, Store, Suggestion, WorkspaceRecord};
use temari_core::structure::{Destination, Structure};
use temari_core::workspace::{self, LIBRARY, Readiness};

/// Judges each Item by its name from a table: (Destination, confidence,
/// scope). Names not in the table go to "書類" with no confidence.
#[derive(Default)]
struct Table(RefCell<HashMap<String, (String, f64, f64)>>);

impl Table {
    fn set(&self, name: &str, destination: &str, confidence: f64, scope: f64) {
        self.0
            .borrow_mut()
            .insert(name.into(), (destination.into(), confidence, scope));
    }
}

impl Classifier for Table {
    fn judge(&self, items: &[ItemFacts], _: &[Destination]) -> Result<Vec<Judgement>> {
        let table = self.0.borrow();
        Ok(items
            .iter()
            .map(|i| {
                let (choice, confidence, scope) = table
                    .get(&i.name)
                    .cloned()
                    .unwrap_or_else(|| ("書類".into(), 0.0, 0.0));
                Judgement {
                    choice,
                    confidence,
                    scope,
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
    tmp: tempfile::TempDir,
    root: PathBuf,
    store: Store,
    ws: WorkspaceRecord,
    table: Table,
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
                    destinations: vec![
                        Destination::new("書類", "書類の説明"),
                        Destination::new("写真", "写真の説明"),
                    ],
                },
            )
            .unwrap();
        Fixture {
            tmp,
            root,
            store,
            ws,
            table: Table::default(),
        }
    }

    /// Makes a manual Plan and applies it, as a manual Run does.
    fn run(&self) {
        let plan = make_plan(&self.store, &self.ws, &self.table, RunKind::Manual, NOW).unwrap();
        apply(&self.store, &self.ws, &plan.moves, &|| false).unwrap();
    }

    fn open(&self) -> Vec<QuestionRecord> {
        questions::open(&self.store, &self.ws, NOW).unwrap()
    }

    fn suggestion(&self, name: &str) -> Option<Suggestion> {
        self.open()
            .into_iter()
            .find(|q| q.name == name)
            .unwrap_or_else(|| panic!("no open Question about {name}"))
            .suggestion
    }

    fn list(&self) -> String {
        held_list::render(&self.store.structure(self.ws.id).unwrap(), &self.open())
    }

    fn parse(&self, text: &str) -> Result<Edited> {
        held_list::parse(
            text,
            &self.store.structure(self.ws.id).unwrap(),
            &self.open(),
        )
    }

    fn apply(&mut self, text: &str) -> held_list::Applied {
        let edited = self.parse(text).unwrap();
        held_list::apply(&mut self.store, &self.ws, &edited, NOW, &|| false).unwrap()
    }

    fn exists(&self, rel: &str) -> bool {
        self.root.join(rel).exists()
    }
}

/// The non-comment lines of a list, with runs of spaces collapsed.
fn answers(list: &str) -> Vec<String> {
    list.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .collect()
}

#[test]
fn a_held_item_keeps_its_judgement_until_the_next_run_judges_it_again() {
    let fx = Fixture::new(&["draft.txt"]);
    fx.table.set("draft.txt", "書類", 0.8, 0.75);
    fx.run();
    assert_eq!(
        fx.suggestion("draft.txt"),
        Some(Suggestion {
            destination: "書類".into(),
            confidence: 0.8,
            scope: 0.75,
            by_content: false,
        })
    );

    fx.table.set("draft.txt", "写真", 0.5, 0.2);
    fx.run();
    let s = fx.suggestion("draft.txt").unwrap();
    assert_eq!((s.destination.as_str(), s.confidence), ("写真", 0.5));
    assert_eq!(fx.open().len(), 1);
}

#[test]
fn a_suggestion_follows_a_renamed_destination_and_is_dropped_with_a_removed_one() {
    let mut fx = Fixture::new(&["a.txt", "b.txt"]);
    fx.table.set("a.txt", "書類", 0.8, 0.8);
    fx.table.set("b.txt", "写真", 0.8, 0.8);
    fx.run();

    fx.store
        .rename_destination(fx.ws.id, "書類", "Papers")
        .unwrap();
    assert_eq!(fx.suggestion("a.txt").unwrap().destination, "Papers");

    fx.store.remove_destination(fx.ws.id, "写真").unwrap();
    assert_eq!(fx.suggestion("b.txt"), None);
    assert!(answers(&fx.list()).contains(&"later / b.txt".into()));
}

#[test]
fn records_from_before_suggestions_open_and_gain_one_on_the_next_run() {
    let fx = Fixture::new(&["draft.txt"]);
    fx.run();
    let db = Connection::open(fx.tmp.path().join("state/temari.db")).unwrap();
    for column in [
        "suggestion",
        "suggestion_confidence",
        "suggestion_scope",
        "suggestion_by_content",
    ] {
        db.execute(&format!("ALTER TABLE questions DROP COLUMN {column}"), [])
            .unwrap();
    }
    drop(db);

    // Opening the records adds the missing columns.
    let store = Store::open(&fx.tmp.path().join("state")).unwrap();
    assert_eq!(store.open_questions(fx.ws.id).unwrap()[0].suggestion, None);

    fx.table.set("draft.txt", "書類", 0.8, 0.8);
    fx.run();
    assert_eq!(fx.suggestion("draft.txt").unwrap().destination, "書類");
}

#[test]
fn the_list_prefills_strong_suggestions_and_comments_weak_ones() {
    let fx = Fixture::new(&["receipt.pdf", "photo.jpg", "notes.txt", "blob.bin"]);
    fx.table.set("receipt.pdf", "書類", 0.85, 0.9);
    fx.table.set("photo.jpg", "写真", 0.7, 0.7);
    // Confident but not settled by its name.
    fx.table.set("notes.txt", "書類", 0.8, 0.5);
    fx.run();

    let list = fx.list();
    assert_eq!(
        answers(&list),
        [
            "書類 / receipt.pdf",
            "写真 / photo.jpg",
            "later / blob.bin",
            "later / notes.txt",
        ],
        "{list}"
    );
    // Answers are padded to one column, counting a wide character as two.
    assert!(list.contains("\n書類  / receipt.pdf\n"), "{list}");
    let notes = list.find("later / notes.txt").unwrap();
    let comment = list[..notes].lines().last().unwrap();
    assert!(
        comment.starts_with("# maybe 書類 (confidence 0.80"),
        "{list}"
    );
    assert!(list.starts_with('#'));
    assert!(list.contains("Destinations: 書類, 写真"), "{list}");
}

#[test]
fn siblings_below_the_bar_take_the_answer_of_the_most_confident_sibling_above_it() {
    let fx = Fixture::new(&[
        "report.docx",
        "report (1).docx",
        "report-2.docx",
        "report-2024.docx",
        "other.docx",
    ]);
    fx.table.set("report.docx", "書類", 0.75, 0.8);
    fx.table.set("report (1).docx", "写真", 0.85, 0.9);
    fx.table.set("report-2.docx", "書類", 0.4, 0.3);
    fx.table.set("report-2024.docx", "書類", 0.4, 0.3);
    fx.run();

    let list = fx.list();
    let lines = answers(&list);
    // Each sibling clearing the bar keeps its own Suggestion.
    assert!(lines.contains(&"書類 / report.docx".into()), "{list}");
    assert!(lines.contains(&"写真 / report (1).docx".into()), "{list}");
    // "-2" is a copy mark, so this sibling takes the most confident answer.
    assert!(lines.contains(&"写真 / report-2.docx".into()), "{list}");
    assert!(
        list.contains("# like its sibling report (1).docx"),
        "{list}"
    );
    // "-2024" is not a copy mark.
    assert!(lines.contains(&"later / report-2024.docx".into()), "{list}");
    assert!(lines.contains(&"later / other.docx".into()), "{list}");
}

#[test]
fn applying_a_list_moves_excludes_and_leaves_the_rest_open_in_one_undoable_run() {
    let mut fx = Fixture::new(&["a.pdf", "b.pdf", "c.bin", "d.bin", "e.bin", "f.txt"]);
    fx.run();
    let runs_before = fx.store.runs(fx.ws.id).unwrap().len();

    let applied = fx.apply(
        "# a comment\n\
         書類 / a.pdf\n\
         写真 / b.pdf\n\
         exclude / c.bin\n\
         later / d.bin\n\
         + 音楽: 音声ファイル\n\
         音楽 / f.txt\n",
    );
    // e.bin's line was deleted.
    let report = applied.run.unwrap();
    assert_eq!(report.done, 3);
    assert_eq!(applied.excluded, 1);
    assert!(applied.not_done.is_empty(), "{:?}", applied.not_done);
    assert_eq!(fx.store.runs(fx.ws.id).unwrap().len(), runs_before + 1);
    assert!(fx.exists(&format!("{LIBRARY}/書類/a.pdf")));
    assert!(fx.exists(&format!("{LIBRARY}/写真/b.pdf")));
    assert!(fx.exists(&format!("{LIBRARY}/音楽/f.txt")));
    assert!(fx.store.structure(fx.ws.id).unwrap().get("音楽").is_some());

    let c = fx.store.exclusions(fx.ws.id).unwrap();
    assert_eq!(c.len(), 1);
    let names: Vec<String> = fx.open().into_iter().map(|q| q.name).collect();
    assert_eq!(names, ["d.bin", "e.bin"]);
    assert!(fx.exists("c.bin"));

    // The list's Run counts as a finished manual Run.
    assert_eq!(
        fx.store.last_finished_manual_run(fx.ws.id).unwrap(),
        Some(report.run_id)
    );

    let undone = undo_run(&fx.store, &fx.ws, report.run_id).unwrap();
    assert_eq!(undone.returned, 3);
    assert!(fx.exists("a.pdf") && fx.exists("b.pdf") && fx.exists("f.txt"));
}

#[test]
fn a_list_with_a_bad_answer_or_an_unknown_name_is_refused_whole() {
    let mut fx = Fixture::new(&["a.pdf", "b.pdf"]);
    fx.run();

    let err = fx
        .parse("書類 / a.pdf\nmisc / b.pdf\n書類 / gone.pdf\n")
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("line 2: \"misc\" is not a Destination"),
        "{err}"
    );
    assert!(err.contains("line 3: no open Question"), "{err}");

    // A new Destination is usable only below its line.
    let err = fx
        .parse("音楽 / a.pdf\n+ 音楽: 音声\n")
        .unwrap_err()
        .to_string();
    assert!(err.contains("line 1"), "{err}");
    let err = fx.parse("書類 / a.pdf\n書類 / a.pdf\n").unwrap_err();
    assert!(err.to_string().contains("more than once"), "{err}");
    let err = fx.parse("+ 書類: 重複\n").unwrap_err();
    assert!(err.to_string().contains("already a Destination"), "{err}");

    assert!(fx.exists("a.pdf") && fx.exists("b.pdf"));
    assert_eq!(fx.open().len(), 2);
    assert!(fx.store.structure(fx.ws.id).unwrap().get("音楽").is_none());

    // Answers are matched without regard to case.
    let applied = fx.apply("LATER / a.pdf\nExclude / b.pdf\n");
    assert!(applied.run.is_none());
    assert_eq!(applied.excluded, 1);
}

#[test]
fn an_item_that_changed_after_the_list_was_made_is_not_moved_and_stays_open() {
    let mut fx = Fixture::new(&["a.pdf", "b.pdf"]);
    fx.run();
    let edited = fx.parse("書類 / a.pdf\n書類 / b.pdf\n").unwrap();
    fs::remove_file(fx.root.join("b.pdf")).unwrap();

    let applied = held_list::apply(&mut fx.store, &fx.ws, &edited, NOW, &|| false).unwrap();
    assert_eq!(applied.run.unwrap().done, 1);
    assert_eq!(applied.not_done.len(), 1);
    assert_eq!(applied.not_done[0].0, "b.pdf");
    assert!(fx.open().is_empty());
}

#[test]
fn an_automatic_run_holds_an_item_whose_suggestion_clears_the_list_bar() {
    let fx = Fixture::new(&["first.pdf"]);
    fx.table.set("first.pdf", "書類", 0.99, 0.99);
    fx.run();
    automatic::enable(&fx.store, &fx.ws).unwrap();

    fs::write(fx.root.join("draft.txt"), b"draft").unwrap();
    fx.table.set("draft.txt", "書類", 0.9, 0.9);
    let outcome = automatic::run(&fx.store, &fx.ws, &fx.table, NOW, &Notifier::new(None)).unwrap();
    let AutoOutcome::Ran(r) = outcome else {
        panic!("{outcome:?}")
    };
    assert_eq!(r.held, 1);
    assert!(r.report.is_none());
    assert!(fx.exists("draft.txt"));
    assert_eq!(fx.suggestion("draft.txt").unwrap().confidence, 0.9);
}
