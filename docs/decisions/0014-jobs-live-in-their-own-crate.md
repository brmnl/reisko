---
status: accepted
date: 2026-12-23
---

# The description of a library job lives in its own crate

## Context and problem statement

A pack stores strategies by flop and by the number of a decision node. The
numbers come from the betting tree that the job of the pack describes, and
the manifest of the pack holds that job (records 0010 and 0013). A program
that wants the decision after "check, bet half the pot" must build the same
tree again and walk it.

The type that reads a job and builds its tree was part of the command-line
package `reisko-cli`. The study functions, the position values from a
library and the strategy player all read packs and need that type. A library
should not depend on the command-line package, which brings the argument
parser and the code of every command with it.

## Considered options

- Keep the job in `reisko-cli` and let the libraries depend on its library
  target.
- Move the job into `reisko-store`, next to the manifest.
- Move the job into a crate of its own, `reisko-job`.
- Let every reader parse the settings of the manifest itself.

## Decision outcome

Chosen option: a crate of its own, `reisko-job`.

- The crate holds the job type unchanged: reading and checking a job file,
  writing the job with every default filled in, the ranges, the betting
  tree, the flops and the memory checks.
- `reisko-cli` depends on it and keeps re-exporting the type, so the
  command-line tool and its job files do not change.
- Crates that read packs and need the tree depend on `reisko-job`.

### Consequences

- Good: one place defines what the settings of a manifest mean. A reader
  cannot build a tree that differs from the one the pack was written with.
- Good: libraries do not depend on the command-line package.
- Bad: `reisko-job` depends on `reisko-postflop`, because a job builds the
  subgame of a flop and checks its memory. A crate that only wants to walk
  the tree gets the solver as a dependency too. If that becomes a burden,
  the memory checks can move behind a feature.
- `reisko-store` stays free of the range notation and of the solver. It
  keeps treating the settings as JSON that it does not interpret.
- The option of parsing the settings in every reader was rejected because
  two parsers would drift apart.
