//! Fuzz target for the parser of job files.
//!
//! Any text must give a job or an error, never a panic. The message of an
//! error must have no control character, whatever it quotes of the text. A
//! job that is accepted must be written as a job file that parses to the
//! same job and is written the same way again.

#![no_main]

use libfuzzer_sys::fuzz_target;
use reisko_cli::Job;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let job = match Job::parse(text) {
        Ok(job) => job,
        Err(error) => {
            let message = error.to_string();
            assert!(!message.chars().any(char::is_control), "{message:?}");
            return;
        }
    };
    let full = job.to_json();
    let again = Job::parse(&full).expect("a written job can be parsed");
    assert_eq!(again, job);
    assert_eq!(again.to_json(), full);
});
