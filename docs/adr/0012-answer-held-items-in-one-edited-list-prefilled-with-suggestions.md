# Answer Held Items in one edited list prefilled with Suggestions

## Status

Accepted

## Context

A Run opens one Question for each Held Item, and `temari questions` asks them one at a time without saying which Destination Temari leaned toward. On one real Downloads folder the first manual Run moved 122 Items and left 76 held, so the user faced 76 prompts and stopped at the first.

The experiment in `docs/experiments/2026-12-04-suggestions-for-held-items.md` looked at why those Items were held. For most of them the choice confidence was below the manual threshold while the Item was judged settleable. Lowering the threshold is not safe: at a choice confidence of 0.6, about half of the labeled Items that would move went to a wrong Destination, nearly all of them drafts of one document that no Destination fits. But the top choice is a useful hint for a person: at 0.7 and above, 10 of 13 labeled Items had the right top choice. Temari discards that judgement when it holds the Item.

Grouping Held Items by their top choice and asking once per group lowers 76 prompts only to about 44, because about 35 Held Items are one of a kind. Sparkle avoids the problem by always moving: an Item that fits nothing goes to a fixed catch-all by extension, which ADR 0001 and the glossary reject.

## Decision

When a Run holds an Item, Temari keeps the judgement with the Item's Question as a Suggestion: the Destination chosen, the choice confidence, the scope value, and whether an excerpt was used. Each later Run that judges the Item again replaces the Suggestion. A Suggestion whose Destination is no longer in the Structure is dropped. Automatic Runs never act on a Suggestion; their thresholds are unchanged.

`temari questions` first asks open Questions about Structure Drift one at a time, as before. It then opens all open Questions about Held Items as one list in the user's editor, one line per Item, with an answer and the Item's name:

- The answer is a Destination name, `later`, or `exclude`.
- A line whose Suggestion has a choice confidence of at least 0.7 and a scope of at least 0.7 is prefilled with the suggested Destination. Every other line is prefilled with `later`; if it has a weaker Suggestion, a comment above it names the Destination.
- Items whose names differ only by a copy mark before the extension, such as ` (1)` or `-1`, are siblings. A sibling below the bar is prefilled with the answer of the sibling with the highest choice confidence that clears it.
- Lines are sorted by answer and then by name, so Items suggested for the same Destination are read together.
- A line that starts with `+` and is written `+ name: description` adds a Destination, which the lines below may then name.

Saving the list does not move anything by itself. Temari reads it back, refuses the whole list if an answer names no Destination or an Item name is unknown, and then shows how many Items go to each Destination, how many are excluded, and how many stay open, and asks once for confirmation. On confirmation it adds the new Destinations, applies all moves as one Run of the manual kind, with the same checks just before each move and the same Undo as any Run, records each Question's answer, and records the Exclusions. A line the user removed, or left as `later`, leaves its Question open.

At the end of an interactive manual Run that leaves open Questions, Temari offers to open the list. It does not offer it with `--yes` or `--dry-run`. `temari questions --list` prints the list without opening an editor, and `temari questions --apply <file>` applies an edited copy, with `--yes` to skip the confirmation; these serve scripts and terminals without an editor. `temari questions --each` keeps the one-at-a-time prompts, now showing the Suggestion.

The name and description of a new Destination are written by the user. Proposing them with a generative model is left for a later decision.

## Consequences

The user answers all Held Items in one sitting by correcting only the lines that are wrong, and sees Temari's lean for each. A Suggestion can be wrong, and a user who confirms without reading moves Items to wrong Destinations; the confirmation shows the counts, and the moves are one Run that Undo returns. The bar of 0.7 comes from one folder and from labels made by the agent, so it is a starting value. A family of Items that fits no Destination is still suggested the nearest one; the user answers it by adding a Destination in the same list. The Question record grows by the Suggestion, and a Question opened before this decision has none until the next Run judges its Item.

## Considered Options

- Lower the manual thresholds until fewer Items are held. Rejected because the experiment shows wrong-Destination moves rising to about half of the added moves, and a Plan approved Move Group by Move Group does not make the user read every name.
- Move Items that fit nothing to a catch-all Destination, as Sparkle 1.7.2c41 does. Rejected by ADR 0001 and the glossary: a Held Item stays where it is.
- Ask one prompt per group of Held Items with the same Suggestion. Rejected as the main way because one-of-a-kind Items keep their own prompts, about 35 of 76 in the experiment; the sorted list gives the same grouping to the eye.
- Store groups of Questions as records. Rejected because a group changes whenever a Run judges again or a Destination is added; the list is built from open Questions each time.
- Treat the saved list as the approval. Rejected because saving an unread list would move every prefilled Item.
- Show Suggestions only in the one-at-a-time prompts. Rejected because the number of prompts stays the same.
