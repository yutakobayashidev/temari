//! The list that answers every open Question about a Held Item in one edit
//! (ADR 0012).
//!
//! The list is built from open Questions each time it is shown and is never
//! stored. Each line holds an answer and an Item's name. Reading an edited
//! list back changes nothing; [`apply`] does, after the caller has shown the
//! counts and the user has confirmed them.

use std::collections::{HashMap, HashSet};

use anyhow::{Result, bail};

use crate::plan::{PlannedMove, free_target};
use crate::questions::{Outcome, locate_in};
use crate::run::{RunReport, apply as apply_run};
use crate::store::{Answer, MoveState, QuestionRecord, Store, Suggestion, WorkspaceRecord};
use crate::structure::{Destination, Structure, check_name};
use crate::time::now_secs;
use crate::workspace::{self, Readiness};

/// A Suggestion whose choice confidence and scope both reach this value
/// prefills its line with the Destination; any other line says `later`.
pub const BAR: f64 = 0.7;

/// The answer that leaves a Question open.
pub const LATER: &str = "later";
/// The answer that records an Exclusion.
pub const EXCLUDE: &str = "exclude";

/// Separates the answer from the Item's name on a line. Neither a Destination
/// name nor the name of an Item directly under the Workspace contains it.
const SEPARATOR: char = '/';

fn clears(s: &Suggestion) -> bool {
    s.confidence >= BAR && s.scope >= BAR
}

/// One line of the list before it is written out.
struct Line<'a> {
    answer: String,
    name: &'a str,
    comment: Option<String>,
}

/// Writes the list for `questions`, the open Questions about Held Items.
/// Suggestions naming no Destination of `structure` are ignored.
pub fn render(structure: &Structure, questions: &[QuestionRecord]) -> String {
    let suggestion = |q| usable(structure, q);
    // For each family of siblings, the sibling whose Suggestion clears the bar
    // with the highest choice confidence.
    let mut best: HashMap<String, &QuestionRecord> = HashMap::new();
    for q in questions {
        let Some(s) = suggestion(q).filter(|s| clears(s)) else {
            continue;
        };
        let key = sibling_key(&q.name);
        let better = best
            .get(&key)
            .is_none_or(|b| suggestion(b).is_none_or(|bs| s.confidence > bs.confidence));
        if better {
            best.insert(key, q);
        }
    }
    let mut lines: Vec<Line> = questions
        .iter()
        // A name with a line break cannot be written on one line; its
        // Question stays open.
        .filter(|q| !q.name.contains(['\n', '\r']))
        .map(|q| {
            let own = suggestion(q);
            if let Some(s) = own.filter(|s| clears(s)) {
                return Line {
                    answer: s.destination.clone(),
                    name: &q.name,
                    comment: None,
                };
            }
            if let Some(b) = best.get(&sibling_key(&q.name)) {
                let s = suggestion(b).expect("only clearing Suggestions are kept");
                return Line {
                    answer: s.destination.clone(),
                    name: &q.name,
                    comment: Some(format!("like its sibling {}", b.name)),
                };
            }
            Line {
                answer: LATER.into(),
                name: &q.name,
                comment: own.map(|s| format!("maybe {}", describe(s))),
            }
        })
        .collect();
    let rank = |answer: &str| {
        structure
            .destinations
            .iter()
            .position(|d| d.name == answer)
            .unwrap_or(structure.destinations.len())
    };
    lines.sort_by(|a, b| {
        rank(&a.answer)
            .cmp(&rank(&b.answer))
            .then_with(|| a.name.cmp(b.name))
    });
    let width = lines.iter().map(|l| width_of(&l.answer)).max().unwrap_or(0);
    let mut out = header(structure);
    let mut previous: Option<&str> = None;
    for l in &lines {
        if previous != Some(l.answer.as_str()) {
            out.push('\n');
        }
        previous = Some(&l.answer);
        if let Some(c) = &l.comment {
            out.push_str(&format!("# {c}\n"));
        }
        let pad = width - width_of(&l.answer);
        out.push_str(&format!(
            "{}{} {SEPARATOR} {}\n",
            l.answer,
            " ".repeat(pad),
            l.name
        ));
    }
    out
}

/// The columns `text` takes in a terminal, counting East Asian wide
/// characters as two, so answers line up.
fn width_of(text: &str) -> usize {
    text.chars()
        .map(|c| match c as u32 {
            0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xA000..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE4F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x20000..=0x3FFFD => 2,
            _ => 1,
        })
        .sum()
}

/// The Suggestion of `q`, unless it names no Destination of `structure`.
fn usable<'a>(structure: &Structure, q: &'a QuestionRecord) -> Option<&'a Suggestion> {
    q.suggestion
        .as_ref()
        .filter(|s| structure.get(&s.destination).is_some())
}

