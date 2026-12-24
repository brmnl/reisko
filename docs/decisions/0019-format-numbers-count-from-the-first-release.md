---
status: accepted
date: 2026-12-24
---

# The numbers of the formats count from the first release

## Context and problem statement

Record 0013 gives job files and results a field `schema`, and a rule: the
number of a format rises when a field is removed or renamed, or when its
meaning or its default changes. Record 0010 gives packs a format version in
the same spirit.

No version of the project has been released. Every job file, result and
pack of format 1 so far was written from the source tree, by its tests, its
examples and its documentation. The formats still change while the first
release is prepared. The job file lost its field `solve.threads`, because
the number of threads belongs to the machine that solves a job and not to
the job. By the letter of record 0013 this needs the number 2 for job
files.

The question is whether a change before the first release raises the number
of a format.

## Considered options

- Apply the rule of record 0013 now, and raise the number with every change.
- Let a format change under its number 1 until the first release, and apply
  the rule from that release on.

## Decision outcome

Chosen option: the rule applies from the first release on.

The rule protects a file that someone holds: an old file must not silently
mean something new. Before the first release no such file exists outside
the repository. A higher number would only make every example and every
test file of the repository refuse, and the first release would start at a
number that says nothing to its users.

- Until the first release, a format can change under its number 1. This
  holds for job files, for results and for packs.
- Each such change is named, in the pull request that makes it or in the
  section of the first release in the changelog.
- From the first release on, the rule of record 0013 holds as it is
  written, and so does the rule for the format version of a pack.
- A change before the first release is still made so that an old file is
  refused with a message that says what is wrong, where that is possible
  without extra code. It is never read as something else.

The changes that this record covers so far:

- The field `solve.threads` of a job file is removed. A job file with the
  field is refused with the message for an unknown field, which names the
  field. A file without it means what it meant before, because no command
  read the field. A pack whose manifest holds a job with the field is
  refused by the commands that read the job of a pack, with the same
  message.
- Pack format version 1 got limits on the lengths that a file can state.
  Record 0016 describes them. It was a change of the same kind, made under
  the version 1 for the same reason.

### Consequences

- Good: the first release starts every format at the number 1, and the
  numbers count what its users have seen.
- Good: the examples, the test files and the documentation keep their
  number while the formats settle.
- Bad: a file or a pack that was written from the source tree before a
  change can be refused after it, with the number 1 on both sides. The
  message has to say what is wrong, because the number does not.
- Bad: the list of such changes has to be kept by hand until the first
  release.
