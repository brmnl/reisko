//! Shared helpers for the integration tests. They run the built command.

// Each test file compiles this module separately and uses only a part of it.
#![allow(dead_code)]

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use reisko_cli::Job;
use reisko_store::{ENTRY_LEN, HEADER_LEN, Header, Manifest, PackInfo};
use serde_json::Value;
use sha2::{Digest, Sha256};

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

/// The path of the tiny job: few hands, three flops and a small tree.
pub(crate) const TINY: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/jobs/tiny.json");

/// The text of the tiny job.
pub(crate) const TINY_TEXT: &str = include_str!("../data/jobs/tiny.json");

/// The date of the generation in these tests.
pub(crate) const DATE: &str = "2026-12-23";

/// A directory of one test, empty at the start, in the directory that
/// cargo gives to integration tests.
pub(crate) fn directory(name: &str) -> TestResult<PathBuf> {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("reisko-{name}"));
    if path.exists() {
        fs::remove_dir_all(&path)?;
    }
    fs::create_dir_all(&path)?;
    Ok(path)
}

/// Runs `reisko generate` on a job file with more arguments, which are
/// separated by whitespace. The paths can hold spaces.
pub(crate) fn generate(job: &str, out: &Path, arguments: &str) -> TestResult<Run> {
    generate_in(job, out, None, arguments)
}

/// Like [`generate`], with a work directory if one is given.
pub(crate) fn generate_in(
    job: &str,
    out: &Path,
    work: Option<&Path>,
    arguments: &str,
) -> TestResult<Run> {
    let out = out.to_string_lossy();
    let work = work.map(Path::to_string_lossy);
    let mut all = vec![
        "generate",
        job,
        "--out",
        &out,
        "--date",
        DATE,
        "--threads",
        "2",
    ];
    if let Some(work) = &work {
        all.extend(["--work", work]);
    }
    all.extend(arguments.split_whitespace());
    reisko_args(&all)
}

/// Returns the path with a text added to its name.
pub(crate) fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// Parses the result that a successful run wrote to standard output. The
/// progress lines on standard error are expected.
pub(crate) fn result(run: &Run) -> TestResult<Value> {
    if run.status != Some(0) {
        return Err(format!("the command failed: {run:?}").into());
    }
    Ok(serde_json::from_str(&run.stdout)?)
}

/// Returns the version of the solver that the tool records in a pack and in
/// a work directory: the version of the tool, and behind it the revision of
/// the results of the postflop solver.
pub(crate) fn solver_version() -> &'static str {
    static VERSION: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    VERSION.get_or_init(|| {
        format!(
            "{}+results.{}",
            env!("CARGO_PKG_VERSION"),
            reisko_postflop::RESULTS_REVISION
        )
    })
}

/// Returns the statement of a pack with another solver version and date.
pub(crate) fn restated(info: &PackInfo, version: &str, date: &str) -> PackInfo {
    let changed = PackInfo::new(version, date)
        .with_settings(info.settings().clone())
        .with_license(info.license())
        .with_origin(info.generated_by(), info.job());
    info.exploitabilities()
        .fold(changed, |changed, (flop, share)| {
            changed.with_exploitability(flop, share)
        })
}

/// Returns a pack with the encoding of one entry of its index replaced by
/// a number that no version knows. The checksums of the header and the
/// hash of the index in the manifest are made to fit again, so the pack
/// passes every check of its bytes.
pub(crate) fn with_unknown_encoding(bytes: &[u8], entry: usize) -> TestResult<Vec<u8>> {
    let header = Header::parse(bytes.get(..HEADER_LEN).ok_or("a header")?)?;
    let blocks_at = usize::try_from(header.blocks_offset())?;
    let manifest_at = usize::try_from(header.manifest_offset())?;
    let mut index = bytes[HEADER_LEN..blocks_at].to_vec();
    // The encoding is the two bytes at the position 10 of an entry.
    index[entry * ENTRY_LEN + 10..][..2].copy_from_slice(&7_u16.to_le_bytes());
    let blocks = &bytes[blocks_at..manifest_at];
    // The hash in lowercase hexadecimal.
    let mut hash = String::new();
    for byte in Sha256::digest(&index) {
        for digit in [byte >> 4, byte & 0xF] {
            hash.push(char::from_digit(u32::from(digit), 16).ok_or("a digit")?);
        }
    }
    let manifest = Manifest::from_json(&bytes[manifest_at..])?;
    let manifest =
        Manifest::new(manifest.info().clone(), &hash, manifest.blocks_sha256())?.to_json()?;
    let header =
        Header::new(header.index_count(), header.blocks_len(), &manifest)?.with_index(&index);
    let mut changed = header.to_bytes().to_vec();
    changed.extend_from_slice(&index);
    changed.extend_from_slice(blocks);
    changed.extend_from_slice(&manifest);
    Ok(changed)
}

/// Writes a variant of the tiny job in which the first flop misses the
/// target: after the 10 iterations of the limit the three flops are at
/// about 0.104, 0.079 and 0.035 percent of the pot, and the target is 0.09
/// percent.
pub(crate) fn job_with_a_miss(directory: &Path) -> TestResult<String> {
    let text = TINY_TEXT
        .replace("\"name\": \"tiny\"", "\"name\": \"tiny-miss\"")
        .replace(
            "\"target\": 0.005, \"max_iterations\": 200",
            "\"target\": 0.0009, \"max_iterations\": 10",
        );
    Job::parse(&text)?;
    assert_ne!(text, TINY_TEXT);
    let path = directory.join("tiny-miss.json");
    fs::write(&path, text)?;
    Ok(path.to_string_lossy().into_owned())
}

/// Writes a variant of the tiny job with a fixed interval of the checks of
/// the exploitability, and returns its path. The file has the name of the
/// tiny job, in a directory of its own below `directory`, so that its pack
/// states the same origin as a pack of the tiny job.
pub(crate) fn tiny_checked_every(directory: &Path, interval: u64) -> TestResult<String> {
    let text = TINY_TEXT.replace(
        "\"max_iterations\": 200 }",
        &format!("\"max_iterations\": 200, \"check_interval\": {interval} }}"),
    );
    assert_ne!(text, TINY_TEXT);
    assert_eq!(Job::parse(&text)?.check_interval(), Some(interval));
    let own = directory.join(format!("every-{interval}"));
    fs::create_dir_all(&own)?;
    let path = own.join("tiny.json");
    fs::write(&path, text)?;
    Ok(path.to_string_lossy().into_owned())
}