/// A Suggestion as shown to the user: "書類 (confidence 0.62, scope 0.40)".
pub fn describe(s: &Suggestion) -> String {
    let contents = if s.by_content { ", from contents" } else { "" };
    format!(
        "{} (confidence {:.2}, scope {:.2}{contents})",
        s.destination, s.confidence, s.scope
    )
}

fn header(structure: &Structure) -> String {
    let names: Vec<&str> = structure
        .destinations
        .iter()
        .map(|d| d.name.as_str())
        .collect();
    format!(
        "# Held Items: answer each one by editing the word before \"{SEPARATOR}\".\n\
         #   <Destination> {SEPARATOR} name   move the Item into that Destination\n\
         #   {LATER} {SEPARATOR} name         leave its Question open (so does deleting the line)\n\
         #   {EXCLUDE} {SEPARATOR} name       never organize the Item\n\
         # A Destination already filled in is what Temari suggests; check it.\n\
         # \"maybe\" comments name weaker Suggestions.\n\
         # Add a Destination with a line \"+ name: description\"; lines below it may use it.\n\
         # Nothing moves until you confirm the counts after saving.\n\
         #\n\
         # Destinations: {}\n",
        names.join(", ")
    )
}

/// The name an Item has without a copy mark before its extension, such as
/// " (1)" or "-1". Items with the same key are siblings.
fn sibling_key(name: &str) -> String {
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    format!("{}{ext}", strip_copy_mark(stem))
}

fn strip_copy_mark(stem: &str) -> &str {
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    if let Some(inner) = stem.strip_suffix(')')
        && let Some(i) = inner.rfind(" (")
        && i > 0
        && digits(&inner[i + 2..])
    {
        return &stem[..i];
    }
    // A longer number after a hyphen is more likely a year or a serial than
    // a copy mark.
    if let Some(i) = stem.rfind('-')
        && i > 0
        && digits(&stem[i + 1..])
        && stem.len() - i - 1 <= 2
    {
        return &stem[..i];
    }
    stem
}

/// An edited list read back: what the user asked for, not yet applied.
#[derive(Clone, Debug, Default)]
pub struct Edited {
    /// Destinations to add, in the order of their lines.
    pub added: Vec<Destination>,
    /// Questions answered with a Destination, and that Destination's name.
    pub moves: Vec<(QuestionRecord, String)>,
    pub excluded: Vec<QuestionRecord>,
    /// Questions left open, by a `later` line or by a deleted line.
    pub open: usize,
}

impl Edited {
    /// The number of Items going to each Destination, in Structure order and
    /// then in the order Destinations are added.
    pub fn counts(&self, structure: &Structure) -> Vec<(String, usize)> {
        structure
            .destinations
            .iter()
            .chain(&self.added)
            .map(|d| {
                let n = self.moves.iter().filter(|(_, to)| *to == d.name).count();
                (d.name.clone(), n)
            })
            .filter(|(_, n)| *n > 0)
            .collect()
    }

    /// Whether applying the list would change nothing.
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.moves.is_empty() && self.excluded.is_empty()
    }
}

/// Reads an edited list. Refuses the whole list, naming every line at fault,
/// if an answer is not a Destination, `later`, or `exclude`, if a name is
/// not one of `questions`, or if an Item appears twice.
pub fn parse(text: &str, structure: &Structure, questions: &[QuestionRecord]) -> Result<Edited> {
    let by_name: HashMap<&str, &QuestionRecord> =
        questions.iter().map(|q| (q.name.as_str(), q)).collect();
    let mut known: HashMap<String, String> = structure
        .destinations
        .iter()
        .map(|d| (d.name.to_lowercase(), d.name.clone()))
        .collect();
    let mut edited = Edited::default();
    let mut seen = HashSet::new();
    let mut errors = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        let n = i + 1;
        let line = raw.trim_end_matches('\r');
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') {
            continue;
        }
        if let Some(rest) = t.strip_prefix('+') {
            match new_destination(rest, &known) {
                Ok(d) => {
                    known.insert(d.name.to_lowercase(), d.name.clone());
                    edited.added.push(d);
                }
                Err(e) => errors.push(format!("line {n}: {e}")),
            }
            continue;
        }
        let Some((answer, name)) = line.split_once(SEPARATOR) else {
            errors.push(format!(
                "line {n}: write the answer, \"{SEPARATOR}\", and the Item's name"
            ));
            continue;
        };
        let answer = answer.trim();
        let name = name.strip_prefix(' ').unwrap_or(name);
        let Some(q) = by_name
            .get(name)
            .or_else(|| by_name.get(name.trim()))
            .copied()
        else {
            errors.push(format!(
                "line {n}: no open Question is about an Item named {:?}",
                name.trim()
            ));
            continue;
        };
        if !seen.insert(q.id) {
            errors.push(format!("line {n}: {} appears more than once", q.name));
            continue;
        }
        match answer.to_lowercase().as_str() {
            LATER => {}
            EXCLUDE => edited.excluded.push(q.clone()),
            lower => match known.get(lower) {
                Some(d) => edited.moves.push((q.clone(), d.clone())),
                None => errors.push(format!(
                    "line {n}: {answer:?} is not a Destination, \"{LATER}\", or \"{EXCLUDE}\""
                )),
            },
        }
    }
    if !edited.added.is_empty() {
        let mut grown = structure.clone();
        grown.destinations.extend(edited.added.iter().cloned());
        if let Err(e) = grown.validate() {
            errors.push(format!("{e:#}"));
        }
    }
    if !errors.is_empty() {
        bail!(
            "the list was not applied and nothing changed:\n  {}",
            errors.join("\n  ")
        );
    }
    edited.open = questions.len() - edited.moves.len() - edited.excluded.len();
    Ok(edited)
}

