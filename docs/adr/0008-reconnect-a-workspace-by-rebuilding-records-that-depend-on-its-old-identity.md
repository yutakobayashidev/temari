# Reconnect a Workspace by rebuilding records that depend on its old identity

## Status

Accepted

## Context

ADR 0005 recognizes a Workspace by its file system identity and asks the user to reconnect it when it can no longer be found. A Workspace moved within one file system keeps its identity and is followed. A Workspace copied, or moved to another file system, gets a new identity for itself and for every Item in it, so `temari` reports that the folder is not a Workspace. The records that Temari keeps for it name Items by device and inode numbers (ADR 0004): the handover baseline that marks Pre-existing Folders and files loose at handover, the time each Item was first seen, Exclusions, open Questions, and moves. Once the folder has a new identity, these numbers describe the old folder. They no longer match the Items they were taken from, and device numbers can be reused after unmounting or on another machine, so they can match unrelated Items. A stale baseline entry would hide a new Item as a Pre-existing Folder, and a stale move would make an unrelated Item a Moved-Back Item. Temari has no record that maps old numbers to new ones, and the old folder may no longer exist.

## Decision

`temari reconnect <new-path> --from <old-path>` attaches the records of the Workspace recorded at the old path to the new folder. More than one Workspace can be recorded at one path: a Workspace moved within its file system keeps its old path in the records until it is opened again, and another folder can be handed over at the path it left. Temari then does not pick one. It changes nothing and lists the candidates in the order they were handed over, each with its handover time, its number of Runs and the time of the last one, its Destinations, and whether the folder now at the path is that Workspace. `--candidate <number>` reconnects the candidate with that number and leaves the records of the others as they are. Before asking for confirmation it shows the old path, the number of Runs, the number of moves in effect, and how many Exclusions carry over. It does not attach records to a folder that is already a Workspace. It also does not attach them to a folder without a Library when the Workspace has moves that put Items into the Library and have not been undone: the Library is made by the first move, so such a folder is most likely not a copy of the Workspace or the folder it was moved to, and the error message asks the user to check that. A Workspace without such moves can be attached to a folder without a Library, because it may never have had one, or undoing removed it when it became empty. On confirmation, holding the Run lock, Temari changes the records in one transaction:

- The Workspace's identity and path become those of the new folder. The Structure, Runs, moves, and answered Questions are kept.
- The handover baseline is rebuilt. Every folder directly in the new folder, except the Library, becomes a Pre-existing Folder, because Temari cannot tell which of them the user had at handover, and leaving a folder alone is the safe mistake. No file is recorded as loose at handover.
- Every first-seen time is forgotten, so every loose file waits as if it had just appeared.
- Moves recorded before the reconnection keep their content fingerprints, which still identify exact copies, but their device and inode numbers are no longer compared. An Item is a Moved-Back Item through such a move only if it is an exact copy of what was moved.
- Runs recorded before the reconnection can be neither continued nor undone. Their moves still planned become Skipped Moves, neither a whole Run nor a single move of one can be undone, and the folders they created are not removed.
- If the old folder still exists with its recorded identity, as after a copy, moves left intended by an interrupted Run are settled against it first, and each Exclusion is carried over to the entry of the same name directly in the new folder. Otherwise moves left intended are recorded as done but unconfirmed, so their fingerprints keep protecting the Items, and Exclusions are dropped.
- Each remembered Destination folder is found by name in the new Library and its new identity is remembered. If no folder has the Destination's name there, its identity is lost: the Destination is in Structure Drift until the user answers, and Temari does not make a folder under the old name on its own.
- Open Questions, including those about Structure Drift, are closed. The next Run opens them again for Items that are still held and Destinations still in Drift.

When a path is not a Workspace, the error message suggests `temari reconnect` as well as `temari init`.

## Consequences

No record taken from the old folder can make an Item a Pre-existing Folder or a Moved-Back Item by its device and inode numbers. Folders that appeared after handover and are still loose at reconnection are never organized. Loose files wait one waiting period before they become eligible. A Stopped Run from before the reconnection must be started again as a new Run. Items moved before the reconnection must be returned by hand if the user wants them back, and a returned Item is protected only if it is unchanged. After a move to another file system, Exclusions must be made again. After a copy, the original folder is no longer a Workspace; handing it over again starts with empty records.

## Considered Options

- Map old identities to new ones by relative path for every record. Rejected because the old folder may be gone, and path matches after the user has renamed or replaced Items would carry protection or eligibility to the wrong Item.
- Keep the old baseline and first-seen records. Rejected because their numbers can match unrelated Items once device numbers are reused.
- Drop the baseline without rebuilding it. Rejected because the user's own folders would become Items and could be moved into the Library.
- Reconnect the Workspace handed over last when several are recorded at the old path. Rejected because the one handed over last is usually the folder now at the path, which is not the Workspace that was copied or moved away.
- Pick a candidate by its internal record id instead of a number in the list. Rejected because record ids are not shown anywhere else, and the list already orders the candidates the same way each time.
- Attach records to any folder that is not a Workspace and rely on the confirmation. Rejected because a mistyped path moves every record to an unrelated folder, and the original Workspace is then not a Workspace until it is reconnected back.
- Keep Runs from before the reconnection undoable by comparing fingerprints instead of identities. Rejected because hashing every Item in a Run to undo it differs from the identity checks of ADR 0004, and a matching copy is not necessarily the Item Temari moved.
