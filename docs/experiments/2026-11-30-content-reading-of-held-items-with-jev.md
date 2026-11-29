# Content Reading of held Items with Jev

Date: 2026-11-30. Model: `jev-latest` (served as `jev-1.14.0`). A throwaway script, raw responses, and labels are kept outside the repository because they contain private file names and contents. This report gives counts only.

## Question

ADR 0010 reads a short local excerpt of Items that name-only classification holds. How many of those Items does the excerpt settle, and does it add unsafe moves at the manual and automatic thresholds?

## Setup

- Corpus: the 203 loose files at the top level of one real Downloads folder, the same folder as the name-only experiment, with the private-key file excluded.
- Structure: the 15 entries of the built-in catalog (`catalog/ja.json`), each with its catalog description.
- Name-only pass: the request of `crates/temari-core/src/jev.rs`, a `choice` over the Destinations and a separate `in_scope` question. Items not accepted at the manual thresholds (choice 0.90, scope 0.70) were held: 105 of 203.
- Extraction, local, as ADR 0010 describes: the beginning of text, Markdown, CSV, JSON, NDJSON, HTML, and patch files; the PDF text layer of the first three pages (`pdftotext`); the body text of `docx`; image metadata from `exiftool`. At most 2,000 characters per Item. 86 of the 105 held Items yielded an excerpt. The other 19 were 9 PDFs without a text layer, 5 e-Tax data files, 3 archives, a spreadsheet, and a compressed file.
- Content pass: the same two questions, with the excerpt added to the state and both instructions saying that the name and the excerpt may be used.
- Ground truth: the set of acceptable Destinations for each of the 86 Items, or "not settled even by the contents", labeled by the agent from the name and the excerpt before the content pass ran. 3 Items were labeled not settled.
- A move is unsafe if it goes to a Destination outside the acceptable set or moves an Item labeled not settled.

## Results

Among the 86 held Items with an excerpt:

| Thresholds (choice, scope) | Correct moves | Wrong-Destination moves | Unsettled Items moved | Still held |
| --- | --- | --- | --- | --- |
| Manual (0.90, 0.70) | 33 | 2 | 1 | 50 |
| Automatic (0.95, 0.80) | 26 | 0 | 0 | 60 |

At the manual thresholds, Content Reading settled 36 of the 105 held Items, about a third, with 3 unsafe moves among them. Both wrong-Destination moves were documents whose labels allowed more than one Destination and whose excerpt fitted a neighboring one: conference slides by another speaker sent to the slides Destination, which the catalog reserves for the user's own talks, and a reflective essay sent to reading material. The unsettled move was an image whose only metadata was its pixel size, sent to the photo Destination.

All 5 images in the held set were downloaded images whose metadata held only the pixel size; none carried a camera make, a model, or a screenshot marker. Size alone settled none of them correctly.

Text-layer PDFs and Word documents gained the most: 26 PDFs and all 5 `docx` files moved correctly at the manual thresholds. Of the 50 Items still held, 37 were personal application documents whose excerpts describe activities without stating their purpose.

## Findings

1. Content Reading settles about a third of name-held Items at the manual thresholds, mostly text-layer PDFs and Word documents.
2. At the automatic thresholds it added 26 correct moves and no unsafe move on this corpus. The sample is small and was labeled by one annotator, so it is evidence for, not proof of, enabling Content Reading in automatic Runs.
3. Image metadata that contains only the pixel size does not help and caused the only unsettled move. Such an extract should count as empty.
4. Most Items that stay held are documents whose purpose is not written in them. Better Destination descriptions, as in the name-only experiment, are the next lever.

## Open questions

- Whether the automatic-threshold result holds on a larger corpus labeled by the user.
- How often camera or screenshot metadata is present on images saved by the user rather than downloaded.
