# Read a short local excerpt of held Items with per-Workspace consent

## Status

Accepted

## Context

In the name-only experiment (`docs/experiments/2026-11-29-name-only-classification-with-jev.md`), roughly half of the labeled files stayed held, and most unsafe moves were generically named images such as `image (1).png`. Content Reading is defined as looking at a limited part of an Item's contents, only when its name does not settle a Destination and the user allows it. Classification runs on Jev, an external service, which so far receives names, extensions, sizes, and modification dates. Contents are more sensitive than names: receipts, tax forms, and contracts are among the files the experiment held.

Sparkle 1.6.9 sends the first 500 characters of the first PDF page for every file when a beta setting is on. Sparkle 1.7.2c41 classifies by name first and re-classifies only files the model marks as needing content, sending up to 10 PDF pages or 10,000 characters and running Vision OCR on images; its notes show no separate consent for sending contents. Neither sends file bytes. Vision and `textutil` exist only on macOS, and Temari also runs on Linux.

## Decision

Content Reading applies only to Items that name-only classification would hold, and only in Workspaces where the user has enabled it with `temari content enable`. `temari content disable` turns it off, and `temari status` shows the setting.

Temari extracts locally and sends only the extract, never file bytes:

- Plain text, Markdown, CSV, JSON, and source code: the beginning of the file.
- PDF: text from the text layer.
- Word documents (`docx`): text from the document body.
- Images: metadata only, namely camera make and model and markers that identify screenshots, sent with the pixel dimensions. Metadata that contains only the pixel dimensions counts as an empty extract. Temari does not run OCR or read pixels.

At most about 2,000 characters are sent per Item, together with the name facts already sent. Files larger than 50 MB are not read. An Item whose extract is empty or fails to read stays held, with no further fallback.

The Item is classified again in the same form as before, a choice plus a separate scope question, with the extract added to the instructions. For now Content Reading is used in manual Runs and in user-initiated split proposals and split Plans (ADR 0011). In a split it applies to files directly in the verified Destination folder whose names settle no Subdivision. An Exclusion follows the file's identity within the Workspace and prevents Content Reading after the file moves into a Destination. Automatic Runs use it only after an experiment on a corpus labeled by the user shows that it does not add unsafe moves at the automatic thresholds. A first benchmark (`docs/experiments/2026-11-30-content-reading-of-held-items-with-jev.md`) added 26 correct moves and no unsafe move at the automatic thresholds, but its 86 Items were labeled by the agent.

## Consequences

Contents leave the machine only for Items that would otherwise stay held, and only after a consent that is separate from handing the folder over and from Automatic Organization. Generically named images can be told apart as photos or screenshots without reading pixels. Scanned PDFs without a text layer and images whose text matters stay held. Supporting more formats or OCR needs a new decision. Until the calibration experiment is done, automatic Runs hold the same Items as before.

## Considered Options

- Read the contents of every Item, as Sparkle 1.6.9 can. Rejected because names settle about half of the Items, and sending more contents than needed is the larger privacy cost.
- Send up to 10 pages or 10,000 characters, as Sparkle 1.7.2c41 does. Rejected for now because a short beginning usually names the kind of document, and the amount sent should stay small until measured.
- OCR images. Rejected for now because a cross-platform local OCR engine adds a large dependency, and metadata already separates most photos from screenshots.
- Use the consent given at handover. Rejected because handing a folder over does not tell the user that contents will be sent to an external service.
