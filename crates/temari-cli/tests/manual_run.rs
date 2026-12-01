//! `temari run` as the user runs it, for Plans where nothing moves.

#[allow(dead_code, reason = "the subprocess supplies its own entry point")]
#[path = "../src/main.rs"]
mod cli;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use anyhow::Result;
use clap::Parser;
use temari_core::automatic;
use temari_core::classify::{Classifier, ItemFacts, Judgement};
use temari_core::drift;
use temari_core::plan::{RunKind, make_plan};
use temari_core::run::apply;
use temari_core::split::SplitProposal;
use temari_core::store::{Store, WorkspaceRecord};
use temari_core::structure::{Destination, Structure, Subdivision};
use temari_core::workspace::{self, LIBRARY, Readiness};

/// Clearly sends every Item to the first Destination.
struct First;

impl Classifier for First {
    fn judge(&self, items: &[ItemFacts], destinations: &[Destination]) -> Result<Vec<Judgement>> {
        Ok(items
            .iter()
            .map(|_| Judgement {
                choice: destinations[0].name.clone(),
                confidence: 0.99,
                scope: 0.95,
            })
            .collect())
    }
}

struct Unclear;

impl Classifier for Unclear {
    fn judge(&self, items: &[ItemFacts], destinations: &[Destination]) -> Result<Vec<Judgement>> {
        Ok(vec![
            Judgement {
                choice: destinations[0].name.clone(),
                confidence: 0.5,
                scope: 0.0,
            };
            items.len()
        ])
    }
}

struct Fixture {
    _tmp: tempfile::TempDir,
    state: PathBuf,
    root: PathBuf,
    store: Store,
    ws: WorkspaceRecord,
}

impl Fixture {
    /// A Workspace with an accepted Structure, no loose Items, and no Runs.
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Downloads");
        let state = tmp.path().join("state");
        fs::create_dir(&root).unwrap();
        let mut store = Store::open(&state).unwrap();
        let ws = workspace::hand_over(&mut store, &root).unwrap();
        let structure = Structure {
            destinations: vec![Destination::new("書類", "書類の説明")],
        };
        store.set_structure(ws.id, &structure).unwrap();
        Fixture {
            _tmp: tmp,
            state,
            root,
            store,
            ws,
        }
    }

    fn temari(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_temari"))
            .arg("-w")
            .arg(&self.root)
            .args(args)
            .env("TEMARI_STATE_DIR", &self.state)
            .env("TYPESAFEAI_API_KEY", "placeholder")
            .env_remove("TEMARI_JEV_KEY_FILE")
            .output()
            .unwrap()
    }

    fn runs(&self) -> usize {
        self.store.runs(self.ws.id).unwrap().len()
    }

    fn run_with_unclear_classifier(&self, mode: &str) -> Output {
        Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "run_with_unclear_classifier",
                "--ignored",
                "--nocapture",
            ])
            .current_dir(&self.root)
            .env("TEMARI_STATE_DIR", &self.state)
            .env("TEMARI_TEST_RUN_MODE", mode)
            .output()
            .unwrap()
    }
}

// Run the same parser and dispatcher in a child process to capture CLI output
// while substituting a classifier that never calls Jev.
#[test]
#[ignore = "subprocess entry point for the Held Item test"]
fn run_with_unclear_classifier() {
    let Ok(mode) = std::env::var("TEMARI_TEST_RUN_MODE") else {
        return;
    };
    let args = cli::Cli::try_parse_from(["temari", "run", "--now", &mode]).unwrap();
    cli::dispatch(args, || Ok(Unclear)).unwrap();
}

fn ok(out: &Output) -> String {
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    stdout
}

