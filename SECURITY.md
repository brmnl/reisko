# Security policy

## Supported versions

The project is pre-release. Until the first release, security fixes are made on
the `main` branch only. After that, the latest released version receives
security fixes.

| Version | Supported |
|---|---|
| `main` | Yes |
| Latest release | Yes, once a release exists |
| Older releases | No |

## Reporting a vulnerability

Report vulnerabilities privately through GitHub private vulnerability
reporting: open the
[Security tab](https://github.com/brmnl/reisko/security/advisories/new) of the
repository and choose "Report a vulnerability".

Do not open a public issue, pull request or discussion for a vulnerability.

Include, as far as you can:

- the affected crate, version or commit;
- a description of the problem and its impact;
- steps or input that reproduce it.

## What to expect

- An acknowledgment within 7 days.
- An assessment and, if the report is accepted, a plan for the fix within
  30 days.
- Credit in the advisory and the changelog, unless you prefer to stay
  anonymous.

## Scope

Reports of interest include memory or time exhaustion from crafted input (range
notation, job files, packs), incorrect handling of untrusted files, and
vulnerable dependencies.

Use of the solver against the rules of a poker site is not a vulnerability in
this project.
