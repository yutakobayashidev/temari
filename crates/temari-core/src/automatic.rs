//! Automatic Organization: the permission per Workspace, automatic Runs, and
//! the notification after an automatic Run that opens new Questions (ADR 0002,
//! ADR 0006, ADR 0009).

use std::collections::HashSet;
use std::fmt;
use std::process::{Command, Stdio};

use anyhow::{Result, bail};

use crate::classify::{Classifier, Thresholds};
use crate::drift;
use crate::plan::make_plan;
use crate::run::{RunReport, apply_locked, recover_locked};
use crate::shell;
use crate::store::{Store, WorkspaceRecord};
use crate::workspace::Readiness;

/// The Run kind recorded for automatic Runs.
pub const RUN_KIND: &str = "automatic";

/// The environment variable naming the notification command.
pub const NOTIFY_COMMAND_VAR: &str = "TEMARI_NOTIFY_COMMAND";

/// Whether automatic Runs may organize a Workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Permission {
    On,
    Off(Off),
}

/// Why Automatic Organization is off for a Workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Off {
    /// These Destinations are in Structure Drift that is not resolved yet.
    Drift(Vec<String>),
    /// No manual Run has finished yet.
    NoManualRun,
    /// The permission was withdrawn for the given reason, and a manual Run
    /// must finish before it can be granted again.
    ManualRunNeeded(String),
    /// The permission is not granted. The reason says why it was withdrawn,
    /// if it was.
    NotGranted(Option<String>),
}

impl fmt::Display for Off {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Off::Drift(names) => write!(
                f,
                "Structure Drift in {} is not resolved; answer it with `temari questions`",
                names.join(", ")
            ),
            Off::NoManualRun => write!(f, "no manual Run has finished yet"),
            Off::ManualRunNeeded(reason) => {
                write!(f, "{reason}; a manual Run must finish first")
            }
            Off::NotGranted(None) => write!(f, "not enabled"),
            Off::NotGranted(Some(reason)) => write!(f, "{reason}"),
        }
    }
}

/// Whether Automatic Organization is on for `ws`, from the records. Structure
/// Drift counts as of the last time it was detected.
pub fn permission(store: &Store, ws: &WorkspaceRecord) -> Result<Permission> {
    let drifted: Vec<String> = store
        .open_drift_questions(ws.id)?
        .into_iter()
        .map(|q| q.destination)
        .collect();
    if !drifted.is_empty() {
        return Ok(Permission::Off(Off::Drift(drifted)));
    }
    let rec = store.automatic(ws.id)?;
    if rec.as_ref().is_some_and(|r| r.granted) {
        return Ok(Permission::On);
    }
    let Some(last) = store.last_finished_manual_run(ws.id)? else {
        return Ok(Permission::Off(Off::NoManualRun));
    };
    let reason = rec.as_ref().and_then(|r| r.reason.clone());
    if rec
        .as_ref()
        .and_then(|r| r.manual_run_after)
        .is_some_and(|after| last <= after)
    {
        return Ok(Permission::Off(Off::ManualRunNeeded(
            reason.unwrap_or_else(|| "the Structure changed".into()),
        )));
    }
    Ok(Permission::Off(Off::NotGranted(reason)))
}

/// Grants the permission. Refuses, with the reason, until a manual Run has
/// finished and while Structure Drift is unresolved. Returns `false` if it was
/// already on.
pub fn enable(store: &Store, ws: &WorkspaceRecord) -> Result<bool> {
    drift::sync(store, ws)?;
    match permission(store, ws)? {
        Permission::On => Ok(false),
        Permission::Off(Off::NotGranted(_)) => {
            store.grant_automatic(ws.id)?;
            Ok(true)
        }
        Permission::Off(why) => bail!("cannot enable Automatic Organization: {why}"),
    }
}

/// Withdraws the permission. Returns `false` if it was not on.
pub fn disable(store: &Store, ws: &WorkspaceRecord) -> Result<bool> {
    if !store.automatic(ws.id)?.is_some_and(|r| r.granted) {
        return Ok(false);
    }
    store.withdraw_automatic(ws.id, "disabled with `temari auto disable`", false)?;
    Ok(true)
}

/// What an automatic Run did for one Workspace.
#[derive(Debug)]
pub enum Outcome {
    /// Another Run holds the Workspace's Run lock, so nothing was done.
    Busy,
    /// Automatic Organization is off, so nothing was done.
    NotPermitted(Off),
    Ran(AutomaticRun),
}

