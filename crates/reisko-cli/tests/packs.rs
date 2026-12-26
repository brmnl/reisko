//! Tests of `reisko verify`, `inspect`, `coverage` and `diff`. They run
//! the built command on packs of a tiny job.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{
    DATE, Run, TINY, TestResult, directory, generate, job_with_a_miss, list, number, reisko_args,
    restated, result, solver_version, tiny_checked_every, with_suffix, with_unknown_encoding,
};
use reisko_cards::Card;
use reisko_reader::PackReader;
use reisko_store::{
    BlockKind, FrequencyBlock, Header, Key, Pack, PackInfo, PackWriter, Precision, ValueBlock,
    hand_index,
};
use serde_json::{Value, json};

/// Generates the tiny job into a directory and returns the path of its
/// pack.
fn tiny_pack(directory: &Path) -> TestResult<PathBuf> {
    let pack = directory.join("tiny.pack");
    result(&generate(TINY, &pack, "")?)?;
    Ok(pack)
}

/// Runs a command on files with more arguments, which are separated by
/// whitespace. The paths can hold spaces.
fn reisko_on(command: &str, files: &[&Path], arguments: &str) -> TestResult<Run> {
    let files: Vec<String> = files
        .iter()
        .map(|file| file.to_string_lossy().into_owned())
        .collect();
    let mut all = vec![command];
    all.extend(files.iter().map(String::as_str));
    all.extend(arguments.split_whitespace());
    reisko_args(&all)
}

/// Runs `reisko verify` with two threads and returns the run with its
/// result as JSON. The result is written also for a pack that fails.
fn verify(pack: &Path, arguments: &str) -> TestResult<(Run, Value)> {
    let run = reisko_on(
        "verify",
        &[pack],
        &format!("--json --threads 2 {arguments}"),
    )?;
    let value = serde_json::from_str(&run.stdout)?;
    Ok((run, value))
}

/// Returns the problems of a result of `verify` as check, flop and reason.
fn problems(result: &Value) -> TestResult<Vec<(String, String, String)>> {
    let text = |value: &Value| value.as_str().unwrap_or_default().to_owned();
    Ok(list(result, "/problems")?
        .iter()
        .map(|problem| {
            (
                text(&problem["check"]),
                text(&problem["flop"]),
                text(&problem["reason"]),
            )
        })
        .collect())
}

/// Writes a pack from the blocks of another pack with another statement.
/// `change` returns the block to store for a key, or `None` to leave the
/// block out.
fn rebuilt(
    bytes: &[u8],
    info: &PackInfo,
    change: impl Fn(Key, &[u8]) -> Option<Vec<u8>>,
) -> TestResult<Vec<u8>> {
    let pack = Pack::parse(bytes)?;
    let mut writer = PackWriter::new();
    for (key, block) in pack.blocks() {
        if let Some(block) = change(key, block) {
            writer.add(key, block)?;
        }
    }
    Ok(writer.finish(info)?)
}

/// Returns the identifiers of the cards of a flop of the tiny job.
fn flop_ids(codes: &str) -> TestResult<[u8; 3]> {
    let cards = Card::parse_list(codes)?;
    Ok([cards[0].id(), cards[1].id(), cards[2].id()])
}

/// Returns the place of a hand in a block of a flop.
fn place(flop: [u8; 3], hand: &str) -> TestResult<usize> {
    let cards = Card::parse_list(hand)?;
    Ok(hand_index(flop, [cards[0].id(), cards[1].id()]).ok_or("a hand of the flop")?)
}

#[test]
fn verify_accepts_a_generated_pack() -> TestResult {
    let directory = directory("verify-valid")?;
    let pack = tiny_pack(&directory)?;
    let path = pack.to_string_lossy();

    // The default: two of the three flops are solved again.
    let text = reisko_on("verify", &[&pack], "--threads 2")?;
    assert_eq!(text.status, Some(0), "{text:?}");
    let lines: Vec<&str> = text.stdout.lines().collect();
    assert_eq!(lines[0], format!("pack: {path}"));
    let bytes = fs::metadata(&pack)?.len();
    let version = solver_version();
    let structure = format!(
        "structure: {bytes} bytes, format 1, 24 blocks of 3 flops; solver {version}, generated \
         2026-12-23"
    );
    assert_eq!(lines[1], structure);
    assert_eq!(lines[2], "job: tiny");
    assert_eq!(lines[3], format!("report: {path}.report.json"));
    assert!(lines[4].starts_with("target: 0.500 percent of the pot; worst flop 0.104 percent"));
    assert!(lines[4].ends_with("0 above the target"), "{}", lines[4]);
    assert_eq!(
        lines[5],
        "accuracy: 2 of 3 flops solved again, picked with the seed 0"
    );
    for line in &lines[6..8] {
        assert!(line.contains(" after 10 iterations; largest difference of a frequency 0.00"));
        assert!(line.ends_with(": as stored"), "{line}");
    }
    assert_eq!(lines[8], "result: valid");
    assert_eq!(lines.len(), 9);
    // A line on standard error for every flop that is solved again.
    assert_eq!(text.stderr.lines().count(), 2, "{}", text.stderr);
    assert!(text.stderr.starts_with("[1/2] "), "{}", text.stderr);

    // Every flop, as JSON.
    let (all, value) = verify(&pack, "--all")?;
    assert_eq!(all.status, Some(0), "{all:?}");
    assert_eq!(all.stdout.lines().count(), 1);
    assert_eq!(value["schema"], json!(1));
    assert_eq!(value["kind"], json!("verify"));
    assert_eq!(value["pack"], json!(path));
    assert_eq!(value["valid"], json!(true));
    assert_eq!(value["problem_count"], json!(0));
    assert_eq!(value["problems"], json!([]));
    let structure = json!({
        "bytes": bytes, "format_version": 1, "solver_version": version,
        "generated": DATE, "job": "tiny", "flops": 3, "blocks": 24,
    });
    assert_eq!(value["structure"], structure);
    assert_eq!(value["report"], json!(format!("{path}.report.json")));
    assert_eq!(value["target"]["target"], json!(0.005));
    assert_eq!(value["target"]["missed"], json!([]));
    assert_eq!(value["accuracy"]["sampled"], json!(3));
    assert_eq!(value["accuracy"]["of"], json!(3));
    assert_eq!(value["accuracy"]["threads"], json!(2));
    let flops = list(&value, "/accuracy/flops")?;
    let names: Vec<&Value> = flops.iter().map(|flop| &flop["flop"]).collect();
    assert_eq!(
        names,
        [&json!("2c9cTc"), &json!("3c8d8h"), &json!("4c7dKh")]
    );
    for flop in flops {
        assert_eq!(flop["accurate"], json!(true));
        assert_eq!(flop["iterations"], json!(10));
        // Frequencies with 8 bits and two actions: half a step of 1/256.
        assert_eq!(
            number(flop, "/frequency_bound")?.to_bits(),
            (0.5 / 256.0 + 1e-12_f64).to_bits()
        );
        assert!(number(flop, "/largest_frequency_difference")? <= 0.5 / 256.0);
        assert!(number(flop, "/largest_value_difference")? <= number(flop, "/value_bound")?);
        assert!(number(flop, "/largest_value_difference")? > 0.0);
    }
    // The solve reaches what the manifest states.
    let reader = PackReader::open(&pack)?;
    let stated = reader
        .manifest()
        .info()
        .exploitability(flop_ids("4c 7d Kh")?);
    assert_eq!(flops[2]["exploitability_share"], json!(stated));

    // Without the accuracy check, and with another sample.
    let (none, value) = verify(&pack, "--sample 0")?;
    assert_eq!(none.status, Some(0));
    assert_eq!(none.stderr, "");
    assert_eq!(value["valid"], json!(true));
    assert_eq!(value["accuracy"], Value::Null);
    let (_, one) = verify(&pack, "--sample 1 --seed 3")?;
    assert_eq!(one["accuracy"]["sampled"], json!(1));
    assert_eq!(one["accuracy"]["seed"], json!(3));

    // Without the report the pack is still valid.
    fs::remove_file(with_suffix(&pack, ".report.json"))?;
    let (run, value) = verify(&pack, "--sample 1")?;
    assert_eq!(run.status, Some(0));
    assert_eq!(value["report"], Value::Null);
    assert_eq!(value["valid"], json!(true));
    Ok(())
}

