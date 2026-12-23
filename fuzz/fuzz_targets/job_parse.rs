//! Fuzz target for the parser of job files.
//!
//! Any text must give a job or an error, never a panic. A job that is
//! accepted must be written as a job file that parses to the same job and
//! is written the same way again.

#![no_main]

use libfuzzer_sys::fuzz_target;
use reisko_cli::Job;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let Ok(job) = Job::parse(text) else {
        return;
    };
    let full = job.to_json();
    let again = Job::parse(&full).expect("a written job can be parsed");
    assert_eq!(again, job);
    assert_eq!(again.to_json(), full);
});
