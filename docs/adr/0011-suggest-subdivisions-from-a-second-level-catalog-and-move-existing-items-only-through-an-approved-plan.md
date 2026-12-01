# Suggest Subdivisions from a second-level catalog and move existing Items only through an approved Plan

## Status

Accepted

## Context

ADR 0007 allows one level of Subdivisions inside a Destination and lets Temari suggest them when a Destination holds more than about 20 to 30 Items, by kind of document or by project, named or accepted by the user and never applied on Temari's own. It leaves open how Subdivisions are represented, where candidates come from without a generative model, when the suggestion appears, and how Items already in the Destination and new Items reach a Subdivision.

Sparkle 1.7.2c41 proposes themes and subfolders together at the start, and editing them later neither moves folders nor suggests reorganizing. Temari starts with one level and subdivides only where Items accumulate, so finding by location keeps working (ADR 0007).

## Decision

A Destination may carry Subdivisions, each with a name and a description. A Subdivision cannot have Subdivisions, so the Structure type itself limits the Library to two levels. Subdivision names follow the Destination name rules and are unique within their Destination. A Subdivision lives at `Temari Library/<Destination>/<Subdivision>/`.

When more than 25 Items sit directly in a Destination, `temari status` and the end of `temari run` show a one-line suggestion. `temari structure split <Destination>` proposes Subdivisions the same way ADR 0007 proposes Destinations: each built-in Destination has a second-level catalog of kinds of document, for example invoices, receipts, and contracts under paperwork, and the user may add names and descriptions of their own. Jev judges which candidate each Item directly in the Destination fits, and only candidates that at least five Items clearly fit are proposed. The user edits and accepts the proposal as TOML, as with the Structure.

Accepting Subdivisions creates a Plan that moves Items directly in the Destination into them. The Plan is approved Move Group by Move Group like any manual Run, and its moves are recorded and undoable like other moves. Items that fit no Subdivision stay directly in the Destination. Automatic Runs never move Items that are already in the Library.

In a Workspace that allows Content Reading (ADR 0010), both the proposal and the Plan judge again, with the same short excerpt as a manual Run, each file directly in the Destination whose name settles no Subdivision and whose identity has no Exclusion. Both check the Destination before extracting contents and refuse to read from a replacement of a remembered folder or through a symbolic link in the Library or Destination path. Moves settled by an excerpt are marked and counted in the Plan like those of a manual Run. In a Workspace that does not allow Content Reading, only names are used.

From then on, an Item classified to the Destination is classified again among its Subdivisions, with the same choice and scope questions and thresholds. If that second judgement does not clear the thresholds, the Item goes directly into the Destination instead of being held, because its Destination is already settled.

## Consequences

The Library never grows past two levels, and its layout changes only when the user approves a Plan. Large Destinations are split by the same catalog-and-Jev method as the first proposal, without a generative model. A Destination whose Items share no catalog kind gets no suggestion beyond the user's own names. Projects as Subdivisions depend on the user naming them. Items classified to a subdivided Destination cost one more Jev request.

## Considered Options

- Propose Subdivisions with the first Structure, as Sparkle 1.7.2c41 does. Rejected because ADR 0007 starts with one level and subdivides only where Items accumulate.
- Generate Subdivision names from Item names with a generative model. Rejected for the same reasons ADR 0007 rejected generated Destinations.
- Group by shared name tokens to find projects. Rejected for now because a shared token does not by itself give the group a name or a description; users can name projects themselves.
- Hold Items whose Subdivision is unsettled. Rejected because the Destination is settled and holding would leave them loose in the Workspace.
