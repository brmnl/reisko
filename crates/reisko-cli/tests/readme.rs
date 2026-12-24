//! Runs the commands that the readme of the repository shows, in its order,
//! on the example job. The readme cannot go out of date unnoticed this way.
//! Checks also that the readme and the description of the commands keep
//! their structure.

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

/// The description of the commands.
const REFERENCE: &str = include_str!("../../../docs/CLI.md");

/// How the readme writes the command.
const NAME: &str = "target/release/reisko";

/// The commands of the tool that the readme shows.
const COMMANDS: [&str; 15] = [
    "solve", "estimate", "generate", "resume", "split", "merge", "iterate", "verify", "inspect",
    "coverage", "diff", "evaluate", "range", "report", "sample",
];

/// The example iteration that the readme runs, and its path in the
/// repository.
const ITERATION: &str = include_str!("../../../docs/jobs/iteration.json");
const ITERATION_PATH: &str = "docs/jobs/iteration.json";

/// Returns the arguments of every line in a code block of a text that runs
/// the tool. A line that ends with a backslash goes on in the next line.
/// An argument in quotes holds no whitespace in the readme, so the quotes
/// are only removed.
fn command_lines(text: &str) -> Vec<Vec<String>> {
    command_lines_of(text, NAME)
}

/// Like [`command_lines`], for lines that write the tool with another
/// name.
fn command_lines_of(text: &str, tool: &str) -> Vec<Vec<String>> {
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
            None if line.starts_with(tool) => String::new(),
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

/// Returns what is wrong with the structure of a Markdown text, each with
/// its line number: a code block that is not closed, a heading inside a
/// code block or without an empty line around it, and a row of a table
/// that follows a line of text. A merge that takes the lines of two
/// versions in turn leaves such marks.
fn structure_faults(text: &str) -> Vec<String> {
    let lines: Vec<&str> = text.lines().collect();
    let mut faults = Vec::new();
    let mut in_block = false;
    for (index, line) in lines.iter().enumerate() {
        let before = index.checked_sub(1).and_then(|index| lines.get(index));
        let after = lines.get(index + 1);
        let is_text = |line: &&str| !line.trim().is_empty();
        if line.starts_with("```") {
            in_block = !in_block;
        } else if in_block {
            if line.starts_with("## ") || line.starts_with("### ") {
                faults.push(format!("{}: a heading in a code block", index + 1));
            }
        } else if line.starts_with('#') {
            if before.is_some_and(is_text) || after.is_some_and(is_text) {
                faults.push(format!("{}: a heading without empty lines", index + 1));
            }
        } else if line.starts_with('|')
            && before.is_some_and(|line| is_text(line) && !line.starts_with('|'))
        {
            faults.push(format!("{}: a table row after text", index + 1));
        }
    }
    if in_block {
        faults.push("a code block is not closed".to_owned());
    }
    faults
}

#[test]
fn the_faults_of_a_mixed_text_are_found() {
    let text = "# Title\n\n```sh\na\n## Heading\n```\n\ntext\n| row |\n\n## Next\ntext\n\n```\n";
    assert_eq!(
        structure_faults(text),
        [
            "5: a heading in a code block",
            "9: a table row after text",
            "11: a heading without empty lines",
            "a code block is not closed"
        ]
    );
}

#[test]
fn the_readme_and_the_reference_keep_their_structure() {
    assert_eq!(structure_faults(README), Vec::<String>::new());
    assert_eq!(structure_faults(REFERENCE), Vec::<String>::new());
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
    fs::write(directory.join(ITERATION_PATH), ITERATION)?;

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

#[test]
fn the_examples_of_iterate_in_the_reference_run_as_written() -> TestResult {
    let start = REFERENCE
        .find("## `reisko iterate`\n")
        .ok_or("the section of iterate")?;
    let length = REFERENCE[start..]
        .find("\n## `reisko verify`")
        .ok_or("the end of the section")?;
    let section = &REFERENCE[start..start + length];

    // The iteration file that the section shows is the example file.
    let files = section
        .find("### Iteration files\n")
        .ok_or("the part about iteration files")?;
    let shown = section[files..]
        .split("```json\n")
        .nth(1)
        .and_then(|rest| rest.split("```").next())
        .ok_or("an iteration file")?;
    let shown: serde_json::Value = serde_json::from_str(shown)?;
    assert_eq!(shown, serde_json::from_str::<serde_json::Value>(ITERATION)?);

    // Every command of the section, in its order, on that file.
    let directory = directory("reference-iterate")?;
    let file = directory.join(ITERATION_PATH);
    fs::create_dir_all(file.parent().ok_or("the example has no directory")?)?;
    fs::write(&file, ITERATION)?;
    let mut seen = Vec::new();
    for line in command_lines_of(section, "reisko ") {
        let output = Command::new(REISKO)
            .args(&line)
            .current_dir(&directory)
            .output()?;
        assert_eq!(
            output.status.code(),
            Some(0),
            "{line:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        seen.push(line[0].clone());
    }
    assert_eq!(
        seen,
        [
            "iterate", "iterate", "split", "generate", "generate", "merge", "iterate"
        ]
    );
    // The run with the merged pack gives the last round of the plain run.
    assert_eq!(
        fs::read(directory.join("spread/round-002.json"))?,
        fs::read(directory.join("iteration/round-002.json"))?
    );
    fs::remove_dir_all(&directory)?;
    Ok(())
}
