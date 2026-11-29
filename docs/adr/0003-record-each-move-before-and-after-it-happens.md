# Record each move before and after it happens

## Status

Accepted

## Context

A Run can stop at any point: the user stops it, the machine sleeps, or the process ends. If moves are recorded only after they happen, a stop between a move and its record leaves an Item that was moved but is unknown to Temari, so it cannot be undone, protected as a Moved-Back Item, or explained to the user. Sparkle records moves only afterwards in both versions studied.

## Decision

Every move in a Run is recorded as intended before it happens and as done after it happens. A Stopped Run keeps both kinds of records. Continuing a Run, undoing it, and deciding whether an Item was moved back are all based on these records, checked against the Items actually on disk. The record of a move also keeps a fingerprint of the Item's contents, so an exact copy returned to the original location is recognized as a Moved-Back Item even when the file system no longer treats it as the same object.

## Consequences

After any interruption, Temari can tell which planned moves completed, which did not start, and which are uncertain and must be checked on disk. Each move costs an extra write before it happens and a fingerprint of the Item's contents. An unrelated file with identical contents placed at the original location is also treated as moved back, which errs toward leaving it alone.

## Considered Options

- Record moves only after they happen, as Sparkle does. Rejected because an interruption can leave moves that no record describes.
- Record only the Plan and infer completion from disk. Rejected because a renamed or replaced Item on disk makes the inference ambiguous.
