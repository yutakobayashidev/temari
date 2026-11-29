# Destination catalog

Built-in, coarse Destinations from which Temari proposes a Structure (ADR 0007). Each key is a stable identifier; each value is the Japanese name and description shown to the user and sent to the classifier.

Entries stay at the basic level of categorization: broad enough that a person can say where a file belongs without thinking, and few enough that a proposal starts at about ten Destinations. Add an entry only when many files have no fitting entry, not to split an existing one.

## Subdivision catalog

`ja-subdivisions.json` lists, for each Destination in `ja.json` under the same key, kinds of document that may become its Subdivisions when it grows large (ADR 0011). Each value is a list of texts in the same "name: description" form. `temari structure split` offers these as candidates only for a Destination whose name still matches its catalog entry; the user can add candidates of their own.