#[test]
fn verify_rejects_corrupted_packs() -> TestResult {
    let directory = directory("verify-corrupted")?;
    let pack = tiny_pack(&directory)?;
    let bytes = fs::read(&pack)?;
    let header = Header::parse(&bytes)?;
    let index = usize::try_from(header.index_offset())?;
    let blocks = usize::try_from(header.blocks_offset())?;
    let manifest = usize::try_from(header.manifest_offset())?;

    // One changed byte in the header, the index, a block and the manifest,
    // a pack that is cut short, an empty file and a file that is no pack.
    let flipped = |place: usize| {
        let mut damaged = bytes.clone();
        damaged[place] ^= 0x01;
        damaged
    };
    let cases = [
        ("header", flipped(9)),
        ("index", flipped(index + 40)),
        ("block", flipped(blocks + 1_000)),
        ("last-block", flipped(manifest - 9)),
        ("manifest", flipped(manifest + 20)),
        ("cut", bytes[..bytes.len() - 1].to_vec()),
        ("empty", Vec::new()),
        ("text", b"this is not a pack".to_vec()),
    ];
    for (name, damaged) in cases {
        let path = directory.join(format!("{name}.pack"));
        fs::write(&path, &damaged)?;
        assert!(Pack::parse(&damaged).is_err(), "{name}");

        let (run, value) = verify(&path, "")?;
        assert_eq!(run.status, Some(1), "{name}: {run:?}");
        assert_eq!(value["valid"], json!(false), "{name}");
        assert_eq!(value["problem_count"], json!(1), "{name}");
        assert_eq!(value["problems"][0]["check"], json!("structure"), "{name}");
        assert_eq!(value["structure"], Value::Null, "{name}");
        assert_eq!(value["accuracy"], Value::Null, "{name}");
        // One line on standard error with the reason.
        let reason = value["problems"][0]["reason"].as_str().ok_or("a reason")?;
        let message = format!(
            "error: {}: the pack is not valid: {reason}\n",
            path.to_string_lossy()
        );
        assert_eq!(run.stderr, message, "{name}");

        // As text.
        let text = reisko_on("verify", &[&path], "")?;
        assert_eq!(text.status, Some(1), "{name}");
        assert!(
            text.stdout.contains("structure: not a valid pack\n"),
            "{name}: {text:?}"
        );
        assert!(
            text.stdout.contains("result: not valid, 1 problems\n"),
            "{name}: {text:?}"
        );
        assert!(
            text.stdout.contains(&format!("  structure: {reason}\n")),
            "{name}: {text:?}"
        );
    }

    // A file that does not exist is an error without a result.
    let missing = reisko_on("verify", &[&directory.join("missing.pack")], "")?;
    assert_eq!(missing.status, Some(1));
    assert_eq!(missing.stdout, "");
    assert!(missing.stderr.starts_with("error: "), "{missing:?}");
    Ok(())
}

#[test]
fn verify_rejects_an_inaccurate_pack() -> TestResult {
    let directory = directory("verify-inaccurate")?;
    let pack = tiny_pack(&directory)?;
    let bytes = fs::read(&pack)?;
    let info = Pack::parse(&bytes)?.manifest().info().clone();
    let flop = flop_ids("4c 7d Kh")?;

    // The first decision of one flop gets other frequencies for one hand of
    // the range: it bets with a frequency of 0.25 in place of about 0.99.
    // The block is encoded as every block, so its checksum and the content
    // hashes of the pack are valid.
    let hand = place(flop, "Ad Kd")?;
    let wrong_frequencies = rebuilt(&bytes, &info, |key, block| {
        if key != Key::new(flop, 0, BlockKind::FREQUENCIES).ok()? {
            return Some(block.to_vec());
        }
        let mut numbers = FrequencyBlock::parse(block).ok()?.decode().ok()?;
        numbers[2 * hand] = 0.75;
        numbers[2 * hand + 1] = 0.25;
        FrequencyBlock::encode(&numbers, 2, Precision::Bits8).ok()
    })?;
    // A decision of another flop gets another value for a hand that is not
    // in the range: 10 chips in place of 0.
    let other = flop_ids("3c 8d 8h")?;
    let outside = place(other, "2h 2d")?;
    let wrong_values = rebuilt(&bytes, &info, |key, block| {
        if key != Key::new(other, 1, BlockKind::VALUES).ok()? {
            return Some(block.to_vec());
        }
        let mut numbers = ValueBlock::parse(block).ok()?.decode().ok()?;
        numbers[2 * outside + 1] = 10.0;
        ValueBlock::encode(&numbers, 2, Precision::Bits16).ok()
    })?;

    let cases = [
        (
            "frequencies",
            wrong_frequencies,
            "4c7dKh",
            0,
            "frequency of the hand KdAd for the action",
        ),
        (
            "values",
            wrong_values,
            "3c8d8h",
            1,
            "value of the hand 2d2h for the action 1 is",
        ),
    ];
    for (name, changed, flop_name, node, text) in cases {
        assert_ne!(changed, bytes, "{name}");
        let path = directory.join(format!("{name}.pack"));
        fs::write(&path, &changed)?;
        // The pack is sound for every check but the accuracy.
        assert!(Pack::parse(&changed).is_ok(), "{name}");
        assert!(PackReader::open(&path).is_ok(), "{name}");
        let (sound, value) = verify(&path, "--sample 0")?;
        assert_eq!(sound.status, Some(0), "{name}: {sound:?}");
        assert_eq!(value["valid"], json!(true), "{name}");

        let (run, value) = verify(&path, "--all")?;
        assert_eq!(run.status, Some(1), "{name}: {run:?}");
        assert_eq!(value["valid"], json!(false), "{name}");
        assert_eq!(value["problem_count"], json!(1), "{name}");
        let problem = &value["problems"][0];
        assert_eq!(problem["check"], json!("accuracy"), "{name}");
        assert_eq!(problem["flop"], json!(flop_name), "{name}");
        assert_eq!(problem["node"], json!(node), "{name}");
        let reason = problem["reason"].as_str().ok_or("a reason")?;
        assert!(
            reason.starts_with(&format!("the stored {text} ")),
            "{reason}"
        );
        assert!(reason.contains("above the error of"), "{reason}");
        // Only this flop is not accurate.
        for flop in list(&value, "/accuracy/flops")? {
            assert_eq!(
                flop["accurate"],
                json!(flop["flop"] != json!(flop_name)),
                "{name}"
            );
        }
        let start = format!(
            "error: {}: the pack is not valid: flop {flop_name}, node {node}: the stored {text}",
            path.to_string_lossy()
        );
        let last = run.stderr.lines().last().unwrap_or_default();
        assert!(last.starts_with(&start), "{name}: {last}");
    }
    Ok(())
}

/// A generated tiny pack with what the tests change in it.
struct Fixture {
    directory: PathBuf,
    bytes: Vec<u8>,
    report: String,
    info: PackInfo,
}

impl Fixture {
    /// Generates the tiny pack into a directory of its own.
    fn new(name: &str) -> TestResult<Fixture> {
        let directory = directory(name)?;
        let pack = tiny_pack(&directory)?;
        let bytes = fs::read(&pack)?;
        let report = fs::read_to_string(with_suffix(&pack, ".report.json"))?;
        let info = Pack::parse(&bytes)?.manifest().info().clone();
        Ok(Fixture {
            directory,
            bytes,
            report,
            info,
        })
    }

    /// Writes a pack, and a report next to it if one is given.
    fn write(&self, name: &str, bytes: &[u8], report: Option<&str>) -> TestResult<PathBuf> {
        let path = self.directory.join(format!("{name}.pack"));
        fs::write(&path, bytes)?;
        if let Some(report) = report {
            fs::write(with_suffix(&path, ".report.json"), report)?;
        }
        Ok(path)
    }
}

/// Keeps a block as it is.
#[expect(
    clippy::unnecessary_wraps,
    reason = "the signature is that of a change to a block, which can leave it out"
)]
fn keep(_: Key, block: &[u8]) -> Option<Vec<u8>> {
    Some(block.to_vec())
}

