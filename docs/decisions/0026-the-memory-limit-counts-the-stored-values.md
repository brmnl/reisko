---
status: accepted
date: 2026-12-26
---

# The memory limit of a solve counts its stored values

## Context and problem statement

The memory limit of a postflop solve is compared with
`Subgame::memory_bytes`: the regret and the part of the average strategy of
every action, hand and board of every decision. The documentation said that
the working memory on top is small in comparison.

Since the threads of a solve take the branches from a queue, the values
below every first dealt card are kept for all lines of the starting street
at once. For the turn of the reference game the process holds 10.5 to
13.8 MiB on top of 39.9 MiB of stored values. For the flop without raises
it holds 38.0 to 40.8 MiB on top of 1,428.7 MiB. A process that solves the
river holds about 6 MiB on top of 0.2 MiB. The benchmarks page has the
runs.

The question is whether the limit should count this memory, or whether the
documentation should state it.

## Considered options

- Count the working memory in the limit.
- Keep the limit as it is and state the size of what comes on top wherever
  the limit is documented.

## Decision outcome

Chosen option: the limit counts the stored values, and the documentation
states what a solve holds on top of them, with measured sizes.

- **The working memory depends on the number of threads.** Every thread has
  a stack. A job has no number of threads, because that number belongs to
  the machine that solves it, and the limit of a job is checked when the
  job is read. A limit that counted the working memory would accept a job
  on one machine and refuse it on another.
- **The largest part for a flop is not working memory.** The process with
  the flop set up holds 36.1 MiB before a solver and its limit exist. The
  subgame prepares the showdowns of every set of five board cards then.
- **Counting it would change which solves pass.** A limit of exactly the
  stored bytes passes today, and the tests and the documentation say so.
  The number that the results state as `memory_bytes`, the upper bound of a
  job and the messages of a refused solve would all mean something else.
- **The size can be stated.** It is measured with `reisko bench`, which
  reports the peak of the process.

### Consequences

- Good: the same job and limit are accepted on every machine and with every
  number of threads, and no existing solve passes or fails its limit in
  another way.
- Good: every place that documents the limit says what it counts.
- Bad: the limit does not bound the memory of the process. A caller with a
  budget for the whole process has to leave room above the limit, more with
  more threads, and for a small subgame the room is larger than the stored
  values.
- Bad: the PRD asks that a solve refuses to exceed a configured limit, and
  that a live solve has a strict memory budget. This holds for the stored
  values only. A limit for the whole process would need a bound of the
  working memory that is computed before a solve, for a given number of
  threads.
