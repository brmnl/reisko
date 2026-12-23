---
status: proposed
date: 2026-12-23
---

# The command-line tool reads and writes JSON with a schema number

## Context and problem statement

The command `reisko` writes results that other programs read, and it reads
job files that people write. A job file describes what a library job solves:
one situation with its ranges, pot, stack, rake and betting tree, the flops,
the target and the limits. Its settings end up in the manifest of a pack,
which is JSON (record 0010).

Both formats will change as the tool grows. A reader of a result must know
which shape it has, and an old job file must not silently mean something new.
This record fixes the format of both and the rule for changing them.

## Considered options

- The format of a job file: JSON, or TOML.
- Fields that a job file does not know: ignored, or an error.
- The values that a job leaves out: filled in when the job runs, or written
  out so that they can be recorded.
- The version of a format: none, one number that rises with every change,
  or one number that rises only when a reader of the old shape would be
  wrong.

## Decision outcome

**Results and job files are JSON.** TOML is nicer to write by hand, because
it has comments. It would add a second format next to the manifest and the
results, and about five packages for its parser. A job file gets an optional
field `description` for the text that a comment would hold. With one format,
the job with every default filled in is itself a job file, and it is what
the manifest of a pack records as its settings.

**Every document starts with the field `schema`.** It is 1 for the results
and for the job files of this record. The two count on their own.

**The compatibility rule.** The number of a format rises when a field is
removed or renamed, or when its meaning or its default changes. A field can
be added to a result without a new number, so a reader of results ignores
fields that it does not know. A field can be added to job files without a
new number if its default keeps the meaning of every existing job file.

**A job file is strict.** An unknown field is an error, so a field with a
typing mistake is not ignored. A job file with another `schema` than the tool
reads is rejected. A job is checked in full before anything runs, and a
message names the field that is wrong.

**The full job can be written out.** `Job::to_json` writes the job with
every default filled in. This text is a valid job file and parses to the same
job. The defaults of the betting tree and of the solver are taken from
`reisko-tree` and `reisko-postflop` when a job is read, and a test pins the
full form of a minimal job. A change of a default therefore fails a test,
and it needs a new `schema` number.

**One job is one situation and one pack.** A flop can be written with any
suits. The job holds its canonical form, as the key of a pack does, and two
flops that are the same after a renaming of suits are an error. The ranges
of a job must treat all suits alike, because a pack stores one solution for
all flops that differ only by a renaming of suits.

**A result writes fields in a fixed order and never leaves one out.** A
field without a value is `null`. Numbers with a fraction are written with
the shortest decimal form that reads back to the same 64-bit float. Results
that do not depend on a clock are the same bytes on every run.

The formats are described in [docs/CLI.md](../CLI.md). The job types live in
the library target of the crate `reisko-cli`, without I/O, so that the parser
has a fuzz target.

### Consequences

- Good: one parser and one format for results, job files and the settings
  of a manifest.
- Good: a pack records the full job that made it, and that record can be
  run again as a job file.
- Good: a reader can tell from one number whether it understands a result.
- Bad: a job file has no comments. The field `description` holds one text
  for the whole job.
- Bad: a memory limit is a number of bytes in a job file, without a unit,
  so that the full job needs no second way to write it.
- Bad: a job cannot give single hands different weights by suit. Such a spot
  is solved with `reisko solve postflop`, which has no such rule.
