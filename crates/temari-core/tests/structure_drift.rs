use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use temari_core::classify::{Classifier, ItemFacts, Judgement};
use temari_core::drift::{self, Drift, DriftKind, DriftOutcome};
use temari_core::plan::{HoldReason, Plan, PlannedMove, RunKind, make_plan};
use temari_core::run::{apply, continue_run, undo_run};
use temari_core::store::{DriftQuestionRecord, Store, WorkspaceRecord};
use temari_core::structure::{Destination, Structure};
use temari_core::workspace::{self, LIBRARY, Readiness, State};

/// Settles `.pdf` on "書類" whenever that Destination is offered. Everything
/// else is held.
struct Fake;

impl Classifier for Fake {
    fn judge(&self, items: &[ItemFacts], destinations: &[Destination]) -> Result<Vec<Judgement>> {
        let target = destinations
            .iter()
            .find(|d| d.name == "書類" || d.name == "Docs")
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "書類".into());
        Ok(items
            .iter()
            .map(|i| {
                let sure = i.extension == "pdf";
                Judgement {
                    choice: target.clone(),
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

struct Fixture {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    store: Store,
    ws: WorkspaceRecord,
    first_run: i64,
}

impl Fixture {
    /// A Workspace whose first Run moved `first.pdf` into "書類", and which
    /// now has `second.pdf` waiting to go to the same Destination.
    fn organized() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Downloads");
        fs::create_dir(&root).unwrap();
        fs::write(root.join("first.pdf"), "first").unwrap();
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
        let plan = make_plan(&store, &ws, &Fake, RunKind::Manual, NOW).unwrap();
        let report = apply(&store, &ws, &plan.moves, &|| false).unwrap();
        assert_eq!(report.done, 1);
        fs::write(root.join("second.pdf"), "second").unwrap();
        Fixture {
            root,
            store,
            ws,
            first_run: report.run_id,
            _tmp: tmp,
        }
    }

    fn lib(&self, rel: &str) -> PathBuf {
        self.root.join(LIBRARY).join(rel)
    }

    fn rename_in_library(&self, from: &str, to: &str) {
        fs::rename(self.lib(from), self.lib(to)).unwrap();
    }

    fn plan(&self) -> Plan {
        make_plan(&self.store, &self.ws, &Fake, RunKind::Manual, NOW).unwrap()
    }

    fn drift_questions(&self) -> Vec<(DriftQuestionRecord, Drift)> {
        drift::open(&self.store, &self.ws).unwrap()
    }

    fn only_question(&self) -> DriftQuestionRecord {
        let open = self.drift_questions();
        assert_eq!(open.len(), 1, "{open:?}");
        open[0].0.clone()
    }

    fn names(&self) -> Vec<String> {
        self.store
            .structure(self.ws.id)
            .unwrap()
            .destinations
            .into_iter()
            .map(|d| d.name)
            .collect()
    }

    /// The next Plan has no Drift and moves `second.pdf` to `dst`; applying
    /// it puts the file there.
    fn assert_second_moves_to(&self, dst: &str) {
        let plan = self.plan();
        assert!(plan.drifts.is_empty(), "{:?}", plan.drifts);
        assert_eq!(plan.moves.len(), 1, "{:?}", plan.held);
        assert_eq!(plan.moves[0].dst, format!("{LIBRARY}/{dst}"));
        apply(&self.store, &self.ws, &plan.moves, &|| false).unwrap();
        assert!(self.root.join(LIBRARY).join(dst).exists());
        assert_eq!(self.store.open_question_count(self.ws.id).unwrap(), 0);
    }
}

#[test]
fn renaming_a_destination_folder_holds_items_bound_for_it() {
    let fx = Fixture::organized();
    fx.rename_in_library("書類", "Docs");

    let plan = fx.plan();
    assert!(
        plan.moves.is_empty(),
        "nothing moves into a drifted Destination"
    );
    assert_eq!(plan.held.len(), 1);
    assert_eq!(plan.held[0].item.name, "second.pdf");
    assert_eq!(plan.held[0].reason, HoldReason::Drift);
    assert_eq!(
        plan.drifts,
        [Drift {
            destination: "書類".into(),
            kind: DriftKind::Renamed { to: "Docs".into() },
        }]
    );
    assert!(!fx.lib("書類").exists(), "the old name is not made again");
    assert_eq!(
        fx.store.open_question_count(fx.ws.id).unwrap(),
        1,
        "one Question for the Drift, none for the Item it holds"
    );

    fx.plan();
    assert_eq!(fx.drift_questions().len(), 1, "one Question per Drift");
}

#[test]
fn a_plan_approved_before_the_rename_does_not_recreate_the_folder() {
    let fx = Fixture::organized();
    let plan = fx.plan();
    assert_eq!(plan.moves.len(), 1);
    fx.rename_in_library("書類", "Docs");

    let report = apply(&fx.store, &fx.ws, &plan.moves, &|| false).unwrap();
    assert_eq!(report.done, 0);
    assert_eq!(report.skipped.len(), 1, "it becomes a Skipped Move");
    assert!(fx.root.join("second.pdf").exists());
    assert!(!fx.lib("書類").exists());
}

#[test]
fn continuing_a_stopped_run_skips_moves_into_a_drifted_destination() {
    let fx = Fixture::organized();
    let plan = fx.plan();
    assert_eq!(plan.moves.len(), 1);
    let stopped = apply(&fx.store, &fx.ws, &plan.moves, &|| true).unwrap();
    assert!(stopped.stopped);
    fx.rename_in_library("書類", "Docs");

    let report = continue_run(&fx.store, &fx.ws, None, &|| false).unwrap();
    assert_eq!(report.run_id, stopped.run_id);
    assert_eq!(report.done, 0);
    assert_eq!(report.skipped.len(), 1, "it becomes a Skipped Move");
    assert!(fx.root.join("second.pdf").exists());
    assert!(!fx.lib("書類").exists(), "the old name is not made again");
}

#[test]
fn adopting_the_new_name_renames_the_destination() {
    let mut fx = Fixture::organized();
    fx.rename_in_library("書類", "Docs");
    fx.plan();
    let q = fx.only_question();

    assert_eq!(
        drift::adopt(&mut fx.store, &fx.ws, &q).unwrap(),
        DriftOutcome::Resolved
    );
    assert_eq!(fx.names(), ["Docs", "写真"], "the position is kept");
    fx.assert_second_moves_to("Docs/second.pdf");

    // Records of earlier moves follow the new name, so Undo still works.
    let undo = undo_run(&fx.store, &fx.ws, fx.first_run).unwrap();
    assert_eq!(undo.returned, 1, "{:?}", undo.kept);
    assert!(fx.root.join("first.pdf").exists());
}

#[test]
fn recreating_the_folder_keeps_the_renamed_one_as_it_is() {
    let fx = Fixture::organized();
    fx.rename_in_library("書類", "Docs");
    fx.plan();
    let q = fx.only_question();

    assert_eq!(
        drift::recreate(&fx.store, &fx.ws, &q).unwrap(),
        DriftOutcome::Resolved
    );
    assert!(fx.lib("書類").is_dir());
    assert!(
        fx.lib("Docs/first.pdf").exists(),
        "the renamed folder is untouched"
    );
    assert_eq!(fx.names(), ["書類", "写真"]);
    fx.assert_second_moves_to("書類/second.pdf");
}

#[test]
fn removing_the_destination_leaves_its_folder_and_items() {
    let mut fx = Fixture::organized();
    fx.rename_in_library("書類", "Docs");
    fx.plan();
    let q = fx.only_question();

    assert_eq!(
        drift::remove(&mut fx.store, &fx.ws, &q).unwrap(),
        DriftOutcome::Resolved
    );
    assert_eq!(fx.names(), ["写真"]);
    assert!(fx.lib("Docs/first.pdf").exists());

    let plan = fx.plan();
    assert!(plan.drifts.is_empty());
    assert!(plan.moves.is_empty());
    assert_eq!(
        plan.held.len(),
        1,
        "no Destination fits second.pdf any more"
    );
    assert_eq!(plan.held[0].reason, HoldReason::Unclear);
    assert!(fx.drift_questions().is_empty());
}

#[test]
fn a_destination_folder_moved_out_of_the_library_is_not_organized() {
    let mut fx = Fixture::organized();
    fs::rename(fx.lib("書類"), fx.root.join("書類 old")).unwrap();

    let plan = fx.plan();
    assert_eq!(
        plan.drifts[0].kind,
        DriftKind::MovedOut {
            to: "書類 old".into()
        }
    );
    assert!(
        plan.moves.iter().all(|m| m.item.name != "書類 old")
            && plan.held.iter().all(|h| h.item.name != "書類 old"),
        "the moved-out folder is not an Item while it is drifted"
    );

    let q = fx.only_question();
    assert!(
        matches!(
            drift::adopt(&mut fx.store, &fx.ws, &q).unwrap(),
            DriftOutcome::NotResolved(_)
        ),
        "only a folder renamed within the Library can be adopted"
    );
    assert_eq!(
        drift::remove(&mut fx.store, &fx.ws, &q).unwrap(),
        DriftOutcome::Resolved
    );
    let items = workspace::scan(&fx.store, &fx.ws, NOW).unwrap();
    let old = items.iter().find(|i| i.name == "書類 old").unwrap();
    assert_eq!(
        old.state,
        State::Excluded,
        "Items Temari organized are not organized again"
    );
}

#[test]
fn a_removed_folder_is_drift_until_the_user_puts_it_back() {
    let fx = Fixture::organized();
    let hidden = fx.root.parent().unwrap().join("elsewhere");
    fs::rename(fx.lib("書類"), &hidden).unwrap();

    let plan = fx.plan();
    assert_eq!(plan.drifts[0].kind, DriftKind::Missing);
    assert!(plan.moves.is_empty());

    fs::rename(&hidden, fx.lib("書類")).unwrap();
    assert!(fx.drift_questions().is_empty(), "the Question closes");
    fx.assert_second_moves_to("書類/second.pdf");
}

#[test]
fn a_folder_removed_by_undo_is_not_drift() {
    let fx = Fixture::organized();
    let undo = undo_run(&fx.store, &fx.ws, fx.first_run).unwrap();
    assert_eq!(undo.returned, 1);
    assert!(!fx.lib("書類").exists());

    let plan = fx.plan();
    assert!(plan.drifts.is_empty());
    assert_eq!(plan.moves.len(), 2, "Temari makes the folder again");
}

#[test]
fn a_folder_renamed_to_another_destination_name_is_not_used_for_it() {
    let fx = Fixture::organized();
    fx.rename_in_library("書類", "写真");
    fs::write(fx.root.join("photo.jpg"), "photo").unwrap();

    let plan = fx.plan();
    assert_eq!(
        plan.drifts[0].kind,
        DriftKind::Renamed {
            to: "写真".into()
        }
    );

    let item = workspace::scan(&fx.store, &fx.ws, NOW)
        .unwrap()
        .into_iter()
        .find(|i| i.name == "photo.jpg")
        .unwrap();
    let to_photos = PlannedMove {
        item,
        destination: "写真".into(),
        dst: format!("{LIBRARY}/写真/photo.jpg"),
        by_content: false,
    };
    let report = apply(&fx.store, &fx.ws, &[to_photos], &|| false).unwrap();
    assert_eq!(report.done, 0, "書類's folder does not take 写真's Items");
    assert!(fx.root.join("photo.jpg").exists());
}
