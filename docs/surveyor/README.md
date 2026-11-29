# Surveyor

Literature notes that inform Temari's design decisions.

## Scope

Research on how people organize personal files and how fine-grained categories should be: personal information management, folder structure and retrieval, menu breadth and depth, and the psychology of categorization.

## Layout

- `incoming/`: downloaded papers (`{yyyy-author}.pdf`), extracted text, and BibTeX. Only the BibTeX files are committed; the papers and their extracted text are third-party copyrighted works.
- `topics/{topic}/{yyyy-author}.md`: one summary per paper.
- `topics/{topic}/overview.md`: how the papers in a topic relate.
