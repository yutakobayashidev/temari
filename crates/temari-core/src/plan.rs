//! Plans and Move Groups (ADR 0002).

use std::collections::HashSet;
use std::path::Path;

use anyhow::{Result, bail};

use crate::classify::{Classifier, Judgement, Thresholds};
use crate::content;
use crate::drift;
use crate::questions;
use crate::store::{Store, WorkspaceRecord};
use crate::structure::Structure;
use crate::time::now_secs;
use crate::workspace::{self, Readiness, ScannedItem, State};

#[derive(Clone, Debug)]
pub struct PlannedMove {
    pub item: ScannedItem,
    pub destination: String,
    /// Target path relative to the Workspace.
    pub dst: String,
    /// The Destination was settled by Content Reading, not by the name alone.
    pub by_content: bool,
}

#[derive(Clone, Debug)]
pub struct HeldItem {
    pub item: ScannedItem,
    pub judgement: Judgement,
    pub reason: HoldReason,
}

/// Why an Eligible Item stays where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HoldReason {
    /// No single Destination clearly fits it; a Question is opened for it.
    Unclear,
    /// Its Destination is in Structure Drift. The Drift has its own Question,
    /// and the Item is classified again once the Drift is resolved.
    Drift,
}

/// The moves proposed for one Run, plus the Items it leaves alone and why.
/// Making a Plan opens a Question for each Held Item that no Destination
/// clearly fits and has none open, and one for each Structure Drift.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    pub moves: Vec<PlannedMove>,
    pub held: Vec<HeldItem>,
    pub waiting: Vec<ScannedItem>,
    pub moved_back: Vec<ScannedItem>,
    pub excluded: Vec<ScannedItem>,
    /// Destinations in Structure Drift; nothing moves into them.
    pub drifts: Vec<drift::Drift>,
}

/// All moves of a Plan that go to the same Destination.
#[derive(Clone, Debug)]
pub struct MoveGroup<'a> {
    pub destination: &'a str,
    pub moves: Vec<&'a PlannedMove>,
}

impl Plan {
    /// Move Groups in Structure order.
    pub fn groups<'a>(&'a self, order: &'a [String]) -> Vec<MoveGroup<'a>> {
        order
            .iter()
            .filter_map(|d| {
                let moves: Vec<_> = self.moves.iter().filter(|m| &m.destination == d).collect();
                (!moves.is_empty()).then_some(MoveGroup {
                    destination: d.as_str(),
                    moves,
                })
            })
            .collect()
    }
}

/// Whether the user approves the Plan (manual) or not (automatic, ADR 0002).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunKind {
    Manual,
    Automatic,
}

impl RunKind {
    pub fn thresholds(self) -> Thresholds {
        match self {
            RunKind::Manual => Thresholds::MANUAL,
            RunKind::Automatic => Thresholds::AUTOMATIC,
        }
    }

    /// Content Reading is used only where the user approves the Plan, until
    /// an experiment calibrates it for automatic Runs (ADR 0010).
    fn may_read_contents(self) -> bool {
        self == RunKind::Manual
    }
}

