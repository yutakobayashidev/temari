# Keep new items in place and collect organized items in one Library

## Status

Accepted

## Context

A Workspace contains folders and loose files the user placed before handing it over, Items that appear later, and Items Temari has organized. Tidying the loose files that are already there is the main reason to hand a Workspace over, while the user's own folders express a layout Temari should not undo. Moving new Items into a waiting area as soon as they appear tidies the top level, but it moves files that applications may still be writing or that the user is about to open, and it doubles the number of moves for every file. Placing Destinations directly at the top level keeps paths short, but mixes Temari's folders with the user's own.

## Decision

Pre-existing Folders stay where they are and are never organized. Loose files that were already in the Workspace are Eligible Items from the start and are organized through the first Plan, which the user approves before anything moves. Waiting Items and Held Items stay where they appeared; Temari tracks their state instead of moving them. Temari moves only Eligible Items with a single clearly fitting Destination, and every Destination lives inside one Library within the Workspace.

## Consequences

The user's own folders and in-progress files are never disturbed, existing clutter is tidied only after the user has reviewed the first Plan, and everything Temari has moved is found under the Library. The top level of a Workspace is not tidied until Items become eligible, so the user needs Temari, rather than the file manager, to see which Items are waiting or held. Held Items do not pile up as repeated prompts: each has at most one open Question, whose answer (move it to a Destination, exclude it, or add a Destination) is kept, and adding a Destination sends Held Items through classification again.

## Considered Options

- Move new Items to a dedicated waiting area, as Sparkle 1.6.9 does with Recents. Rejected because it moves files that may still be in use.
- Create Destinations at the top level of the Workspace, as Sparkle 1.7.2c41 does. Rejected because Temari's folders would mix with the user's folders.
- Leave every pre-existing Item, including loose files, untouched. Rejected because the existing clutter, which is why the user hands a Workspace over, would never be organized.