#[test]
fn verify_checks_the_manifest_and_the_report() -> TestResult {
    let fixture = Fixture::new("verify-report")?;
    let flop = flop_ids("4c 7d Kh")?;

    // The manifest states a better exploitability than the solve reaches.
    let better = fixture.info.clone().with_exploitability(flop, 0.000_5);
    let path = fixture.write("better", &rebuilt(&fixture.bytes, &better, keep)?, None)?;
    let (run, value) = verify(&path, "--sample 0")?;
    assert_eq!(run.status, Some(0), "{run:?}");
    let (run, value_all) = verify(&path, "--all")?;
    assert_eq!(run.status, Some(1));
    assert_eq!(value["valid"], json!(true));
    let found = problems(&value_all)?;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        (found[0].0.as_str(), found[0].1.as_str()),
        ("accuracy", "4c7dKh")
    );
    assert_eq!(
        found[0].2,
        "the manifest states an exploitability of 0.050 percent of the pot, and the solve \
         reaches 0.104 percent"
    );
    // With the report of the real run next to it, the report disagrees too.
    let path = fixture.write(
        "better-report",
        &rebuilt(&fixture.bytes, &better, keep)?,
        Some(&fixture.report),
    )?;
    let (run, value) = verify(&path, "--sample 0")?;
    assert_eq!(run.status, Some(1));
    let found = problems(&value)?;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        (found[0].0.as_str(), found[0].1.as_str()),
        ("report", "4c7dKh")
    );
    assert!(
        found[0]
            .2
            .starts_with("the report states an exploitability of 0.00104")
    );

    // A report with other iterations than the solve takes, a report that
    // is not JSON and a report of another job.
    let slower = fixture
        .report
        .replacen("\"iterations\": 10", "\"iterations\": 20", 1);
    assert_ne!(slower, fixture.report);
    let path = fixture.write("slower", &fixture.bytes, Some(&slower))?;
    assert_eq!(verify(&path, "--sample 0")?.0.status, Some(0));
    let (run, value) = verify(&path, "--all")?;
    assert_eq!(run.status, Some(1));
    let found = problems(&value)?;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "accuracy");
    assert_eq!(
        found[0].2,
        "the report states 20 iterations, and the solve takes 10"
    );
    let path = fixture.write("no-report", &fixture.bytes, Some("not a report"))?;
    let (run, value) = verify(&path, "--sample 0")?;
    assert_eq!(run.status, Some(1));
    assert!(problems(&value)?[0].2.contains(" is not a report: "));
    let renamed = fixture
        .report
        .replace("\"job\": \"tiny\"", "\"job\": \"other\"");
    let path = fixture.write("other-report", &fixture.bytes, Some(&renamed))?;
    let (run, value) = verify(&path, "--sample 0")?;
    assert_eq!(run.status, Some(1));
    assert_eq!(
        problems(&value)?[0].2,
        "the report is of another job than the manifest"
    );
    Ok(())
}

#[test]
fn verify_checks_the_blocks_and_the_job() -> TestResult {
    let fixture = Fixture::new("verify-blocks")?;
    let flop = flop_ids("4c 7d Kh")?;

    // A pack without the blocks of one flop of its job.
    let partial = rebuilt(&fixture.bytes, &fixture.info, |key, block| {
        (key.flop() != flop).then(|| block.to_vec())
    })?;
    let path = fixture.write("partial", &partial, None)?;
    let (run, value) = verify(&path, "--sample 0")?;
    assert_eq!(run.status, Some(1));
    let reasons: Vec<String> = problems(&value)?.into_iter().map(|found| found.2).collect();
    assert!(reasons.contains(&String::from(
        "1 of the 3 flops of the job are missing: 4c7dKh"
    )));
    assert!(reasons.contains(&String::from(
        "the manifest states the exploitability of 3 flops, and the pack holds 2"
    )));
    // A pack without one block of a flop.
    let key = Key::new(flop, 9, BlockKind::VALUES)?;
    let holed = rebuilt(&fixture.bytes, &fixture.info, |found, block| {
        (found != key).then(|| block.to_vec())
    })?;
    let path = fixture.write("holed", &holed, None)?;
    let (run, value) = verify(&path, "--all")?;
    assert_eq!(run.status, Some(1));
    let found = problems(&value)?;
    assert!(
        found
            .iter()
            .all(|problem| problem.0 == "blocks" && problem.1 == "4c7dKh")
    );
    assert!(
        found
            .iter()
            .any(|problem| problem.2 == "values: the block is missing")
    );
    // The flop is left out of the accuracy check.
    assert_eq!(value["accuracy"]["of"], json!(2));

    // A pack of another version of the solver cannot be solved again.
    let old = PackInfo::new("0.0.1", DATE)
        .with_settings(fixture.info.settings().clone())
        .with_license(fixture.info.license())
        .with_origin(fixture.info.generated_by(), fixture.info.job());
    let old = fixture
        .info
        .exploitabilities()
        .fold(old, |old, (flop, share)| {
            old.with_exploitability(flop, share)
        });
    let path = fixture.write("old", &rebuilt(&fixture.bytes, &old, keep)?, None)?;
    assert_eq!(verify(&path, "--sample 0")?.0.status, Some(0));
    let (run, value) = verify(&path, "")?;
    assert_eq!(run.status, Some(1));
    let found = problems(&value)?;
    assert_eq!(found[0].0, "accuracy");
    assert!(
        found[0]
            .2
            .starts_with("the pack was written by version 0.0.1 and this is version ")
    );
    assert!(
        found[0]
            .2
            .ends_with("give --sample 0 to leave this check out")
    );

    // A pack of the same version of the tool and of a solver with other
    // results: its manifest names the version of the tool alone, as the
    // tool wrote it before the revision of the results was part of it. The
    // only problem is that it cannot be solved again, and the message
    // names both solvers. The pack itself is sound.
    let tool = env!("CARGO_PKG_VERSION");
    assert_ne!(solver_version(), tool);
    let before = restated(&fixture.info, tool, DATE);
    let path = fixture.write("before", &rebuilt(&fixture.bytes, &before, keep)?, None)?;
    assert_eq!(verify(&path, "--sample 0")?.0.status, Some(0));
    let (run, value) = verify(&path, "--all")?;
    assert_eq!(run.status, Some(1));
    let found = problems(&value)?;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "accuracy");
    assert_eq!(
        found[0].2,
        format!(
            "the pack was written by version {tool} and this is version {}, which may solve to \
             other numbers; check the pack with the version that wrote it, or give --sample 0 \
             to leave this check out",
            solver_version()
        )
    );
    assert!(!run.stderr.contains("solving the flop again"), "{run:?}");

    // A pack whose settings are not a job.
    let other = PackInfo::new(solver_version(), DATE)
        .with_settings(json!({ "stack": 100 }))
        .with_license("CC-BY-4.0")
        .with_origin("Example Lab", "job.json");
    let path = fixture.write("no-job", &rebuilt(&fixture.bytes, &other, keep)?, None)?;
    let (run, value) = verify(&path, "")?;
    assert_eq!(run.status, Some(1));
    let found = problems(&value)?;
    assert_eq!(found[0].0, "manifest");
    assert!(
        found[0]
            .2
            .starts_with("the settings of the manifest are not a job: ")
    );
    assert_eq!(value["structure"]["job"], Value::Null);
    Ok(())
}

#[test]
fn verify_checks_the_target() -> TestResult {
    let fixture = Fixture::new("verify-target")?;

    // A flop above the target is a problem, unless it is allowed.
    let job = job_with_a_miss(&fixture.directory)?;
    let missed = fixture.directory.join("missed.pack");
    result(&generate(&job, &missed, "")?)?;
    let (run, value) = verify(&missed, "--all")?;
    assert_eq!(run.status, Some(1));
    let found = problems(&value)?;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        (found[0].0.as_str(), found[0].1.as_str()),
        ("target", "4c7dKh")
    );
    assert_eq!(
        found[0].2,
        "the flop reached 0.104 percent of the pot, above the target of 0.090 percent"
    );
    assert_eq!(value["target"]["missed"], json!(["4c7dKh"]));
    let (run, value) = verify(&missed, "--all --allow-missed")?;
    assert_eq!(run.status, Some(0), "{run:?}");
    assert_eq!(value["valid"], json!(true));
    assert_eq!(value["target"]["missed"], json!(["4c7dKh"]));
    Ok(())
}

