//! Shared helpers for the integration tests. They run the built command.

// Each test file compiles this module separately and uses only a part of it.
#![allow(dead_code)]

use std::fmt;
use std::process::Command;

use serde_json::Value;

/// The result of a test or a helper that can fail in several ways.
pub(crate) type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

/// The path of the built command.
pub(crate) const REISKO: &str = env!("CARGO_BIN_EXE_reisko");

/// What a run of the command left behind.
pub(crate) struct Run {
    /// The exit status, or `None` if a signal ended the command.
    pub(crate) status: Option<i32>,
    /// Everything written to standard output.
    pub(crate) stdout: String,
    /// Everything written to standard error.
    pub(crate) stderr: String,
}

/// Shows the start of standard output only. A result can be long.
impl fmt::Debug for Run {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let start: String = self.stdout.chars().take(200).collect();
        f.debug_struct("Run")
            .field("status", &self.status)
            .field("stdout", &start)
            .field("stderr", &self.stderr)
            .finish()
    }
}

impl Run {
    /// Parses standard output as JSON after checking that the command
    /// succeeded and wrote nothing to standard error.
    pub(crate) fn json(&self) -> TestResult<Value> {
        if self.status != Some(0) || !self.stderr.is_empty() {
            return Err(format!("the command failed: {self:?}").into());
        }
        Ok(serde_json::from_str(&self.stdout)?)
    }
}

/// Runs the command with the arguments of a command line. The arguments
/// are separated by whitespace, so no argument can hold a space.
pub(crate) fn reisko(line: &str) -> TestResult<Run> {
    reisko_args(&line.split_whitespace().collect::<Vec<_>>())
}

/// Runs the command with the given arguments.
pub(crate) fn reisko_args(args: &[&str]) -> TestResult<Run> {
    let output = Command::new(REISKO).args(args).output()?;
    Ok(Run {
        status: output.status.code(),
        stdout: String::from_utf8(output.stdout)?,
        stderr: String::from_utf8(output.stderr)?,
    })
}

/// Runs `reisko solve` with the arguments of a command line and parses the
/// result.
pub(crate) fn solve(line: &str) -> TestResult<Value> {
    reisko(&format!("solve {line}"))?.json()
}

/// Returns the number at a JSON pointer such as `/report/iterations`.
pub(crate) fn number(value: &Value, pointer: &str) -> TestResult<f64> {
    value
        .pointer(pointer)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("no number at {pointer}").into())
}

/// Returns the list of numbers at a JSON pointer.
pub(crate) fn numbers(value: &Value, pointer: &str) -> TestResult<Vec<f64>> {
    list(value, pointer)?
        .iter()
        .map(|entry| {
            entry
                .as_f64()
                .ok_or_else(|| format!("not a number in {pointer}").into())
        })
        .collect()
}

/// Returns the list at a JSON pointer.
pub(crate) fn list<'a>(value: &'a Value, pointer: &str) -> TestResult<&'a [Value]> {
    value
        .pointer(pointer)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(|| format!("no list at {pointer}").into())
}

/// Returns the text at a JSON pointer.
pub(crate) fn text<'a>(value: &'a Value, pointer: &str) -> TestResult<&'a str> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("no text at {pointer}").into())
}

/// Replaces the computed numbers of an indented result by placeholders, so
/// that the text shows the shape of the result: every field in its order,
/// the settings as they were given, and the length of every list of
/// numbers.
///
/// A number with a fraction or an exponent is a computed number, except in
/// the settings. A field with such a number gets the text `<number>`. A run
/// of such numbers in a list becomes one line with their count. Whole
/// numbers, texts and the settings stay as they are.
pub(crate) fn shape(pretty: &str) -> String {
    let mut lines = Vec::new();
    let mut in_settings = false;
    let mut run = 0_usize;
    let mut run_indent = "";
    for line in pretty.lines() {
        let trimmed = line.trim_start();
        let indent = &line[..line.len() - trimmed.len()];
        if line == "  \"settings\": {" || line == "  \"job\": {" {
            in_settings = true;
        } else if line == "  }," {
            in_settings = false;
        }
        let (token, comma) = match trimmed.strip_suffix(',') {
            Some(rest) => (rest, ","),
            None => (trimmed, ""),
        };
        if !in_settings && is_computed(token) {
            run += 1;
            run_indent = indent;
            continue;
        }
        if run > 0 {
            lines.push(format!("{run_indent}\"<{run} numbers>\""));
            run = 0;
        }
        match token.rsplit_once("\": ") {
            Some((key, value)) if !in_settings && is_computed(value) => {
                lines.push(format!("{indent}{key}\": \"<number>\"{comma}"));
            }
            _ => lines.push(line.to_owned()),
        }
    }
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// Returns `true` for a JSON number with a fraction or an exponent.
fn is_computed(token: &str) -> bool {
    token.contains(['.', 'e', 'E']) && token.parse::<f64>().is_ok() && token.parse::<i64>().is_err()
}

/// Returns the number of two-card hands of a hand class by its name: 6 for
/// a pair, 4 for a suited class and 12 for an offsuit class.
pub(crate) fn combos(class: &str) -> f64 {
    if class.ends_with('s') {
        4.0
    } else if class.ends_with('o') {
        12.0
    } else {
        6.0
    }
}
