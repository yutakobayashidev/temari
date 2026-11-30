# Approve Plans for manual Runs and permit Automatic Organization separately

## Status

Accepted

## Context

Temari moves user files, so the user must be able to see what will happen before it happens and must be able to judge the results before delegating future moves. A single action that approves a Structure and immediately starts automatic moves saves steps, but it asks the user to trust results they have never seen, and it hides which Items go where until after they have moved.

## Decision

A manual Run applies only a Plan that the user has approved, and the Plan lists every move and every Destination it will create. The Plan is presented as Move Groups, one per Destination, each showing how many Items it moves and listing them on request. The user approves or declines each Move Group and may drop individual moves from it; declined and dropped Items stay where they are and remain eligible for a later Plan. This keeps a first Plan for a cluttered Workspace reviewable when it holds thousands of moves. Automatic Organization is a separate permission per Workspace, available only after the user has approved a Structure and completed a first manual Run. Within that permission, automatic Runs apply their Plans without a per-Run approval.

A manual Run finishes when the user has decided on every Move Group of its Plan and every approved move has been attempted. It is recorded as finished even when the Plan has no moves or every Move Group was declined, because the user has still looked at the Workspace through a Plan and judged it. Showing a Plan with `--dry-run` decides nothing, so it is not recorded as a Run and does not count.

Just before each move, Temari checks that the Item is still the one in the Plan and that its destination is still free. A move that fails either check becomes a Skipped Move, reported with its reason; Temari never substitutes a newly computed move for an approved one. Adding a Destination keeps the permission for Automatic Organization, because it only adds places Items may go. Renaming or removing an existing Destination withdraws the permission until the user completes another manual Run.

## Consequences

The user sees exact moves before the first files move and can inspect a real result before delegating. Setting up a Workspace takes three distinct decisions: accepting the Structure, approving the first Plan, and permitting Automatic Organization.

## Considered Options

- Start automatic moves as soon as the folder is chosen, as Sparkle 1.6.9 does. Rejected because the user delegates before seeing any result.
- Approve only the Structure and decide moves afterwards, as Sparkle 1.7.2c41 does. Rejected because the user cannot see which Items go where, including fallback destinations.
- Require Plan approval for every automatic Run as well. Rejected because it defeats the purpose of delegation.
- Approve each move individually. Rejected because a first Plan with thousands of moves would be approved without being read.
- Show the result per Destination only after the moves, relying on Undo, as Sparkle 1.7.2c41 does on its completion screen. Rejected because the user could not stop a wrong group before it moved.