#[test]
fn inspect_shows_the_manifest() -> TestResult {
    let directory = directory("inspect-manifest")?;
    let pack = tiny_pack(&directory)?;
    let path = pack.to_string_lossy();
    let reader = PackReader::open(&pack)?;

    // The manifest, as text and as JSON.
    let text = reisko_on("inspect", &[&pack], "")?;
    assert_eq!(text.status, Some(0), "{text:?}");
    assert_eq!(text.stderr, "");
    let version = solver_version();
    let start = format!(
        "pack: {path}\nformat 1, solver {version}, generated 2026-12-23\nlicense: CC-BY-4.0\n\
         origin: Example Lab, job file tiny.json\nindex sha256: "
    );
    assert!(text.stdout.starts_with(&start), "{}", text.stdout);
    assert!(text.stdout.contains("\ncontent: 24 blocks of 3 flops\n"));
    assert!(
        text.stdout
            .contains("\nexploitability: target 0.500 percent of the pot, worst flop")
    );
    assert!(
        text.stdout
            .contains("\njob:\n  {\n    \"schema\": 1,\n    \"name\": \"tiny\",\n")
    );
    let value = reisko_on("inspect", &[&pack], "--json")?.json()?;
    assert_eq!(value["schema"], json!(1));
    assert_eq!(value["kind"], json!("manifest"));
    assert_eq!(value["pack"], json!(path));
    assert_eq!(value["format_version"], json!(1));
    assert_eq!(value["solver_version"], json!(version));
    assert_eq!(value["generated"], json!(DATE));
    assert_eq!(
        value["origin"],
        json!({ "generated_by": "Example Lab", "job": "tiny.json" })
    );
    let manifest = reader.manifest();
    assert_eq!(
        value["content"]["index_sha256"],
        json!(manifest.index_sha256())
    );
    assert_eq!(
        value["content"]["blocks_sha256"],
        json!(manifest.blocks_sha256())
    );
    assert_eq!((&value["flops"], &value["blocks"]), (&json!(3), &json!(24)));
    assert_eq!(value["exploitability_share"]["above_target"], json!(0));
    assert_eq!(&value["job"], manifest.info().settings());
    let pretty = reisko_on("inspect", &[&pack], "--pretty")?;
    assert!(pretty.stdout.lines().count() > 50);
    assert_eq!(pretty.json()?, value);
    Ok(())
}

#[test]
fn inspect_shows_decisions_with_one_hand_or_the_range() -> TestResult {
    let directory = directory("inspect-decision")?;
    let pack = tiny_pack(&directory)?;
    let reader = PackReader::open(&pack)?;

    // The first decision of a flop with other suits than the pack holds,
    // for the whole range of the player who acts.
    let value = reisko_on("inspect", &[&pack], "--flop Ks7d4c --json")?.json()?;
    assert_eq!(value["kind"], json!("decision"));
    assert_eq!(value["flop"], json!("Ks7d4c"));
    assert_eq!(value["canonical_flop"], json!("4c7dKh"));
    assert_eq!(value["node"], json!(0));
    assert_eq!(value["line"], json!([]));
    assert_eq!(value["player"], json!("out_of_position"));
    assert_eq!(value["pot"], json!(100));
    let actions = json!([
        { "action": "check", "amount": null, "node": 1, "leads_to": "decision", "stored": true },
        { "action": "bet", "amount": 50, "node": 18, "leads_to": "decision", "stored": true },
    ]);
    assert_eq!(value["actions"], actions);
    // Kings and aces without the king of spades, and ace-king suited.
    let hands = list(&value, "/hands")?;
    assert_eq!(hands.len(), 12);
    let flop = Card::parse_list("Ks 7d 4c")?;
    let flop = [flop[0], flop[1], flop[2]];
    for hand in hands {
        let cards = Card::parse_list(hand["hand"].as_str().ok_or("a hand")?)?;
        let cards = [cards[0], cards[1]];
        assert!(!cards.contains(&flop[0]));
        assert_eq!(hand["weight"], json!(1.0));
        let stored = reader.frequencies(flop, 0, cards)?.found();
        assert_eq!(hand["frequencies"], json!(stored));
        assert_eq!(
            hand["values"],
            json!(reader.values(flop, 0, cards)?.found())
        );
    }

    // A decision by its line and by its node, for one hand.
    let by_line = reisko_on(
        "inspect",
        &[&pack],
        "--flop Ks7d4c --line check,bet --hand KhKd --json",
    )?;
    let by_line = by_line.json()?;
    let by_node = reisko_on(
        "inspect",
        &[&pack],
        "--flop Ks7d4c --node 9 --hand KhKd --json",
    )?
    .json()?;
    assert_eq!(by_line, by_node);
    assert_eq!(by_line["node"], json!(9));
    let line = json!([
        { "action": "check", "amount": null }, { "action": "bet", "amount": 50 },
    ]);
    assert_eq!(by_line["line"], line);
    assert_eq!(by_line["pot"], json!(150));
    assert_eq!(by_line["actions"][0]["leads_to"], json!("fold"));
    assert_eq!(by_line["actions"][1]["leads_to"], json!("next_card"));
    assert_eq!(by_line["actions"][1]["stored"], json!(false));
    // Three kings always call.
    let hand = json!([{
        "hand": "KhKd", "weight": 1.0, "frequencies": [0.0, 1.0],
        "values": by_line["hands"][0]["values"],
    }]);
    assert_eq!(by_line["hands"], hand);

    // As text.
    let text = reisko_on(
        "inspect",
        &[&pack],
        "--flop Ks7d4c --line check,bet:50 --hand KhKd",
    )?;
    let lines: Vec<&str> = text.stdout.lines().collect();
    assert_eq!(lines[1], "flop: Ks7d4c (stored as 4c7dKh)");
    assert_eq!(
        lines[2],
        "node 9 after check,bet:50: out_of_position acts, pot 150"
    );
    assert_eq!(lines[3], "  fold leads to node 10 (fold)");
    assert_eq!(lines[4], "  call leads to node 11 (next_card)");
    assert_eq!(
        lines[5],
        "frequencies of the actions | values of the actions in chips"
    );
    assert_eq!(
        lines[6],
        "hand   weight      fold      call |      fold      call"
    );
    assert!(lines[7].starts_with("KhKd    1.000    0.0000    1.0000 |     0.000   14"));
    assert_eq!(lines.len(), 8);

    // A hand that is not in the range has the weight 0.
    let value = reisko_on("inspect", &[&pack], "--flop 4c7dKh --hand 2h2d --json")?.json()?;
    assert_eq!(value["hands"][0]["weight"], json!(0.0));
    assert_eq!(value["hands"][0]["frequencies"], json!([0.5, 0.5]));
    Ok(())
}

#[test]
fn inspect_rejects_what_the_pack_does_not_hold() -> TestResult {
    let directory = directory("inspect-errors")?;
    let pack = tiny_pack(&directory)?;
    let cases = [
        (
            "--flop Ks7d4c --node 5",
            "the node 5 is not a decision of the flop; the decisions of the flop are the nodes \
             0, 1, 9, 18",
        ),
        ("--flop AsAd2c", "the pack does not hold the flop 2cAdAh"),
        (
            "--flop Ks7d4c --hand KsKd",
            "the flop and the hand are not five different cards",
        ),
        (
            "--flop Ks7d4c --line fold",
            "the action 1 of the line, fold, is not of the actions",
        ),
        (
            "--flop Ks7d4c --line check,check",
            "ends the betting of the flop",
        ),
        (
            "--node 1",
            "a node, a line or a hand needs a flop; give one with --flop",
        ),
        ("--hand KhKd", "a node, a line or a hand needs a flop"),
    ];
    for (arguments, message) in cases {
        let failed = reisko_on("inspect", &[&pack], arguments)?;
        assert_eq!(failed.status, Some(1), "{arguments}: {failed:?}");
        assert_eq!(failed.stdout, "", "{arguments}");
        assert!(
            failed.stderr.starts_with("error: "),
            "{arguments}: {failed:?}"
        );
        assert!(failed.stderr.contains(message), "{arguments}: {failed:?}");
        assert_eq!(failed.stderr.lines().count(), 1, "{arguments}");
    }
    let cases = [
        ("--flop Ks7d", "a flop has three cards"),
        ("--flop Ks7d4c --hand Kh", "a hand has two cards"),
        ("--flop Ks7d4c --node 1 --line check", "cannot be used with"),
    ];
    for (arguments, message) in cases {
        let failed = reisko_on("inspect", &[&pack], arguments)?;
        assert_eq!(failed.status, Some(2), "{arguments}: {failed:?}");
        assert!(failed.stderr.contains(message), "{arguments}: {failed:?}");
    }
    // A file that is no pack, and a part of a work directory.
    let other = directory.join("other.pack");
    fs::write(&other, b"not a pack")?;
    for command in ["inspect", "coverage"] {
        let failed = reisko_on(command, &[&other], "")?;
        assert_eq!(failed.status, Some(1), "{command}: {failed:?}");
        assert_eq!(failed.stdout, "");
        assert!(failed.stderr.starts_with("error: "), "{failed:?}");
    }
    let failed = reisko_on("diff", &[&pack, &other], "")?;
    assert_eq!(failed.status, Some(1));
    Ok(())
}

