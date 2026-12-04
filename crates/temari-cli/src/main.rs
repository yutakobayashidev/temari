use std::io::{self, BufRead, Write};
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use temari_core::automatic::{self, Notification, Notifier, Outcome as AutoOutcome, Permission};
use temari_core::catalog;
use temari_core::classify::{Classifier, propose};
use temari_core::content;
use temari_core::drift::{self, Drift, DriftKind, DriftOutcome};
use temari_core::held_list::{self, Edited};
use temari_core::jev::Jev;
use temari_core::plan::{HoldReason, MoveGroup, PlannedMove, RunKind, make_plan, preview_plan};
use temari_core::questions::{self, Outcome};
use temari_core::run::{
    RunReport, apply, continue_run, latest_run_with_moves, recover, undo_move, undo_run,
};
use temari_core::shell::quote as shell;
use temari_core::split::{self, SplitProposal};
use temari_core::store::{DriftQuestionRecord, MoveState, QuestionRecord, Store, WorkspaceRecord};
use temari_core::structure::{Destination, Structure, Subdivision};
use temari_core::workspace::{self, Readiness, State};

#[derive(Parser)]
#[command(name = "temari", version, about = "Organize files from the terminal")]
pub(crate) struct Cli {
    /// The Workspace to act on.
    #[arg(short, long, global = true, default_value = ".")]
    workspace: PathBuf,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Hand a folder over to Temari.
    Init { path: PathBuf },
    /// Attach a Workspace's records to its copy, or to where it was moved on
    /// another disk.
    Reconnect {
        /// The folder the Workspace is in now.
        path: PathBuf,
        /// The path the Workspace had before it was copied or moved.
        #[arg(long)]
        from: PathBuf,
        /// Which of the Workspaces recorded at the old path to reconnect, by
        /// the number listed when there is more than one.
        #[arg(long, value_name = "NUMBER")]
        candidate: Option<usize>,
        /// Reconnect without asking.
        #[arg(long)]
        yes: bool,
    },
    /// Propose a Structure from the built-in catalog, as TOML to edit.
    Propose {
        /// Catalog entries need at least this many clearly fitting Items.
        #[arg(long, default_value_t = 3)]
        min_items: usize,
    },
    /// Show or accept the Structure.
    Structure {
        #[command(subcommand)]
        action: StructureCmd,
    },
    /// Make a Plan, approve it Move Group by Move Group, and apply it.
    Run {
        /// Show the Plan without moving anything.
        #[arg(long)]
        dry_run: bool,
        /// Approve every Move Group without asking.
        #[arg(long)]
        yes: bool,
        /// Treat every Item as eligible now, ignoring waiting time.
        #[arg(long)]
        now: bool,
        /// Continue a Stopped Run instead of making a new Plan.
        #[arg(long = "continue", conflicts_with_all = ["dry_run", "yes", "now"])]
        continue_: bool,
        /// Run as Automatic Organization: apply the Plan without approval, with
        /// stricter thresholds, only if `temari auto enable` granted it.
        #[arg(long, conflicts_with_all = ["dry_run", "yes", "now", "continue_"])]
        auto: bool,
        /// With `--auto`, organize every Workspace whose permission is granted.
        #[arg(long, requires = "auto")]
        all: bool,
        /// The Stopped Run to continue (the latest by default).
        #[arg(long, requires = "continue_")]
        run: Option<i64>,
    },
    /// Undo a Run (by default the latest one with moves), or a single move.
    Undo {
        #[arg(long, conflicts_with = "move_")]
        run: Option<i64>,
        /// Undo only this move; `status` lists move ids.
        #[arg(long = "move")]
        move_: Option<i64>,
    },
    /// Grant or withdraw the permission for Automatic Organization.
    Auto {
        #[command(subcommand)]
        action: AutoCmd,
    },
    /// Answer open Questions: Structure Drift one at a time, then every Held
    /// Item in one list opened in $VISUAL or $EDITOR.
    Questions {
        /// Allow moving Items that changed in the last ten minutes.
        #[arg(long)]
        now: bool,
        /// Print the list of Held Items with Temari's Suggestions instead of
        /// opening an editor.
        #[arg(long, conflicts_with_all = ["apply", "each"])]
        list: bool,
        /// Apply an edited list of Held Items.
        #[arg(long, value_name = "FILE", conflicts_with = "each")]
        apply: Option<PathBuf>,
        /// With `--apply`, apply without asking for confirmation.
        #[arg(long, requires = "apply")]
        yes: bool,
        /// Ask about each Held Item in turn instead of opening the list.
        #[arg(long)]
        each: bool,
    },
    /// Show the Workspace's Structure, Structure Drift, Runs, Items, and open Questions.
    Status,
    /// Tell Temari never to organize an Item directly under the Workspace.
    Exclude { name: String },
    /// Remove an Exclusion, so Temari may organize the Item again.
    Include { name: String },
    /// Allow or forbid reading a short excerpt of Items whose names settle
    /// nothing (Content Reading).
    Content {
        #[command(subcommand)]
        action: ContentCmd,
    },
}

#[derive(Subcommand)]
enum ContentCmd {
    /// Allow manual Runs to send a short excerpt of held Items to the classifier.
    Enable,
    /// Stop reading contents; only names are used again.
    Disable,
}

#[derive(Subcommand)]
enum AutoCmd {
    /// Let hourly automatic Runs organize this Workspace without approval.
    Enable,
    /// Stop automatic Runs for this Workspace.
    Disable,
}

