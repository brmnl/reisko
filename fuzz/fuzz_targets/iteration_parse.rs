//! Fuzz target for the parser of iteration files.
//!
//! Any text must give an iteration or an error, never a panic. An iteration
//! that is accepted must be written as an iteration file that parses to the
//! same iteration and is written the same way again.

#![no_main]

use libfuzzer_sys::fuzz_target;
use reisko_cli::Iteration;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let Ok(iteration) = Iteration::parse(text) else {
        return;
    };
    let full = iteration.to_json();
    let again = Iteration::parse(&full).expect("a written iteration can be parsed");
    assert_eq!(again, iteration);
    assert_eq!(again.to_json(), full);
});
