# Identify Items by file system identity and fingerprint them before moving

## Status

Accepted

## Context

Temari must tell whether an Item is the same one in three places: just before a move, to confirm the Item is still the one in the approved Plan; when deciding whether an Item is a Moved-Back Item, including an exact copy returned by the user; and during Undo, to find the Item at its Destination. Temari runs on Linux and macOS, where every file and folder has a device and inode number that survives renames within one file system. Because the Library lives inside the Workspace, Temari's own moves are renames within one file system. Content hashes identify exact copies but are costly for large Items and change whenever an Item is edited. Marking Items with extended attributes, as Sparkle does, writes to the user's files, and copies and cloud sync can drop the mark.

## Decision

An Item is identified by its device and inode numbers. Its size and modification time, captured when the Plan is made, detect change: if either differs just before the move, the Item has changed and the move becomes a Skipped Move. A content fingerprint is taken just before each approved move and stored in the record of the intended move. For a file it is a hash of its contents. For a folder it is a hash over the relative path and content hash of every file inside it. The fingerprint is used only to recognize an exact copy returned to the original location, when the device and inode numbers no longer match.

## Consequences

Identity checks during planning and revalidation read no file contents, and only approved moves pay for hashing. Temari never writes marks into the user's files. An editor that saves by replacing a file gives it a new inode, so an Item saved that way between the Plan and the move becomes a Skipped Move rather than being moved. A copy returned with any change is not a Moved-Back Item. An Item on a different file system from the Library cannot keep its identity through a move, so Temari does not move it.

## Considered Options

- Identify Items by content hash alone. Rejected because every edit would make an Item a different one, and large Items would be hashed on every check.
- Write an identifier into each Item's extended attributes, as Sparkle does. Rejected because it modifies the user's files and the mark can be lost by copying or syncing.
- Take fingerprints when the Plan is made. Rejected because it hashes Items the user may decline.
- Take fingerprints only when a moved-back check needs them. Rejected because the Item may have been edited by then, leaving nothing to compare against.
- Identify folders by inode alone. Rejected because a folder returned as a copy would not be protected, contradicting the decision to protect exact copies.