#[derive(Debug)]
pub struct AutomaticRun {
    /// The Run that applied the Plan, or `None` if nothing was moved.
    pub report: Option<RunReport>,
    pub held: usize,
    pub waiting: usize,
    /// Questions about Items and about Structure Drift opened by this Run.
    pub new_questions: usize,
    /// Set when making the Plan found Structure Drift, which withdrew the
    /// permission; nothing was moved.
    pub withdrawn: Option<Off>,
    pub notification: Notification,
}

/// What happened to the notification after an automatic Run.
#[derive(Debug, PartialEq, Eq)]
pub enum Notification {
    /// The Run opened no new Questions.
    NotNeeded,
    /// The notification command ran and succeeded.
    Sent,
    /// No notification command is configured; the message is for the log.
    Logged { message: String },
    /// The notification command failed. The Run is not affected.
    Failed { message: String, error: String },
}

/// Runs the configured notification command, or reports that there is none.
pub struct Notifier {
    command: Option<String>,
}

impl Notifier {
    /// A notifier that runs `command` through `sh` with the title and the
    /// message appended as arguments. An empty command counts as none.
    pub fn new(command: Option<String>) -> Self {
        Self {
            command: command.filter(|c| !c.trim().is_empty()),
        }
    }

    /// The command named by `TEMARI_NOTIFY_COMMAND`.
    pub fn from_env() -> Self {
        Self::new(std::env::var(NOTIFY_COMMAND_VAR).ok())
    }

    fn send(&self, title: &str, message: &str) -> Notification {
        let Some(command) = &self.command else {
            return Notification::Logged {
                message: format!("{title}: {message}"),
            };
        };
        let status = Command::new("sh")
            .arg("-c")
            .arg(format!("{command} \"$@\""))
            .arg("sh")
            .arg(title)
            .arg(message)
            .stdin(Stdio::null())
            .status();
        let error = match status {
            Ok(s) if s.success() => return Notification::Sent,
            Ok(s) => format!("{command} exited with {s}"),
            Err(e) => format!("could not run {command}: {e}"),
        };
        Notification::Failed {
            message: format!("{title}: {message}"),
            error,
        }
    }
}

/// Makes a Plan for `ws` with [`Thresholds::AUTOMATIC`] and applies it without
/// approval, if Automatic Organization is on and no other Run holds the
/// Workspace. The Run is recorded like a manual one. If it opens new
/// Questions, `notifier` is used once; its failure does not fail the Run.
pub fn run(
    store: &Store,
    ws: &WorkspaceRecord,
    classifier: &dyn Classifier,
    readiness: Readiness,
    notifier: &Notifier,
) -> Result<Outcome> {
    let Some(_lock) = store.try_lock(ws)? else {
        return Ok(Outcome::Busy);
    };
    if let Permission::Off(why) = permission(store, ws)? {
        return Ok(Outcome::NotPermitted(why));
    }
    recover_locked(store, ws)?;
    let before = open_question_ids(store, ws)?;
    let plan = make_plan(store, ws, classifier, Thresholds::AUTOMATIC, readiness)?;
    let new_questions = open_question_ids(store, ws)?.difference(&before).count();
    // Making the Plan detects Structure Drift, which withdraws the permission.
    let withdrawn = match permission(store, ws)? {
        Permission::On => None,
        Permission::Off(why) => Some(why),
    };
    let report = if withdrawn.is_none() && !plan.moves.is_empty() {
        Some(apply_locked(store, ws, &plan.moves, &|| false, RUN_KIND)?)
    } else {
        None
    };
    let notification = if new_questions == 0 {
        Notification::NotNeeded
    } else {
        let noun = if new_questions == 1 {
            "Question"
        } else {
            "Questions"
        };
        notifier.send(
            &format!("Temari: {new_questions} new {noun}"),
            &format!(
                "Answer them with `temari -w {} questions`.",
                shell::quote(&ws.path)
            ),
        )
    };
    Ok(Outcome::Ran(AutomaticRun {
        report,
        held: plan.held.len(),
        waiting: plan.waiting.len(),
        new_questions,
        withdrawn,
        notification,
    }))
}

/// Ids of open Questions, tagged by kind so the two id spaces do not collide.
fn open_question_ids(store: &Store, ws: &WorkspaceRecord) -> Result<HashSet<(bool, i64)>> {
    let items = store
        .open_questions(ws.id)?
        .into_iter()
        .map(|q| (false, q.id));
    let drifts = store
        .open_drift_questions(ws.id)?
        .into_iter()
        .map(|q| (true, q.id));
    Ok(items.chain(drifts).collect())
}
