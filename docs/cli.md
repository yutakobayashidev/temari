# Command-line interaction

How the user makes the decisions Temari leaves to them, without a graphical interface. Terms follow [GLOSSARY.md](../GLOSSARY.md).

## Approving a Plan

A manual Run presents its Plan one Move Group at a time. For each Move Group the user chooses to approve it, decline it, or inspect it. Inspecting opens the Move Group's moves in `$EDITOR`, one per line; deleting a line drops that move, and saving returns to the same choice. Nothing moves until every Move Group has been decided. The Run is recorded once every Move Group has been decided, even when nothing was approved or the Plan had no moves, and counts as a finished manual Run for `auto enable`.

`run --dry-run` shows the Plan and the Held Items without moving Items, recording a new Run, or opening Questions for Held Items. Like `status`, it still checks for Structure Drift, updates Drift Questions, and withdraws Automatic Organization permission when it finds Drift. It records when Items are first seen and can close Questions for Items that have left the Workspace root or are now excluded. Recovery can also update records from an interrupted Run.

Moves whose Destination was settled by Content Reading carry the `[contents]` mark, and the Plan's summary counts them, so the user can tell them from moves settled by name before approving.

## Splitting a crowded Destination

`status` and the end of a manual Run print one line naming each Destination with more than 25 Items directly in it. `structure split <Destination>` prints proposed Subdivisions as TOML, listing the Destination's current Subdivisions first because accepting replaces them; `--candidate "name: description"` offers a Subdivision of the user's own. The user edits the file and passes it to `structure split --accept`. Accepting changes the Structure, then shows the Plan for the Items directly in the Destination one Move Group per Subdivision, with the same approve, decline, and inspect choices as a manual Run. In a Workspace that allows Content Reading, Items whose names settle no Subdivision are judged again with an excerpt, and their moves carry the `[contents]` mark as in a manual Run. Accepting the same file again makes a new Plan for the Items still directly in the Destination ([ADR 0011](adr/0011-suggest-subdivisions-from-a-second-level-catalog-and-move-existing-items-only-through-an-approved-plan.md)).

`structure split --accept <file> --dry-run` saves the accepted Subdivisions and lists the planned moves and Items that would stay directly in the Destination. It updates Structure Drift records as usual. It leaves Items in place and creates neither a Run nor Questions for those Items. Use `--yes` to approve all planned moves without prompts.

## Allowing Content Reading

`content enable` allows manual Runs and `structure split` in the Workspace to send a short local excerpt of Items whose names settle nothing, and says what is read and what is sent. `content disable` stops it. `status` shows whether it is on ([ADR 0010](adr/0010-read-a-short-local-excerpt-of-held-items-with-per-workspace-consent.md)).

## Stopping, continuing, and undoing

Ctrl-C during the moves stops before the next move. Every approved move was recorded before the first one happened, so the Stopped Run knows which moves are left. `run --continue` performs them, checking each Item just before it moves; `--run <id>` picks a Stopped Run other than the latest. `undo` returns every move of a Run, by default the latest Run that has moves; undoing a Run without moves changes nothing. `undo --move <id>` returns one move and leaves the rest of its Run in place. `status` lists Stopped Runs with the number of moves left, and the id of every move in effect.

## Answering Questions

`questions` asks open Questions about Structure Drift one at a time first, because resolving them changes where Held Items may go. Each of those answers is kept as soon as it is given, so stopping partway loses nothing.

It then opens every open Question about a Held Item as one list in `$VISUAL` or `$EDITOR` ([ADR 0012](adr/0012-answer-held-items-in-one-edited-list-prefilled-with-suggestions.md)). A comment at the top explains the format. Each line reads `<answer> / <Item name>`, where the answer is a Destination name, `later`, or `exclude`, matched without regard to case. Lines are sorted by answer and then by name, so Items suggested for the same Destination are read together. Temari prefills a line with the suggested Destination when the Suggestion's choice confidence and scope are both at least 0.7, and with `later` otherwise; a weaker Suggestion appears as a `# maybe …` comment above the line. Siblings, Items whose names differ only by a copy mark such as ` (1)` or `-1` before the extension, take the answer of the most confident sibling that clears 0.7. A line `+ name: description` adds a Destination that the lines below it may name.

After the editor closes, Temari reads the list back. If any line has an answer that is not a Destination, `later`, or `exclude`, names an Item without an open Question, or repeats an Item, it lists those lines and changes nothing; the list can be edited again or left. Otherwise it shows the Destinations to add, how many Items go to each Destination, how many are excluded, and how many Questions stay open, and asks once. Declining changes nothing. On confirmation, the moves are one manual Run: each Item is checked just before it moves, Ctrl-C stops the Run as with `run`, and `undo` returns the moves together. A line left as `later`, or deleted, leaves its Question open.

`questions --list` prints the same list to standard output, and `questions --apply <file>` reads an edited copy and asks the same confirmation; `--yes` skips it. These serve scripts and terminals without an editor. `questions --each` asks about each Held Item in turn, as before, and shows the Suggestion. `--now` lets Items that changed in the last ten minutes move.

At the end of a manual Run that leaves Questions about Held Items open, Temari offers to open the list. It does not offer it with `--yes` or `--dry-run`.

## Permitting Automatic Organization

`auto enable` grants the permission for the Workspace and `auto disable` withdraws it. `enable` refuses, with the reason, until a manual Run has finished and while Structure Drift is unresolved; after Drift, or after a Destination is renamed or removed, it refuses until another manual Run finishes. `status` shows "Automatic Organization: on", or "off" with the reason. The schedule runs `run --auto --all`, which prints one line per Workspace: what it moved, or why it was skipped.

## Learning about new Questions

After an automatic Run that opens new Questions, Temari runs the configured notification command (`TEMARI_NOTIFY_COMMAND`) once, with a title giving the number of new Questions and a message naming the Workspace (ADR 0009). The status command and the end of every manual Run also show how many Questions are open, and list Destinations in Structure Drift.

## Reconnecting a Workspace

When a Workspace was copied or moved to another disk, the reconnect command names the folder it is in now and the path it had before. Before anything changes, Temari shows the old path, the number of Runs, the number of moves in effect, how many Exclusions carry over, and what the reconnection gives up, and asks the user to confirm. It refuses a folder without a Library when the Workspace has moves into the Library that are still in effect. If more than one Workspace was recorded at the old path, nothing changes: Temari lists them, numbered, with when each was handed over and its Runs, and the user names one with `--candidate` ([ADR 0008](adr/0008-reconnect-a-workspace-by-rebuilding-records-that-depend-on-its-old-identity.md)).
