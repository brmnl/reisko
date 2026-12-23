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

Reports are handled on a best-effort basis. There is no guaranteed response
time and no commitment to a fix or to a schedule.

Reporters may be credited in the advisory if they wish.

## No bounties or payments

This project does not run or take part in any bug bounty or reward program.
Reports are voluntary. No payment, reward, reimbursement or other compensation
is offered or owed for any report, under any circumstances. Submitting a report
creates no obligation for the project or its maintainers.

## Scope

Reports of interest include memory or time exhaustion from crafted input (range
notation, job files, packs), incorrect handling of untrusted files, and
vulnerable dependencies.

Use of the solver against the rules of a poker site is not a vulnerability in
this project.
