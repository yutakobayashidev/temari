//! `temari questions` answering Held Items in one list (ADR 0012), as the
//! user runs it.

#[allow(dead_code, reason = "the subprocess supplies its own entry point")]
#[path = "../src/main.rs"]
mod cli;

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

use anyhow::Result;
use clap::Parser;
use temari_core::classify::{Classifier, ItemFacts, Judgement};
use temari_core::plan::{RunKind, make_plan};
use temari_core::run::apply;
use temari_core::store::{Store, WorkspaceRecord};
use temari_core::structure::{Destination, Structure};
use temari_core::workspace::{self, LIBRARY, Readiness};

/// Leans toward "書類" for `.pdf` (strongly enough to prefill the list, not
/// to move) and weakly toward "写真" for everything else.
struct Leaning;

impl Classifier for Leaning {
    fn judge(&self, items: &[ItemFacts], _: &[Destination]) -> Result<Vec<Judgement>> {
        Ok(items
            .iter()
            .map(|i| {
                if i.extension == "pdf" {
                    Judgement {
                        choice: "書類".into(),
                        confidence: 0.8,
                        scope: 0.8,
                    }
                } else {
                    Judgement {
                        choice: "写真".into(),
                        confidence: 0.4,
                        scope: 0.2,
                    }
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
    state: PathBuf,
    root: PathBuf,
    store: Store,
    ws: WorkspaceRecord,
}

impl Fixture {
    /// A Workspace whose first manual Run held `files` with Suggestions.
    fn held(files: &[&str]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Downloads");
        let state = tmp.path().join("state");
        fs::create_dir(&root).unwrap();
        for f in files {
            fs::write(root.join(f), f.as_bytes()).unwrap();
        }
        let mut store = Store::open(&state).unwrap();
        let ws = workspace::hand_over(&mut store, &root).unwrap();
        let structure = Structure {
            destinations: vec![
                Destination::new("書類", "書類の説明"),
                Destination::new("写真", "写真の説明"),
            ],
        };
        store.set_structure(ws.id, &structure).unwrap();
        let plan = make_plan(&store, &ws, &Leaning, RunKind::Manual, NOW).unwrap();
        apply(&store, &ws, &plan.moves, &|| false).unwrap();
        Fixture {
            tmp,
            state,
            root,
            store,
            ws,
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_temari"));
        c.arg("-w")
            .arg(&self.root)
            .args(args)
            .env("TEMARI_STATE_DIR", &self.state)
            .env_remove("VISUAL")
            .env_remove("EDITOR");
        c
    }

    fn temari(&self, args: &[&str]) -> Output {
        self.temari_with(args, "", &[])
    }

    /// Runs Temari with `input` on its standard input and `env` set.
    fn temari_with(&self, args: &[&str], input: &str, env: &[(&str, &str)]) -> Output {
        let mut c = self.command(args);
        c.envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = c.spawn().unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    fn write(&self, name: &str, text: &str) -> String {
        let path = self.tmp.path().join(name);
        fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_string()
    }

    fn open_names(&self) -> Vec<String> {
        self.store
            .open_questions(self.ws.id)
            .unwrap()
            .into_iter()
            .map(|q| q.name)
            .collect()
    }

    fn runs(&self) -> usize {
        self.store.runs(self.ws.id).unwrap().len()
    }

    fn exists(&self, rel: &str) -> bool {
        self.root.join(rel).exists()
    }

    fn run_with_leaning_classifier(&self, args: &str, input: &str) -> Output {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "run_with_leaning_classifier",
                "--ignored",
                "--nocapture",
            ])
            .current_dir(&self.root)
            .env("TEMARI_STATE_DIR", &self.state)
            .env("TEMARI_TEST_RUN_ARGS", args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }
}

// Run the same parser and dispatcher in a child process to capture CLI output
// while substituting a classifier that never calls Jev.
#[test]
#[ignore = "subprocess entry point for manual Run tests"]
fn run_with_leaning_classifier() {
    let Ok(args) = std::env::var("TEMARI_TEST_RUN_ARGS") else {
        return;
    };
    let args = ["temari", "run"].into_iter().chain(args.split_whitespace());
    let cli = cli::Cli::try_parse_from(args).unwrap();
    cli::dispatch(cli, || Ok(Leaning)).unwrap();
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

#[test]
fn the_list_prefills_strong_suggestions_and_needs_no_editor() {
    let fx = Fixture::held(&["invoice.pdf", "blob.bin"]);
    let out = ok(&fx.temari(&["questions", "--list"]));
    assert!(out.starts_with("# Held Items"), "{out}");
    assert!(out.contains("\n書類  / invoice.pdf\n"), "{out}");
    assert!(
        out.contains("# maybe 写真 (confidence 0.40, scope 0.20)\nlater / blob.bin\n"),
        "{out}"
    );
    assert_eq!(fx.open_names(), ["blob.bin", "invoice.pdf"]);
}

#[test]
fn applying_an_edited_list_asks_once_and_a_no_changes_nothing() {
    let fx = Fixture::held(&["invoice.pdf", "blob.bin", "keep.bin"]);
    let list = fx.write(
        "list.txt",
        "書類 / invoice.pdf\n+ 雑多: その他\n雑多 / keep.bin\nexclude / blob.bin\n",
    );
    let runs = fx.runs();

    let out = ok(&fx.temari_with(&["questions", "--now", "--apply", &list], "n\n", &[]));
    assert!(out.contains("add the Destination 雑多"), "{out}");
    assert!(out.contains("move 1 Item to 書類"), "{out}");
    assert!(out.contains("move 1 Item to 雑多"), "{out}");
    assert!(out.contains("exclude 1 Item"), "{out}");
    assert!(out.contains("Nothing changed."), "{out}");
    assert_eq!(fx.runs(), runs);
    assert_eq!(fx.open_names().len(), 3);
    assert!(fx.store.structure(fx.ws.id).unwrap().get("雑多").is_none());
    assert!(fx.store.exclusions(fx.ws.id).unwrap().is_empty());

    let out = ok(&fx.temari(&["questions", "--now", "--apply", &list, "--yes"]));
    assert!(out.contains("moved 2 Items"), "{out}");
    assert!(out.contains("Excluded 1 Item"), "{out}");
    assert_eq!(fx.runs(), runs + 1);
    assert!(fx.exists(&format!("{LIBRARY}/書類/invoice.pdf")));
    assert!(fx.exists(&format!("{LIBRARY}/雑多/keep.bin")));
    assert!(fx.open_names().is_empty());

    let out = ok(&fx.temari(&["undo"]));
    assert!(out.contains("returned 2 Items"), "{out}");
    assert!(fx.exists("invoice.pdf") && fx.exists("keep.bin"));
}

#[test]
fn a_list_with_an_unknown_answer_is_refused_without_changes() {
    let fx = Fixture::held(&["invoice.pdf", "blob.bin"]);
    let list = fx.write("list.txt", "書類 / invoice.pdf\nmisc / blob.bin\n");
    let e = err(&fx.temari(&["questions", "--now", "--apply", &list, "--yes"]));
    assert!(e.contains("line 2"), "{e}");
    assert!(e.contains("nothing changed"), "{e}");
    assert!(fx.exists("invoice.pdf"));
    assert_eq!(fx.open_names().len(), 2);
}

#[test]
fn questions_opens_the_list_in_the_editor_and_applies_it_once_confirmed() {
    let fx = Fixture::held(&["invoice.pdf", "blob.bin"]);
    // The "editor" answers every `later` line with `exclude`.
    let editor = [("VISUAL", "sed -i 's/^later /exclude /'")];
    let out = ok(&fx.temari_with(&["questions", "--now"], "y\n", &editor));
    assert!(out.contains("move 1 Item to 書類"), "{out}");
    assert!(out.contains("exclude 1 Item"), "{out}");
    assert!(out.contains("Open Questions: none."), "{out}");
    assert!(fx.exists(&format!("{LIBRARY}/書類/invoice.pdf")));
    assert_eq!(fx.store.exclusions(fx.ws.id).unwrap().len(), 1);
}

#[test]
fn a_list_broken_in_the_editor_can_be_left_without_changes() {
    let fx = Fixture::held(&["invoice.pdf"]);
    let editor = [("EDITOR", "sed -i 's/^書類 /misc /'")];
    let out = ok(&fx.temari_with(&["questions"], "q\n", &editor));
    assert!(out.contains("\"misc\" is not a Destination"), "{out}");
    assert!(out.contains("Nothing changed."), "{out}");
    assert!(fx.exists("invoice.pdf"));
    assert_eq!(fx.open_names(), ["invoice.pdf"]);
}

#[test]
fn questions_each_asks_one_at_a_time_and_shows_the_suggestion() {
    let fx = Fixture::held(&["invoice.pdf"]);
    let out = ok(&fx.temari_with(&["questions", "--each"], "l\n", &[]));
    assert!(
        out.contains("Temari leans toward 書類 (confidence 0.80, scope 0.80)"),
        "{out}"
    );
    assert_eq!(fx.open_names(), ["invoice.pdf"]);
}

#[test]
fn an_interactive_run_offers_the_list_and_yes_or_dry_run_do_not() {
    let fx = Fixture::held(&["invoice.pdf"]);
    let offer = "Open the list of 1 Held Item";

    let out = ok(&fx.run_with_leaning_classifier("--now --dry-run", ""));
    assert!(!out.contains(offer), "{out}");
    let out = ok(&fx.run_with_leaning_classifier("--now --yes", ""));
    assert!(!out.contains(offer), "{out}");

    let out = ok(&fx.run_with_leaning_classifier("--now", "n\n"));
    assert!(out.contains(offer), "{out}");
    assert_eq!(fx.open_names(), ["invoice.pdf"]);
}
