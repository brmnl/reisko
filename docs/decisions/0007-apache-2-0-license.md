---
status: accepted
date: 2026-12-23
---

# The project is licensed under Apache-2.0

## Context and problem statement

The project needs a license that lets applications embed the library,
including closed and commercial ones. The product requirements document listed
the choice as open.

## Considered options

- MIT
- Apache-2.0
- MIT OR Apache-2.0 (dual licensing, common for Rust crates)

## Decision outcome

The project is licensed under Apache-2.0 only.

Apache-2.0 includes an explicit patent grant from contributors to users and
states that contributions are made under the same license. A single license
keeps the terms simple.

### Consequences

- Good: users receive a patent license for contributed code.
- Good: contributions are licensed under Apache-2.0 without a separate
  agreement.
- Bad: projects under GPL version 2 only cannot include the code.
- Bad: users must keep the notices and mark the files they change.
- Code from crates licensed under MIT OR Apache-2.0 can be used. Those crates
  cannot take code from this project under MIT.
