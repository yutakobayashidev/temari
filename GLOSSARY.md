# File organization

Temari organizes files in folders that a user hands over to it. The user decides where files may go, and Temari never guesses when a file or a decision is uncertain.

## Language

### Items and where they go

**Workspace**:
A folder the user has handed over to Temari for organization.
_Avoid_: Watch folder, managed folder, root

**Item**:
A particular file or folder inside a Workspace, identified as the same thing even if its name or location changes.
_Avoid_: Entry, path

**Library**:
The single area inside a Workspace that holds every Destination, and therefore every Item Temari has organized.
_Avoid_: AI Library, organized folder

**Destination**:
A place in the Library that the user has accepted as a home for a described kind of Item.
_Avoid_: Category, theme, folder

**Subdivision**:
A place inside a Destination, one level deep, that the user has accepted for a described kind of Item or a project.
_Avoid_: Subfolder, subcategory, nested Destination

**Structure**:
The set of Destinations, with their descriptions and any Subdivisions, that the user has accepted for a Workspace.
_Avoid_: Folder tree, layout

**Structure Proposal**:
A draft set of Destinations with descriptions, chosen from Temari's catalog of general Destinations to fit representative Items, that the user edits and then accepts as the Structure.
_Avoid_: Suggested folders, theme draft

**Pre-existing Folder**:
A folder that was already in the Workspace when the user handed it over, which Temari leaves where it is and never organizes.
_Avoid_: Manual Library, existing folder, legacy item

### Readiness

**Waiting Item**:
An Item that appeared after the Workspace was handed over and is too new or still changing to be organized; it stays where it appeared until it becomes eligible.
_Avoid_: Recent file, pending file

**Eligible Item**:
An Item that has stopped changing and either was already loose in the Workspace when it was handed over or has been seen for long enough, so Temari may organize it.

**Held Item**:
An Eligible Item that Temari leaves where it is because no single Destination clearly fits it, and that is classified again when a Destination is added.
_Avoid_: Fallback, Others, misc

### Decisions left to the user

**Question**:
A decision Temari asks the user to make because it must not make it alone, about a Held Item or a Structure Drift; an Item or a Destination has at most one open Question, and Temari keeps the answer.
_Avoid_: Pending folder, needs attention

**Suggestion**:
The Destination Temari leaned toward for a Held Item, kept with the Item's Question and shown to the user as a starting answer; Temari never moves an Item on a Suggestion alone.
_Avoid_: Guess, fallback, default Destination

**Moved-Back Item**:
An Item that the user returned to where it was before Temari moved it, recognized as the same Item or as an exact copy of it, which Temari must not move again unless the user asks.
_Avoid_: Excluded file, ignored name

**Exclusion**:
A standing instruction from the user that Temari must never organize a particular Item.
_Avoid_: Skip rule, ignore list, don't-touch rule

**Structure Drift**:
A difference between the Structure and the Workspace on disk, such as a Destination renamed outside Temari, that the user must resolve.
_Avoid_: Sync error

### Organizing

**Plan**:
The list of moves, and of Destinations to create, proposed for one Run.
_Avoid_: Preview, proposal, batch

**Move Group**:
All moves in a Plan that go to the same Destination, which the user approves or declines together after inspecting them as needed.
_Avoid_: Batch, bucket, chunk

**Skipped Move**:
A move in an approved Plan that Temari does not perform because the Item or its destination changed after approval.
_Avoid_: Failed move, error

**Run**:
One pass of organization over a Workspace, whose every move is recorded as intended before it happens and as done after it happens.
_Avoid_: Session, job, scan

**Undo**:
Returning either a single move or all moves of one Run to where the Items were, and removing Destinations that the Run created if they are left empty.
_Avoid_: Revert, restore, rollback

**Stopped Run**:
A Run halted before its next move, which keeps the moves already done and the moves still planned so it can be continued or undone.
_Avoid_: Cancelled run, aborted run

**Automatic Organization**:
Runs that Temari starts on its own for a Workspace, allowed only after the user has seen a first manual Run and has granted permission separately, and withdrawn when an existing Destination is renamed or removed.
_Avoid_: Continuous mode, monitoring, scheduled run, daemon

**Content Reading**:
Looking at a limited part of an Item's contents, done only when its name does not settle a Destination and the user allows it.
_Avoid_: Extraction, content mode, deep scan
