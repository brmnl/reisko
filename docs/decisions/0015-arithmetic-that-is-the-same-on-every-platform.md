---
status: accepted
date: 2026-12-24
---

# Solvers use arithmetic that is the same on every platform

## Context and problem statement

The project promises that the same input and settings give the same output
on any machine. Packs are compared byte for byte, and `verify` solves flops
again and compares the result with what a pack holds.

Addition, subtraction, multiplication, division and the square root of
floating-point numbers are rounded the same way on every platform. Other
functions of the standard library are not: the documentation of `powf`,
`exp` and `ln` says that their precision can differ between platforms and
versions. A solver repeats its update thousands of times, and a difference
in the last bit of one factor grows. In a test on Leduc poker, one bit in
the exponent of the discount changed the strategies by 0.02 after 200
iterations.

The discount factors of Discounted CFR were computed with `powf`.

## Considered options

- Keep `powf` and weaken the promise to "the same output on the same
  platform".
- Compute the powers that the solvers need from multiplications and square
  roots.
- Add a dependency with mathematical functions written in Rust, and use it
  everywhere.

## Decision outcome

Chosen option: the solvers use only operations that are rounded the same way
everywhere, and a function written in Rust where that is not enough.

- The exponents of the named discount schemes are whole numbers of halves:
  1.5, 0, 2 and 1. A power with such an exponent is computed with
  multiplications in a fixed order and one square root.
- An exponent outside this rule still uses `powf`. The documentation of the
  discount says that such a scheme is not covered by the promise.
- New code in a solver, in a value model or in anything that a stored result
  depends on does not call `powf`, `powi`, `exp`, `ln`, the trigonometric
  functions or `mul_add`. If it needs one of them, it uses a function
  written in Rust whose result does not depend on the platform.
- Reports and benchmarks, whose numbers are not stored and not compared,
  are free to use any function.

### Consequences

- Good: the promise holds for the default settings on every platform that
  follows the standard for floating-point numbers.
- Good: no new dependency for the solvers.
- Bad: a solve with the default discount can differ in its last bits from a
  solve made before this decision. Nothing was published before it.
- Bad: the rule is not enforced by a tool. A reviewer has to look for the
  listed functions.
- The equity model for three or more players uses a power with an exponent
  that is found by iteration. It needs a power function written in Rust,
  which is issue 157.
