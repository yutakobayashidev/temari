//! Content Reading when splitting a Destination into Subdivisions
//! (ADR 0010, ADR 0011): which Items are read, and where they go.

use std::cell::RefCell;
use std::fs;
use std::path::PathBuf;

use anyhow::Result;
use temari_core::classify::{Classifier, ItemFacts, Judgement, SUBDIVISION_MIN_ITEMS};
use temari_core::plan::{RunKind, make_plan};
use temari_core::run::apply;
use temari_core::split::{self, SplitPlan, SplitProposal};
use temari_core::store::{Store, WorkspaceRecord};
use temari_core::structure::{Destination, Structure, Subdivision};
use temari_core::workspace::{self, LIBRARY, Readiness};

const MONEY: &str = "お金の書類";
const BILLS: &str = "請求書";
const RECEIPTS: &str = "領収書・レシート";

/// Settles every `.pdf` on "お金の書類" when Destinations are offered. Among
/// Subdivisions, settles names starting with `inv` on "請求書" by name, and
/// excerpts mentioning an invoice or a receipt on "請求書" or
/// "領収書・レシート"; anything else is unclear. Records every Item it is
/// asked about among Subdivisions, with the excerpt it received.
#[derive(Default)]
struct Recording {
    asked: RefCell<Vec<(String, Option<String>)>>,
}

impl Recording {
    fn asked_with_excerpt(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .asked
            .borrow()
            .iter()
            .filter(|(_, e)| e.is_some())
            .map(|(n, _)| n.rsplit('/').next().unwrap().to_string())
            .collect();
        names.sort();
        names
    }
}

