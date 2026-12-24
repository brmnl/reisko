---
status: accepted
date: 2026-12-24
---

# Packs are read with positioned reads, not through memory-mapped files

## Context and problem statement

The product requirements document asked for two things that do not fit
together. Its storage section said that packs are read through
memory-mapped files, and its requirements forbid `unsafe` code. Mapping a
file into memory is an `unsafe` operation in Rust, also behind a crate that
wraps it, because another process can change the file while it is mapped.

## Considered options

- Positioned reads: each lookup reads the block it needs from the file.
- One reviewed `unsafe` call that maps the file, in the reader crate only.
- Read whole packs into memory.

## Decision outcome

Chosen option: positioned reads. The rule against `unsafe` code stays
without an exception.

The reader holds the index in memory and reads one block per lookup with a
positioned read. This is safe code and works from many threads at once,
because a positioned read does not move a shared position in the file.
The command `reisko bench --case lookup` measures a lookup. On the machine
of `docs/BENCHMARKS.md` a lookup takes about 25 microseconds with a release
build, against the target of under 1 ms.

### Consequences

- Good: no `unsafe` code anywhere in the workspace, and no dependency for
  mapping files.
- Good: a pack that changes or shrinks while it is read gives an error of
  the reader, not a fault of the process.
- Bad: a lookup costs a system call where a mapped file costs none. This
  matters only for an application that makes far more lookups per second
  than a study tool does.
- The pack format does not depend on this choice. Its blocks are found by
  offset and length, so a later reader could map a pack without a change
  of the format.
