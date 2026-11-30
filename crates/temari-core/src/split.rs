//! Splitting a crowded Destination into Subdivisions (ADR 0011).
//!
//! When more than [`CROWDED_AFTER`] Items sit directly in a Destination,
//! Temari suggests splitting it. A proposal offers the candidates from the
//! second-level catalog and the user's own names that enough of those Items
//! clearly fit. Accepting Subdivisions only changes the Structure; Items
//! already in the Destination move only through a Plan the user approves
//! Move Group by Move Group, and automatic Runs never move them.
//! In a Workspace that allows Content Reading, Items whose names settle no
//! Subdivision are judged again with an excerpt, as in a manual Run (ADR 0010).

use std::collections::HashSet;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};

use crate::catalog;
use crate::classify::{
    Classifier, Judgement, PROPOSAL_THRESHOLDS, Thresholds, subdivisions_fitting,
};
use crate::drift;
use crate::identity::{FileId, Stamp};
use crate::plan::{MoveGroup, PlannedMove, free_target, read_contents};
use crate::run::{RunReport, apply_as};
use crate::store::{Store, WorkspaceRecord};
use crate::structure::{Destination, Subdivision, check_subdivisions, place};
use crate::workspace::{ScannedItem, State, top_level};

/// A Destination with more Items than this directly in it is crowded.
pub const CROWDED_AFTER: usize = 25;

/// The Run kind recorded for moves into Subdivisions from an accepted split.
pub const RUN_KIND: &str = "split";

/// Items directly in a Destination's folder: everything Temari would treat
/// as an Item there, except the folders of its Subdivisions and folders
/// Temari remembers for another place. Empty if the folder does not exist.
pub fn direct_items(
    store: &Store,
    ws: &WorkspaceRecord,
    destination: &Destination,
) -> Result<Vec<ScannedItem>> {
    let rel = format!("{}/{}", ws.library, destination.name);
    let dir = ws.path.join(&rel);
    if !dir.is_dir() {
        return Ok(Vec::new());
    }
    let subdivisions: HashSet<String> = destination
        .subdivisions
        .iter()
        .map(|s| s.name.to_lowercase())
        .collect();
    let mut items = Vec::new();
    for (name, meta) in top_level(&dir)? {
        let file = FileId::of(&meta);
        if meta.is_dir()
            && (subdivisions.contains(&name.to_lowercase())
                || store.destination_of_folder(ws.id, file)?.is_some())
        {
            continue;
        }
        items.push(ScannedItem {
            name: format!("{rel}/{name}"),
            file,
            stamp: Stamp::of(&meta),
            is_dir: meta.is_dir(),
            state: State::Eligible,
        });
    }
    items.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(items)
}

/// Destinations with more than [`CROWDED_AFTER`] Items directly in them, in
/// Structure order, with their counts.
pub fn crowded(store: &Store, ws: &WorkspaceRecord) -> Result<Vec<(String, usize)>> {
    let mut out = Vec::new();
    for d in store.structure(ws.id)?.destinations {
        let n = direct_items(store, ws, &d)?.len();
        if n > CROWDED_AFTER {
            out.push((d.name, n));
        }
    }
    Ok(out)
}

/// Subdivisions proposed for one Destination, as TOML the user edits and
/// accepts. It lists the Destination's current Subdivisions too, because
/// accepting replaces them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SplitProposal {
    pub destination: String,
    #[serde(rename = "subdivision", default)]
    pub subdivisions: Vec<Subdivision>,
}

impl SplitProposal {
    pub fn from_toml(text: &str) -> Result<Self> {
        let p: SplitProposal = toml::from_str(text)?;
        check_subdivisions(&p.destination, &p.subdivisions)?;
        Ok(p)
    }

    pub fn to_toml(&self) -> Result<String> {
        Ok(toml::to_string_pretty(self)?)
    }
}

/// The candidates for a Destination: its second-level catalog entries, if it
/// is a built-in Destination, then the user's own, leaving out names it
/// already has as Subdivisions and repeated names.
pub fn candidates(destination: &Destination, own: Vec<Subdivision>) -> Vec<Subdivision> {
    let mut seen: HashSet<String> = destination
        .subdivisions
        .iter()
        .map(|s| s.name.to_lowercase())
        .collect();
    catalog::japanese_subdivisions(&destination.name)
        .into_iter()
        .chain(own)
        .filter(|s| seen.insert(s.name.to_lowercase()))
        .collect()
}

/// Judges `items` among `choices` by name. In a Workspace that allows Content
/// Reading, files whose name does not `settle` are judged again with an
/// excerpt of their contents, as in a manual Run (ADR 0010): accepting a split
/// is approved by the user like a manual Run. Returns each judgement and
/// whether it was made with an excerpt.
fn judge(
    store: &Store,
    ws: &WorkspaceRecord,
    classifier: &dyn Classifier,
    items: &[ScannedItem],
    choices: &[Destination],
    settles: impl Fn(&Judgement) -> bool,
) -> Result<(Vec<Judgement>, Vec<bool>)> {
    let facts: Vec<_> = items.iter().map(ScannedItem::facts).collect();
    let mut judgements = classifier.judge(&facts, choices)?;
    let by_content = if store.content_reading(ws.id)? {
        read_contents(
            &ws.path,
            classifier,
            items,
            &mut judgements,
            choices,
            settles,
        )?
    } else {
        vec![false; items.len()]
    };
    Ok((judgements, by_content))
}

