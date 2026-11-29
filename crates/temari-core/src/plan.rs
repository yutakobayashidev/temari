//! Plans and Move Groups (ADR 0002).

use std::collections::HashSet;
use std::path::Path;

use anyhow::{Result, bail};

use crate::classify::{Classifier, Judgement, Thresholds};
use crate::drift;
use crate::questions;
use crate::store::{Store, WorkspaceRecord};
use crate::structure::{Structure, Subdivision, place};
use crate::time::now_secs;
use crate::workspace::{self, Readiness, ScannedItem, State};

#[derive(Clone, Debug)]
pub struct PlannedMove {
    pub item: ScannedItem,
    pub destination: String,
    /// Target path relative to the Workspace.
    pub dst: String,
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

pub fn make_plan(
    store: &Store,
    ws: &WorkspaceRecord,
    classifier: &dyn Classifier,
    thresholds: Thresholds,
    readiness: Readiness,
) -> Result<Plan> {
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
    let mut settled = Vec::new();
    for (item, judgement) in eligible.into_iter().zip(judgements) {
        if thresholds.accepts(&judgement) && structure.get(&judgement.choice).is_some() {
            settled.push((item, judgement));
        } else {
            store.open_question(ws.id, item.file, &item.name, now_secs())?;
            plan.held.push(HeldItem {
                item,
                judgement,
                reason: HoldReason::Unclear,
            });
        }
    }
    let places = places_within(classifier, &structure, &settled, thresholds)?;
    let mut taken = HashSet::new();
    for ((item, judgement), place) in settled.into_iter().zip(places) {
        if drifted.contains(&place) || drifted.contains(&judgement.choice) {
            plan.held.push(HeldItem {
                item,
                judgement,
                reason: HoldReason::Drift,
            });
            continue;
        }
        let dst = free_target(&ws.path, &ws.library, &place, &item.name, &mut taken);
        plan.moves.push(PlannedMove {
            item,
            destination: place,
            dst,
        });
    }
    Ok(plan)
}

/// Where each settled Item goes: for a Destination with Subdivisions, the
/// Subdivision a second judgement settles, else the Destination itself, so
/// an Item whose Destination is settled is never held (ADR 0011).
fn places_within(
    classifier: &dyn Classifier,
    structure: &Structure,
    settled: &[(ScannedItem, Judgement)],
    thresholds: Thresholds,
) -> Result<Vec<String>> {
    let mut places: Vec<String> = settled.iter().map(|(_, j)| j.choice.clone()).collect();
    for d in structure
        .destinations
        .iter()
        .filter(|d| !d.subdivisions.is_empty())
    {
        let at: Vec<usize> = (0..settled.len())
            .filter(|&i| settled[i].1.choice == d.name)
            .collect();
        if at.is_empty() {
            continue;
        }
        let facts: Vec<_> = at.iter().map(|&i| settled[i].0.facts()).collect();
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
