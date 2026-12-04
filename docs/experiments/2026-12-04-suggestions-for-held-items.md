# Suggestions for held Items

Date: 2026-12-04. Model: `jev-latest`. Throwaway code, raw judgements, and labels are kept outside the repository because they contain private file names and contents. This report gives counts only.

## Question

After the first manual Run on a real folder, most Held Items each needed a Question. Why were they held, would lower thresholds be safe, and how many prompts would grouping save?

## Setup

- Workspace: one real Downloads folder with 199 loose Items and an accepted Structure of 11 Destinations from the built-in catalog. Content Reading was on.
- The first manual Run moved 122 Items and held 77. One was excluded by hand; the other 76 were judged again for this report, by name and, where an excerpt could be made, by contents (44 of 76).
- Labels: the sets of acceptable Destinations made by the agent for the Content Reading experiment of 2026-11-30 cover 49 of the 76. They were made against the catalog, not by the user.

## Why Items were held

| Reason at the manual thresholds (choice 0.90, scope 0.70) | Items |
| --- | --- |
| Choice confidence too low, scope high enough | 46 |
| Both too low | 24 |
| Scope too low, choice confidence high enough | 5 |
| Accepted on this judgement (variation between requests) | 1 |

By kind of file, 50 of the 76 were PDFs, half of all PDFs in the folder. No excerpt could be made for 32 Items: 12 PDFs, 6 images, 6 e-Tax data files, and archives, a spreadsheet, a video, a browser extension, and a key file. Of the 12 PDFs, most were scans without a text layer; for at least one, `pdftotext` returned text that Temari's extraction did not. The e-Tax `.xtx` files are XML text but their extension is not in the list Temari reads.

## Lower thresholds

Among the 49 labeled Items, with the scope threshold kept at 0.70:

| Choice threshold | Would move | Correct | Wrong Destination |
| --- | --- | --- | --- |
| 0.90 | 1 | 1 | 0 |
| 0.80 | 6 | 5 | 1 |
| 0.70 | 13 | 10 | 3 |
| 0.60 | 27 | 14 | 13 |

All but one of the wrong moves were drafts of a single document, about 15 files that fit no Destination; the model chose the reading-material Destination for them with a confidence between 0.6 and 0.85.

## Grouping

Held Items were grouped by top choice where the choice confidence and the scope were both at least 0.70, after giving siblings (names differing only by a copy mark, a version suffix, or a time within one date) the best sibling's choice.

| | Prompts |
| --- | --- |
| One per Held Item, as now | 76 |
| One per group, the rest one each | 44 (7 groups with a shared choice and 1 family of siblings without one, covering 39 Items; 36 single Items; 1 accepted without a prompt) |
| The same with OCR text for unreadable files | 42 |

## OCR trial

`oar-ocr` 0.11.2 with the PP-OCRv6 small models, on CPU on a laptop, read the first one or two pages of the 12 PDFs and the 6 images without an excerpt. 15 of 18 yielded at least 20 characters, in 0.3 to 2 seconds each; the models are 36 MB together. Japanese text of a one-page scan was read with one wrong character apart from a seal. Judged again with that text, 3 of the 15 cleared the manual thresholds, 5 scans changed from scattered low-confidence choices to one Destination at 0.77 to 0.84, and 7 stayed unsettled, including all images. It ran on Linux only and was built outside Nix.

## Reading

Thresholds are holding back wrong moves and should stay. The cost is in how Questions are asked: the judgement is discarded, and each Item is asked alone. Grouping alone removes under half of the prompts because many Held Items are one of a kind. OCR makes the top choice right for scans but rarely lifts it over the threshold by itself.
