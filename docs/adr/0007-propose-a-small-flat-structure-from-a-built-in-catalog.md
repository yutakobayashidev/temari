# Propose a small, flat Structure from a built-in catalog

## Status

Accepted. Supersedes the drafting part of ADR 0006.

## Context

ADR 0006 had a generative model draft the Structure Proposal. Temari's appeal is that a typed-decision model such as Jev decides cheaply, so depending on a generative model for every Workspace undercuts it. Jev cannot invent Destinations, but it can choose among listed ones. Sparkle uses fixed Destinations only as a fallback: extension-based `Others/*` folders in 1.7.2c41.

The literature in `docs/surveyor/topics/categorization-granularity/overview.md` points the same way on granularity. Rosch et al. found that a basic level of categorization gives the most information for the least effort, and that finer splits add little. Larson and Czerwinski, and Bergman et al., found that each extra level of depth costs more retrieval time than broader folders. Bergman et al.'s model puts one level at about 21 items. Barreau and Nardi, and Boardman and Sasse, found elaborate schemes abandoned and fine folders flattened. Bergman et al. (2013) found that people keep each item in one place and rarely use multiple classification.

In the Jev experiment, letting Jev choose from a 42-entry catalog produced 17 Destinations with three or more Items each. That Structure made more unsafe moves than a hand-written Structure of 10 coarse Destinations.

## Decision

Temari ships a built-in catalog of coarse, general Destinations, each with a name and description written at the basic level, such as receipts, photos, or source code. To propose a Structure, Temari asks Jev which catalog entry each representative Item belongs to, and proposes only the entries that enough Items clearly fit. The user renames, rewrites, removes, or adds Destinations before accepting the proposal. No generative model is involved.

Destinations sit in one flat level directly under the Library, with no nesting. Each Item goes to exactly one Destination. The proposal starts small, about ten Destinations or fewer, and grows only where Held Items accumulate. When a Destination grows well beyond about 21 Items, Temari may suggest splitting it into sibling Destinations, but it never splits on its own.

Classification against the accepted Structure stays as ADR 0006 decided: a choice plus a separate scope question per Item, with stricter thresholds for automatic Runs.

## Consequences

Setting up a Workspace costs only Jev requests. Proposals are as good as the catalog, so writing and maintaining catalog descriptions becomes part of Temari's own work, and Destinations the catalog lacks must come from the user. Flat, coarse Destinations keep paths short and Items in places users can remember, at the cost of large Destinations in big Workspaces until the user accepts a split.

## Considered Options

- Draft the Structure with a generative model, as ADR 0006 decided and Sparkle does. Rejected because it adds a costly dependency for a step a catalog and Jev can cover.
- Have the user write every Destination. Rejected because description quality drives accuracy and a blank page produces weak descriptions.
- Use a fine catalog and propose every entry with Items. Rejected because the 17-entry Structure made more unsafe moves than 10 coarse Destinations, and the literature finds fine schemes abandoned.
- Nest Destinations in a hierarchy. Rejected because each level costs retrieval time, and people's collections are already broad and shallow at the top.
- Allow an Item in several Destinations, like tags. Rejected because people rarely use multiple classification and retrieve tagged items more slowly.
