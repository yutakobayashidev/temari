use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use anyhow::Result;
use temari_core::automatic::{self, Notification, Notifier, Off, Outcome, Permission};
use temari_core::classify::{Classifier, ItemFacts, Judgement};
use temari_core::drift;
use temari_core::plan::{RunKind, make_plan};
use temari_core::run::{apply, undo_run};
use temari_core::store::{Store, WorkspaceRecord};
use temari_core::structure::{Destination, Structure};
use temari_core::workspace::{self, LIBRARY, Readiness};

/// Picks the first Destination: clearly for `pdf`, likely for `doc` (enough
/// for a manual Run but not for an automatic one), and unclearly otherwise.
struct ByExtension;

impl Classifier for ByExtension {
    fn judge(&self, items: &[ItemFacts], destinations: &[Destination]) -> Result<Vec<Judgement>> {
        Ok(items
            .iter()
            .map(|i| {
                let (confidence, scope) = match i.extension.as_str() {
                    "pdf" => (0.99, 0.95),
                    "doc" => (0.92, 0.75),
                    _ => (0.4, 0.1),
                };
                Judgement {
                    choice: destinations[0].name.clone(),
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
}

impl Fixture {
    /// A Workspace with an accepted Structure and no Runs yet.
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Downloads");
        fs::create_dir(&root).unwrap();
        let mut store = Store::open(&tmp.path().join("state")).unwrap();
        let ws = workspace::hand_over(&mut store, &root).unwrap();
        let structure = Structure {
            destinations: vec![Destination::new("書類", "書類の説明")],
        };
        store.set_structure(ws.id, &structure).unwrap();
        Fixture {
            tmp,
            root,
            store,
            ws,
        }
    }

    /// A Workspace after a finished manual Run that moved `first.pdf`.
    fn organized() -> Self {
        let fx = Self::new();
        fx.add("first.pdf");
        fx.manual_run();
        fx
    }

    fn add(&self, name: &str) {
        fs::write(self.root.join(name), name.as_bytes()).unwrap();
    }

    fn manual_run(&self) {
        let plan = make_plan(&self.store, &self.ws, &ByExtension, RunKind::Manual, NOW).unwrap();
        apply(&self.store, &self.ws, &plan.moves, &|| false).unwrap();
    }

    fn in_library(&self, name: &str) -> bool {
        self.root.join(LIBRARY).join("書類").join(name).exists()
    }

    fn run(&self, notifier: &Notifier) -> Outcome {
        automatic::run(&self.store, &self.ws, &ByExtension, NOW, notifier).unwrap()
    }

    /// A notification command that appends its arguments to a log, and the log.
    fn recording_notifier(&self) -> (Notifier, PathBuf) {
        let log = self.tmp.path().join("notifications.log");
        let script = self.tmp.path().join("notify.sh");
        fs::write(
            &script,
            format!(
                "#!/bin/sh\nprintf '%s|%s\\n' \"$1\" \"$2\" >> '{}'\n",
                log.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        (Notifier::new(Some(format!("'{}'", script.display()))), log)
    }
}

fn ran(outcome: Outcome) -> automatic::AutomaticRun {
    match outcome {
        Outcome::Ran(r) => r,
        other => panic!("expected the automatic Run to happen, got {other:?}"),
    }
}

fn lines(path: &PathBuf) -> Vec<String> {
    fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .map(str::to_string)
        .collect()
}

#[test]
fn enabling_before_a_manual_run_fails_with_the_reason() {
    let fx = Fixture::new();
    let err = automatic::enable(&fx.store, &fx.ws).unwrap_err();
    assert!(
        format!("{err:#}").contains("no manual Run has finished yet"),
        "{err:#}"
    );
    assert_eq!(
        automatic::permission(&fx.store, &fx.ws).unwrap(),
        Permission::Off(Off::NoManualRun)
    );

    fx.add("first.pdf");
    fx.manual_run();
    assert!(automatic::enable(&fx.store, &fx.ws).unwrap());
    assert_eq!(
        automatic::permission(&fx.store, &fx.ws).unwrap(),
        Permission::On
    );
}

#[test]
fn a_workspace_without_the_permission_is_left_alone() {
    let fx = Fixture::organized();
    fx.add("second.pdf");
    let (notifier, log) = fx.recording_notifier();

    let outcome = fx.run(&notifier);
    assert!(
        matches!(outcome, Outcome::NotPermitted(Off::NotGranted(None))),
        "{outcome:?}"
    );
    assert!(fx.root.join("second.pdf").exists(), "nothing moves");
    assert_eq!(
        fx.store.runs(fx.ws.id).unwrap().len(),
        1,
        "no Run is recorded"
    );
    assert!(lines(&log).is_empty());
}

#[test]
fn an_automatic_run_uses_stricter_thresholds_and_notifies_once_per_new_question() {
    let fx = Fixture::organized();
    automatic::enable(&fx.store, &fx.ws).unwrap();
    fx.add("second.pdf");
    fx.add("draft.doc");
    let (notifier, log) = fx.recording_notifier();

    let r = ran(fx.run(&notifier));
    let report = r.report.expect("the clear Item is moved");
    assert_eq!(report.done, 1);
    assert!(fx.in_library("second.pdf"));
    assert!(
        fx.root.join("draft.doc").exists(),
        "an Item a manual Run would move is held by an automatic one"
    );
    assert_eq!(r.held, 1);
    assert_eq!(r.new_questions, 1);
    assert_eq!(r.notification, Notification::Sent);
    let sent = lines(&log);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert!(sent[0].starts_with("Temari: 1 new Question|"), "{sent:?}");
    assert!(sent[0].contains("questions"), "{sent:?}");

    // The Run is recorded like a manual one, so it can be undone.
    let undo = undo_run(&fx.store, &fx.ws, report.run_id).unwrap();
    assert_eq!(undo.returned, 1);

    // The Question is still open, so the next Run opens none and stays quiet.
    let r = ran(fx.run(&notifier));
    assert_eq!(r.new_questions, 0);
    assert_eq!(r.notification, Notification::NotNeeded);
    assert_eq!(lines(&log).len(), 1);
}

#[test]
fn a_failing_notification_command_does_not_fail_the_run() {
    let fx = Fixture::organized();
    automatic::enable(&fx.store, &fx.ws).unwrap();
    fx.add("second.pdf");
    fx.add("notes.xyz");

    let r = ran(fx.run(&Notifier::new(Some("exit 3; :".into()))));
    assert_eq!(r.report.map(|r| r.done), Some(1));
    assert!(fx.in_library("second.pdf"));
    assert!(
        matches!(&r.notification, Notification::Failed { error, .. } if error.contains("exit")),
        "{:?}",
        r.notification
    );
}

#[test]
fn without_a_notification_command_the_message_is_only_logged() {
    let fx = Fixture::organized();
    automatic::enable(&fx.store, &fx.ws).unwrap();
    fx.add("notes.xyz");

    let r = ran(fx.run(&Notifier::new(None)));
    assert!(r.report.is_none());
    assert!(
        matches!(&r.notification, Notification::Logged { message } if message.contains("1 new Question")),
        "{:?}",
        r.notification
    );
}

#[test]
fn another_active_run_makes_the_automatic_run_skip_the_workspace() {
    let fx = Fixture::organized();
    automatic::enable(&fx.store, &fx.ws).unwrap();
    fx.add("second.pdf");

    let _held = fx.store.lock(&fx.ws).unwrap();
    assert!(matches!(fx.run(&Notifier::new(None)), Outcome::Busy));
    assert!(fx.root.join("second.pdf").exists());
}

#[test]
fn structure_drift_withdraws_the_permission_until_another_manual_run() {
    let mut fx = Fixture::organized();
    automatic::enable(&fx.store, &fx.ws).unwrap();
    let lib = fx.root.join(LIBRARY);
    fs::rename(lib.join("書類"), lib.join("Papers")).unwrap();
    fx.add("second.pdf");

    // The automatic Run notices the Drift itself and moves nothing.
    let r = ran(fx.run(&Notifier::new(None)));
    assert!(r.report.is_none());
    assert!(
        matches!(r.withdrawn, Some(Off::Drift(_))),
        "{:?}",
        r.withdrawn
    );
    assert_eq!(r.new_questions, 1, "the Drift Question counts as new");
    assert!(fx.root.join("second.pdf").exists());

    let err = automatic::enable(&fx.store, &fx.ws).unwrap_err();
    assert!(format!("{err:#}").contains("Structure Drift"), "{err:#}");

    let (q, _) = drift::open(&fx.store, &fx.ws).unwrap().remove(0);
    drift::adopt(&mut fx.store, &fx.ws, &q).unwrap();
    let err = automatic::enable(&fx.store, &fx.ws).unwrap_err();
    assert!(
        format!("{err:#}").contains("a manual Run must finish first"),
        "{err:#}"
    );
    assert!(matches!(
        fx.run(&Notifier::new(None)),
        Outcome::NotPermitted(Off::ManualRunNeeded(_))
    ));

    fx.manual_run();
    assert!(automatic::enable(&fx.store, &fx.ws).unwrap());
    ran(fx.run(&Notifier::new(None)));
}

#[test]
fn disabling_stops_automatic_runs_and_enabling_again_needs_no_new_manual_run() {
    let fx = Fixture::organized();
    automatic::enable(&fx.store, &fx.ws).unwrap();
    assert!(automatic::disable(&fx.store, &fx.ws).unwrap());
    assert!(!automatic::disable(&fx.store, &fx.ws).unwrap());
    fx.add("second.pdf");
    assert!(matches!(
        fx.run(&Notifier::new(None)),
        Outcome::NotPermitted(Off::NotGranted(Some(_)))
    ));
    assert!(fx.root.join("second.pdf").exists());

    assert!(automatic::enable(&fx.store, &fx.ws).unwrap());
    ran(fx.run(&Notifier::new(None)));
    assert!(fx.in_library("second.pdf"));
}

#[test]
fn accepting_a_structure_without_an_existing_destination_withdraws_the_permission() {
    let mut fx = Fixture::organized();
    automatic::enable(&fx.store, &fx.ws).unwrap();
    let renamed = Structure {
        destinations: vec![Destination::new("Papers", "書類の説明")],
    };
    fx.store.set_structure(fx.ws.id, &renamed).unwrap();
    assert!(matches!(
        automatic::permission(&fx.store, &fx.ws).unwrap(),
        Permission::Off(Off::ManualRunNeeded(_))
    ));
}

#[test]
fn a_manual_run_that_moves_nothing_after_drift_lets_enabling_pass() {
    let mut fx = Fixture::organized();
    automatic::enable(&fx.store, &fx.ws).unwrap();
    let lib = fx.root.join(LIBRARY);
    fs::rename(lib.join("書類"), lib.join("Papers")).unwrap();
    drift::sync(&fx.store, &fx.ws).unwrap();
    let (q, _) = drift::open(&fx.store, &fx.ws).unwrap().remove(0);
    drift::adopt(&mut fx.store, &fx.ws, &q).unwrap();
    let err = automatic::enable(&fx.store, &fx.ws).unwrap_err();
    assert!(
        format!("{err:#}").contains("a manual Run must finish first"),
        "{err:#}"
    );

    let plan = make_plan(&fx.store, &fx.ws, &ByExtension, RunKind::Manual, NOW).unwrap();
    assert!(plan.moves.is_empty());
    let report = apply(&fx.store, &fx.ws, &plan.moves, &|| false).unwrap();
    assert_eq!(report.done, 0);

    assert!(automatic::enable(&fx.store, &fx.ws).unwrap());
}

#[test]
fn declining_every_move_group_of_a_first_manual_run_lets_enabling_pass() {
    let fx = Fixture::new();
    fx.add("first.pdf");
    let plan = make_plan(&fx.store, &fx.ws, &ByExtension, RunKind::Manual, NOW).unwrap();
    assert_eq!(plan.moves.len(), 1);

    // Every Move Group declined: nothing is approved.
    let report = apply(&fx.store, &fx.ws, &[], &|| false).unwrap();
    assert_eq!(report.done, 0);
    assert!(fx.root.join("first.pdf").exists());

    assert!(automatic::enable(&fx.store, &fx.ws).unwrap());
}

#[test]
fn a_plan_that_is_only_shown_does_not_count_as_a_manual_run() {
    let fx = Fixture::new();
    fx.add("first.pdf");
    // A dry run makes the Plan and applies nothing.
    make_plan(&fx.store, &fx.ws, &ByExtension, RunKind::Manual, NOW).unwrap();

    assert!(fx.store.runs(fx.ws.id).unwrap().is_empty());
    let err = automatic::enable(&fx.store, &fx.ws).unwrap_err();
    assert!(
        format!("{err:#}").contains("no manual Run has finished yet"),
        "{err:#}"
    );
}
