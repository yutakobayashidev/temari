# Command-line interaction

How the user makes the decisions Temari leaves to them, without a graphical interface. Terms follow [GLOSSARY.md](../GLOSSARY.md).

## Approving a Plan

A manual Run presents its Plan one Move Group at a time. For each Move Group the user chooses to approve it, decline it, or inspect it. Inspecting opens the Move Group's moves in `$EDITOR`, one per line; deleting a line drops that move, and saving returns to the same choice. Nothing moves until every Move Group has been decided.

## Answering Questions

A command lists open Questions one at a time and offers the answers that fit each Question, plus "later", which leaves it open. Each answer is kept as soon as it is given, so stopping partway loses nothing.

## Learning about new Questions

After an automatic Run that opens new Questions, Temari sends one desktop notification with the number of new Questions. The status command and the end of every manual Run also show how many Questions are open.

## Reconnecting a Workspace

When a Workspace was copied or moved to another disk, the reconnect command names the folder it is in now and the path it had before. Before anything changes, Temari shows the old path, the number of Runs, the number of moves in effect, how many Exclusions carry over, and what the reconnection gives up, and asks the user to confirm ([ADR 0008](adr/0008-reconnect-a-workspace-by-rebuilding-records-that-depend-on-its-old-identity.md)).
