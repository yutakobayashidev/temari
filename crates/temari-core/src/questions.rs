//! Questions about Held Items and the user's answers to them.
//!
//! Preparing a Run opens a Question for each unclear Held Item. Each answer
//! is kept as soon as it is given, and moves made from an answer are recorded
//! in a Run of their own, so they can be undone like any other Run (ADR 0002, ADR 0003).

use std::collections::HashSet;

use anyhow::{Result, bail};

use crate::plan::{HoldReason, Plan, PlannedMove, free_target};
use crate::run::apply_as;
use crate::store::{Answer, QuestionRecord, Store, Suggestion, WorkspaceRecord};
use crate::structure::Destination;
use crate::time::now_secs;
use crate::workspace::{self, Readiness, ScannedItem, State};

/// The Run kind recorded for moves made from answers.
pub const RUN_KIND: &str = "question";

/// What happened when the user answered a Question.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The Item was moved; the answer is kept and the Question is answered.
    Moved {
        run_id: i64,
        /// Target path relative to the Workspace.
        dst: String,
    },
    /// An Exclusion was recorded; the answer is kept.
    Excluded,
    /// Nothing moved and the Question stays open, for the given reason.
    NotMoved(String),
    /// The Item is gone or excluded, so the Question was closed unanswered.
    Closed(String),
}

/// Opens a Question for each Item the Plan holds because no single
/// Destination clearly fits it, and keeps the Plan's judgement of the Item
/// with it as its Suggestion. Items held by Structure Drift get none; the
/// Drift has its own Question. An Item that already has an open Question
/// keeps it, under its current name, and its Suggestion is replaced.
pub(crate) fn open_for_held(store: &Store, ws: &WorkspaceRecord, plan: &Plan) -> Result<()> {
    let now = now_secs();
    let structure = store.structure(ws.id)?;
    for h in plan.held.iter().filter(|h| h.reason == HoldReason::Unclear) {
        store.open_question(ws.id, h.item.file, &h.item.name, now)?;
        // A judgement naming no Destination of the Structure suggests nothing.
        let suggestion = structure.get(&h.judgement.choice).map(|_| Suggestion {
            destination: h.judgement.choice.clone(),
            confidence: h.judgement.confidence,
            scope: h.judgement.scope,
            by_content: h.by_content,
        });
        store.set_suggestion(ws.id, h.item.file, suggestion.as_ref())?;
    }
    Ok(())
}

/// Closes open Questions whose Items are no longer directly under the
/// Workspace or are now excluded. `scanned` is a fresh scan of the Workspace.
pub fn close_settled(store: &Store, ws: &WorkspaceRecord, scanned: &[ScannedItem]) -> Result<()> {
    for q in store.open_questions(ws.id)? {
        if let Some(reason) = settled(scanned.iter().find(|i| i.file == q.file)) {
            store.close_question(ws.id, q.file, reason, now_secs())?;
        }
    }
    Ok(())
}

fn settled(item: Option<&ScannedItem>) -> Option<&'static str> {
    match item {
        None => Some("the Item is no longer directly under the Workspace"),
        Some(i) if i.state == State::Excluded => Some("the Item was excluded"),
        Some(_) => None,
    }
}

/// Open Questions, oldest first, after closing those that no longer apply.
pub fn open(
    store: &Store,
    ws: &WorkspaceRecord,
    readiness: Readiness,
) -> Result<Vec<QuestionRecord>> {
    let scanned = workspace::scan(store, ws, readiness)?;
    close_settled(store, ws, &scanned)?;
    store.open_questions(ws.id)
}

/// Answers a Question by moving the Item to an existing Destination. The move
/// is checked just before it happens and recorded before and after it.
pub fn move_to(
    store: &Store,
    ws: &WorkspaceRecord,
    q: &QuestionRecord,
    destination: &str,
    readiness: Readiness,
) -> Result<Outcome> {
    if store.structure(ws.id)?.get(destination).is_none() {
        bail!("there is no Destination named {destination:?}");
    }
    move_and_answer(store, ws, q, destination, Answer::Move, readiness)
}