/// Makes the Plan for a Run. Each Eligible Item is classified by its name.
/// In a manual Run in a Workspace that allows Content Reading, Items the name
/// leaves unclear are classified again with an excerpt of their contents.
pub fn make_plan(
    store: &Store,
    ws: &WorkspaceRecord,
    classifier: &dyn Classifier,
    kind: RunKind,
    readiness: Readiness,
) -> Result<Plan> {
    let thresholds = kind.thresholds();
    let structure = store.structure(ws.id)?;
    if structure.destinations.is_empty() {
        bail!("this Workspace has no accepted Structure yet");
    }
    let mut plan = Plan {
        drifts: drift::sync(store, ws)?,
        ..Plan::default()
    };
    let drifted: HashSet<String> = plan.drifts.iter().map(|d| d.destination.clone()).collect();
    let mut eligible = Vec::new();
    let scanned = workspace::scan(store, ws, readiness)?;
    questions::close_settled(store, ws, &scanned)?;
    for item in scanned {
        match item.state {
            State::Eligible => eligible.push(item),
            State::Waiting => plan.waiting.push(item),
            State::MovedBack => plan.moved_back.push(item),
            State::Excluded => plan.excluded.push(item),
        }
    }
    let facts: Vec<_> = eligible.iter().map(ScannedItem::facts).collect();
    let judgements = if facts.is_empty() {
        Vec::new()
    } else {
        classifier.judge_structure(&facts, &structure)?
    };
    let mut judged: Vec<Judged> = eligible
        .into_iter()
        .zip(judgements)
        .map(|(item, judgement)| Judged {
            item,
            judgement,
            by_content: false,
        })
        .collect();
    if kind.may_read_contents() && store.content_reading(ws.id)? {
        read_contents(ws, classifier, &structure, thresholds, &mut judged)?;
    }
    let mut taken = HashSet::new();
    for Judged {
        item,
        judgement,
        by_content,
    } in judged
    {
        let settled = settles(thresholds, &structure, &judgement);
        if settled && drifted.contains(&judgement.choice) {
            plan.held.push(HeldItem {
                item,
                judgement,
                reason: HoldReason::Drift,
            });
        } else if settled {
            let dst = free_target(
                &ws.path,
                &ws.library,
                &judgement.choice,
                &item.name,
                &mut taken,
            );
            plan.moves.push(PlannedMove {
                item,
                destination: judgement.choice,
                dst,
                by_content,
            });
        } else {
            store.open_question(ws.id, item.file, &item.name, now_secs())?;
            plan.held.push(HeldItem {
                item,
                judgement,
                reason: HoldReason::Unclear,
            });
        }
    }
    Ok(plan)
}

struct Judged {
    item: ScannedItem,
    judgement: Judgement,
    /// The judgement was made with an excerpt of the contents.
    by_content: bool,
}

fn settles(thresholds: Thresholds, structure: &Structure, j: &Judgement) -> bool {
    thresholds.accepts(j) && structure.get(&j.choice).is_some()
}

/// Classifies again, with an excerpt, each file whose name settled nothing
/// (ADR 0010). Files with an empty excerpt keep their name-only judgement.
fn read_contents(
    ws: &WorkspaceRecord,
    classifier: &dyn Classifier,
    structure: &Structure,
    thresholds: Thresholds,
    judged: &mut [Judged],
) -> Result<()> {
    let mut asked = Vec::new();
    let mut facts = Vec::new();
    for (i, j) in judged.iter().enumerate() {
        if j.item.is_dir || settles(thresholds, structure, &j.judgement) {
            continue;
        }
        let mut f = j.item.facts();
        f.excerpt = content::excerpt(&ws.path.join(&j.item.name), &f.extension);
        if f.excerpt.is_some() {
            asked.push(i);
            facts.push(f);
        }
    }
    if facts.is_empty() {
        return Ok(());
    }
    let again = classifier.judge_structure(&facts, structure)?;
    for (i, judgement) in asked.into_iter().zip(again) {
        judged[i].judgement = judgement;
        judged[i].by_content = true;
    }
    Ok(())
}

/// Picks `Library/Destination/name`, adding " (2)", " (3)", … before the
/// extension when the name is already taken on disk or in this Plan.
pub(crate) fn free_target(
    root: &Path,
    library: &str,
    dest: &str,
    name: &str,
    taken: &mut HashSet<String>,
) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    let mut n = 1;
    loop {
        let candidate = if n == 1 {
            name.to_string()
        } else {
            format!("{stem} ({n}){ext}")
        };
        let rel = format!("{library}/{dest}/{candidate}");
        if !taken.contains(&rel) && !root.join(&rel).exists() {
            taken.insert(rel.clone());
            return rel;
        }
        n += 1;
    }
}
