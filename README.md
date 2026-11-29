# Temari

Temari organizes the loose files in a folder you hand over to it. It proposes a small set of Destinations, shows every move before anything moves, records each move before and after it happens, and can undo any Run. Items whose names do not settle a single Destination stay where they are.

Terms are defined in [GLOSSARY.md](GLOSSARY.md), and decisions are recorded in [docs/adr](docs/adr).

## Usage

Classification uses [Jev](https://docs.typesafe.ai). Set `TYPESAFEAI_API_KEY`, or point `TEMARI_JEV_KEY_FILE` at a file containing the key. File names, extensions, sizes, and modification dates are sent to Jev; contents are not read.

```sh
temari init ~/Downloads                      # hand the folder over
temari -w ~/Downloads propose > structure.toml
$EDITOR structure.toml                       # rename, rewrite, or remove Destinations
temari -w ~/Downloads structure accept structure.toml
temari -w ~/Downloads run --dry-run          # see the Plan
temari -w ~/Downloads run                    # approve each Move Group, then move
temari -w ~/Downloads run --continue         # continue the latest Stopped Run
temari -w ~/Downloads questions              # decide what to do with Held Items
temari -w ~/Downloads undo                   # undo the latest Run
temari -w ~/Downloads undo --move 12         # undo one move (ids are listed by status)
temari -w ~/Downloads status
temari -w ~/Downloads exclude taxes.pdf      # never organize this Item, even after a rename
temari -w ~/Downloads include taxes.pdf      # remove that Exclusion
temari -w ~/Downloads structure add --name メモ --description "テキストのメモ"
temari reconnect /mnt/backup/Downloads --from ~/Downloads  # after copying or moving to another disk
```

Held Items stay in place and are classified again on every Run, so a Destination added with `structure add` is offered to them on the next Run. Destinations can be added; they are renamed or removed only by answering a Structure Drift Question.

Each Held Item gets one open Question. `questions` asks them one at a time: move the Item to a Destination, exclude it, add a Destination for it and move it there, or leave it for later. Each answer is kept as soon as it is given, and a move made from an answer is its own Run, so `undo` returns it; the Item is then held again and gets a new Question. A Question closes without an answer when its Item is moved, excluded, or leaves the Workspace. `status` and the end of every `run` show how many Questions are open.

Temari remembers the identity of each Destination folder it makes (ADR 0004). Before every Plan it looks for each folder under its Destination's name; a folder renamed, moved, or removed outside Temari is Structure Drift. Nothing moves into a drifted Destination: Items bound for it are held, and an approved move into it becomes a Skipped Move instead of making the old name again. Each drifted Destination gets one Question, asked first by `questions`: adopt the folder's new name as the Destination's name (only for a folder renamed inside the Library), make a folder with the old name again, or drop the Destination from the Structure while leaving its folder and Items alone. A Destination folder moved directly under the Workspace is not organized as an Item; if the user recreates or drops its Destination, it gets an Exclusion. Putting the folder back under its name closes the Question. `status` lists drifted Destinations.

Folders that were already in the Workspace at handover are never touched. New files wait until they have been seen for a day and unchanged for ten minutes; `run --now` skips the wait. Organized Items go to `Temari Library/` inside the Workspace. Records live in `$XDG_STATE_HOME/temari` on Linux and `~/Library/Application Support/temari` on macOS, or in `$TEMARI_STATE_DIR`.

Pressing Ctrl-C during the moves stops before the next move and leaves a Stopped Run. `run --continue` performs its remaining moves; an Item that changed, was excluded, or was bound for a drifted Destination in the meantime becomes a Skipped Move.

Temari recognizes a Workspace by its file system identity, so it follows a Workspace renamed or moved on the same disk. A copy, or a move to another disk, needs `reconnect`. It keeps the Structure and the history of Runs, treats every folder then in the Workspace as a Pre-existing Folder, finds each Destination folder by its name in the Library, makes loose files wait again, and makes earlier Runs impossible to undo or continue ([ADR 0008](docs/adr/0008-reconnect-a-workspace-by-rebuilding-records-that-depend-on-its-old-identity.md)).

Not built yet: renaming or removing Destinations directly, Automatic Organization, and Content Reading.

## Development

With Rust 1.89 or later, run:

```sh
cargo test --locked --workspace
cargo clippy --workspace --all-targets --locked -- -D warnings
```

On Nix, `nix develop` provides Cargo, Clippy, Rust, and rustfmt.

The previous implementation and its tests are available in Git at `2d1367e`.
