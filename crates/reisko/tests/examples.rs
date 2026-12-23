//! Runs the examples of the crate, so that they keep working.
//!
//! Each example is a module of this test, and its test calls the `main`
//! function that the example program runs. The function is `pub(crate)` so
//! that the test can call it.

#[path = "../examples/pack.rs"]
mod pack;
#[path = "../examples/preflop.rs"]
mod preflop;
#[path = "../examples/push_fold.rs"]
mod push_fold;
#[path = "../examples/river.rs"]
mod river;

type TestResult = Result<(), Box<dyn std::error::Error>>;

#[test]
fn the_push_fold_example_runs() -> TestResult {
    push_fold::main()
}

#[test]
fn the_river_example_runs() -> TestResult {
    river::main()
}

#[test]
fn the_preflop_example_runs() -> TestResult {
    preflop::main()
}

#[test]
fn the_pack_example_runs() -> TestResult {
    pack::main()
}