#[derive(Subcommand)]
enum StructureCmd {
    Show,
    /// Accept a Structure written as TOML.
    Accept {
        file: PathBuf,
    },
    /// Add a Destination to the accepted Structure.
    Add {
        #[arg(long)]
        name: String,
        #[arg(long)]
        description: String,
    },
    /// Propose Subdivisions for a crowded Destination, as TOML to edit; or,
    /// with `--accept`, accept them and move Items directly in the
    /// Destination into them, Move Group by Move Group.
    Split {
        /// The Destination to split.
        #[arg(required_unless_present = "accept", conflicts_with = "accept")]
        destination: Option<String>,
        /// A Subdivision of your own to offer, as "name: description".
        /// Repeat for more.
        #[arg(long = "candidate", value_name = "NAME: DESCRIPTION")]
        candidates: Vec<String>,
        /// Candidates need at least this many clearly fitting Items.
        #[arg(long, default_value_t = temari_core::classify::SUBDIVISION_MIN_ITEMS)]
        min_items: usize,
        /// Accept the Subdivisions written in this file.
        #[arg(long, value_name = "FILE")]
        accept: Option<PathBuf>,
        /// With `--accept`, show the Plan without moving anything.
        #[arg(long, requires = "accept")]
        dry_run: bool,
        /// With `--accept`, approve every Move Group without asking.
        #[arg(long, requires = "accept")]
        yes: bool,
    },
}

fn main() {
    if let Err(e) = real_main() {
        eprintln!("temari: {e:#}");
        std::process::exit(1);
    }
}

fn real_main() -> Result<()> {
    dispatch(Cli::parse(), Jev::from_env)
}

