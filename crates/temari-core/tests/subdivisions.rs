use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use temari_core::automatic::{self, Notifier, Outcome};
use temari_core::classify::{Classifier, ItemFacts, Judgement, SUBDIVISION_MIN_ITEMS, Thresholds};
use temari_core::drift::{self, DriftKind, DriftOutcome};
use temari_core::plan::{HoldReason, make_plan};
use temari_core::run::{apply, undo_run};
use temari_core::split::{self, SplitProposal};
use temari_core::store::{Store, WorkspaceRecord};
use temari_core::structure::{Destination, Structure, Subdivision};
use temari_core::workspace::{self, LIBRARY, Readiness};

const MONEY: &str = "お金の書類";
const BILLS: &str = "請求書";
const RECEIPTS: &str = "領収書・レシート";

/// Settles every `.pdf` on "お金の書類" when Destinations are offered.
/// Among Subdivisions, settles names starting with `inv` on "請求書", `rcpt`
/// on "領収書・レシート", and `proj` on "案件A", when offered; anything else
/// is unclear.
struct Fake;

impl Classifier for Fake {
    fn judge(&self, items: &[ItemFacts], choices: &[Destination]) -> Result<Vec<Judgement>> {
        let offered = |name: &str| choices.iter().any(|c| c.name == name);
        Ok(items
            .iter()
            .map(|i| {
                let sure = if offered(MONEY) {
                    (i.extension == "pdf").then_some(MONEY)
                } else {
                    [("inv", BILLS), ("rcpt", RECEIPTS), ("proj", "案件A")]
                        .into_iter()
                        .find(|(prefix, name)| i.name.starts_with(prefix) && offered(name))
                        .map(|(_, name)| name)
                };
                match sure {
                    Some(name) => Judgement {
                        choice: name.into(),
                        confidence: 0.99,
                        scope: 0.95,
                    },
                    None => Judgement {
                        choice: choices[0].name.clone(),
                        confidence: 0.3,
                        scope: 0.1,
                    },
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

impl Fixture {
    /// A Workspace whose Structure has "お金の書類" and "写真", and whose
    /// first manual Run moved `first.pdf` into "お金の書類".
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Downloads");
        fs::create_dir(&root).unwrap();
        let mut store = Store::open(&tmp.path().join("state")).unwrap();
        let ws = workspace::hand_over(&mut store, &root).unwrap();
        store
            .set_structure(
                ws.id,
                &Structure {
                    destinations: vec![
                        Destination::new(MONEY, "領収書や請求書"),
                        Destination::new("写真", "写真と画像"),
                    ],
                },
            )
            .unwrap();
        let fx = Fixture {
            _tmp: tmp,
            root,
            store,
            ws,
        };
        fx.add("first.pdf");
        let report = fx.manual_run();
        assert_eq!(report, 1);
        fx
    }

    fn add(&self, name: &str) {
        fs::write(self.root.join(name), name).unwrap();
    }

    fn money(&self) -> PathBuf {
        self.root.join(LIBRARY).join(MONEY)
    }

    /// Puts Items directly into "お金の書類", as earlier Runs would have.
    fn fill(&self, names: &[String]) {
        for n in names {
            fs::write(self.money().join(n), n).unwrap();
        }
    }

    fn manual_run(&self) -> usize {
        let plan = make_plan(&self.store, &self.ws, &Fake, Thresholds::MANUAL, NOW).unwrap();
        apply(&self.store, &self.ws, &plan.moves, &|| false)
            .unwrap()
            .done
    }

    fn accept(&mut self, names: &[&str]) {
        let proposal = SplitProposal {
            destination: MONEY.into(),
            subdivisions: names
                .iter()
                .map(|n| Subdivision::new(*n, format!("{n}の説明")))
                .collect(),
        };
        split::accept(&mut self.store, &self.ws, &proposal).unwrap();
    }

    fn money_destination(&self) -> Destination {
        self.store
            .structure(self.ws.id)
            .unwrap()
            .get(MONEY)
            .unwrap()
            .clone()
    }
}

fn names(prefix: &str, n: usize) -> Vec<String> {
    (1..=n).map(|i| format!("{prefix}-{i}.pdf")).collect()
}

#[test]
fn suggests_splitting_only_a_destination_with_more_than_25_items_directly_in_it() {
    let mut fx = Fixture::new();
    // `first.pdf` plus 24 more.
    fx.fill(&names("doc", 24));
    // Hidden files and Subdivision folders are not Items in the Destination.
    fs::write(fx.money().join(".DS_Store"), "").unwrap();
    fx.accept(&[BILLS]);
    fs::create_dir(fx.money().join(BILLS)).unwrap();
    fs::write(fx.money().join(BILLS).join("inv-0.pdf"), "").unwrap();
    assert_eq!(
        split::direct_items(&fx.store, &fx.ws, &fx.money_destination())
            .unwrap()
            .len(),
        25
    );
    assert!(split::crowded(&fx.store, &fx.ws).unwrap().is_empty());

    fx.fill(&["doc-25.pdf".into()]);
    assert_eq!(
        split::crowded(&fx.store, &fx.ws).unwrap(),
        vec![(MONEY.to_string(), 26)]
    );
}

#[test]
fn proposes_only_candidates_that_at_least_five_items_clearly_fit() {
    let fx = Fixture::new();
    fx.fill(&names("inv", 5));
    fx.fill(&names("rcpt", 4));
    fx.fill(&names("proj", 6));
    let own = vec![Subdivision::new("案件A", "案件A: 案件A の資料")];
    let candidates = split::candidates(&fx.money_destination(), own);
    // The built-in Destination offers its second-level catalog.
    assert!(candidates.iter().any(|c| c.name == BILLS));
    assert!(candidates.iter().any(|c| c.name == RECEIPTS));
    assert!(candidates.iter().any(|c| c.name == "案件A"));

    let p = split::propose(
        &fx.store,
        &fx.ws,
        &Fake,
        MONEY,
        &candidates,
        SUBDIVISION_MIN_ITEMS,
    )
    .unwrap();
    let proposed: Vec<&str> = p.subdivisions.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(proposed, ["案件A", BILLS]);
    // The proposal is TOML the user edits and accepts.
    assert_eq!(SplitProposal::from_toml(&p.to_toml().unwrap()).unwrap(), p);
}

#[test]
fn a_renamed_destination_gets_no_catalog_candidates() {
    let mut fx = Fixture::new();
    fx.store
        .rename_destination(fx.ws.id, MONEY, "家計")
        .unwrap();
    let d = fx
        .store
        .structure(fx.ws.id)
        .unwrap()
        .get("家計")
        .unwrap()
        .clone();
    assert!(split::candidates(&d, Vec::new()).is_empty());
}

#[test]
fn a_split_proposal_cannot_nest_subdivisions() {
    let text = format!(
        "destination = \"{MONEY}\"\n\n[[subdivision]]\nname = \"{BILLS}\"\ndescription = \"d\"\n\n\
         [[subdivision.subdivision]]\nname = \"2026\"\ndescription = \"d\"\n"
    );
    assert!(SplitProposal::from_toml(&text).is_err());
}

#[test]
fn existing_items_move_only_through_the_approved_plan_and_undo_returns_them() {
    let mut fx = Fixture::new();
    fx.fill(&names("inv", 5));
    fx.fill(&names("rcpt", 5));
    fx.accept(&[BILLS, RECEIPTS]);
    // Accepting changes the Structure only.
    assert!(fx.money().join("inv-1.pdf").exists());
    assert!(!fx.money().join(BILLS).exists());

    let plan = split::make_plan(&fx.store, &fx.ws, &Fake, MONEY).unwrap();
    assert_eq!(plan.moves.len(), 10);
    // `first.pdf` fits no Subdivision and stays directly in the Destination.
    let staying: Vec<&str> = plan.staying.iter().map(|i| i.file_name()).collect();
    assert_eq!(staying, ["first.pdf"]);

    // Approve the "請求書" Move Group and decline "領収書・レシート".
    let order = fx.store.structure(fx.ws.id).unwrap().places();
    let groups = plan.groups(&order);
    assert_eq!(groups.len(), 2);
    let bills = format!("{MONEY}/{BILLS}");
    let approved: Vec<_> = groups
        .iter()
        .find(|g| g.destination == bills)
        .unwrap()
        .moves
        .iter()
        .map(|m| (*m).clone())
        .collect();
    let report = split::apply(&fx.store, &fx.ws, &approved, &|| false).unwrap();
    assert_eq!(report.done, 5);
    assert!(fx.money().join(BILLS).join("inv-1.pdf").exists());
    assert!(!fx.money().join("inv-1.pdf").exists());
    assert!(fx.money().join("rcpt-1.pdf").exists());
    assert!(fx.money().join("first.pdf").exists());

    let undo = undo_run(&fx.store, &fx.ws, report.run_id).unwrap();
    assert_eq!(undo.returned, 5);
    assert!(fx.money().join("inv-1.pdf").exists());
    // The Subdivision folder the Run made is removed once empty.
    assert!(!fx.money().join(BILLS).exists());
}

#[test]
fn automatic_runs_never_move_items_already_in_the_library() {
    let mut fx = Fixture::new();
    fx.fill(&names("inv", 5));
    fx.accept(&[BILLS]);
    // Accepting Subdivisions does not change the permission, and a manual Run
    // already finished.
    automatic::enable(&fx.store, &fx.ws).unwrap();
    fx.add("inv-new.pdf");
    let outcome = automatic::run(&fx.store, &fx.ws, &Fake, NOW, &Notifier::new(None)).unwrap();
    let Outcome::Ran(r) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(r.report.unwrap().done, 1);
    assert!(fx.money().join(BILLS).join("inv-new.pdf").exists());
    for n in names("inv", 5) {
        assert!(fx.money().join(&n).exists(), "{n}");
    }
}

#[test]
fn new_items_go_into_a_subdivision_or_directly_into_the_destination() {
    let mut fx = Fixture::new();
    fx.accept(&[BILLS, RECEIPTS]);
    fx.add("inv-new.pdf");
    fx.add("misc.pdf");
    fx.add("note.txt");
    let plan = make_plan(&fx.store, &fx.ws, &Fake, Thresholds::MANUAL, NOW).unwrap();
    let dst = |name: &str| {
        plan.moves
            .iter()
            .find(|m| m.item.name == name)
            .map(|m| (m.destination.clone(), m.dst.clone()))
    };
    assert_eq!(
        dst("inv-new.pdf"),
        Some((
            format!("{MONEY}/{BILLS}"),
            format!("{LIBRARY}/{MONEY}/{BILLS}/inv-new.pdf")
        ))
    );
    // Its Destination is settled, so an Item no Subdivision fits is not held.
    assert_eq!(
        dst("misc.pdf"),
        Some((MONEY.to_string(), format!("{LIBRARY}/{MONEY}/misc.pdf")))
    );
    let held: Vec<&str> = plan.held.iter().map(|h| h.item.name.as_str()).collect();
    assert_eq!(held, ["note.txt"]);

    let report = apply(&fx.store, &fx.ws, &plan.moves, &|| false).unwrap();
    assert_eq!(report.done, 2);
    assert!(fx.money().join(BILLS).join("inv-new.pdf").exists());
    assert!(fx.money().join("misc.pdf").exists());
}

#[test]
fn a_subdivision_folder_renamed_outside_temari_is_structure_drift() {
    let mut fx = Fixture::new();
    fx.accept(&[BILLS]);
    fx.add("inv-1.pdf");
    let first = make_plan(&fx.store, &fx.ws, &Fake, Thresholds::MANUAL, NOW).unwrap();
    let run = apply(&fx.store, &fx.ws, &first.moves, &|| false).unwrap();
    assert_eq!(run.done, 1);

    fs::rename(fx.money().join(BILLS), fx.money().join("Bills")).unwrap();
    let place = format!("{MONEY}/{BILLS}");
    let drifts = drift::detect(&fx.store, &fx.ws).unwrap();
    assert_eq!(drifts.len(), 1);
    assert_eq!(drifts[0].destination, place);
    assert_eq!(drifts[0].kind, DriftKind::Renamed { to: "Bills".into() });

    // Nothing moves into the drifted Subdivision meanwhile.
    fx.add("inv-2.pdf");
    let plan = make_plan(&fx.store, &fx.ws, &Fake, Thresholds::MANUAL, NOW).unwrap();
    assert!(plan.moves.is_empty());
    assert_eq!(plan.held[0].reason, HoldReason::Drift);

    let (q, _) = drift::open(&fx.store, &fx.ws).unwrap().remove(0);
    assert_eq!(
        drift::adopt(&mut fx.store, &fx.ws, &q).unwrap(),
        DriftOutcome::Resolved
    );
    assert!(fx.money_destination().subdivision("Bills").is_some());
    assert!(drift::detect(&fx.store, &fx.ws).unwrap().is_empty());
    // Undo finds the Item under the new name.
    assert_eq!(undo_run(&fx.store, &fx.ws, run.run_id).unwrap().returned, 1);
    assert!(fx.root.join("inv-1.pdf").exists());
}

#[test]
fn a_renamed_destination_drifts_alone_and_carries_its_subdivisions() {
    let mut fx = Fixture::new();
    fx.accept(&[BILLS]);
    fx.add("inv-1.pdf");
    let plan = make_plan(&fx.store, &fx.ws, &Fake, Thresholds::MANUAL, NOW).unwrap();
    let run = apply(&fx.store, &fx.ws, &plan.moves, &|| false).unwrap();

    fs::rename(fx.money(), fx.root.join(LIBRARY).join("家計")).unwrap();
    let drifts = drift::detect(&fx.store, &fx.ws).unwrap();
    let drifted: Vec<&str> = drifts.iter().map(|d| d.destination.as_str()).collect();
    assert_eq!(drifted, [MONEY]);

    let (q, _) = drift::open(&fx.store, &fx.ws).unwrap().remove(0);
    drift::adopt(&mut fx.store, &fx.ws, &q).unwrap();
    let s = fx.store.structure(fx.ws.id).unwrap();
    assert!(s.has_place(&format!("家計/{BILLS}")));
    assert!(drift::detect(&fx.store, &fx.ws).unwrap().is_empty());
    assert_eq!(undo_run(&fx.store, &fx.ws, run.run_id).unwrap().returned, 1);
    assert!(fx.root.join("inv-1.pdf").exists());
}
