# Temari

Temari organizes the loose files in a folder you hand over to it. It proposes a small set of Destinations, shows every move before anything moves, records each move before and after it happens, and can undo any Run. Items whose names do not settle a single Destination stay where they are.

Terms are defined in [GLOSSARY.md](GLOSSARY.md), and decisions are recorded in [docs/adr](docs/adr).

## Usage

Classification uses [Jev](https://docs.typesafe.ai). Set `TYPESAFEAI_API_KEY`, or point `TEMARI_JEV_KEY_FILE` at a file containing the key. File names, extensions, sizes, and modification dates are sent to Jev. Contents are read only in Workspaces where Content Reading is enabled, as described below.

```sh
temari init ~/Downloads                      # hand the folder over
temari -w ~/Downloads propose > structure.toml
$EDITOR structure.toml                       # rename, rewrite, or remove Destinations
temari -w ~/Downloads structure accept structure.toml
temari -w ~/Downloads run --dry-run          # see the Plan
temari -w ~/Downloads run                    # approve each Move Group, then move
temari -w ~/Downloads run --continue         # continue the latest Stopped Run
temari -w ~/Downloads questions              # decide what to do with Held Items
temari -w ~/Downloads questions --list > held.txt  # the same list, printed instead of opened in an editor
temari -w ~/Downloads questions --apply held.txt   # apply an edited list after one confirmation
temari -w ~/Downloads undo                   # undo the latest Run with moves
temari -w ~/Downloads undo --move 12         # undo one move (ids are listed by status)
temari -w ~/Downloads status
temari -w ~/Downloads exclude taxes.pdf      # never organize this Item, even after a rename
temari -w ~/Downloads include taxes.pdf      # remove that Exclusion
temari -w ~/Downloads structure add --name メモ --description "テキストのメモ"
temari -w ~/Downloads structure split お金の書類 > split.toml  # propose Subdivisions for a crowded Destination
temari -w ~/Downloads structure split --accept split.toml      # accept them and move its Items, Move Group by Move Group
temari -w ~/Downloads content enable         # allow reading a short excerpt of held Items
temari -w ~/Downloads content disable
temari reconnect /mnt/backup/Downloads --from ~/Downloads  # after copying or moving to another disk
temari -w ~/Downloads auto enable            # let automatic Runs organize it (after a manual Run)
temari -w ~/Downloads auto disable
temari run --auto --all                      # what the hourly schedule runs
```

Held Items stay in place and are classified again on every Run, so a Destination added with `structure add` is offered to them on the next Run. Destinations can be added; they are renamed or removed only by answering a Structure Drift Question.

A Run opens one Question for each Held Item whose Destination is unclear, and keeps the Run's judgement of the Item with it as a Suggestion: the Destination it leaned toward, the choice confidence, the scope, and whether an excerpt was read. Each later Run that judges the Item replaces the Suggestion, and a Suggestion whose Destination leaves the Structure is dropped. No Run moves an Item on a Suggestion alone. `run --dry-run` lists Held Items without opening Questions about them.

`questions` first asks each Structure Drift Question in turn, then opens every Held Item in one list in `$VISUAL` or `$EDITOR` ([ADR 0012](docs/adr/0012-answer-held-items-in-one-edited-list-prefilled-with-suggestions.md)). Each line is an answer, `/`, and the Item's name. The answer is a Destination name, `later`, or `exclude`. A line whose Suggestion has a choice confidence and a scope of at least 0.7 is prefilled with that Destination; every other line says `later`, with a comment above it naming a weaker Suggestion. Items whose names differ only by a copy mark such as ` (1)` or `-1` are siblings, and a sibling below 0.7 takes the answer of the most confident sibling above it. A line `+ name: description` adds a Destination that the lines below it may name. Saving the list moves nothing: Temari refuses the whole list if a line names an unknown answer or Item, and otherwise shows how many Items go to each Destination, how many are excluded, and how many stay open, and asks once. On confirmation it adds the new Destinations and makes every move as one manual Run, so `undo` returns them together; a deleted line or a `later` line leaves its Question open. The list is built from open Questions each time and never stored. `questions --list` prints it, `questions --apply <file>` applies an edited copy (`--yes` skips the confirmation), and `questions --each` asks about Held Items one at a time, showing each Suggestion. An interactive manual Run that leaves Questions open offers to open the list. An Item that is moved back by `undo` is held again and gets a new Question. A Question closes without an answer when its Item is moved, excluded, or leaves the Workspace. `status` and the end of a manual Run show how many Questions are open.

Temari remembers the identity of each Destination folder it makes (ADR 0004). Before every Plan it looks for each folder under its Destination's name; a folder renamed, moved, or removed outside Temari is Structure Drift. Nothing moves into a drifted Destination: Items bound for it are held, and an approved move into it becomes a Skipped Move instead of making the old name again. Each drifted Destination gets one Question, asked first by `questions`: adopt the folder's new name as the Destination's name (only for a folder renamed inside the Library), make a folder with the old name again, or drop the Destination from the Structure while leaving its folder and Items alone. A Destination folder moved directly under the Workspace is not organized as an Item; if the user recreates or drops its Destination, it gets an Exclusion. Putting the folder back under its name closes the Question. `status` lists drifted Destinations.

A Destination may have one level of Subdivisions, at `Temari Library/<Destination>/<Subdivision>/` ([ADR 0011](docs/adr/0011-suggest-subdivisions-from-a-second-level-catalog-and-move-existing-items-only-through-an-approved-plan.md)). When more than 25 Items sit directly in a Destination, `status` and the end of `run` say so in one line. `structure split <Destination>` asks Jev which candidate fits each of those Items, from the second-level catalog of a built-in Destination and from names given with `--candidate "name: description"`, and prints the candidates at least five Items clearly fit as TOML to edit. `structure split --accept <file>` makes them the Destination's Subdivisions, then presents a Plan that moves its Items into them, approved Move Group by Move Group and undoable like any Run; Items no Subdivision fits stay where they are. Automatic Runs never move Items already in the Library. From then on, an Item classified to the Destination is classified again among its Subdivisions and goes directly into the Destination when none clearly fits. Subdivision folders are checked for Structure Drift like Destination folders.

Folders that were already in the Workspace at handover are never touched. New files wait until they have been seen for a day and unchanged for ten minutes; `run --now` skips the wait. Organized Items go to `Temari Library/` inside the Workspace. Records live in `$XDG_STATE_HOME/temari` on Linux and `~/Library/Application Support/temari` on macOS, or in `$TEMARI_STATE_DIR`.

Pressing Ctrl-C during the moves stops before the next move and leaves a Stopped Run. `run --continue` performs its remaining moves; an Item that changed, was excluded, or was bound for a drifted Destination in the meantime becomes a Skipped Move.

Temari recognizes a Workspace by its file system identity, so it follows a Workspace renamed or moved on the same disk. A copy, or a move to another disk, needs `reconnect`. It keeps the Structure and the history of Runs, treats every folder then in the Workspace as a Pre-existing Folder, finds each Destination folder by its name in the Library, makes loose files wait again, and makes earlier Runs impossible to undo or continue ([ADR 0008](docs/adr/0008-reconnect-a-workspace-by-rebuilding-records-that-depend-on-its-old-identity.md)).

Automatic Organization is a separate permission per Workspace ([ADR 0002](docs/adr/0002-approve-plans-for-manual-runs-and-permit-automatic-organization-separately.md)). `auto enable` refuses, with the reason, until a manual Run has finished and while Structure Drift is unresolved. A manual Run finishes once every Move Group of its Plan has been decided, even if nothing moved; `run --dry-run` does not count. Structure Drift, and renaming or removing a Destination, withdraws the permission until another manual Run finishes. `run --auto --all` makes a Plan for every Workspace whose permission is granted, with stricter thresholds than a manual Run, and applies it without asking; its Runs are recorded and undone like manual ones. A Workspace whose Run lock is held by another Run is skipped. After an automatic Run that opens new Questions, Temari runs the command in `TEMARI_NOTIFY_COMMAND` once through `sh`, with a title and a message appended as two arguments; a failing command is logged and does not fail the Run, and without a command the message is only logged. `status` shows whether Automatic Organization is on and, if not, why.

Content Reading is off until `content enable` is run for a Workspace, and `status` shows the setting ([ADR 0010](docs/adr/0010-read-a-short-local-excerpt-of-held-items-with-per-workspace-consent.md)). When it is on, a manual Run classifies each file whose name settles no Destination again with a short excerpt extracted locally: the beginning of text, Markdown, CSV, JSON, and source files, the text layer of the first three PDF pages, the body of a `docx`, or an image's camera make and model and screenshot markers. Only the excerpt, at most 2,000 characters, is sent; the file is not. Files over 50 MB, files that cannot be read, scanned PDFs, and images whose metadata holds only their pixel size stay held. The Plan marks moves settled this way with `[contents]`. `structure split` and `structure split --accept` read Items directly in the Destination whose names settle no Subdivision in the same way. Automatic Runs do not read contents.

Not built yet: renaming or removing Destinations directly.

## Home Manager

The flake's `homeManagerModules.default` schedules `temari run --auto --all` with a systemd user timer on Linux and a launchd agent on macOS ([ADR 0009](docs/adr/0009-run-automatic-organization-from-one-scheduled-command-and-notify-through-a-command.md)). It declares no Workspaces; grant the permission with `auto enable`.

```nix
{
  imports = [ temari.homeManagerModules.default ];
  services.temari = {
    enable = true;
    frequency = "hourly";                  # systemd.time(7) on Linux; hourly, daily, … on macOS
    jevKeyFile = "/run/agenix/jev-api-key"; # read at run time, never copied into the store
    # notifyCommand defaults to notify-send on Linux and terminal-notifier on macOS;
    # set it to your own script on a headless machine, or to null to only log.
  };
}
```

## Development

With Rust 1.89 or later, run:

```sh
cargo test --locked --workspace
cargo clippy --workspace --all-targets --locked -- -D warnings
```

On Nix, `nix develop` provides Cargo, Clippy, Rust, and rustfmt.

The previous implementation and its tests are available in Git at `2d1367e`.
