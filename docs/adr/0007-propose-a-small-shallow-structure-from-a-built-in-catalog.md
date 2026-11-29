# Propose a small, shallow Structure from a built-in catalog

## Status

Accepted. Supersedes the drafting part of ADR 0006.

## Context

ADR 0006 had a generative model draft the Structure Proposal. Temari's appeal is that a typed-decision model such as Jev decides cheaply, so depending on a generative model for every Workspace undercuts it. Jev cannot invent Destinations, but it can choose among listed ones. Sparkle uses fixed Destinations only as a fallback: extension-based `Others/*` folders in 1.7.2c41.

The literature in `docs/surveyor/topics/categorization-granularity/overview.md` points the same way on granularity. Rosch et al. found that a basic level of categorization gives the most information for the least effort, and that finer splits add little. Larson and Czerwinski, and Bergman et al., found that each extra level of depth costs more retrieval time than broader folders. Bergman et al.'s model puts one level at about 21 items. Barreau and Nardi, and Boardman and Sasse, found elaborate schemes abandoned and fine folders flattened. Bergman et al. (2013) found that people keep each item in one place and rarely use multiple classification.

In the Jev experiment, letting Jev choose from a 42-entry catalog produced 17 Destinations with three or more Items each. That Structure made more unsafe moves than a hand-written Structure of 10 coarse Destinations.

## Decision

Temari ships a built-in catalog of coarse, general Destinations, each with a name and description written at the basic level, such as receipts, photos, or source code. To propose a Structure, Temari asks Jev which catalog entry each representative Item belongs to, and proposes only the entries that enough Items clearly fit. The user renames, rewrites, removes, or adds Destinations before accepting the proposal. No generative model is involved.

The Library holds at most two levels: Destinations directly under it, and optionally one level of subdivisions inside a Destination. This follows Larson and Czerwinski, where both two-level structures beat the three-level one, and Bergman et al., where each level costs as much as about 21 extra items.

The top level stays within about 16 Destinations, the breadth that performed best in Larson and Czerwinski's study and close to the 15 to 18 top-level folders Dinneen et al. observed. A proposal contains only the catalog entries that enough Items clearly fit. New Destinations are added only where Held Items accumulate.

Each Item goes to exactly one Destination, following Bergman et al. (2013). When a Destination holds more than about 20 to 30 Items, Temari may suggest subdividing it. The lower figure is Bergman et al.'s trade-off point, and the upper is the bottom-level breadth in Larson and Czerwinski's best structure. Subdivisions are by kind of document or by project, the folder types Boardman and Sasse found most common, and are named or accepted by the user. Temari never subdivides or restructures on its own, because location-based finding depends on a stable layout (Barreau and Nardi; Boardman and Sasse).

Classification against the accepted Structure stays as ADR 0006 decided: a choice plus a separate scope question per Item, with stricter thresholds for automatic Runs.

## Consequences

Setting up a Workspace costs only Jev requests. Proposals are as good as the catalog, so writing and maintaining catalog descriptions becomes part of Temari's own work, and Destinations the catalog lacks must come from the user. Few, coarse Destinations keep paths short and Items in places users can remember. Large Destinations stay large until the user accepts a subdivision. The figures are starting values, not optima. Bergman et al.'s 21-item trade-off is a ratio of regression coefficients, and the model explains 22 percent of retrieval time. Larson and Czerwinski studied web menus rather than personal files. Neither study measured classification by a model. Sparkle 1.6.9's prompt caps proposals at ten broad folders, and 1.7.2c41 uses themes with subfolders, so Temari's limits are close to Sparkle's in practice but are grounded in the literature rather than in a prompt.

## Considered Options

- Draft the Structure with a generative model, as ADR 0006 decided and Sparkle does. Rejected because it adds a costly dependency for a step a catalog and Jev can cover.
- Have the user write every Destination. Rejected because description quality drives accuracy and a blank page produces weak descriptions.
- Use a fine catalog and propose every entry with Items. Rejected because the 17-entry Structure made more unsafe moves than 10 coarse Destinations, and the literature finds fine schemes abandoned.
- Nest Destinations freely. Rejected because each level costs retrieval time, and three levels performed worse than two in Larson and Czerwinski's study.
- Keep Destinations strictly flat and split large ones into siblings. Rejected because a Workspace receiving thousands of files would need dozens of top-level Destinations, far beyond the 15 to 18 top-level folders Dinneen et al. observed.
- Allow an Item in several Destinations, like tags. Rejected because people rarely use multiple classification and retrieve tagged items more slowly.
