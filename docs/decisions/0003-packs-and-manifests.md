---
status: accepted
date: 2026-12-23
---

# Strategy data is stored in immutable packs with manifests

## Context and problem statement

A strategy library covers many situations and takes days to weeks of core time
to generate. Results computed from stored data must stay reproducible, and
adding a situation must not require regenerating the others.

## Considered options

- One large file or database per library that is updated in place.
- One immutable pack per situation, each with its own manifest.

## Decision outcome

Data is organized in packs. A pack holds one situation, is immutable and
carries a manifest. A library is a set of packs plus an index. A new run of a
situation is a new pack version.

The manifest records the format version, the solver version, all settings, the
reached exploitability per flop, the generation date, content hashes, and the
license and origin of the data.

### Consequences

- Good: new situations are added as new packs next to existing ones.
- Good: every result can be traced to the settings and the solver version that
  produced it, and older results stay reproducible.
- Good: packs can be verified, split across machines and merged.
- Bad: several versions of a pack take more storage until old ones are
  removed.
- Bad: readers must support every published format version.