#[test]
fn coverage_lists_solved_and_missing_flops() -> TestResult {
    let directory = directory("coverage")?;
    let pack = tiny_pack(&directory)?;
    let path = pack.to_string_lossy();

    let text = reisko_on("coverage", &[&pack], "")?;
    assert_eq!(text.status, Some(0), "{text:?}");
    let expected = format!(
        "pack: {path}\n\
         all flops: 3 of 1755 solved, 1752 missing\n\
         flops of the job: 3 of 3 solved, 0 missing\n\
         values for a safe re-solve of the turn: 0 of 3 solved flops\n\
         \x20 rainbow: 1 of 286 solved, 285 missing\n\
         \x20 two_tone: 0 of 858 solved, 858 missing\n\
         \x20 monotone: 1 of 286 solved, 285 missing\n\
         \x20 paired: 1 of 312 solved, 311 missing\n\
         \x20 trips: 0 of 13 solved, 13 missing\n\
         missing of all flops: 1752 flops; --list shows them\n\
         target: 0.500 percent of the pot; no flop is above it\n"
    );
    assert_eq!(text.stdout, expected);
    let listed = reisko_on("coverage", &[&pack], "--list")?;
    let line = listed
        .stdout
        .lines()
        .find(|line| line.starts_with("missing of all flops: "))
        .ok_or("the list")?;
    assert_eq!(line.split_whitespace().count(), 4 + 1_752);
    assert!(
        line.starts_with("missing of all flops: 2c2d2h 2c2d3c "),
        "{}",
        &line[..60]
    );

    let value = reisko_on("coverage", &[&pack], "--json")?.json()?;
    assert_eq!(value["schema"], json!(1));
    assert_eq!(value["kind"], json!("coverage"));
    assert_eq!(value["packs"], json!([path]));
    assert_eq!(
        value["all"],
        json!({ "count": 1_755, "solved": 3, "missing": 1_752 })
    );
    assert_eq!(
        value["job"],
        json!({ "count": 3, "solved": 3, "missing": 0 })
    );
    let rainbow = json!({ "type": "rainbow", "count": 286, "solved": 1, "missing": 285 });
    assert_eq!(value["types"][0], rainbow);
    assert_eq!(list(&value, "/types")?.len(), 5);
    assert_eq!(list(&value, "/missing")?.len(), 1_752);
    assert_eq!(value["missing_of_job"], json!([]));
    assert_eq!(value["more_than_once"], json!([]));
    assert_eq!(value["target"], json!(0.005));
    assert_eq!(value["missed_target"], json!([]));
    Ok(())
}

#[test]
fn coverage_takes_several_packs_of_one_situation() -> TestResult {
    let directory = directory("coverage-packs")?;
    let pack = tiny_pack(&directory)?;
    let path = pack.to_string_lossy();

    // Two packs of the same situation with other flops: one flop is in
    // both, and the second job lists a flop that no pack holds.
    let bytes = fs::read(&pack)?;
    let info = Pack::parse(&bytes)?.manifest().info().clone();
    let mut settings = info.settings().clone();
    settings["name"] = json!("second");
    settings["flops"] = json!(["3c8d8h", "2c2d2h", "2c3d4h"]);
    let ids = [flop_ids("3c 8d 8h")?, flop_ids("2c 2d 2h")?];
    let second = PackInfo::new(solver_version(), DATE)
        .with_settings(settings.clone())
        .with_license("CC0-1.0")
        .with_origin("Another Lab", "second.json")
        .with_exploitability(ids[0], 0.001)
        .with_exploitability(ids[1], 0.02);
    // The blocks of the flop of three twos are those of another flop under
    // its key. Coverage reads the index and the manifest only.
    let from = flop_ids("4c 7d Kh")?;
    let pack_bytes = Pack::parse(&bytes)?;
    let mut writer = PackWriter::new();
    for (key, block) in pack_bytes.blocks() {
        if key.flop() == ids[0] {
            writer.add(key, block.to_vec())?;
        } else if key.flop() == from {
            writer.add(Key::new(ids[1], key.node(), key.kind())?, block.to_vec())?;
        }
    }
    let second_path = directory.join("second.pack");
    fs::write(&second_path, writer.finish(&second)?)?;
    let value = reisko_on("coverage", &[&pack, &second_path], "--json")?.json()?;
    assert_eq!(list(&value, "/packs")?.len(), 2);
    assert_eq!(
        value["all"],
        json!({ "count": 1_755, "solved": 4, "missing": 1_751 })
    );
    assert_eq!(
        value["job"],
        json!({ "count": 5, "solved": 4, "missing": 1 })
    );
    assert_eq!(value["missing_of_job"], json!(["2c3d4h"]));
    assert_eq!(value["more_than_once"], json!(["3c8d8h"]));
    let missed = json!([{ "flop": "2c2d2h", "exploitability_share": 0.02 }]);
    assert_eq!(value["missed_target"], missed);
    let trips = json!({ "type": "trips", "count": 13, "solved": 1, "missing": 12 });
    assert_eq!(value["types"][4], trips);
    let text = reisko_on("coverage", &[&pack, &second_path], "")?;
    assert!(
        text.stdout.contains("\nmissing of the job: 2c3d4h\n"),
        "{}",
        text.stdout
    );
    assert!(
        text.stdout.contains("\nin more than one pack: 3c8d8h\n"),
        "{}",
        text.stdout
    );
    assert!(
        text.stdout
            .contains("\ntarget: 0.500 percent of the pot; 1 flops are above it\n")
    );
    assert!(
        text.stdout.ends_with("\n  2c2d2h: 2.000 percent\n"),
        "{}",
        text.stdout
    );

    // A pack of another situation is refused with the field that differs.
    settings["pot"] = json!(120);
    let third = PackInfo::new(solver_version(), DATE)
        .with_settings(settings)
        .with_license("CC0-1.0")
        .with_origin("Another Lab", "third.json");
    let third_path = directory.join("third.pack");
    fs::write(&third_path, PackWriter::new().finish(&third)?)?;
    let failed = reisko_on("coverage", &[&pack, &third_path], "")?;
    assert_eq!(failed.status, Some(1), "{failed:?}");
    assert_eq!(failed.stdout, "");
    let message = format!(
        "error: {}: the pack is of another situation than {path}: the field pot of its job \
         differs\n",
        third_path.to_string_lossy()
    );
    assert_eq!(failed.stderr, message);
    Ok(())
}