/// Answers a Question by adding a Destination for the Item and moving it
/// there. The Destination stays in the Structure even if the move does not
/// happen.
pub fn add_destination_and_move(
    store: &mut Store,
    ws: &WorkspaceRecord,
    q: &QuestionRecord,
    destination: Destination,
    readiness: Readiness,
) -> Result<Outcome> {
    // Check the Item first so a gone Item does not leave a new Destination behind.
    if let Err(outcome) = locate(store, ws, q, readiness)? {
        return Ok(outcome);
    }
    let name = destination.name.clone();
    store.add_destination(ws.id, destination)?;
    move_and_answer(store, ws, q, &name, Answer::NewDestination, readiness)
}

/// Answers a Question with an Exclusion, so Temari never organizes the Item.
pub fn exclude(store: &Store, ws: &WorkspaceRecord, q: &QuestionRecord) -> Result<Outcome> {
    let scanned = workspace::scan(store, ws, Readiness::default())?;
    if let Some(reason) = settled(scanned.iter().find(|i| i.file == q.file)) {
        store.close_question(ws.id, q.file, reason, now_secs())?;
        return Ok(Outcome::Closed(reason.into()));
    }
    store.add_exclusion(ws.id, q.file)?;
    store.answer_question(q.id, Answer::Exclude, None, None, now_secs())?;
    Ok(Outcome::Excluded)
}

fn move_and_answer(
    store: &Store,
    ws: &WorkspaceRecord,
    q: &QuestionRecord,
    destination: &str,
    answer: Answer,
    readiness: Readiness,
) -> Result<Outcome> {
    let item = match locate(store, ws, q, readiness)? {
        Ok(item) => item,
        Err(outcome) => return Ok(outcome),
    };
    let dst = free_target(
        &ws.path,
        &ws.library,
        destination,
        &item.name,
        &mut HashSet::new(),
    );
    let planned = PlannedMove {
        item,
        destination: destination.to_string(),
        dst: dst.clone(),
        by_content: false,
    };
    let report = apply_as(store, ws, &[planned], &|| false, RUN_KIND)?;
    if report.done == 1 {
        store.answer_question(
            q.id,
            answer,
            Some(destination),
            Some(report.run_id),
            now_secs(),
        )?;
        return Ok(Outcome::Moved {
            run_id: report.run_id,
            dst,
        });
    }
    let reason = report
        .skipped
        .into_iter()
        .next()
        .map(|(_, why)| why)
        .unwrap_or_else(|| "the move did not happen".into());
    Ok(Outcome::NotMoved(reason))
}

/// Finds the Question's Item on disk, or says why it cannot be moved now.
fn locate(
    store: &Store,
    ws: &WorkspaceRecord,
    q: &QuestionRecord,
    readiness: Readiness,
) -> Result<std::result::Result<ScannedItem, Outcome>> {
    let scanned = workspace::scan(store, ws, readiness)?;
    locate_in(store, ws, q, &scanned)
}

/// [`locate`] in an existing scan of the Workspace.
pub(crate) fn locate_in(
    store: &Store,
    ws: &WorkspaceRecord,
    q: &QuestionRecord,
    scanned: &[ScannedItem],
) -> Result<std::result::Result<ScannedItem, Outcome>> {
    let item = scanned.iter().find(|i| i.file == q.file).cloned();
    if let Some(reason) = settled(item.as_ref()) {
        store.close_question(ws.id, q.file, reason, now_secs())?;
        return Ok(Err(Outcome::Closed(reason.into())));
    }
    Ok(match item {
        Some(item) if item.state == State::Eligible => Ok(item),
        Some(item) if item.state == State::MovedBack => Err(Outcome::NotMoved(
            "the user returned this Item after Temari moved it".into(),
        )),
        _ => Err(Outcome::NotMoved("the Item is still changing".into())),
    })
}