fn err(out: &Output) -> String {
    assert!(!out.status.success());
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn rename(lib: &Path, from: &str, to: &str) {
    fs::rename(lib.join(from), lib.join(to)).unwrap();
}

#[test]
fn a_run_that_moves_nothing_after_resolving_drift_lets_auto_enable_pass() {
    let mut fx = Fixture::new();
    fs::write(fx.root.join("first.pdf"), b"first").unwrap();
    let ready = Readiness {
        wait_secs: 0,
        stable_secs: 0,
    };
    let plan = make_plan(&fx.store, &fx.ws, &First, RunKind::Manual, ready).unwrap();
    apply(&fx.store, &fx.ws, &plan.moves, &|| false).unwrap();
    ok(&fx.temari(&["auto", "enable"]));

    rename(&fx.root.join(LIBRARY), "書類", "Papers");
    drift::sync(&fx.store, &fx.ws).unwrap();
    let (q, _) = drift::open(&fx.store, &fx.ws).unwrap().remove(0);
    drift::adopt(&mut fx.store, &fx.ws, &q).unwrap();
    assert!(err(&fx.temari(&["auto", "enable"])).contains("a manual Run must finish first"));

    let before = fx.runs();
    let out = ok(&fx.temari(&["run", "--yes"]));
    assert!(out.contains("Plan: 0 moves"), "{out}");
    assert!(out.contains("nothing moved"), "{out}");
    assert_eq!(fx.runs(), before + 1);

    ok(&fx.temari(&["auto", "enable"]));
    assert!(matches!(
        automatic::permission(&fx.store, &fx.ws).unwrap(),
        automatic::Permission::On
    ));
}

#[test]
fn a_dry_run_records_no_run_and_a_real_one_does() {
    let fx = Fixture::new();

    let out = ok(&fx.temari(&["run", "--dry-run"]));
    assert!(out.contains("Nothing moved."), "{out}");
    assert_eq!(fx.runs(), 0);
    assert!(err(&fx.temari(&["auto", "enable"])).contains("no manual Run has finished yet"));

    ok(&fx.temari(&["run", "--yes"]));
    assert_eq!(fx.runs(), 1);
    let status = ok(&fx.temari(&["status"]));
    assert!(status.contains("finished (0 moves in effect)"), "{status}");
    ok(&fx.temari(&["auto", "enable"]));

    // The Run has nothing to undo, so `undo` has no Run to pick.
    assert!(err(&fx.temari(&["undo"])).contains("no Runs with moves yet"));
}

#[test]
fn a_dry_run_lists_held_items_and_a_manual_run_opens_their_questions() {
    let fx = Fixture::new();
    let name = "unclassified.bin";
    fs::write(fx.root.join(name), b"unclassified").unwrap();

    let before = fx.store.open_question_count(fx.ws.id).unwrap();
    assert_eq!(before, 0);
    let out = ok(&fx.run_with_unclear_classifier("--dry-run"));
    assert!(out.contains("Plan: 0 moves, 1 held"), "{out}");
    assert!(out.lines().any(|line| line.trim() == name), "{out}");
    assert_eq!(fx.store.open_question_count(fx.ws.id).unwrap(), before);

    let out = ok(&fx.run_with_unclear_classifier("--yes"));
    assert!(out.contains("Open Questions: 1."), "{out}");
    assert_eq!(fx.store.open_question_count(fx.ws.id).unwrap(), before + 1);
    let questions = fx.store.open_questions(fx.ws.id).unwrap();
    assert_eq!(questions[0].name, name);
    assert!(fx.root.join(name).is_file());
}

#[test]
fn a_dry_run_records_structure_drift_without_recording_another_run() {
    let fx = Fixture::new();
    fs::write(fx.root.join("first.pdf"), b"first").unwrap();
    let ready = Readiness {
        wait_secs: 0,
        stable_secs: 0,
    };
    let plan = make_plan(&fx.store, &fx.ws, &First, RunKind::Manual, ready).unwrap();
    apply(&fx.store, &fx.ws, &plan.moves, &|| false).unwrap();
    ok(&fx.temari(&["auto", "enable"]));
    rename(&fx.root.join(LIBRARY), "書類", "Papers");

    let before = fx.runs();
    assert_eq!(fx.store.open_question_count(fx.ws.id).unwrap(), 0);
    let out = ok(&fx.temari(&["run", "--dry-run"]));
    assert!(out.contains("Structure Drift"), "{out}");
    assert_eq!(fx.store.open_drift_questions(fx.ws.id).unwrap().len(), 1);
    assert_eq!(fx.runs(), before);
    assert!(err(&fx.temari(&["auto", "enable"])).contains("Structure Drift"));
}

#[test]
fn accepting_a_split_in_a_dry_run_saves_the_structure_without_recording_a_run() {
    let fx = Fixture::new();
    let proposal = SplitProposal {
        destination: "書類".into(),
        subdivisions: vec![Subdivision::new("Invoices", "Invoices and receipts")],
    };
    let path = fx._tmp.path().join("split.toml");
    fs::write(&path, proposal.to_toml().unwrap()).unwrap();

    let out = ok(&fx.temari(&[
        "structure",
        "split",
        "--accept",
        path.to_str().unwrap(),
        "--dry-run",
    ]));
    assert!(out.contains("Plan: 0 moves into Subdivisions"), "{out}");
    let structure = fx.store.structure(fx.ws.id).unwrap();
    assert_eq!(
        structure.get("書類").unwrap().subdivisions,
        proposal.subdivisions
    );
    assert_eq!(fx.store.open_question_count(fx.ws.id).unwrap(), 0);
    assert_eq!(fx.runs(), 0);
}