#[test]
fn diff_finds_no_difference_in_a_copy() -> TestResult {
    let directory = directory("diff-copy")?;
    let pack = tiny_pack(&directory)?;
    let path = pack.to_string_lossy();

    // A pack and its copy.
    let copy = directory.join("copy.pack");
    fs::copy(&pack, &copy)?;
    let same = reisko_on("diff", &[&pack, &copy], "")?;
    assert_eq!(same.status, Some(0), "{same:?}");
    let expected = format!(
        "a: {path}\nb: {}\nthe packs hold the same\n",
        copy.to_string_lossy()
    );
    assert_eq!(same.stdout, expected);
    let value = reisko_on("diff", &[&pack, &copy], "--json")?.json()?;
    assert_eq!(value["schema"], json!(1));
    assert_eq!(value["kind"], json!("diff"));
    assert_eq!(value["identical"], json!(true));
    assert_eq!(value["manifest"], json!([]));
    assert_eq!(value["settings"], json!([]));
    let blocks = json!({
        "compared": 24, "different": 0, "only_a": 0, "only_b": 0, "other_shape": 0,
    });
    assert_eq!(value["blocks"], blocks);
    let none = json!({ "different": 0, "largest": 0.0, "differences": [] });
    assert_eq!(value["frequencies"], none);
    assert_eq!(value["values"], none);
    Ok(())
}

/// Returns another version of the tiny pack: other settings, one flop less,
/// one flop with another exploitability, and other numbers in two blocks.
fn another_version(bytes: &[u8], info: &PackInfo) -> TestResult<Vec<u8>> {
    let flop = flop_ids("4c 7d Kh")?;
    let gone = flop_ids("2c 9c Tc")?;
    let hand = place(flop, "Ad Kd")?;
    let outside = place(flop, "2h 2d")?;
    let mut settings = info.settings().clone();
    settings["name"] = json!("tiny-2");
    settings["solve"]["target"] = json!(0.002);
    settings["rake"]["cap"] = Value::Null;
    let other = PackInfo::new("9.9.9", "2027-01-01")
        .with_settings(settings)
        .with_license(info.license())
        .with_origin(info.generated_by(), "tiny-2.json");
    let other = info
        .exploitabilities()
        .filter(|(stated, _)| *stated != gone)
        .fold(other, |other, (stated, share)| {
            other.with_exploitability(stated, if stated == flop { 0.5 * share } else { share })
        });
    rebuilt(bytes, &other, |key, block| {
        if key.flop() == gone {
            None
        } else if key == Key::new(flop, 0, BlockKind::FREQUENCIES).ok()? {
            let mut numbers = FrequencyBlock::parse(block).ok()?.decode().ok()?;
            numbers[2 * hand] = 0.75;
            numbers[2 * hand + 1] = 0.25;
            numbers[2 * outside] = 0.625;
            numbers[2 * outside + 1] = 0.375;
            FrequencyBlock::encode(&numbers, 2, Precision::Bits8).ok()
        } else if key == Key::new(flop, 1, BlockKind::VALUES).ok()? {
            // A block without the values of the hands, and no block at all
            // for the same decision of the other flop.
            ValueBlock::encode(&vec![0.0; 2 * 1_176], 2, Precision::Bits16).ok()
        } else if key == Key::new(flop, 9, BlockKind::VALUES).ok()? {
            None
        } else {
            Some(block.to_vec())
        }
    })
}

#[test]
fn diff_compares_settings_flops_and_numbers() -> TestResult {
    let directory = directory("diff")?;
    let pack = tiny_pack(&directory)?;
    let bytes = fs::read(&pack)?;
    let info = Pack::parse(&bytes)?.manifest().info().clone();
    let second = directory.join("second.pack");
    fs::write(&second, another_version(&bytes, &info)?)?;

    let value = reisko_on("diff", &[&pack, &second], "--json --top 3")?.json()?;
    assert_eq!(value["identical"], json!(false));
    let manifest = json!([
        { "field": "generated", "a": DATE, "b": "2027-01-01" },
        { "field": "origin.job", "a": "tiny.json", "b": "tiny-2.json" },
        { "field": "solver_version", "a": solver_version(), "b": "9.9.9" },
    ]);
    assert_eq!(value["manifest"], manifest);
    let settings = json!([
        { "field": "name", "a": "tiny", "b": "tiny-2" },
        { "field": "rake.cap", "a": 4, "b": null },
        { "field": "solve.target", "a": 0.005, "b": 0.002 },
    ]);
    assert_eq!(value["settings"], settings);
    let flops = json!({
        "both": 2, "only_a": ["2c9cTc"], "only_b": [], "other_exploitability": ["4c7dKh"],
    });
    assert_eq!(value["flops"], flops);
    let blocks = json!({
        "compared": 15, "different": 2, "only_a": 1, "only_b": 0, "other_shape": 0,
    });
    assert_eq!(value["blocks"], blocks);

    // Two hands have other frequencies, with two actions each.
    assert_eq!(value["frequencies"]["different"], json!(4));
    let largest = number(&value, "/frequencies/largest")?;
    assert!(largest > 0.73 && largest < 0.75, "{largest}");
    let differences = list(&value, "/frequencies/differences")?;
    assert_eq!(differences.len(), 3);
    let first = &differences[0];
    assert_eq!(first["flop"], json!("4c7dKh"));
    assert_eq!(first["node"], json!(0));
    assert_eq!(first["hand"], json!("KdAd"));
    assert_eq!(
        first["b"],
        json!(if first["action"] == json!(0) {
            0.75
        } else {
            0.25
        })
    );
    assert_eq!(first["difference"], json!(largest));
    assert_eq!(differences[2]["hand"], json!("2d2h"));
    assert_eq!(differences[2]["difference"], json!(0.125));
    // All values of the block at node 1 differ: the 16 hands of the range
    // by their values, and the other hands by the small error with which
    // the first pack stores their value of 0.
    assert_eq!(value["values"]["different"], json!(2 * 1_176));
    assert_eq!(list(&value, "/values/differences")?.len(), 3);
    assert_eq!(value["values"]["differences"][0]["node"], json!(1));
    assert_eq!(value["values"]["differences"][0]["b"], json!(0.0));

    // As text, and the other way around.
    let text = reisko_on("diff", &[&second, &pack], "--top 1")?;
    assert_eq!(text.status, Some(0));
    let lines: Vec<&str> = text.stdout.lines().collect();
    assert_eq!(lines[2], "manifest: 3 fields differ");
    assert_eq!(lines[3], "  generated: \"2027-01-01\" | \"2026-12-23\"");
    assert_eq!(lines[6], "settings: 3 fields differ");
    assert_eq!(lines[8], "  rake.cap: null | 4");
    assert_eq!(lines[10], "flops: 2 in both, 0 only in a, 1 only in b");
    assert_eq!(lines[11], "  only in b: 2c9cTc");
    assert_eq!(lines[12], "  with another exploitability: 4c7dKh");
    assert_eq!(
        lines[13],
        "blocks of the flops in both: 15 compared, 2 of them differ; 0 only in a, 1 only in b, \
         0 of another shape"
    );
    assert!(lines[14].starts_with("frequencies: 4 differ, the largest difference is 0.74"));
    assert!(
        lines[15].starts_with("  4c7dKh node 0 hand KdAd action "),
        "{}",
        lines[15]
    );
    assert!(lines[16].starts_with("values: 2352 differ, the largest difference is "));
    assert!(
        lines[17].starts_with("  4c7dKh node 1 hand "),
        "{}",
        lines[17]
    );
    assert_eq!(lines.len(), 18);
    Ok(())
}

#[test]
fn verify_finds_a_block_that_no_reader_reads() -> TestResult {
    let fixture = Fixture::new("verify-encoding")?;
    // The first entry of the index is the first block of the flop 2c9cTc.
    // Its encoding becomes a number that no version knows. Every checksum
    // and hash of the pack fits, so the pack parses.
    let changed = with_unknown_encoding(&fixture.bytes, 0)?;
    assert!(!Pack::parse(&changed)?.entries()[0].encoding().is_known());
    let path = fixture.write("encoding", &changed, None)?;

    let (run, value) = verify(&path, "--all")?;
    assert_eq!(run.status, Some(1), "{run:?}");
    assert_eq!(value["valid"], json!(false));
    let found = problems(&value)?;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        (found[0].0.as_str(), found[0].1.as_str()),
        ("blocks", "2c9cTc")
    );
    assert_eq!(
        found[0].2,
        "the block is stored in an encoding that this version does not read"
    );
    assert_eq!(value["problems"][0]["node"], json!(0));
    // The flop is not solved again. The two others are.
    assert_eq!(value["accuracy"]["of"], json!(2));

    // `inspect` says that the block is there and cannot be read.
    let unread = reisko_on("inspect", &[&path], "--flop 2c9cTc --node 0")?;
    assert_eq!(unread.status, Some(1), "{unread:?}");
    assert!(
        unread.stderr.contains(
            "the pack holds the node 0 of the flop 2c9cTc, but the block is stored in an \
             encoding that this version does not read"
        ),
        "{unread:?}"
    );
    // The other flops of the pack are shown as before.
    let shown = reisko_on("inspect", &[&path], "--flop Ks7d4c")?;
    assert_eq!(shown.status, Some(0), "{shown:?}");
    Ok(())
}

