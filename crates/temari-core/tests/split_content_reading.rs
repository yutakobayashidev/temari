//! Content Reading when splitting a Destination into Subdivisions
//! (ADR 0010, ADR 0011): which Items are read, and where they go.

use std::cell::RefCell;
use std::fs;
use std::os::unix::fs::symlink;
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

/// Observes actual opens of a regular file, even if the excerpt is discarded.
/// Linux supplies IN_OPEN. The classifier assertions run on every platform.
#[cfg(target_os = "linux")]
struct OpenWatch(fs::File);

#[cfg(target_os = "linux")]
impl OpenWatch {
    fn new(path: &std::path::Path) -> Self {
        use std::ffi::CString;
        use std::os::fd::FromRawFd;
        use std::os::unix::ffi::OsStrExt;

        let path = CString::new(path.as_os_str().as_bytes()).unwrap();
        // SAFETY: a successful inotify_init1 returns a new descriptor. The
        // watch uses that descriptor and a live NUL-terminated path.
        let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC | libc::IN_NONBLOCK) };
        assert!(fd >= 0, "{}", std::io::Error::last_os_error());
        let file = unsafe { fs::File::from_raw_fd(fd) };
        let watch = unsafe { libc::inotify_add_watch(fd, path.as_ptr(), libc::IN_OPEN) };
        assert!(watch >= 0, "{}", std::io::Error::last_os_error());
        Self(file)
    }

    fn saw_open(&mut self) -> bool {
        use std::io::{ErrorKind, Read};

        match self.0.read(&mut [0; 256]) {
            Ok(n) => n > 0,
            Err(err) if err.kind() == ErrorKind::WouldBlock => false,
            Err(err) => panic!("could not read the file-open watch: {err}"),
        }
    }
}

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
    #[cfg(target_os = "linux")]
    let mut watch = OpenWatch::new(&fx.money.join("scan0001.txt"));
    let classifier = Recording::default();
    let plan = split::make_plan(&fx.store, &fx.ws, &classifier, MONEY).unwrap();
    #[cfg(target_os = "linux")]
    assert!(
        !watch.saw_open(),
        "the split Plan opened a file without consent"
    );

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

    #[cfg(target_os = "linux")]
    {
        workspace::set_content_reading(&fx.store, &fx.ws, true).unwrap();
        split::make_plan(&fx.store, &fx.ws, &classifier, MONEY).unwrap();
        assert!(
            watch.saw_open(),
            "the watch should see the read with consent"
        );
    }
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

    #[cfg(target_os = "linux")]
    let mut watch = OpenWatch::new(&fx.money.join("scan0001.txt"));
    let classifier = Recording::default();
    assert!(propose(&classifier).is_empty());
    assert!(classifier.asked_with_excerpt().is_empty());
    #[cfg(target_os = "linux")]
    assert!(
        !watch.saw_open(),
        "the split proposal opened a file without consent"
    );

    workspace::set_content_reading(&fx.store, &fx.ws, true).unwrap();
    let classifier = Recording::default();
    assert_eq!(propose(&classifier), [BILLS]);
    #[cfg(target_os = "linux")]
    assert!(
        watch.saw_open(),
        "the watch should see the read with consent"
    );
    assert!(
        !classifier
            .asked_with_excerpt()
            .contains(&"inv-1.pdf".to_string()),
        "a name that settles is not read"
    );
}

#[test]
fn split_proposal_and_plan_do_not_open_or_send_excluded_files() {
    let mut fx = Fixture::new();
    workspace::set_content_reading(&fx.store, &fx.ws, true).unwrap();
    let loose = fx.ws.path.join("receipt.txt");
    let excluded = fx.money.join("excluded.txt");
    fs::write(&loose, "レシート").unwrap();
    assert!(workspace::exclude(&fx.store, &fx.ws, "receipt.txt").unwrap());
    fs::rename(loose, &excluded).unwrap();

    #[cfg(target_os = "linux")]
    let mut watch = OpenWatch::new(&excluded);
    let classifier = Recording::default();
    let candidates = [Subdivision::new(RECEIPTS, "レシート")];
    // The unexcluded receipt qualifies. Require two to detect counting the excluded one.
    let proposal = split::propose(&fx.store, &fx.ws, &classifier, MONEY, &candidates, 2).unwrap();
    #[cfg(target_os = "linux")]
    assert!(
        !watch.saw_open(),
        "the split proposal opened an excluded file"
    );
    assert!(proposal.subdivisions.is_empty());
    let excerpts = classifier.asked_with_excerpt();
    assert!(excerpts.iter().any(|name| name == "doc_a.txt"));
    assert!(!excerpts.iter().any(|name| name == "excluded.txt"));

    fx.accept();
    let classifier = Recording::default();
    let plan = split::make_plan(&fx.store, &fx.ws, &classifier, MONEY).unwrap();
    #[cfg(target_os = "linux")]
    assert!(!watch.saw_open(), "the split Plan opened an excluded file");
    assert_eq!(
        classifier.asked_with_excerpt(),
        ["doc_a.txt", "note.txt", "scan0001.txt"]
    );
    assert!(staying(&plan).contains(&"excluded.txt"));
}

#[test]
fn proposals_refuse_a_replaced_destination_before_contacting_the_classifier() {
    for link in [false, true] {
        let fx = Fixture::new();
        workspace::set_content_reading(&fx.store, &fx.ws, true).unwrap();
        fs::rename(&fx.money, fx.money.with_file_name("moved")).unwrap();
        let replacement = if link {
            let outside = fx._tmp.path().join("outside");
            fs::create_dir(&outside).unwrap();
            symlink(&outside, &fx.money).unwrap();
            outside
        } else {
            fs::create_dir(&fx.money).unwrap();
            fx.money.clone()
        };
        fs::write(replacement.join("scan0001.txt"), "請求書").unwrap();

        let classifier = Recording::default();
        let candidates = [Subdivision::new(BILLS, "請求書")];
        assert!(
            split::propose(&fx.store, &fx.ws, &classifier, MONEY, &candidates, 1).is_err(),
            "a replaced Destination must be refused"
        );
        assert!(classifier.asked.borrow().is_empty());
    }
}
