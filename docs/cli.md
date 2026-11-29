# Command-line interaction

How the user makes the decisions Temari leaves to them, without a graphical interface. Terms follow [GLOSSARY.md](../GLOSSARY.md).

## Approving a Plan

A manual Run presents its Plan one Move Group at a time. For each Move Group the user chooses to approve it, decline it, or inspect it. Inspecting opens the Move Group's moves in `$EDITOR`, one per line; deleting a line drops that move, and saving returns to the same choice. Nothing moves until every Move Group has been decided.

## Answering Questions

A command lists open Questions one at a time and offers the answers that fit each Question, plus "later", which leaves it open. Questions about Structure Drift come first, because resolving them changes where Held Items may go. Each answer is kept as soon as it is given, so stopping partway loses nothing.

## Learning about new Questions

After an automatic Run that opens new Questions, Temari sends one desktop notification with the number of new Questions. The status command and the end of every manual Run also show how many Questions are open, and list Destinations in Structure Drift.
