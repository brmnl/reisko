---
status: proposed
date: 2026-12-26
---

# A fixed check interval is a setting of the job, written only if it is set

## Context and problem statement

A solve of the postflop solver checks its exploitability at predicted
checks by default (record 0023). The library also has a fixed interval,
`SolveOptions::with_check_interval`, and the commands could not ask for it.
The predicted checks have no bound for a solve whose exploitability is at
most the target at one multiple of 10 iterations and above it again at the
next. A check every 10 iterations ends such a solve there.

The two schedules can end a solve at different iterations. The strategy,
the values and the exploitability of a result differ then. So a result has
to say which schedule it had, and a pack of a job with one schedule must not
pass for a pack of the same job with the other.

Record 0013 fixes the rules of the formats: a result never leaves a field
out, and the full form of a job has every default filled in. The manifest
of a pack holds the full job, and tests pin the full form of a job and the
bytes of packs.

## Considered options

- An option of `solve postflop` only, with nothing in a job file.
- A field `solve.check_interval` of a job file that the full job always
  writes, with `null` for the predicted checks.
- The same field, written by the full job only if the job sets it.
- A field in the report of a pack as well.

## Decision outcome

Chosen option: `--check-interval <COUNT>` for `solve postflop`, and a field
`solve.check_interval` of a job file that the full job writes only if it is
set.

- **The result of `solve postflop`** has the field
  `settings.check_interval`: the count, or `null` for the predicted checks.
  It is always written, as record 0013 asks. A field is added, so the
  `schema` of the results stays 1.
- **A job file** has the field `solve.check_interval`: a whole number of at
  least 1, or `null` or no field for the predicted checks. The default
  keeps the meaning of every existing job file, so the `schema` of job
  files stays 1. The reader stays strict: 0, a number with a fraction, a
  text and a field of another name are refused.
- **The full job writes the field only if the job sets an interval.** This
  is an exception to the rule that the full job has every default filled
  in. With `null` written out, the full form of every job would change, and
  with it the manifest and the bytes of every pack, the checksum of the job
  in every part of a work directory and every pinned digest. With the
  exception, a job with predicted checks has the full form that it had
  before the field existed.
- **A pack states its schedule through its job.** The manifest holds the
  full job. A work directory holds it too, and every part records a
  checksum of it, so `resume` cannot mix parts of two schedules. `merge`
  compares the job of every part with the job that was given, field by
  field. `verify` solves a flop again with the schedule of the manifest.
- **The report of a pack does not change.** It states the target and the
  iteration limit of its job to be told from the report of another job. A
  new field would be missing in every report that exists, and the manifest
  already states the schedule.
- **The other commands have no option.** `generate`, `resume`, `estimate`,
  `split`, `merge`, `verify` and `iterate` take the schedule from the job.
  `evaluate` and `bench` have no option for it.
- **The revision of the results stays.** The solver computes what it
  computed. Only a solve that asks for an interval is checked elsewhere.

### Consequences

- Good: every pack and every result that exists stays what it was, bit for
  bit, and a pack of a job with a fixed interval says so.
- Good: a version of the tool from before the field reads the packs of jobs
  with predicted checks. It refuses a job file and a pack with a fixed
  interval and names the field.
- Bad: the full job is no longer the job with every field. A reader of a
  manifest has to know that a missing `solve.check_interval` means
  predicted checks.
- Bad: the report of a pack does not name the schedule. A reader of a
  report alone cannot tell it.