impl Classifier for Recording {
    fn judge(&self, items: &[ItemFacts], choices: &[Destination]) -> Result<Vec<Judgement>> {
        let offered = |name: &str| choices.iter().any(|c| c.name == name);
        Ok(items
            .iter()
            .map(|i| {
                let sure = if offered(MONEY) {
                    (i.extension == "pdf").then_some(MONEY)
                } else {
                    self.asked
                        .borrow_mut()
                        .push((i.name.clone(), i.excerpt.clone()));
                    let file = i.name.rsplit('/').next().unwrap();
                    let excerpt = i.excerpt.as_deref().unwrap_or("");
                    if file.starts_with("inv") || excerpt.contains("請求書") {
                        Some(BILLS)
                    } else if excerpt.contains("レシート") {
                        Some(RECEIPTS)
                    } else {
                        None
                    }
                    .filter(|name| offered(name))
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
    store: Store,
    ws: WorkspaceRecord,
    money: PathBuf,
}

impl Fixture {
    /// A Workspace whose first manual Run moved `first.pdf` into
    /// "お金の書類", which then holds an invoice settled by name, an invoice
    /// and a receipt whose names say nothing, and a note that fits no
    /// Subdivision.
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
                    destinations: vec![Destination::new(MONEY, "領収書や請求書")],
                },
            )
            .unwrap();
        fs::write(root.join("first.pdf"), "first").unwrap();
        let plan = make_plan(&store, &ws, &Recording::default(), RunKind::Manual, NOW).unwrap();
        assert_eq!(apply(&store, &ws, &plan.moves, &|| false).unwrap().done, 1);
        let money = root.join(LIBRARY).join(MONEY);
        fs::write(money.join("inv-1.pdf"), "請求書").unwrap();
        fs::write(money.join("scan0001.txt"), "請求書\n株式会社サンプル 御中").unwrap();
        fs::write(money.join("doc_a.txt"), "レシート\nコンビニ 合計 540円").unwrap();
        fs::write(money.join("note.txt"), "買い物メモ").unwrap();
        Fixture {
            _tmp: tmp,
            store,
            ws,
            money,
        }
    }

    fn accept(&mut self) {
        let proposal = SplitProposal {
            destination: MONEY.into(),
            subdivisions: vec![
                Subdivision::new(BILLS, "請求書"),
                Subdivision::new(RECEIPTS, "領収書とレシート"),
            ],
        };
        split::accept(&mut self.store, &self.ws, &proposal).unwrap();
    }
}

fn moved(plan: &SplitPlan) -> Vec<(&str, &str, bool)> {
    let mut m: Vec<_> = plan
        .moves
        .iter()
        .map(|m| (m.item.file_name(), m.destination.as_str(), m.by_content))
        .collect();
    m.sort();
    m
}

fn staying(plan: &SplitPlan) -> Vec<&str> {
    let mut s: Vec<_> = plan.staying.iter().map(|i| i.file_name()).collect();
    s.sort();
    s
}

#[test]
fn with_consent_items_their_contents_settle_go_into_the_subdivision() {
    let mut fx = Fixture::new();
    workspace::set_content_reading(&fx.store, &fx.ws, true).unwrap();
    fx.accept();
    let classifier = Recording::default();
    let plan = split::make_plan(&fx.store, &fx.ws, &classifier, MONEY).unwrap();

    assert_eq!(
        classifier.asked_with_excerpt(),
        ["doc_a.txt", "note.txt", "scan0001.txt"],
        "names that settle are not read, and empty excerpts are not sent"
    );
    let bills = format!("{MONEY}/{BILLS}");
    let receipts = format!("{MONEY}/{RECEIPTS}");
    assert_eq!(
        moved(&plan),
        [
            ("doc_a.txt", receipts.as_str(), true),
            ("inv-1.pdf", bills.as_str(), false),
            ("scan0001.txt", bills.as_str(), true),
        ]
    );
    assert_eq!(staying(&plan), ["first.pdf", "note.txt"]);

    let report = split::apply(&fx.store, &fx.ws, &plan.moves, &|| false).unwrap();
    assert_eq!(report.done, 3);
    assert!(fx.money.join(BILLS).join("scan0001.txt").exists());
    assert!(fx.money.join(RECEIPTS).join("doc_a.txt").exists());
    assert!(fx.money.join("note.txt").exists());
}

#[test]
fn without_consent_no_excerpt_is_made_or_sent() {
    let mut fx = Fixture::new();
    assert!(!fx.store.content_reading(fx.ws.id).unwrap());
    fx.accept();
    let classifier = Recording::default();
    let plan = split::make_plan(&fx.store, &fx.ws, &classifier, MONEY).unwrap();

    assert!(!classifier.asked.borrow().is_empty());
    assert!(classifier.asked_with_excerpt().is_empty());
    assert_eq!(
        moved(&plan),
        [("inv-1.pdf", format!("{MONEY}/{BILLS}").as_str(), false)]
    );
    assert_eq!(
        staying(&plan),
        ["doc_a.txt", "first.pdf", "note.txt", "scan0001.txt"]
    );
}

#[test]
fn proposals_count_items_their_contents_settle_only_with_consent() {
    let fx = Fixture::new();
    // Four more invoices whose names say nothing, five in all with `scan0001.txt`.
    for i in 2..=5 {
        fs::write(fx.money.join(format!("scan{i:04}.txt")), "請求書").unwrap();
    }
    let candidates = split::candidates(
        fx.store.structure(fx.ws.id).unwrap().get(MONEY).unwrap(),
        Vec::new(),
    );
    let propose = |classifier: &Recording| {
        let p = split::propose(
            &fx.store,
            &fx.ws,
            classifier,
            MONEY,
            &candidates,
            SUBDIVISION_MIN_ITEMS,
        )
        .unwrap();
        p.subdivisions
            .into_iter()
            .map(|s| s.name)
            .collect::<Vec<_>>()
    };

    let classifier = Recording::default();
    assert!(propose(&classifier).is_empty());
    assert!(classifier.asked_with_excerpt().is_empty());

    workspace::set_content_reading(&fx.store, &fx.ws, true).unwrap();
    let classifier = Recording::default();
    assert_eq!(propose(&classifier), [BILLS]);
    assert!(
        !classifier
            .asked_with_excerpt()
            .contains(&"inv-1.pdf".to_string()),
        "a name that settles is not read"
    );
}
