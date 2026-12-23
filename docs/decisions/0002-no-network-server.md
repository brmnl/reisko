---
status: accepted
date: 2026-12-23
---

# The project ships a library and a CLI, not a network server

## Context and problem statement

Applications need to look up stored strategies and to run small solves. The
project has to choose how applications connect to it.

## Considered options

- A network server with an API that applications call.
- A Rust library plus command-line tools that applications use directly.

## Decision outcome

The project is a Rust library plus command-line tools. Applications use the
crates as ordinary dependencies pinned to a release, keep packs in a data
folder, and run live solves in their own worker process with time and memory
limits. There is no network server.

### Consequences

- Good: no network code, no authentication and no network dependencies in the
  project, which keeps the attack surface small.
- Good: applications control scheduling, limits and deployment themselves.
- Bad: applications written in other languages cannot use the library
  directly.
- A server can be added later as a separate crate without changing the
  library.
