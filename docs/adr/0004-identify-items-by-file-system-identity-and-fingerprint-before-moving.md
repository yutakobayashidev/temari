# Identify Items by file system identity and fingerprint them before moving

## Status

Accepted

## Context

Temari must tell whether an Item is the same one in three places: just before a move, to confirm the Item is still the one in the approved Plan; when deciding whether an Item is a Moved-Back Item, including an exact copy returned by the user; and during Undo, to find the Item at its Destination. Temari runs on Linux and macOS, where every file and folder has a device and inode number that survives renames within one file system. Because the Library lives inside the Workspace, Temari's own moves are renames within one file system. Content hashes identify exact copies but are costly for large Items and change whenever an Item is edited. Marking Items with extended attributes, as Sparkle does, writes to the user's files, and copies and cloud sync can drop the mark.

## Decision

An Item is identified by its device and inode numbers. Its size and modification time, captured when the Plan is made, detect change: if either differs just before the move, the Item has changed and the move becomes a Skipped Move. A content fingerprint is taken just before each approved move and stored in the record of the intended move. For a file it is a hash of its contents. For a folder it is a hash over the relative path and content hash of every file inside it. The fingerprint is used only to recognize an exact copy returned to the original location, when the device and inode numbers no longer match.

A device number is not stable across restarts: btrfs gives each subvolume an anonymous device number when it is mounted, and LVM and network file systems renumber as well. Git leaves the device number out of its change detection for this reason. So Temari also records, for each Workspace, the identifier the file system reports for itself through `statfs` (`f_fsid`), which btrfs and ext4 derive from the file system's UUID, and btrfs also from the subvolume. When no Workspace has a folder's device and inode numbers, but exactly one was recorded with the same inode number and the same file system identifier, and the folder it was recorded at no longer has the recorded identity, the device number has changed. Temari then replaces the old device number with the new one in every record of that Workspace, in one transaction, and goes on as before.

## Consequences

Identity checks during planning and revalidation read no file contents, and only approved moves pay for hashing. Temari never writes marks into the user's files. An editor that saves by replacing a file gives it a new inode, so an Item saved that way between the Plan and the move becomes a Skipped Move rather than being moved. A copy returned with any change is not a Moved-Back Item. An Item on a different file system from the Library cannot keep its identity through a move, so Temari does not move it. A Workspace on a file system that reports no identifier of its own, a Workspace on macOS, where the identifier is derived from the device number, and a Workspace recorded before the identifier was kept and not opened since, are not recognized after the device number changes; the user reconnects them (ADR 0008). Identities recorded for Items on another file system mounted inside the Workspace are not renumbered.

## Considered Options

- Identify Items by content hash alone. Rejected because every edit would make an Item a different one, and large Items would be hashed on every check.
- Write an identifier into each Item's extended attributes, as Sparkle does. Rejected because it modifies the user's files and the mark can be lost by copying or syncing.
- Take fingerprints when the Plan is made. Rejected because it hashes Items the user may decline.
- Take fingerprints only when a moved-back check needs them. Rejected because the Item may have been edited by then, leaving nothing to compare against.
- Identify Items by the file system identifier and inode number instead of the device number. Rejected because the identifier is read from a path, while the checks just before a move compare identities read from open files, and because it is missing or derived from the device number on some file systems.
- Ignore the device number and match the Workspace by path and inode number. Rejected because another disk mounted at the same path can hold a folder with the same inode number.
- Identify folders by inode alone. Rejected because a folder returned as a copy would not be protected, contradicting the decision to protect exact copies.
