---
status: accepted
date: 2026-12-24
---

# Pack format version 1 has limits that bound what a reader allocates

## Context and problem statement

Record 0010 defines the pack format. A header states the lengths of the
index and of the manifest, and an index entry states the length of its
block. A reader has to hold these parts in memory before it can check them.

A review found that a file of a few bytes can state any length. A file with
a valid header and no content made the reader allocate what the header
claimed, and the process ended when the memory ran out. The reader also
answered from a block that did not list the hands of a flop, and a manifest
could hold text of any length, which tools print.

## Considered options

- Leave the format as it is and let every reader defend itself.
- Add limits to format version 1 that every pack written so far meets.
- Make a format version 2 with the limits.

## Decision outcome

Chosen option: limits in format version 1. Every pack that was written meets
them, so no pack becomes unreadable, and nothing was published without them.

- A block has at most 1 MiB. The largest block of the kinds of this project,
  1,176 hands with 255 numbers of 16 bits each, has about 600,000 bytes.
- The manifest has at most 4 MiB. It holds a job of at most 1 MiB and a few
  numbers per flop. Reading its JSON text can need several times that
  memory, because a short number takes more memory than its text.
- The index has no limit on its length, because a large library has a large
  index. A reader checks the entries in the order of the file and gives up
  at the first one that breaks a rule. A file that only claims a large
  index is then refused after its first entries.
- A block of frequencies or of values lists the 1,176 hands of its flop. A
  reader does not answer from a block that lists another number.
- The date of the manifest is a date of the calendar.
- The settings of the manifest have no key twice, at any depth. A JSON
  parser alone keeps one of two equal keys, and another parser may keep the
  other.
- The solver version, the license and the two texts of the origin have at
  most 1,000 characters each and no control characters.

Writers refuse to write what a reader would refuse to read.

### Consequences

- Good: a reader allocates at most a fixed amount for a block and for the
  text of the manifest, whatever a file states, and the memory for an index
  grows only with entries that passed their checks.
- Good: tools can print the texts of a manifest as they are.
- Bad: a damaged index can be refused with the error of the rule that an
  entry breaks, not with the error of the checksum, because the entries are
  checked before the checksum of the whole index is known.
- Bad: a block of a private kind above 1 MiB cannot be stored. Such a kind
  has to split its data.
- A later format version can raise the limits.