/// Proposes Subdivisions for `destination` from `candidates`, keeping only
/// those that at least `min_items` of the Items directly in it clearly fit.
/// The proposal starts with the Subdivisions the Destination already has.
pub fn propose(
    store: &Store,
    ws: &WorkspaceRecord,
    classifier: &dyn Classifier,
    destination: &str,
    candidates: &[Subdivision],
    min_items: usize,
) -> Result<SplitProposal> {
    let structure = store.structure(ws.id)?;
    let Some(d) = structure.get(destination) else {
        bail!("there is no Destination named {destination:?}");
    };
    check_subdivisions(destination, candidates)?;
    let items = direct_items(store, ws, d)?;
    let found = if items.is_empty() || candidates.is_empty() {
        Vec::new()
    } else {
        let choices: Vec<_> = candidates.iter().map(Subdivision::as_choice).collect();
        let (judgements, _) = judge(store, ws, classifier, &items, &choices, |j| {
            PROPOSAL_THRESHOLDS.accepts(j) && choices.iter().any(|c| c.name == j.choice)
        })?;
        subdivisions_fitting(&judgements, &choices, min_items)
    };
    Ok(SplitProposal {
        destination: d.name.clone(),
        subdivisions: d.subdivisions.iter().cloned().chain(found).collect(),
    })
}

/// Makes the accepted Subdivisions the Destination's Subdivisions. Items
/// already in the Destination stay where they are; see [`make_plan`].
pub fn accept(store: &mut Store, ws: &WorkspaceRecord, proposal: &SplitProposal) -> Result<()> {
    if proposal.subdivisions.is_empty() {
        bail!("the proposal has no Subdivisions");
    }
    store.set_subdivisions(ws.id, &proposal.destination, proposal.subdivisions.clone())
}

/// Moves of Items directly in a Destination into its Subdivisions, plus the
/// Items that stay.
#[derive(Clone, Debug, Default)]
pub struct SplitPlan {
    pub moves: Vec<PlannedMove>,
    /// Items no Subdivision clearly fits, or whose Subdivision is in
    /// Structure Drift. They stay directly in the Destination.
    pub staying: Vec<ScannedItem>,
}

impl SplitPlan {
    /// Move Groups, one per Subdivision, in the Destination's order.
    pub fn groups<'a>(&'a self, order: &'a [String]) -> Vec<MoveGroup<'a>> {
        crate::plan::groups(&self.moves, order)
    }
}

/// Classifies the Items directly in `destination` among its Subdivisions,
/// with the thresholds of a manual Run. Refuses while the Destination itself
/// is in Structure Drift.
pub fn make_plan(
    store: &Store,
    ws: &WorkspaceRecord,
    classifier: &dyn Classifier,
    destination: &str,
) -> Result<SplitPlan> {
    let structure = store.structure(ws.id)?;
    let Some(d) = structure.get(destination) else {
        bail!("there is no Destination named {destination:?}");
    };
    if d.subdivisions.is_empty() {
        bail!("{destination:?} has no Subdivisions yet");
    }
    let drifts = drift::sync(store, ws)?;
    if drifts.iter().any(|x| x.destination == d.name) {
        bail!(
            "the folder of {destination:?} is in Structure Drift; answer it with `temari questions` first"
        );
    }
    let drifted: HashSet<&str> = drifts.iter().map(|x| x.destination.as_str()).collect();
    let items = direct_items(store, ws, d)?;
    let mut plan = SplitPlan::default();
    if items.is_empty() {
        return Ok(plan);
    }
    let choices: Vec<_> = d.subdivisions.iter().map(Subdivision::as_choice).collect();
    let fits = |j: &Judgement| Thresholds::MANUAL.accepts(j) && d.subdivision(&j.choice).is_some();
    let (judgements, by_content) = judge(store, ws, classifier, &items, &choices, fits)?;
    let mut taken = HashSet::new();
    for ((item, j), by_content) in items.into_iter().zip(judgements).zip(by_content) {
        let target = fits(&j)
            .then(|| place(&d.name, &j.choice))
            .filter(|p| !drifted.contains(p.as_str()));
        match target {
            Some(p) => {
                let dst = free_target(&ws.path, &ws.library, &p, &item.name, &mut taken);
                plan.moves.push(PlannedMove {
                    item,
                    destination: p,
                    dst,
                    by_content,
                });
            }
            None => plan.staying.push(item),
        }
    }
    Ok(plan)
}

/// Applies approved moves of a split Plan in one Run, recorded, checked
/// just before each move, and undoable like any other Run.
pub fn apply(
    store: &Store,
    ws: &WorkspaceRecord,
    approved: &[PlannedMove],
    stop: &dyn Fn() -> bool,
) -> Result<RunReport> {
    apply_as(store, ws, approved, stop, RUN_KIND)
}
