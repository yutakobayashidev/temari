# Draft Structures with a generative model and classify with typed decisions

## Status

Accepted. The drafting part is superseded by ADR 0007; the classification part still holds.

## Context

Classification picks a Destination from the Structure, so the Structure must exist first. A typed-decision model such as Jev returns probabilities over given choices and cannot invent Destinations. Sparkle uses a generative model in both versions studied to draft folder names, and in 1.7.2c41 descriptions, from representative files, lets the user edit them, and then assigns files. The name-only experiment in `docs/experiments/2026-11-29-name-only-classification-with-jev.md` showed that description quality decides how many Items can move safely: revised descriptions raised correct moves from 71 to 98 of 153 without wrong-Destination moves. It also showed that the top choice alone moves every unsettled Item somewhere, and that thresholds safe on one half of the data let one or two unsafe moves through per hundred on the other half.

## Decision

Temari drafts a Structure Proposal with a generative model from the names of representative Items, and from their contents only where Content Reading is allowed. The user edits the proposal and accepts it as the Structure; nothing is classified against a proposal that has not been accepted. Classification uses a typed-decision model. Each Item gets one request that asks a choice over the Destinations and, as a separate question, whether its name settles a single Destination. An Item moves only when both answers clear their thresholds; otherwise it becomes a Held Item. Automatic Runs use stricter thresholds than manual Runs, because no Plan approval stands between their decisions and the moves.

## Consequences

The user starts from a concrete draft instead of a blank page, and the descriptions that drive classification are reviewed before any Item moves. Two models are involved, each used for what it returns: text for drafting, calibrated probabilities for deciding. Representative names are sent to the drafting model. Thresholds are measured from recorded responses and can be retuned without new requests. Automatic Runs hold more Items than manual Runs would.

## Considered Options

- Have the user write every Destination and description. Rejected because description quality drives accuracy and a blank page produces weak descriptions.
- Use a generative model for both drafting and classification, as Sparkle does. Rejected because generated answers give no calibrated way to hold an Item whose name does not settle a Destination.
- Add a "none of these" choice instead of a separate question. Rejected because the Jev playground measured that difficult but answerable Items escape into that choice.
- Use the same thresholds for manual and automatic Runs. Rejected because only manual Runs have Plan approval to catch the unsafe moves that thresholds let through.
