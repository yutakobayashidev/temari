# Keep records in a per-user SQLite database outside the Workspace

## Status

Accepted

## Context

ADR 0003 requires every move to be recorded before and after it happens, and the record of an intended move must survive power loss or a killed process. Moved-Back Items and Undo depend on these records for as long as the user might return an Item. Both a manual command and a background process may start Runs on the same Workspace. Records kept inside the Workspace travel with it, but they add files to the user's folder, get copied by cloud sync, and can be overwritten by the user. Sparkle keeps a database per folder and treats a lock file as stale after a fixed age, which can let two writers proceed at once.

## Decision

Temari keeps all records for a Workspace, including Runs, moves, Questions, and Exclusions, in one SQLite database in the user's state directory: `$XDG_STATE_HOME/temari` on Linux and `~/Library/Application Support/temari` on macOS. The record of an intended move is committed durably before the move starts. Records are kept for the life of the Workspace and are not pruned by age. Only one Run may be active per Workspace at a time; a Run holds an operating-system file lock for the Workspace, and a second Run that cannot take the lock reports the active Run and exits. The lock is released when its holder exits, so no age-based staleness rule exists.

## Consequences

The Workspace contains nothing but the user's Items and the Library. Moves recorded years ago still protect Moved-Back Items and can still be undone while their Items remain where Temari put them. The database grows by a few hundred bytes per move. Reading records requires SQLite tooling rather than a text editor. Because the records live outside the Workspace, Temari must recognize the Workspace by its file system identity, as in ADR 0004, and ask the user to reconnect it if it can no longer be found (ADR 0008).

## Considered Options

- Keep records in a hidden folder inside the Workspace, as Sparkle 1.7.2c41 does. Rejected because it adds files to the user's folder and is exposed to sync and overwrites.
- Keep records inside the Library. Rejected because the user may move or delete Library contents.
- Append JSON Lines to a journal file. Rejected because lookups for Moved-Back Items and Undo would scan the whole history, and recovering a torn final line must be handled by hand.
- Prune records after a fixed period. Rejected because Items moved before the cutoff would lose their protection and could be moved again after the user returned them.
- Let only the background process write records. Rejected because a manual Run would then be impossible while it is not running.