#[test]
fn inspect_tells_a_missing_flop_from_a_missing_node() -> TestResult {
    let fixture = Fixture::new("inspect-missing")?;
    // A pack without the blocks of the node 9 of one flop.
    let flop = flop_ids("4c 7d Kh")?;
    let without = rebuilt(&fixture.bytes, &fixture.info, |key, block| {
        (key.flop() != flop || key.node() != 9).then(|| block.to_vec())
    })?;
    let path = fixture.write("without-node", &without, None)?;
    for (arguments, message) in [
        (
            "--flop Ks7d4c --node 9",
            "the pack holds the flop 4c7dKh, but not the node 9 of it",
        ),
        ("--flop AsAd2c", "the pack does not hold the flop 2cAdAh"),
    ] {
        let failed = reisko_on("inspect", &[&path], arguments)?;
        assert_eq!(failed.status, Some(1), "{arguments}: {failed:?}");
        assert_eq!(failed.stdout, "", "{arguments}");
        assert!(failed.stderr.contains(message), "{arguments}: {failed:?}");
        assert_eq!(failed.stderr.lines().count(), 1, "{arguments}");
    }
    // The node 0 of the flop is still there.
    let shown = reisko_on("inspect", &[&path], "--flop Ks7d4c")?;
    assert_eq!(shown.status, Some(0), "{shown:?}");
    Ok(())
}

/// Generates the tiny job, and the tiny job with a check of the
/// exploitability after every iteration, into a directory. Returns the
/// paths of the two packs.
fn packs_of_both_schedules(directory: &Path) -> TestResult<[PathBuf; 2]> {
    let tiny = tiny_pack(directory)?;
    let pack = directory.join("every.pack");
    result(&generate(&tiny_checked_every(directory, 1)?, &pack, "")?)?;
    Ok([tiny, pack])
}

#[test]
fn the_check_interval_of_a_pack_is_shown_and_compared() -> TestResult {
    let directory = directory("pack-interval")?;
    let [tiny, pack] = packs_of_both_schedules(&directory)?;

    // `inspect` shows the job of the manifest with its interval, as JSON
    // and as text. The job of the tiny pack does not have the field.
    let shown = reisko_on("inspect", &[&pack], "--json")?.json()?;
    assert_eq!(shown["job"]["solve"]["check_interval"], json!(1));
    let text = reisko_on("inspect", &[&pack], "")?;
    let lines = "\n      \"max_iterations\": 200,\n      \"check_interval\": 1,\n";
    assert!(text.stdout.contains(lines), "{}", text.stdout);
    let plain = reisko_on("inspect", &[&tiny], "--json")?.json()?;
    assert_eq!(plain["job"]["solve"].get("check_interval"), None);
    assert!(
        !reisko_on("inspect", &[&tiny], "")?
            .stdout
            .contains("check_interval")
    );

    // `diff` lists the interval among the settings that differ. The two
    // packs state the same name of their job file.
    let value = reisko_on("diff", &[&tiny, &pack], "--json")?.json()?;
    assert_eq!(value["identical"], json!(false));
    assert_eq!(value["manifest"], json!([]));
    assert_eq!(
        value["settings"],
        json!([{ "field": "solve.check_interval", "a": null, "b": 1 }])
    );
    assert_eq!(
        value["flops"]["other_exploitability"],
        json!(["2c9cTc", "3c8d8h", "4c7dKh"])
    );

    // A manifest with an interval of 0 holds no job.
    let bytes = fs::read(&pack)?;
    let info = Pack::parse(&bytes)?.manifest().info().clone();
    let mut settings = info.settings().clone();
    settings["solve"]["check_interval"] = json!(0);
    let zero = directory.join("zero.pack");
    fs::write(&zero, rebuilt(&bytes, &info.with_settings(settings), keep)?)?;
    let run = reisko_on("inspect", &[&zero], "")?;
    assert_eq!(run.status, Some(1), "{run:?}");
    assert!(
        run.stderr
            .contains("solve.check_interval: the interval is at least 1 iteration"),
        "{run:?}"
    );
    Ok(())
}

#[test]
fn verify_solves_a_flop_again_with_the_check_interval_of_its_job() -> TestResult {
    let directory = directory("verify-interval")?;
    let [tiny, pack] = packs_of_both_schedules(&directory)?;

    // `verify` solves the flops again with the interval of the job in the
    // manifest, and finds what is stored.
    let (run, value) = verify(&pack, "--all")?;
    assert_eq!(run.status, Some(0), "{run:?}");
    assert_eq!(problems(&value)?, []);
    for flop in list(&value, "/accuracy/flops")? {
        let iterations = number(flop, "/iterations")?;
        assert!((1.0..10.0).contains(&iterations), "{flop}");
    }

    // The same blocks under a manifest without the interval: the job of
    // that manifest has predicted checks, whose solves end later with
    // other numbers. Every flop is found.
    let bytes = fs::read(&pack)?;
    let info = Pack::parse(&bytes)?.manifest().info().clone();
    let mut settings = info.settings().clone();
    settings["solve"]
        .as_object_mut()
        .ok_or("an object")?
        .remove("check_interval");
    let without = directory.join("without.pack");
    let restated = info.clone().with_settings(settings.clone());
    fs::write(&without, rebuilt(&bytes, &restated, keep)?)?;
    // The flops whose new solve reaches another exploitability than the
    // manifest states. Their frequencies and values differ too.
    let inaccurate = |value: &Value| -> TestResult<Vec<String>> {
        let found = problems(value)?;
        assert!(found.iter().all(|(check, _, _)| check == "accuracy"));
        Ok(found
            .into_iter()
            .filter(|(_, _, reason)| reason.starts_with("the manifest states an exploitability"))
            .map(|(_, flop, _)| flop)
            .collect())
    };
    let (run, value) = verify(&without, "--all")?;
    assert_eq!(run.status, Some(1), "{run:?}");
    assert_eq!(inaccurate(&value)?, ["2c9cTc", "3c8d8h", "4c7dKh"]);

    // And the blocks of the tiny pack under a manifest with an interval
    // of 1 are not what that job computes either.
    let tiny_bytes = fs::read(&tiny)?;
    let tiny_info = Pack::parse(&tiny_bytes)?.manifest().info().clone();
    let claimed = directory.join("claimed.pack");
    let restated = tiny_info.clone().with_settings(info.settings().clone());
    fs::write(&claimed, rebuilt(&tiny_bytes, &restated, keep)?)?;
    let (run, value) = verify(&claimed, "--all")?;
    assert_eq!(run.status, Some(1), "{run:?}");
    assert_eq!(inaccurate(&value)?, ["2c9cTc", "3c8d8h", "4c7dKh"]);

    // An interval of 10 ends the solves of this job where the predicted
    // checks end them, with the same numbers. So the blocks of the tiny
    // pack are what the job with that interval computes.
    settings["solve"]["check_interval"] = json!(10);
    let tenth = directory.join("tenth.pack");
    let restated = tiny_info.with_settings(settings);
    fs::write(&tenth, rebuilt(&tiny_bytes, &restated, keep)?)?;
    let (run, value) = verify(&tenth, "--all")?;
    assert_eq!(run.status, Some(0), "{run:?}");
    assert_eq!(problems(&value)?, []);
    Ok(())
}

