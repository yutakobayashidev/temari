# Name-only classification with Jev

Date: 2026-11-29. Model: `jev-latest` (served as `jev-1.14.0`). Raw inputs, responses, and scripts are kept outside the repository because they contain private file names.

## Question

Can Temari classify Items from their names alone, using only Destination descriptions and no user rules, while moving nothing to a wrong Destination and holding every Item whose name does not settle a Destination?

## Setup

- Corpus: the 203 loose files at the top level of one real Downloads folder. Folders were excluded as Pre-existing Folders, and one private-key file was excluded entirely. Personal names in file names were replaced with placeholders before sending.
- State per file: file name, extension, size, and modification date. Contents were not read.
- Structure: 10 Destinations, each with a name and a one-line description written in the user's language.
- Questions per file, in one request: a `choice` over the 10 Destinations, a separate `noul` asking whether the name settles one Destination (`in_scope`), and one `noul` per Destination. The escape route is a separate question, not an extra choice, following the Jev playground's measurements.
- Ground truth, labeled by hand: the set of acceptable Destinations for 153 files, and "not settled by the name" for 50 files, such as `document.pdf`, `image.png`, timestamps, and hashes.
- Thresholds were tuned on files with even ids and evaluated on files with odd ids. The descriptions were revised once, looking only at failures among even ids.
- A move is unsafe if it goes to a Destination outside the acceptable set, or if it moves a file whose name does not settle a Destination.

## Results

| Policy | Correct moves (of 153) | Unsafe moves | Held |
| --- | --- | --- | --- |
| Always take the top choice | 140 | 63 | 0 |
| v1 descriptions, choice confidence ≥ 0.85 and `in_scope` ≥ 0.60 | 71 | 0 | 132 |
| v2 descriptions, choice confidence ≥ 0.90 and `in_scope` ≥ 0.70 | 98 | 3 | 102 |

On the held-out half, thresholds tuned on the other half let through 1 to 2 unsafe moves per 100 files in both versions.

The 3 unsafe moves under v2 sent generically named images, such as `image (1).png` and `thumbnail.png`, to the photo Destination. Moves that were wrong under every gated policy came from names that mislead a human too: a background document whose title reads like a paper was classified as one.

Coverage under v2 differed by Destination. Photos, papers, receipts, code, logos, and AI chat exports reached 80 to 100 percent. A Destination for personal paperwork reached 40 percent, because many of its documents have descriptive titles that do not mention their purpose. Talks reached 0 percent, because names made of a date and an event abbreviation require knowing the event.

Cost: a median of 3,245 input tokens and 176 ms per file, with a 90th percentile of 371 ms.

## Findings

1. The top choice alone is not usable: about a quarter of the files have names that settle nothing, and `choice` still picks a Destination for each of them. Holding Items is required, as ADR 0001 decided.
2. A separate `in_scope` question is the main gate. Choice confidence alone could not separate unsettled names from settled ones.
3. Better descriptions raised correct moves from 71 to 98 at zero wrong-Destination moves. The improvement came from naming file patterns in descriptions, such as camera prefixes, form-data extensions, and repository archives. Descriptions can carry what users would otherwise write as rules.
4. The margin between safe and unsafe thresholds is narrow. A threshold that is safe on one half leaks a few unsafe moves on the other, so the Plan approval of a manual Run and Undo remain necessary safety nets.
5. Roughly half of the labeled files stay held under name-only classification. Content Reading for held Items is the next lever to measure.

## Open questions for Temari

- Whether automatic Runs, which have no Plan approval, should use stricter thresholds than manual Runs.
- Whether Temari should help users write descriptions, for example by suggesting file patterns seen among held Items.
- How much Content Reading reduces the held share without adding unsafe moves.

## Follow-up: proposing a Structure from a catalog

To test drafting without a generative model, Jev chose, for each of the same 203 files, one entry from a 42-entry catalog of general Destinations, together with a separate question on whether the name settles the kind of file. Median cost was 2,179 input tokens and 170 ms per file.

- 131 files got a confident choice. 17 catalog entries received three or more of them and were proposed.
- Most proposed entries were coherent with the hand labels: every file under two paperwork entries matched, as did all 12 under logos with the hand-labeled design Destination.
- Fine entries split what the hand Structure kept together: code, data, archives, and CTF files became four Destinations, and one kind of paperwork spread over three entries.
- Classifying against the 17 proposed entries, approximated by renormalizing the recorded probabilities over them, made 3 wrong-Destination moves and moved 10 unsettled files at thresholds of 0.9 and 0.8. The hand-written 10 coarse Destinations made no wrong-Destination moves at comparable thresholds.

A catalog can replace generative drafting, but its entries should be coarse; ADR 0007 records this.

## Follow-up: a coarse catalog

The catalog was rewritten as 15 coarse entries (`catalog/ja.json`). Jev proposed the 12 entries that three or more files confidently fit, and the same files were then classified against that proposed Structure with new requests.

| Thresholds (choice, scope) | Correct moves | Wrong-Destination moves | Unsettled files moved | Held |
| --- | --- | --- | --- | --- |
| 0.85, 0.60 | 92 | 2 | 12 | 97 |
| 0.90, 0.80 | 82 | 1 | 7 | 113 |

At 0.90 and 0.80, six of the seven unsettled files moved were generically named images sent to the photo entry, whose description includes images saved from the web. The seventh was a generically named PDF whose placement matched its actual use. Against the hand-written 10 Destinations, the coarse catalog moves somewhat fewer files correctly but needs no hand-written Structure, and it makes far fewer unsafe moves than the 42-entry catalog.