pub(crate) fn dispatch<C: Classifier>(
    cli: Cli,
    manual_classifier: impl FnOnce() -> Result<C>,
) -> Result<()> {
    let mut store = Store::open_default()?;
    match cli.command {
        Cmd::Init { path } => {
            let ws = workspace::hand_over(&mut store, &path)?;
            println!("Handed over {}.", ws.path.display());
            println!(
                "Next: `temari -w {} propose > structure.toml`, edit it, then `structure accept`.",
                shell(&ws.path)
            );
        }
        Cmd::Reconnect {
            path,
            from,
            candidate,
            yes,
        } => {
            let r = workspace::prepare_reconnect(&store, &path, &from, candidate)?;
            println!("Workspace recorded at {}", r.ws.path.display());
            println!(
                "  {} Runs, {} moves in effect, {} Exclusions",
                r.runs, r.moves_in_effect, r.exclusions
            );
            println!("Reconnecting it to {} will:", r.path.display());
            println!("  - keep the Structure and the history of Runs");
            println!("  - leave every folder now directly in it alone, as Pre-existing Folders");
            println!("  - make every loose file wait again, as if it had just appeared");
            println!("  - make Runs so far impossible to undo or continue");
            if r.exclusions > 0 {
                println!(
                    "  - carry over {} of {} Exclusions (matched by name in the old folder)",
                    r.exclusions_carried, r.exclusions
                );
            }
            if r.old_folder_remains {
                println!("  - stop treating {} as a Workspace", r.ws.path.display());
            }
            if !yes && ask("Reconnect? [y/N] ")? != "y" {
                println!("Nothing changed.");
                return Ok(());
            }
            let ws = workspace::reconnect(&mut store, r)?;
            println!("Reconnected {}.", ws.path.display());
        }
        Cmd::Propose { min_items } => {
            let ws = workspace::open(&store, &cli.workspace)?;
            let items = workspace::scan(
                &store,
                &ws,
                Readiness {
                    wait_secs: 0,
                    stable_secs: 0,
                },
            )?;
            let facts: Vec<_> = items.iter().map(|i| i.facts()).collect();
            if facts.is_empty() {
                bail!("there are no loose Items to base a proposal on");
            }
            eprintln!("Asking Jev about {} Items…", facts.len());
            let s = propose(&Jev::from_env()?, &facts, &catalog::japanese(), min_items)?;
            if s.destinations.is_empty() {
                bail!(
                    "no catalog entry fits at least {min_items} Items; write a Structure by hand"
                );
            }
            print!("{}", s.to_toml()?);
        }
        Cmd::Structure {
            action: StructureCmd::Show,
        } => {
            let ws = workspace::open(&store, &cli.workspace)?;
            print!("{}", store.structure(ws.id)?.to_toml()?);
        }
        Cmd::Structure {
            action: StructureCmd::Accept { file },
        } => {
            let ws = workspace::open(&store, &cli.workspace)?;
            let s = Structure::from_toml(&std::fs::read_to_string(&file)?)?;
            store.set_structure(ws.id, &s)?;
            println!("Accepted {} Destinations.", s.destinations.len());
        }
        Cmd::Structure {
            action: StructureCmd::Add { name, description },
        } => {
            let ws = workspace::open(&store, &cli.workspace)?;
            store.add_destination(ws.id, Destination::new(name.clone(), description))?;
            println!("Added {name}. The next Run classifies Held Items again.");
        }
        Cmd::Structure {
            action:
                StructureCmd::Split {
                    destination,
                    candidates,
                    min_items,
                    accept,
                    dry_run,
                    yes,
                },
        } => {
            let ws = workspace::open(&store, &cli.workspace)?;
            match (destination, accept) {
                (_, Some(file)) => {
                    let proposal = SplitProposal::from_toml(&std::fs::read_to_string(&file)?)?;
                    split::accept(&mut store, &ws, &proposal)?;
                    println!(
                        "Accepted {} Subdivisions for {}.",
                        proposal.subdivisions.len(),
                        proposal.destination
                    );
                    split_existing(
                        &store,
                        &ws,
                        &Jev::from_env()?,
                        &proposal.destination,
                        dry_run,
                        yes,
                    )?;
                }
                (Some(destination), None) => {
                    let own = candidates
                        .iter()
                        .map(|c| parse_candidate(c))
                        .collect::<Result<Vec<_>>>()?;
                    propose_split(&store, &ws, &destination, own, min_items)?;
                }
                (None, None) => unreachable!("clap requires a Destination or --accept"),
            }
        }
        Cmd::Exclude { name } => {
            let ws = workspace::open(&store, &cli.workspace)?;
            if workspace::exclude(&store, &ws, &name)? {
                println!("Excluded {name}. Temari will not organize it, even if it is renamed.");
            } else {
                println!("{name} is already excluded.");
            }
        }
        Cmd::Include { name } => {
            let ws = workspace::open(&store, &cli.workspace)?;
            workspace::include(&store, &ws, &name)?;
            println!("Removed the Exclusion for {name}.");
        }
        Cmd::Content { action } => {
            let ws = workspace::open(&store, &cli.workspace)?;
            match action {
                ContentCmd::Enable => {
                    workspace::set_content_reading(&store, &ws, true)?;
                    println!("Content Reading is on for {}.", ws.path.display());
                    println!(
                        "Manual Runs and `structure split` read Items whose names settle no \
                         Destination or Subdivision, extract up to {} characters locally (text, PDF text layer, docx body, image camera and \
                         screenshot metadata), and send only that excerpt to the classifier. Files \
                         over {} MB are not read. Automatic Runs never read contents.",
                        content::MAX_CHARS,
                        content::MAX_FILE_BYTES / (1024 * 1024)
                    );
                }
                ContentCmd::Disable => {
                    workspace::set_content_reading(&store, &ws, false)?;
                    println!(
                        "Content Reading is off for {}. Only names are used.",
                        ws.path.display()
                    );
                }
            }
        }
        Cmd::Run {
            dry_run,
            yes,
            now,
            continue_,
            auto,
            all,
            run: run_id,
        } => {
            if auto {
                return run_automatic(&store, (!all).then_some(cli.workspace.as_path()));
            }
            let ws = workspace::open(&store, &cli.workspace)?;
            let recovered = recover(&store, &ws)?;
            if recovered > 0 {
                println!("Settled {recovered} moves left by an interrupted Run.");
            }
            if continue_ {
                let report = continue_run(&store, &ws, run_id, &stop_on_ctrl_c()?)?;
                return print_report(&store, &ws, &report);
            }
            let readiness = if now {
                Readiness {
                    wait_secs: 0,
                    stable_secs: 0,
                }
            } else {
                Readiness::default()
            };
            let classifier = manual_classifier()?;
            run(&store, &ws, &classifier, readiness, dry_run, yes)?;
            if !dry_run {
                print_crowded(&store, &ws)?;
            }
            if !dry_run && !yes {
                offer_list(&mut store, &ws, question_readiness(now))?;
            }
        }
        Cmd::Undo {
            move_: Some(id), ..
        } => {
            let ws = workspace::open(&store, &cli.workspace)?;
            let r = undo_move(&store, &ws, id)?;
            println!(
                "Move {id}: returned {} Items, removed {} empty folders.",
                r.returned, r.removed_dirs
            );
            for (item, why) in r.kept {
                println!("  kept {item}: {why}");
            }
        }
        Cmd::Undo { run, move_: None } => {
            let ws = workspace::open(&store, &cli.workspace)?;
            let id = match run {
                Some(id) => id,
                None => latest_run_with_moves(&store, &ws)?.context("no Runs with moves yet")?,
            };
            let r = undo_run(&store, &ws, id)?;
            println!(
                "Run {id}: returned {} Items, removed {} empty folders.",
                r.returned, r.removed_dirs
            );
            for (item, why) in r.kept {
                println!("  kept {item}: {why}");
            }
        }
        Cmd::Status => {
            let ws = workspace::open(&store, &cli.workspace)?;
            println!("Workspace: {}", ws.path.display());
            let s = store.structure(ws.id)?;
            println!(
                "Destinations: {}",
                s.destinations
                    .iter()
                    .map(|d| if d.subdivisions.is_empty() {
                        d.name.clone()
                    } else {
                        let subs: Vec<&str> =
                            d.subdivisions.iter().map(|x| x.name.as_str()).collect();
                        format!("{} ({})", d.name, subs.join(", "))
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            println!(
                "Content Reading: {}",
                if store.content_reading(ws.id)? {
                    "on (manual Runs read held Items; `temari content disable` to stop)"
                } else {
                    "off (`temari content enable` to allow)"
                }
            );
            print_drifts(&drift::sync(&store, &ws)?);
            match automatic::permission(&store, &ws)? {
                Permission::On => println!("Automatic Organization: on"),
                Permission::Off(why) => println!("Automatic Organization: off ({why})"),
            }
            let items = workspace::scan(&store, &ws, Readiness::default())?;
            questions::close_settled(&store, &ws, &items)?;
            let count = |st| items.iter().filter(|i| i.state == st).count();
            println!(
                "Items: {} eligible, {} waiting, {} moved back, {} excluded",
                count(State::Eligible),
                count(State::Waiting),
                count(State::MovedBack),
                count(State::Excluded)
            );
            let reconnected_after = store.reconnected_after_run(ws.id)?.unwrap_or(0);
            for r in store.runs(ws.id)? {
                let moves = store.moves_of_run(r.id)?;
                let count = |st| moves.iter().filter(|m| m.state == st).count();
                let left = count(MoveState::Planned);
                if r.state == "stopped" && left > 0 {
                    println!(
                        "Run {}: stopped ({} moves in effect, {left} left; continue with `run --continue --run {}`)",
                        r.id,
                        count(MoveState::Done),
                        r.id
                    );
                } else {
                    let note = if r.id <= reconnected_after {
                        "; before reconnecting, cannot be undone"
                    } else {
                        ""
                    };
                    println!(
                        "Run {}: {} ({} moves in effect{note})",
                        r.id,
                        r.state,
                        count(MoveState::Done)
                    );
                }
                for m in moves.iter().filter(|m| m.state == MoveState::Done) {
                    println!("  move {}: {} → {}", m.id, m.src, m.dst);
                }
            }
            print_open_questions(&store, &ws)?;
            print_crowded(&store, &ws)?;
        }
        Cmd::Auto {
            action: AutoCmd::Enable,
        } => {
            let ws = workspace::open(&store, &cli.workspace)?;
            if automatic::enable(&store, &ws)? {
                println!(
                    "Automatic Organization is on for {}. Hourly automatic Runs move Items \
                     without asking; `temari undo` still returns them.",
                    ws.path.display()
                );
            } else {
                println!("Automatic Organization is already on.");
            }
        }
        Cmd::Auto {
            action: AutoCmd::Disable,
        } => {
            let ws = workspace::open(&store, &cli.workspace)?;
            if automatic::disable(&store, &ws)? {
                println!("Automatic Organization is off for {}.", ws.path.display());
            } else {
                println!("Automatic Organization was not on.");
            }
        }
        Cmd::Questions {
            now,
            list,
            apply,
            yes,
            each,
        } => {
            let ws = workspace::open(&store, &cli.workspace)?;
            let readiness = question_readiness(now);
            if list {
                let open = questions::open(&store, &ws, readiness)?;
                print!("{}", held_list::render(&store.structure(ws.id)?, &open));
            } else if let Some(file) = apply {
                let text = std::fs::read_to_string(&file)
                    .with_context(|| format!("reading {}", file.display()))?;
                let open = questions::open(&store, &ws, readiness)?;
                let edited = held_list::parse(&text, &store.structure(ws.id)?, &open)?;
                confirm_and_apply(&mut store, &ws, &edited, readiness, yes)?;
            } else {
                answer_questions(&mut store, &ws, readiness, each)?;
            }
        }
    }
    Ok(())
}

fn print_drifts(drifts: &[Drift]) {
    if drifts.is_empty() {
        println!("Structure Drift: none.");
        return;
    }
    println!("Structure Drift (nothing moves into these Destinations until resolved):");
    for d in drifts {
        println!("  {}: {}", d.destination, d.describe());
    }
}

fn print_open_questions(store: &Store, ws: &WorkspaceRecord) -> Result<()> {
    let n = store.open_question_count(ws.id)?;
    if n == 0 {
        println!("Open Questions: none.");
    } else {
        println!(
            "Open Questions: {n}. Answer them with `temari -w {} questions`.",
            shell(&ws.path)
        );
    }
    Ok(())
}

/// How ready an Item with a Question must be to move. An Item with a
/// Question was already eligible when it was held, so only recent changes
/// keep it in place, and `--now` drops that too.
fn question_readiness(now: bool) -> Readiness {
    Readiness {
        wait_secs: 0,
        stable_secs: if now {
            0
        } else {
            Readiness::default().stable_secs
        },
    }
}

/// Asks each open Question about Structure Drift in turn, then opens the
/// list of Held Items, or with `each` asks about them in turn too. Every
/// answer to a single Question is kept as soon as it is given, so stopping
/// partway (end of input or Ctrl-C) loses nothing.
fn answer_questions(
    store: &mut Store,
    ws: &WorkspaceRecord,
    readiness: Readiness,
    each: bool,
) -> Result<()> {
    // Drift first: resolving it can change where Held Items may go.
    let drifts = drift::open(store, ws)?;
    let open = questions::open(store, ws, readiness)?;
    if drifts.is_empty() && open.is_empty() {
        println!("No open Questions.");
        return Ok(());
    }
    let total = if each {
        drifts.len() + open.len()
    } else {
        drifts.len()
    };
    for (i, (q, d)) in drifts.iter().enumerate() {
        println!(
            "\n[{}/{total}] Destination {} — {}.",
            i + 1,
            q.destination,
            d.describe()
        );
        let Some(outcome) = answer_drift(store, ws, q, d)? else {
            println!("\nStopped. Answers so far are kept.");
            return print_open_questions(store, ws);
        };
        match outcome {
            None => println!(
                "  Left open. Nothing moves into {} meanwhile.",
                q.destination
            ),
            Some(DriftOutcome::Resolved) => {
                println!("  Resolved. The next Run classifies Held Items again.")
            }
            Some(DriftOutcome::NotResolved(why)) => {
                println!("  Not resolved ({why}); the Question stays open.")
            }
            Some(DriftOutcome::Closed(why)) => println!("  Closed without an answer: {why}."),
        }
    }
    if !each {
        if !drifts.is_empty() {
            println!();
        }
        return edit_list(store, ws, readiness);
    }
    let structure = store.structure(ws.id)?;
    for (i, q) in open.iter().enumerate() {
        println!(
            "\n[{}/{total}] {} — no single Destination clearly fits it.",
            drifts.len() + i + 1,
            q.name
        );
        if let Some(s) = q
            .suggestion
            .as_ref()
            .filter(|s| structure.get(&s.destination).is_some())
        {
            println!("  Temari leans toward {}.", held_list::describe(s));
        }
        let Some(outcome) = answer_one(store, ws, q, readiness)? else {
            println!("\nStopped. Answers so far are kept.");
            break;
        };
        match outcome {
            None => println!("  Left open."),
            Some(Outcome::Moved { run_id, dst }) => println!(
                "  Moved to {dst}. Undo with `temari -w {} undo --run {run_id}`.",
                shell(&ws.path)
            ),
            Some(Outcome::Excluded) => println!("  Excluded. Temari will not organize it."),
            Some(Outcome::NotMoved(why)) => {
                println!("  Not moved ({why}); the Question stays open.")
            }
            Some(Outcome::Closed(why)) => println!("  Closed without an answer: {why}."),
        }
    }
    println!();
    print_open_questions(store, ws)
}

/// Asks one Question about Structure Drift. `None` means input ended;
/// `Some(None)` means "later".
fn answer_drift(
    store: &mut Store,
    ws: &WorkspaceRecord,
    q: &DriftQuestionRecord,
    d: &Drift,
) -> Result<Option<Option<DriftOutcome>>> {
    let adoptable = match &d.kind {
        DriftKind::Renamed { to } => Some(to.as_str()),
        _ => None,
    };
    let prompt = match adoptable {
        Some(to) => format!(
            "[a]dopt {to:?} as its name, [r]ecreate {:?}, [d]rop it from the Structure (the folder stays), [l]ater? ",
            q.destination
        ),
        None => format!(
            "[r]ecreate {:?}, [d]rop it from the Structure (the folder stays), [l]ater? ",
            q.destination
        ),
    };
    loop {
        let Some(choice) = ask_line(&prompt)? else {
            return Ok(None);
        };
        return Ok(Some(Some(match choice.to_lowercase().as_str() {
            "a" if adoptable.is_some() => drift::adopt(store, ws, q)?,
            "r" => drift::recreate(store, ws, q)?,
            "d" => drift::remove(store, ws, q)?,
            "l" => return Ok(Some(None)),
            _ => continue,
        })));
    }
}

/// Asks one Question. `None` means input ended; `Some(None)` means "later".
fn answer_one(
    store: &mut Store,
    ws: &WorkspaceRecord,
    q: &QuestionRecord,
    readiness: Readiness,
) -> Result<Option<Option<Outcome>>> {
    loop {
        let Some(choice) = ask_line(
            "[m]ove to a Destination, [e]xclude for good, [n]ew Destination for it, [l]ater? ",
        )?
        else {
            return Ok(None);
        };
        match choice.to_lowercase().as_str() {
            "m" => {
                let names: Vec<String> = store
                    .structure(ws.id)?
                    .destinations
                    .into_iter()
                    .map(|d| d.name)
                    .collect();
                for (n, name) in names.iter().enumerate() {
                    println!("  {}. {name}", n + 1);
                }
                let Some(pick) = ask_line("Destination number (empty to go back): ")? else {
                    return Ok(None);
                };
                if pick.is_empty() {
                    continue;
                }
                let Some(name) = pick
                    .parse::<usize>()
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .and_then(|n| names.get(n))
                else {
                    println!("  No Destination numbered {pick}.");
                    continue;
                };
                return Ok(Some(Some(questions::move_to(
                    store, ws, q, name, readiness,
                )?)));
            }
            "e" => return Ok(Some(Some(questions::exclude(store, ws, q)?))),
            "n" => {
                let Some(name) = ask_line("Name of the new Destination: ")? else {
                    return Ok(None);
                };
                let Some(description) = ask_line("Describe what belongs there: ")? else {
                    return Ok(None);
                };
                let d = Destination::new(name, description);
                match questions::add_destination_and_move(store, ws, q, d, readiness) {
                    Ok(outcome) => return Ok(Some(Some(outcome))),
                    // An invalid or duplicate name; ask again.
                    Err(e) => println!("  {e:#}"),
                }
            }
            "l" => return Ok(Some(None)),
            _ => {}
        }
    }
}

/// At the end of an interactive manual Run, offers to open the list of
/// Held Items if any Question about one is open.
fn offer_list(store: &mut Store, ws: &WorkspaceRecord, readiness: Readiness) -> Result<()> {
    let n = store.open_questions(ws.id)?.len();
    if n == 0 {
        return Ok(());
    }
    let noun = if n == 1 { "Item" } else { "Items" };
    let prompt =
        format!("\nOpen the list of {n} Held {noun} in your editor to answer them? [y/N] ");
    match ask_line(&prompt)? {
        Some(answer) if answer.eq_ignore_ascii_case("y") => edit_list(store, ws, readiness),
        _ => Ok(()),
    }
}

/// Opens the list of Held Items in the editor, reads it back, and applies
/// it once the user confirms the counts. A list that cannot be read can be
/// edited again; nothing changes until it is confirmed.
fn edit_list(store: &mut Store, ws: &WorkspaceRecord, readiness: Readiness) -> Result<()> {
    let open = questions::open(store, ws, readiness)?;
    if open.is_empty() {
        println!("No open Questions about Held Items.");
        return Ok(());
    }
    let structure = store.structure(ws.id)?;
    let dir = std::env::temp_dir().join(format!("temari-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("held-items.txt");
    std::fs::write(&file, held_list::render(&structure, &open))?;
    let edited = loop {
        let read = open_in_editor(&file)
            .and_then(|()| Ok(std::fs::read_to_string(&file)?))
            .and_then(|text| held_list::parse(&text, &structure, &open));
        match read {
            Ok(edited) => break Some(edited),
            Err(e) => {
                println!("{e:#}");
                match ask_line("[e]dit the list again, or [q]uit? ")? {
                    Some(a) if a.eq_ignore_ascii_case("e") => continue,
                    _ => break None,
                }
            }
        }
    };
    let _ = std::fs::remove_dir_all(&dir);
    match edited {
        Some(edited) => confirm_and_apply(store, ws, &edited, readiness, false),
        None => {
            println!("Nothing changed.");
            print_open_questions(store, ws)
        }
    }
}

/// Shows what an edited list would do, asks once unless `yes`, and applies it.
fn confirm_and_apply(
    store: &mut Store,
    ws: &WorkspaceRecord,
    edited: &Edited,
    readiness: Readiness,
    yes: bool,
) -> Result<()> {
    if edited.is_empty() {
        println!(
            "The list answers nothing; {} Questions stay open.",
            edited.open
        );
        return Ok(());
    }
    let structure = store.structure(ws.id)?;
    println!("The list will:");
    for d in &edited.added {
        println!("  add the Destination {}", d.name);
    }
    for (name, n) in edited.counts(&structure) {
        println!("  move {n} {} to {name}", items(n));
    }
    if !edited.excluded.is_empty() {
        let n = edited.excluded.len();
        println!("  exclude {n} {}", items(n));
    }
    println!("  leave {} Questions open", edited.open);
    if !yes {
        match ask_line("Apply? [y/N] ")? {
            Some(a) if a.eq_ignore_ascii_case("y") => {}
            _ => {
                println!("Nothing changed.");
                return Ok(());
            }
        }
    }
    let stop = if edited.moves.is_empty() {
        None
    } else {
        Some(stop_on_ctrl_c()?)
    };
    let never = || false;
    let stop: &dyn Fn() -> bool = match &stop {
        Some(f) => f,
        None => &never,
    };
    let applied = held_list::apply(store, ws, edited, readiness, stop)?;
    let w = shell(&ws.path);
    if let Some(report) = &applied.run {
        println!("\nRun {}: moved {} Items.", report.run_id, report.done);
        if report.stopped {
            println!(
                "Stopped. Continue with `temari -w {w} run --continue --run {}`.",
                report.run_id
            );
        }
        println!("Undo with `temari -w {w} undo --run {}`.", report.run_id);
    }
    if applied.excluded > 0 {
        println!(
            "Excluded {} {}. Temari will not organize them.",
            applied.excluded,
            items(applied.excluded)
        );
    }
    for (item, why) in &applied.not_done {
        println!("  not done for {item}: {why}");
    }
    print_open_questions(store, ws)
}

fn items(n: usize) -> &'static str {
    if n == 1 { "Item" } else { "Items" }
}

fn run(
    store: &Store,
    ws: &WorkspaceRecord,
    classifier: &dyn Classifier,
    readiness: Readiness,
    dry_run: bool,
    yes: bool,
) -> Result<()> {
    let plan = if dry_run {
        preview_plan(store, ws, classifier, RunKind::Manual, readiness)?
    } else {
        make_plan(store, ws, classifier, RunKind::Manual, readiness)?
    };
    let order = store.structure(ws.id)?.places();
    println!(
        "Plan: {} moves{}, {} held, {} waiting, {} moved back, {} excluded.",
        plan.moves.len(),
        settled_by_content(&plan.moves),
        plan.held.len(),
        plan.waiting.len(),
        plan.moved_back.len(),
        plan.excluded.len()
    );
    let approved = approve(plan.groups(&order), dry_run, yes)?;
    let unclear: Vec<&str> = plan
        .held
        .iter()
        .filter(|h| h.reason == HoldReason::Unclear)
        .map(|h| h.item.name.as_str())
        .collect();
    let drifted: Vec<&str> = plan
        .held
        .iter()
        .filter(|h| h.reason == HoldReason::Drift)
        .map(|h| h.item.name.as_str())
        .collect();
    print_names(
        "Held (no single Destination clearly fits; they stay in place):",
        &unclear,
    );
    print_names(
        "Held (their Destination is in Structure Drift; they stay in place):",
        &drifted,
    );
    if !plan.drifts.is_empty() {
        println!();
        print_drifts(&plan.drifts);
    }
    if dry_run {
        println!("\nNothing moved.");
        return Ok(());
    }
    // A Plan the user has decided on finishes a manual Run even when nothing
    // was approved, so Automatic Organization can be permitted again (ADR 0002).
    if approved.is_empty() {
        let report = apply(store, ws, &[], &|| false)?;
        println!("\nRun {}: nothing moved.", report.run_id);
        return print_open_questions(store, ws);
    }
    let stop = stop_on_ctrl_c()?;
    println!("\nMoving {} Items.", approved.len());
    let report = apply(store, ws, &approved, &stop)?;
    print_report(store, ws, &report)
}

/// " (N settled by [contents])" when Content Reading settled any of `moves`.
fn settled_by_content(moves: &[PlannedMove]) -> String {
    match moves.iter().filter(|m| m.by_content).count() {
        0 => String::new(),
        n => format!(" ({n} settled by {CONTENT_MARK})"),
    }
}

/// Shows each Move Group and asks whether to approve it. Returns the
/// approved moves; none with `dry_run`.
fn approve(groups: Vec<MoveGroup<'_>>, dry_run: bool, yes: bool) -> Result<Vec<PlannedMove>> {
    let mut approved: Vec<PlannedMove> = Vec::new();
    for group in groups {
        println!("\n{} — {} Items", group.destination, group.moves.len());
        for m in group.moves.iter().take(5) {
            if m.by_content {
                println!("  {} {CONTENT_MARK}", m.item.file_name());
            } else {
                println!("  {}", m.item.file_name());
            }
        }
        if group.moves.len() > 5 {
            println!("  … and {} more", group.moves.len() - 5);
        }
        if dry_run {
            continue;
        }
        let mut moves: Vec<PlannedMove> = group.moves.iter().map(|m| (*m).clone()).collect();
        loop {
            if yes {
                approved.extend(moves);
                break;
            }
            match ask("[a]pprove, [d]ecline, [i]nspect? ")?.as_str() {
                "a" => {
                    approved.extend(moves);
                    break;
                }
                "d" => break,
                "i" => moves = inspect(moves)?,
                _ => continue,
            }
        }
    }
    Ok(approved)
}

/// Prints a Subdivision proposal for `destination` as TOML.
fn propose_split(
    store: &Store,
    ws: &WorkspaceRecord,
    destination: &str,
    own: Vec<Subdivision>,
    min_items: usize,
) -> Result<()> {
    let structure = store.structure(ws.id)?;
    let Some(d) = structure.get(destination) else {
        bail!("there is no Destination named {destination:?}");
    };
    let candidates = split::candidates(d, own);
    if candidates.is_empty() {
        bail!(
            "there are no candidates for {destination:?}; offer your own with \
             --candidate \"name: description\""
        );
    }
    let jev = Jev::from_env()?;
    let n = split::direct_items(store, ws, d)?.len();
    eprintln!(
        "Asking Jev which of {} candidates fits each of {n} Items in {destination}…",
        candidates.len()
    );
    if store.content_reading(ws.id)? {
        eprintln!(
            "Content Reading is on: files whose names fit no candidate are asked again with a \
             short excerpt of their contents."
        );
    }
    let p = split::propose(store, ws, &jev, destination, &candidates, min_items)?;
    if p.subdivisions.len() == d.subdivisions.len() {
        bail!(
            "no candidate fits at least {min_items} Items in {destination:?}; offer your own \
             with --candidate \"name: description\", or write the Subdivisions by hand"
        );
    }
    print!("{}", p.to_toml()?);
    eprintln!(
        "Edit it, then `temari -w {} structure split --accept <file>`.",
        shell(&ws.path)
    );
    Ok(())
}

/// Makes the Plan that moves Items directly in `destination` into its
/// Subdivisions, asks for approval Move Group by Move Group, and applies it.
fn split_existing(
    store: &Store,
    ws: &WorkspaceRecord,
    classifier: &dyn Classifier,
    destination: &str,
    dry_run: bool,
    yes: bool,
) -> Result<()> {
    let plan = split::make_plan(store, ws, classifier, destination)?;
    let order = store.structure(ws.id)?.places();
    println!(
        "Plan: {} moves into Subdivisions{}, {} stay directly in {destination}.",
        plan.moves.len(),
        settled_by_content(&plan.moves),
        plan.staying.len()
    );
    let approved = approve(plan.groups(&order), dry_run, yes)?;
    if dry_run {
        let staying: Vec<_> = plan.staying.iter().map(|item| item.name.as_str()).collect();
        print_names("Items staying in place:", &staying);
    }
    if dry_run || approved.is_empty() {
        println!("\nNothing moved.");
        return Ok(());
    }
    let stop = stop_on_ctrl_c()?;
    println!("\nMoving {} Items.", approved.len());
    let report = split::apply(store, ws, &approved, &stop)?;
    print_report(store, ws, &report)
}

/// "name: description" into a Subdivision; a bare name is its own description.
fn parse_candidate(text: &str) -> Result<Subdivision> {
    let text = text.trim();
    let name = text.split_once(':').map_or(text, |(n, _)| n).trim();
    if name.is_empty() {
        bail!("a candidate needs a name: {text:?}");
    }
    Ok(Subdivision::new(name, text))
}

/// One line naming Destinations with more than 25 Items directly in them.
fn print_crowded(store: &Store, ws: &WorkspaceRecord) -> Result<()> {
    let crowded = split::crowded(store, ws)?;
    if crowded.is_empty() {
        return Ok(());
    }
    let list: Vec<String> = crowded
        .iter()
        .map(|(name, n)| format!("{name} ({n} Items)"))
        .collect();
    println!(
        "Crowded: {}; propose Subdivisions with `temari -w {} structure split <Destination>`.",
        list.join(", "),
        shell(&ws.path)
    );
    Ok(())
}

/// Runs Automatic Organization for one Workspace, or for every Workspace when
/// `only` is `None`. A Workspace that fails is reported and the others still
/// run; the command fails at the end if any did.
fn run_automatic(store: &Store, only: Option<&std::path::Path>) -> Result<()> {
    let targets = match only {
        Some(path) => vec![workspace::open(store, path)?],
        None => store.workspaces()?,
    };
    let notifier = Notifier::from_env();
    // The key is read only when a Workspace actually runs.
    let mut jev = None;
    let mut failed = 0;
    for rec in targets {
        let path = rec.path.display().to_string();
        let result = (|| -> Result<AutoOutcome> {
            // Skip without touching the disk or reading the key, so a
            // Workspace on an unmounted disk without the permission is not an
            // error. `automatic::run` checks again under the Run lock.
            if let Permission::Off(why) = automatic::permission(store, &rec)? {
                return Ok(AutoOutcome::NotPermitted(why));
            }
            let ws = workspace::open(store, &rec.path)?;
            if ws.id != rec.id {
                bail!("a different Workspace is now at this path");
            }
            let jev = match &jev {
                Some(j) => j,
                None => jev.insert(Jev::from_env()?),
            };
            automatic::run(store, &ws, jev, Readiness::default(), &notifier)
        })();
        match result {
            Ok(outcome) => print_automatic(&path, outcome),
            Err(e) => {
                failed += 1;
                eprintln!("{path}: automatic Run failed: {e:#}");
            }
        }
    }
    if failed > 0 {
        bail!("automatic Runs failed for {failed} Workspaces");
    }
    Ok(())
}

fn print_automatic(path: &str, outcome: AutoOutcome) {
    let r = match outcome {
        AutoOutcome::Busy => {
            println!("{path}: skipped; another Run is active.");
            return;
        }
        AutoOutcome::NotPermitted(why) => {
            println!("{path}: skipped; Automatic Organization is off ({why}).");
            return;
        }
        AutoOutcome::Ran(r) => r,
    };
    match &r.report {
        Some(report) => {
            println!(
                "{path}: Run {} moved {} Items, {} held, {} waiting.",
                report.run_id, report.done, r.held, r.waiting
            );
            for (item, why) in &report.skipped {
                println!("  skipped {item}: {why}");
            }
        }
        None => println!(
            "{path}: nothing moved, {} held, {} waiting.",
            r.held, r.waiting
        ),
    }
    if let Some(why) = &r.withdrawn {
        println!("  Automatic Organization was withdrawn: {why}.");
    }
    match r.notification {
        Notification::NotNeeded | Notification::Sent => {}
        Notification::Logged { message } => println!("  {message}"),
        Notification::Failed { message, error } => {
            eprintln!("  notification command failed: {error}");
            println!("  {message}");
        }
    }
}

/// Marks a move whose Destination was settled by Content Reading.
const CONTENT_MARK: &str = "[contents]";

/// Ctrl-C during the moves stops before the next move (a Stopped Run).
fn stop_on_ctrl_c() -> Result<impl Fn() -> bool> {
    static STOP: AtomicBool = AtomicBool::new(false);
    static HANDLED: AtomicBool = AtomicBool::new(false);
    // One process may apply a Plan and then a list of Held Items.
    if !HANDLED.swap(true, Ordering::SeqCst) {
        ctrlc::set_handler(|| STOP.store(true, Ordering::SeqCst))?;
    }
    println!("Press Ctrl-C to stop after the current move.");
    Ok(|| STOP.load(Ordering::SeqCst))
}

fn print_report(store: &Store, ws: &WorkspaceRecord, report: &RunReport) -> Result<()> {
    println!("\nRun {}: moved {} Items.", report.run_id, report.done);
    for (item, why) in &report.skipped {
        println!("  skipped {item}: {why}");
    }
    let w = shell(&ws.path);
    if report.stopped {
        println!(
            "Stopped. Continue with `temari -w {w} run --continue --run {}`.",
            report.run_id
        );
    }
    println!("Undo with `temari -w {w} undo --run {}`.", report.run_id);
    print_open_questions(store, ws)
}

fn print_names(heading: &str, names: &[&str]) {
    if names.is_empty() {
        return;
    }
    println!("\n{heading}");
    for name in names.iter().take(10) {
        println!("  {name}");
    }
    if names.len() > 10 {
        println!("  … and {} more", names.len() - 10);
    }
}

/// Opens the moves in `$EDITOR`; deleting a line drops that move.
fn inspect(moves: Vec<PlannedMove>) -> Result<Vec<PlannedMove>> {
    let dir = std::env::temp_dir().join(format!("temari-{}", std::process::id()));
    std::fs::create_dir_all(&dir)?;
    let file = dir.join("move-group.txt");
    let mut text = String::from("# Delete a line to drop that move. Save and quit to continue.\n");
    for m in &moves {
        text.push_str(&m.item.name);
        text.push('\n');
    }
    std::fs::write(&file, text)?;
    open_in_editor(&file)?;
    let kept: std::collections::HashSet<String> = std::fs::read_to_string(&file)?
        .lines()
        .filter(|l| !l.starts_with('#'))
        .map(str::to_string)
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    let moves: Vec<_> = moves
        .into_iter()
        .filter(|m| kept.contains(&m.item.name))
        .collect();
    println!("  {} moves remain in this group.", moves.len());
    Ok(moves)
}

/// Opens `file` in `$VISUAL`, else `$EDITOR`, else `vi`, and waits for it.
fn open_in_editor(file: &std::path::Path) -> Result<()> {
    let editor = std::env::var("VISUAL")
        .or_else(|_| std::env::var("EDITOR"))
        .unwrap_or_else(|_| "vi".into());
    let status = Command::new("sh")
        .arg("-c")
        .arg(format!("{editor} \"$1\""))
        .arg("sh")
        .arg(file)
        .status()?;
    if !status.success() {
        bail!("{editor} exited with {status}");
    }
    Ok(())
}

fn ask(prompt: &str) -> Result<String> {
    match ask_line(prompt)? {
        Some(line) => Ok(line.to_lowercase()),
        None => bail!("input closed"),
    }
}

/// Reads one trimmed line, or `None` at the end of input.
fn ask_line(prompt: &str) -> Result<Option<String>> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut line = String::new();
    if io::stdin().lock().read_line(&mut line)? == 0 {
        println!();
        return Ok(None);
    }
    Ok(Some(line.trim().to_string()))
}
