//! Runs the commands that the readme of the repository shows, in its order,
//! on the example job. The readme cannot go out of date unnoticed this way.

mod common;

use std::fs;
use std::process::Command;

use common::{REISKO, TestResult, directory};

/// The readme of the repository.
const README: &str = include_str!("../../../README.md");

/// The example job that the commands of the readme use, and its path in the
/// repository.
const EXAMPLE: &str = include_str!("../../../docs/jobs/example.json");
const EXAMPLE_PATH: &str = "docs/jobs/example.json";

/// How the readme writes the command.
const NAME: &str = "target/release/reisko";

/// The commands of the tool that the readme shows.
const COMMANDS: [&str; 14] = [
    "solve", "estimate", "generate", "resume", "split", "merge", "verify", "inspect", "coverage",
    "diff", "evaluate", "range", "report", "sample",
];

/// Returns the arguments of every line in a code block of a text that runs
/// the tool. A line that ends with a backslash goes on in the next line.
/// An argument in quotes holds no whitespace in the readme, so the quotes
/// are only removed.
fn command_lines(text: &str) -> Vec<Vec<String>> {
    let mut lines = Vec::new();
    let mut in_block = false;
    let mut open: Option<String> = None;
    for line in text.lines() {
        if line.starts_with("```") {
            in_block = !in_block;
            open = None;
            continue;
        }
        if !in_block {
            continue;
        }
        let mut joined = match open.take() {
            Some(start) => start,
            None if line.starts_with(NAME) => String::new(),
            None => continue,
        };
        if let Some(part) = line.strip_suffix('\\') {
            joined.push_str(part);
            open = Some(joined);
            continue;
        }
        joined.push_str(line);
        lines.push(
            joined
                .split_whitespace()
                .skip(1)
                .map(|argument| argument.trim_matches('"').to_owned())
                .collect(),
        );
    }
    lines
}

#[test]
fn a_line_is_read_with_its_continuation_and_without_quotes() {
    let text = "target/release/reisko not in a block\n```sh\n# A comment.\ncargo build\n\
                target/release/reisko solve --oop \"KK,AQ\" \\\n    --pot 100\n\
                target/release/reisko verify a.pack\n```\n";
    assert_eq!(
        command_lines(text),
        [
            vec!["solve", "--oop", "KK,AQ", "--pot", "100"],
            vec!["verify", "a.pack"]
        ]
    );
}

#[test]
fn the_commands_of_the_readme_run_on_the_example_job() -> TestResult {
    let directory = directory("readme")?;
    let job = directory.join(EXAMPLE_PATH);
    fs::create_dir_all(job.parent().ok_or("the example has no directory")?)?;
    fs::write(&job, EXAMPLE)?;

    let lines = command_lines(README);
    let mut seen = Vec::new();
    let mut pack = None;
    for line in &lines {
        let command = line.first().ok_or("a line without a command")?.as_str();
        seen.push(command);
        if command == "resume" {
            // The readme says that this line is for a run that was stopped.
            // The run above it has finished, and its work directory is gone.
            let work = pack.map(|pack: &String| format!("{pack}.work"));
            assert_eq!(line.get(1), work.as_ref(), "{line:?}");
            continue;
        }
        if command == "generate" && pack.is_none() {
            pack = line.last();
        }
        let output = Command::new(REISKO)
            .args(line)
            .current_dir(&directory)
            .output()?;
        assert_eq!(
            output.status.code(),
            Some(0),
            "{line:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(!output.stdout.is_empty(), "{line:?}");
    }
    for command in COMMANDS {
        assert!(
            seen.contains(&command),
            "the readme does not show {command}"
        );
    }
    fs::remove_dir_all(&directory)?;
    Ok(())
}