#[test]
fn verify_solves_within_its_own_limits() -> TestResult {
    let fixture = Fixture::new("verify-limits")?;
    // A manifest whose job never reaches its target and allows 10^15
    // iterations. Solving a flop of it again would not end.
    let mut settings = fixture.info.settings().clone();
    settings["solve"]["target"] = json!(0.0);
    settings["solve"]["max_iterations"] = json!(1_000_000_000_000_000_u64);
    let endless = fixture.info.clone().with_settings(settings);
    let path = fixture.write("endless", &rebuilt(&fixture.bytes, &endless, keep)?, None)?;
    let (run, value) = verify(&path, "--allow-missed")?;
    assert_eq!(run.status, Some(1), "{run:?}");
    let found = problems(&value)?;
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, "accuracy");
    assert_eq!(
        found[0].2,
        "the job of the pack allows 1000000000000000 iterations for a flop, above the limit of \
         1000; give a higher limit with --max-iterations to solve its flops again, or --sample \
         0 to leave this check out"
    );
    // No flop was solved again: no result and no progress line.
    assert_eq!(value["accuracy"], Value::Null);
    assert!(!run.stderr.contains("solving the flop again"), "{run:?}");
    // Without the accuracy check the other checks run as before.
    let (run, _) = verify(&path, "--sample 0 --allow-missed")?;
    assert_eq!(run.status, Some(0), "{run:?}");

    // The limit is that of the command line, also for a real pack: the
    // tiny job allows 200 iterations.
    let path = fixture.write("tiny", &fixture.bytes, Some(&fixture.report))?;
    let (run, value) = verify(&path, "--max-iterations 199")?;
    assert_eq!(run.status, Some(1), "{run:?}");
    assert!(problems(&value)?[0].2.starts_with(
        "the job of the pack allows 200 iterations for a flop, above the limit of 199;"
    ));
    let (run, _) = verify(&path, "--max-iterations 200")?;
    assert_eq!(run.status, Some(0), "{run:?}");

    // A flop that needs more memory than the limit is not solved either.
    let (run, value) = verify(&path, "--all --memory-limit 20kB")?;
    assert_eq!(run.status, Some(1), "{run:?}");
    let found = problems(&value)?;
    assert_eq!(found.len(), 3, "{found:?}");
    for (check, _, reason) in &found {
        assert_eq!(check, "accuracy");
        assert!(
            reason.starts_with("the solve of the flop needs "),
            "{reason}"
        );
        assert!(
            reason.contains(
                " bytes, above the limit of 20000 bytes; give a higher limit with --memory-limit"
            ),
            "{reason}"
        );
    }
    assert_eq!(value["accuracy"], Value::Null);
    assert!(!run.stderr.contains("solving the flop again"), "{run:?}");
    let (run, _) = verify(&path, "--all --memory-limit 1GiB")?;
    assert_eq!(run.status, Some(0), "{run:?}");
    Ok(())
}

#[test]
fn verify_compares_the_date_and_the_version_of_a_report() -> TestResult {
    let fixture = Fixture::new("verify-report-origin")?;
    let version = format!("\"solver_version\": \"{}\"", solver_version());
    for (old, new, reason) in [
        (
            format!("\"generated\": \"{DATE}\""),
            "\"generated\": \"1999-01-01\"",
            format!("the report states the date 1999-01-01, and the manifest states {DATE}"),
        ),
        (
            version,
            "\"solver_version\": \"9.9.9\"",
            format!(
                "the report states the solver version 9.9.9, and the manifest states {}",
                solver_version()
            ),
        ),
    ] {
        let report = fixture.report.replace(&old, new);
        assert_ne!(report, fixture.report);
        let path = fixture.write("origin", &fixture.bytes, Some(&report))?;
        let (run, value) = verify(&path, "--sample 0")?;
        assert_eq!(run.status, Some(1), "{run:?}");
        let found = problems(&value)?;
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(
            (found[0].0.as_str(), found[0].2.as_str()),
            ("report", reason.as_str())
        );
    }
    // A pack of another date with the report of this one.
    let later = restated(&fixture.info, solver_version(), "2027-01-01");
    let path = fixture.write(
        "later",
        &rebuilt(&fixture.bytes, &later, keep)?,
        Some(&fixture.report),
    )?;
    let (run, value) = verify(&path, "--sample 0")?;
    assert_eq!(run.status, Some(1), "{run:?}");
    assert!(
        problems(&value)?[0]
            .2
            .starts_with("the report states the date ")
    );
    Ok(())
}

#[test]
fn a_message_quotes_a_bounded_part_of_a_report() -> TestResult {
    let fixture = Fixture::new("long-report")?;
    // A report whose schema is a text of 300,000 characters.
    let long = format!("{{\"schema\": \"{}\"}}", "x".repeat(300_000));
    let path = fixture.write("long", &fixture.bytes, Some(&long))?;
    let run = reisko_on("verify", &[&path], "--sample 0 --json")?;
    assert_eq!(run.status, Some(1), "{}", run.stderr.len());
    let value: Value = serde_json::from_str(&run.stdout)?;
    let found = problems(&value)?;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, "report");
    let quoted = found[0].2.matches('x').count();
    assert!((100..=200).contains(&quoted), "{quoted}");
    // Both streams stay small.
    assert!(run.stdout.len() < 2_000, "{}", run.stdout.len());
    assert!(run.stderr.len() < 2_000, "{}", run.stderr.len());

    // A report that is far larger than any report is not read in full.
    let huge = format!("{{\"schema\": \"{}\"}}", "x".repeat(17 << 20));
    let path = fixture.write("huge", &fixture.bytes, Some(&huge))?;
    let run = reisko_on("verify", &[&path], "--sample 0 --json")?;
    assert_eq!(run.status, Some(1));
    let value: Value = serde_json::from_str(&run.stdout)?;
    assert!(
        problems(&value)?[0]
            .2
            .ends_with(" is longer than the 16777216 bytes of the largest report"),
        "{:?}",
        problems(&value)?
    );
    Ok(())
}

#[test]
fn a_pack_of_a_job_with_a_number_of_threads_is_refused_with_the_field() -> TestResult {
    let fixture = Fixture::new("old-job")?;
    // The job of the pack as the tool writes it now has no such field.
    assert_eq!(fixture.info.settings()["solve"]["threads"], Value::Null);
    assert_eq!(
        fixture.info.settings()["solve"]["memory_limit"],
        json!(1_u64 << 30)
    );

    // A pack as an earlier form of the tool wrote it: the job in its
    // manifest holds a number of threads. Its bytes are a valid pack.
    let mut settings = fixture.info.settings().clone();
    settings["solve"]["threads"] = json!(1);
    let old = fixture.info.exploitabilities().fold(
        PackInfo::new(fixture.info.solver_version(), fixture.info.generated())
            .with_settings(settings)
            .with_license(fixture.info.license())
            .with_origin(fixture.info.generated_by(), fixture.info.job()),
        |info, (flop, share)| info.with_exploitability(flop, share),
    );
    let bytes = rebuilt(&fixture.bytes, &old, keep)?;
    let path = fixture.write("old", &bytes, Some(&fixture.report))?;
    Pack::parse(&bytes)?;

    // The reader does not read the job, so it reads the pack as before.
    let reader = PackReader::open(&path)?;
    let flop = [
        "Ks".parse::<Card>()?,
        "7d".parse::<Card>()?,
        "4c".parse::<Card>()?,
    ];
    let hand = ["Ah".parse::<Card>()?, "Ad".parse::<Card>()?];
    assert!(reader.frequencies(flop, 0, hand)?.is_found());

    // The commands that read the job of a pack refuse it. The message
    // names the field, so it says what is old about the pack.
    let not_a_job = "the settings of the manifest are not a job: the job file cannot be read: \
                     unknown field `threads`";
    let (run, value) = verify(&path, "--sample 0")?;
    assert_eq!(run.status, Some(1));
    let found = problems(&value)?;
    assert_eq!(found[0].0, "manifest");
    assert!(found[0].2.starts_with(not_a_job), "{found:?}");
    for (command, arguments) in [
        ("inspect", ""),
        ("coverage", ""),
        ("evaluate", "--flop Ks7d4c --hand AhAd"),
        ("range", "--flop Ks7d4c"),
    ] {
        let run = reisko_on(command, &[&path], arguments)?;
        assert_eq!(run.status, Some(1), "{command}: {run:?}");
        assert_eq!(run.stdout, "", "{command}");
        assert!(run.stderr.contains(not_a_job), "{command}: {run:?}");
        assert_eq!(run.stderr.lines().count(), 1, "{command}: {run:?}");
    }
    Ok(())
}
