//! Plans and Move Groups (ADR 0002).

use std::collections::HashSet;
use std::path::Path;

use anyhow::{Result, bail};

use crate::classify::{Classifier, Judgement, Thresholds};
use crate::content;
use crate::drift;
use crate::questions;
use crate::store::{Store, WorkspaceRecord};
use crate::structure::{Destination, Structure, Subdivision, place};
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
    /// The judgement was made with an excerpt of the contents.
    pub by_content: bool,
    pub reason: HoldReason,
}

/// Why an Eligible Item stays where it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HoldReason {
    /// No single Destination clearly fits it.
    Unclear,
    /// Its Destination is in Structure Drift. The Drift has its own Question,
    /// and the Item is classified again once the Drift is resolved.
    Drift,
}

/// The moves proposed for one Run, plus the Items it leaves alone and why.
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

/// All moves of a Plan that go to the same Destination or Subdivision.
#[derive(Clone, Debug)]
pub struct MoveGroup<'a> {
    pub destination: &'a str,
    pub moves: Vec<&'a PlannedMove>,
}

impl Plan {
    /// Move Groups in the order of `order`, the places of the Structure
    /// (see [`Structure::places`]).
    pub fn groups<'a>(&'a self, order: &'a [String]) -> Vec<MoveGroup<'a>> {
        groups(&self.moves, order)
    }
}

pub(crate) fn groups<'a>(moves: &'a [PlannedMove], order: &'a [String]) -> Vec<MoveGroup<'a>> {
    order
        .iter()
        .filter_map(|d| {
            let moves: Vec<_> = moves.iter().filter(|m| &m.destination == d).collect();
            (!moves.is_empty()).then_some(MoveGroup {
                destination: d.as_str(),
                moves,
            })
        })
        .collect()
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

/// Makes the Plan for a Run and opens Questions for unclear Held Items.
pub fn make_plan(
    store: &Store,
    ws: &WorkspaceRecord,
    classifier: &dyn Classifier,
    kind: RunKind,
    readiness: Readiness,
) -> Result<Plan> {
    let plan = preview_plan(store, ws, classifier, kind, readiness)?;
    questions::open_for_held(store, ws, &plan)?;
    Ok(plan)
}

/// Previews a Plan. Each Eligible Item is classified by its name.
/// In a manual Run in a Workspace that allows Content Reading, Items the name
/// leaves unclear are classified again with an excerpt of their contents.
///
/// Like `status`, this detects Structure Drift and closes Questions for
/// Items that have left the Workspace root or are now excluded.
pub fn preview_plan(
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
    let mut judgements = if facts.is_empty() {
        Vec::new()
    } else {
        classifier.judge_structure(&facts, &structure)?
    };
    let by_content = if kind.may_read_contents() && store.content_reading(ws.id)? {
        read_contents(
            classifier,
            &eligible,
            &mut judgements,
            &structure.destinations,
            |j| settles(thresholds, &structure, j),
            |item, extension| content::excerpt(&ws.path.join(&item.name), extension),
        )?
    } else {
        vec![false; eligible.len()]
    };
    let judged = eligible.into_iter().zip(judgements).zip(by_content).map(
        |((item, judgement), by_content)| Judged {
            item,
            judgement,
            by_content,
        },
    );
    let mut settled = Vec::new();
    for j in judged {
        if settles(thresholds, &structure, &j.judgement) {
            settled.push(j);
        } else {
            plan.held.push(HeldItem {
                item: j.item,
                judgement: j.judgement,
                by_content: j.by_content,
                reason: HoldReason::Unclear,
            });
        }
    }
    let places = places_within(classifier, &structure, &settled, thresholds)?;
    let mut taken = HashSet::new();
    for (
        Judged {
            item,
            judgement,
            by_content,
        },
        place,
    ) in settled.into_iter().zip(places)
    {
        if drifted.contains(&place) || drifted.contains(&judgement.choice) {
            plan.held.push(HeldItem {
                item,
                judgement,
                by_content,
                reason: HoldReason::Drift,
            });
            continue;
        }
        let dst = free_target(&ws.path, &ws.library, &place, &item.name, &mut taken);
        plan.moves.push(PlannedMove {
            item,
            destination: place,
            dst,
            by_content,
        });
    }
    Ok(plan)
}

/// Where each settled Item goes: for a Destination with Subdivisions, the
/// Subdivision a second judgement by name settles, else the Destination
/// itself, so an Item whose Destination is settled is never held (ADR 0011).
fn places_within(
    classifier: &dyn Classifier,
    structure: &Structure,
    settled: &[Judged],
    thresholds: Thresholds,
) -> Result<Vec<String>> {
    let mut places: Vec<String> = settled.iter().map(|j| j.judgement.choice.clone()).collect();
    for d in structure
        .destinations
        .iter()
        .filter(|d| !d.subdivisions.is_empty())
    {
        let at: Vec<usize> = (0..settled.len())
            .filter(|&i| settled[i].judgement.choice == d.name)
            .collect();
        if at.is_empty() {
            continue;
        }
        let facts: Vec<_> = at.iter().map(|&i| settled[i].item.facts()).collect();
        let choices: Vec<_> = d.subdivisions.iter().map(Subdivision::as_choice).collect();
        let second = classifier.judge(&facts, &choices)?;
        for (&i, j) in at.iter().zip(second) {
            if thresholds.accepts(&j) && d.subdivision(&j.choice).is_some() {
                places[i] = place(&d.name, &j.choice);
            }
        }
    }
    Ok(places)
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

/// Classifies again among `choices`, with an excerpt of its contents, each
/// file whose name-only judgement does not `settle` (ADR 0010). Files with an
/// empty excerpt, and folders, keep their name-only judgement. Returns, per
/// Item, whether its judgement was made with an excerpt.
pub(crate) fn read_contents(
    classifier: &dyn Classifier,
    items: &[ScannedItem],
    judgements: &mut [Judgement],
    choices: &[Destination],
    settles: impl Fn(&Judgement) -> bool,
    excerpt: impl Fn(&ScannedItem, &str) -> Option<String>,
) -> Result<Vec<bool>> {
    let mut by_content = vec![false; items.len()];
    let mut asked = Vec::new();
    let mut facts = Vec::new();
    for (i, (item, j)) in items.iter().zip(judgements.iter()).enumerate() {
        if item.is_dir || settles(j) {
            continue;
        }
        let mut f = item.facts();
        f.excerpt = excerpt(item, &f.extension);
        if f.excerpt.is_some() {
            asked.push(i);
            facts.push(f);
        }
    }
    if facts.is_empty() {
        return Ok(by_content);
    }
    let again = classifier.judge(&facts, choices)?;
    for (i, judgement) in asked.into_iter().zip(again) {
        judgements[i] = judgement;
        by_content[i] = true;
    }
    Ok(by_content)
}

/// Picks `Library/<place>/name`, where a place is a Destination or a
/// Subdivision's "Destination/Subdivision", adding " (2)", " (3)", … before the
/// extension when the name is already taken on disk or in this Plan.
pub(crate) fn free_target(
    root: &Path,
    library: &str,
    dest: &str,
    name: &str,
    taken: &mut HashSet<String>,
) -> String {
    let name = name.rsplit('/').next().unwrap_or(name);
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
