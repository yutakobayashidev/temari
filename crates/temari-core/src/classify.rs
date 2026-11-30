//! Classification interface (ADR 0006).

use anyhow::Result;

use crate::structure::{Destination, Structure, Subdivision};

/// What a classifier knows about an Item.
#[derive(Clone, Debug)]
pub struct ItemFacts {
    pub name: String,
    pub extension: String,
    pub size: u64,
    pub modified: String,
    /// A short excerpt of the contents, present only when Content Reading
    /// looked at an Item its name did not settle (ADR 0010).
    pub excerpt: Option<String>,
}

/// A classifier's answer for one Item, before thresholds are applied.
#[derive(Clone, Debug)]
pub struct Judgement {
    /// The chosen Destination name.
    pub choice: String,
    /// Confidence of the choice.
    pub confidence: f64,
    /// Probability that the name (and the excerpt, if any) settles a single
    /// Destination.
    pub scope: f64,
}

/// Thresholds an Item must clear to move; everything else is held.
#[derive(Clone, Copy, Debug)]
pub struct Thresholds {
    pub confidence: f64,
    pub scope: f64,
}

impl Thresholds {
    /// Starting values for manual Runs, from the name-only experiment.
    pub const MANUAL: Thresholds = Thresholds {
        confidence: 0.9,
        scope: 0.7,
    };
    /// Stricter values for automatic Runs, which have no Plan approval.
    pub const AUTOMATIC: Thresholds = Thresholds {
        confidence: 0.95,
        scope: 0.8,
    };

    pub fn accepts(&self, j: &Judgement) -> bool {
        j.confidence >= self.confidence && j.scope >= self.scope
    }
}

pub trait Classifier {
    /// Judges each Item against the given Destinations, in order.
    fn judge(&self, items: &[ItemFacts], destinations: &[Destination]) -> Result<Vec<Judgement>>;

    fn judge_structure(
        &self,
        items: &[ItemFacts],
        structure: &Structure,
    ) -> Result<Vec<Judgement>> {
        self.judge(items, &structure.destinations)
    }
}

/// Thresholds for counting an Item toward a catalog entry in a proposal.
pub const PROPOSAL_THRESHOLDS: Thresholds = Thresholds {
    confidence: 0.5,
    scope: 0.5,
};

/// Catalog entries that at least `min_items` Items clearly fit, most-fitted
/// first; ties keep catalog order.
fn fitting<'a>(
    classifier: &dyn Classifier,
    items: &[ItemFacts],
    catalog: &'a [Destination],
    min_items: usize,
) -> Result<Vec<&'a Destination>> {
    let judgements = classifier.judge(items, catalog)?;
    Ok(fitting_judged(&judgements, catalog, min_items))
}

/// Catalog entries that at least `min_items` of `judgements` clearly choose,
/// most-chosen first; ties keep catalog order.
fn fitting_judged<'a>(
    judgements: &[Judgement],
    catalog: &'a [Destination],
    min_items: usize,
) -> Vec<&'a Destination> {
    let mut counts: Vec<(usize, &Destination)> = catalog.iter().map(|d| (0, d)).collect();
    for j in judgements.iter().filter(|j| PROPOSAL_THRESHOLDS.accepts(j)) {
        if let Some(entry) = counts.iter_mut().find(|(_, d)| d.name == j.choice) {
            entry.0 += 1;
        }
    }
    counts.retain(|(n, _)| *n >= min_items);
    counts.sort_by_key(|c| std::cmp::Reverse(c.0));
    counts.into_iter().map(|(_, d)| d).collect()
}

/// Builds a Structure Proposal from catalog entries that at least `min_items`
/// Items clearly fit, most-fitted first, capped at the Structure limit (ADR 0007).
pub fn propose(
    classifier: &dyn Classifier,
    items: &[ItemFacts],
    catalog: &[Destination],
    min_items: usize,
) -> Result<Structure> {
    let mut found = fitting(classifier, items, catalog, min_items)?;
    found.truncate(crate::structure::MAX_DESTINATIONS);
    Ok(Structure {
        destinations: found.into_iter().cloned().collect(),
    })
}

/// Items a Subdivision candidate must clearly fit to be proposed (ADR 0011).
pub const SUBDIVISION_MIN_ITEMS: usize = 5;

/// The candidates that at least `min_items` of `judgements`, made among
/// `choices` (the candidates as [`Subdivision::as_choice`]), clearly choose,
/// most-chosen first (ADR 0011).
pub fn subdivisions_fitting(
    judgements: &[Judgement],
    choices: &[Destination],
    min_items: usize,
) -> Vec<Subdivision> {
    fitting_judged(judgements, choices, min_items)
        .into_iter()
        .map(|d| Subdivision::new(d.name.clone(), d.description.clone()))
        .collect()
}