/// Reads "name: description" after the "+" of a line.
fn new_destination(text: &str, known: &HashMap<String, String>) -> Result<Destination> {
    let Some((name, description)) = text.split_once(':') else {
        bail!("write a new Destination as \"+ name: description\"");
    };
    let (name, description) = (name.trim(), description.trim());
    check_name("Destination", name)?;
    if description.is_empty() {
        bail!("Destination {name:?} needs a description");
    }
    let lower = name.to_lowercase();
    if lower == LATER || lower == EXCLUDE {
        bail!("{name:?} is an answer, not a Destination name");
    }
    if known.contains_key(&lower) {
        bail!("there is already a Destination named {name:?}");
    }
    Ok(Destination::new(name, description))
}

/// What applying a list did.
#[derive(Debug, Default)]
pub struct Applied {
    /// The Run that made the moves, if any move was attempted.
    pub run: Option<RunReport>,
    pub excluded: usize,
    /// Items that were not moved or excluded, with the reason. Their
    /// Questions stay open unless the reason says the Item is gone.
    pub not_done: Vec<(String, String)>,
    /// Questions still open afterwards.
    pub open: usize,
}

/// Applies an edited list the user confirmed: adds the new Destinations,
/// makes every move as one manual Run, with the same checks just before each
/// move and the same Undo as any Run, records each answer, and records the
/// Exclusions. Questions not answered stay open.
pub fn apply(
    store: &mut Store,
    ws: &WorkspaceRecord,
    edited: &Edited,
    readiness: Readiness,
    stop: &dyn Fn() -> bool,
) -> Result<Applied> {
    for d in &edited.added {
        store.add_destination(ws.id, d.clone())?;
    }
    let added: HashSet<&str> = edited.added.iter().map(|d| d.name.as_str()).collect();
    let scanned = workspace::scan(store, ws, readiness)?;
    let mut applied = Applied::default();
    let mut planned = Vec::new();
    let mut answering = HashMap::new();
    let mut taken = HashSet::new();
    for (q, destination) in &edited.moves {
        let item = match locate_in(store, ws, q, &scanned)? {
            Ok(item) => item,
            Err(outcome) => {
                applied.not_done.push((q.name.clone(), reason(outcome)));
                continue;
            }
        };
        let dst = free_target(&ws.path, &ws.library, destination, &item.name, &mut taken);
        answering.insert(item.file, (q.id, destination.as_str()));
        planned.push(PlannedMove {
            item,
            destination: destination.clone(),
            dst,
            by_content: false,
        });
    }

    for q in &edited.excluded {
        if let Err(outcome) = locate_in(store, ws, q, &scanned)? {
            // An Item that changes or was returned by the user can still be
            // excluded; only a gone or already excluded one cannot.
            if let Outcome::Closed(_) = outcome {
                applied.not_done.push((q.name.clone(), reason(outcome)));
                continue;
            }
        }
        store.add_exclusion(ws.id, q.file)?;
        store.answer_question(q.id, Answer::Exclude, None, None, now_secs())?;
        applied.excluded += 1;
    }

    if !planned.is_empty() {
        let report = apply_run(store, ws, &planned, stop)?;
        for m in store.moves_of_run(report.run_id)? {
            if m.state != MoveState::Done {
                continue;
            }
            if let Some(&(id, destination)) = answering.get(&m.file) {
                let answer = if added.contains(destination) {
                    Answer::NewDestination
                } else {
                    Answer::Move
                };
                store.answer_question(
                    id,
                    answer,
                    Some(destination),
                    Some(report.run_id),
                    now_secs(),
                )?;
            }
        }
        applied.not_done.extend(report.skipped.iter().cloned());
        applied.run = Some(report);
    }
    applied.open = store.open_questions(ws.id)?.len();
    Ok(applied)
}

/// Why an Item the list answered was not moved or excluded.
fn reason(outcome: Outcome) -> String {
    match outcome {
        Outcome::NotMoved(why) => why,
        Outcome::Closed(why) => format!("{why}; its Question was closed"),
        Outcome::Moved { .. } | Outcome::Excluded => unreachable!("locating moves nothing"),
    }
}
