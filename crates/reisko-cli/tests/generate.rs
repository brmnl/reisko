//! Tests of `reisko generate` and `reisko resume`. They run the built
//! command on a tiny job.

mod common;

use std::fs;
use std::path::Path;

use common::{
    DATE, Run, TINY, TINY_TEXT, TestResult, directory, generate, generate_in, job_with_a_miss,
    list, number, reisko_args, result, with_suffix,
};
use reisko_cards::{Card, canonical_flop};
use reisko_cfr::Discount;
use reisko_cli::Job;
use reisko_postflop::Solver;
use reisko_reader::{Lookup, PackReader};
use reisko_store::{Pack, PackInfo, PackWriter, Precision};
use reisko_tree::{NodeKind, Street};
use serde_json::{Value, json};

/// Runs `reisko resume` on a work directory with more arguments. The run
/// has two threads unless the arguments say otherwise.
fn resume(work: &Path, arguments: &str) -> TestResult<Run> {
    resume_to(work, None, arguments)
}

/// Like [`resume`], with the path of the pack if one is given.
fn resume_to(work: &Path, out: Option<&Path>, arguments: &str) -> TestResult<Run> {
    let work = work.to_string_lossy();
    let out = out.map(Path::to_string_lossy);
    let mut all = vec!["resume", &work];
    if let Some(out) = &out {
        all.extend(["--out", out]);
    }
    all.extend(arguments.split_whitespace());
    if !arguments.contains("--threads") {
        all.extend(["--threads", "2"]);
    }
    reisko_args(&all)
}

/// Checks that a run failed with an error on standard error that holds the
/// given text, and wrote nothing to standard output.
fn refused(run: &Run, status: i32, message: &str) {
    assert_eq!(run.status, Some(status), "{run:?}");
    assert_eq!(run.stdout, "", "{run:?}");
    let error = run.stderr.lines().find(|line| line.starts_with("error: "));
    assert!(error.is_some(), "{run:?}");
    assert!(run.stderr.contains(message), "{run:?}");
}

/// Returns the names of the files of a directory, sorted.
fn files(directory: &Path) -> TestResult<Vec<String>> {
    let mut names = Vec::new();
    for entry in fs::read_dir(directory)? {
        names.push(entry?.file_name().to_string_lossy().into_owned());
    }
    names.sort();
    Ok(names)
}

/// Generates the tiny job in one run and returns the bytes of the pack and
/// of its report.
fn uninterrupted(directory: &Path) -> TestResult<(Vec<u8>, Vec<u8>)> {
    let pack = directory.join("whole.pack");
    result(&generate(TINY, &pack, "")?)?;
    Ok((
        fs::read(&pack)?,
        fs::read(with_suffix(&pack, ".report.json"))?,
    ))
}

#[test]
fn generate_reports_what_it_does() -> TestResult {
    let directory = directory("output")?;
    let pack = directory.join("tiny.pack");
    let run = generate(TINY, &pack, "")?;
    let output = result(&run)?;
    let bytes = fs::read(&pack)?;
    let report = with_suffix(&pack, ".report.json");

    // The result on standard output.
    assert_eq!(output["schema"], json!(1));
    assert_eq!(output["kind"], json!("generate"));
    assert_eq!(output["job"], json!("tiny"));
    assert_eq!(output["complete"], json!(true));
    assert_eq!(output["work"], Value::Null);
    assert_eq!(output["pack"], json!(pack.to_string_lossy()));
    assert_eq!(output["report"], json!(report.to_string_lossy()));
    assert_eq!(output["pack_bytes"], json!(bytes.len()));
    assert_eq!(output["threads"], json!(2));
    let flops = json!({
        "count": 3, "solved": 3, "solved_in_this_run": 3, "missed_target": 0, "missed": []
    });
    assert_eq!(output["flops"], flops);
    assert_eq!(output["exploitability_share"]["target"], json!(0.005));
    let worst = number(&output, "/exploitability_share/worst")?;
    let mean = number(&output, "/exploitability_share/mean")?;
    assert!(mean > 0.0 && mean <= worst && worst <= 0.005);

    // The work directory is removed when the pack is written. Only the pack
    // and its report are left.
    assert_eq!(files(&directory)?, ["tiny.pack", "tiny.pack.report.json"]);

    // Progress on standard error: a line for the start, one for every
    // flop, a summary and the files that were written.
    let lines: Vec<&str> = run.stderr.lines().collect();
    assert_eq!(lines.len(), 6, "{}", run.stderr);
    assert_eq!(
        lines[0],
        "tiny: 3 flops, 0 found in the work directory, 3 to solve with 2 threads"
    );
    let starts = ["[1/3] 4c7dKh: ", "[2/3] 3c8d8h: ", "[3/3] 2c9cTc: "];
    for (line, start) in lines[1..4].iter().zip(starts) {
        assert!(line.starts_with(start), "{line}");
        assert!(line.contains(" percent of the pot after "), "{line}");
        assert!(line.contains(" iterations in "), "{line}");
        assert!(line.contains("; worst so far 0."), "{line}");
        assert!(
            line.contains("; about ") && line.ends_with(" left"),
            "{line}"
        );
        assert!(!line.contains("above the target"), "{line}");
    }
    assert_eq!(lines[4], "3 of 3 flops solved");
    assert!(lines[5].starts_with("wrote "), "{}", lines[5]);
    assert!(lines[5].contains(&format!(" with {} bytes and ", bytes.len())));

    // The size is what `estimate` predicts, apart from the manifest, whose
    // numbers have other digits.
    let estimate = reisko_args(&["estimate", TINY, "--no-calibration"])?.json()?;
    let predicted = number(&estimate, "/storage/pack_bytes")?;
    assert!((predicted - number(&output, "/pack_bytes")?).abs() < 64.0);
    Ok(())
}

#[test]
fn a_generated_pack_reads_back_as_the_solver_solved_it() -> TestResult {
    let directory = directory("end-to-end")?;
    let pack = directory.join("tiny.pack");
    result(&generate(TINY, &pack, "")?)?;

    // The manifest: all settings, the solver version, the date, the
    // exploitability of every flop, and the license and origin of the job.
    let job = Job::parse(TINY_TEXT)?;
    let reader = PackReader::open(&pack)?;
    let info = reader.manifest().info();
    assert_eq!(info.settings(), &job.to_value());
    assert_eq!(info.solver_version(), env!("CARGO_PKG_VERSION"));
    assert_eq!(info.generated(), DATE);
    assert_eq!(info.license(), "CC-BY-4.0");
    assert_eq!(info.generated_by(), "Example Lab");
    assert_eq!(info.job(), "tiny.json");
    assert_eq!(info.exploitabilities().count(), 3);

    // The report next to the pack says what every flop reached.
    let report: Value = serde_json::from_slice(&fs::read(with_suffix(&pack, ".report.json"))?)?;
    assert_eq!(report["schema"], json!(1));
    assert_eq!(report["kind"], json!("report"));
    assert_eq!(report["job"], json!("tiny"));
    assert_eq!(report["generated"], json!(DATE));
    assert_eq!(report["solver_version"], json!(env!("CARGO_PKG_VERSION")));
    assert_eq!(report["target"], json!(0.005));
    assert_eq!(report["max_iterations"], json!(200));
    let reported = list(&report, "/flops")?;
    assert_eq!(reported.len(), 3);

    // Every flop is solved again here, as the command solves it, and every
    // lookup of the reader is compared with the solver.
    let mut lookups = 0;
    for (flop, reported) in job.flops().iter().zip(reported) {
        let subgame = job.subgame(*flop)?;
        let mut solver = Solver::with_memory_limit(subgame, Discount::dcfr(), job.memory_limit())?;
        let reached = solver.solve(&job.solve_options());
        assert!(reached.converged());
        let share = reached.exploitability_share();
        assert_eq!(info.exploitability(flop.map(Card::id)), Some(share));
        assert_eq!(reported["exploitability_share"], json!(share));
        assert_eq!(reported["iterations"], json!(reached.iterations()));
        assert_eq!(reported["converged"], json!(true));
        lookups += compare(&reader, &solver, *flop)?;
    }
    // Four decisions on each of three flops. The first flop leaves 12 and
    // 16 hands, the others 16 and 16.
    assert_eq!(lookups, 2 * (12 + 16) + 4 * (16 + 16));

    // A hand that is not in a range plays every action equally often and
    // has the value 0.
    let first = job.flops()[0];
    let outside = Card::parse_list("2h 2d")?;
    let outside = [outside[0], outside[1]];
    assert_eq!(
        reader.frequencies(first, 0, outside)?,
        Lookup::Found(vec![0.5, 0.5])
    );
    let values = reader.values(first, 0, outside)?.found().ok_or("values")?;
    assert!(values.iter().all(|value| value.abs() < 0.01), "{values:?}");

    // A flop with other suits is found through its canonical form: the job
    // file says "Ks 7d 4c", and the pack holds 4c7dKh.
    let actual = Card::parse_list("Ks 7d 4c")?;
    let actual = [actual[0], actual[1], actual[2]];
    let (canonical, renaming) = canonical_flop(actual);
    assert_eq!(canonical, first);
    let hand = Card::parse_list("Ad Kd")?;
    let renamed = [renaming.apply(hand[0]), renaming.apply(hand[1])];
    let found = reader.frequencies(actual, 0, [hand[0], hand[1]])?;
    assert!(found.is_found());
    assert_eq!(found, reader.frequencies(canonical, 0, renamed)?);
    Ok(())
}

/// Compares every lookup of a flop in a pack with the solver: the
/// frequencies and the values of every hand of the acting player at every
/// decision of the flop, within the error of the quantization. Returns the
/// number of hands that were compared.
fn compare(reader: &PackReader, solver: &Solver, flop: [Card; 3]) -> TestResult<usize> {
    // The tiny job stores frequencies with 8 bits and values with 16.
    let frequency_bits = Precision::Bits8;
    let value_bits = Precision::Bits16;
    let subgame = solver.subgame();
    let mut lookups = 0;
    for (id, node) in subgame.tree().nodes().iter().enumerate() {
        let NodeKind::Decision {
            player, children, ..
        } = node.kind()
        else {
            continue;
        };
        let number = u32::try_from(id)?;
        let hands = subgame.hands(*player);
        // A decision after the flop is not in the pack.
        if node.street() != Street::Flop {
            assert_eq!(
                reader.frequencies(flop, number, hands[0])?,
                Lookup::NotCovered
            );
            assert_eq!(reader.values(flop, number, hands[0])?, Lookup::NotCovered);
            continue;
        }
        let strategy = solver.strategy(id).ok_or("a strategy")?;
        let values = solver.action_values(id).ok_or("values")?;
        // The values of a block span the values of all its hands and the 0
        // of the hands that are not in the range.
        let mut low = 0.0_f64;
        let mut high = 0.0_f64;
        for action in 0..children.len() {
            for value in values.action(action).ok_or("an action")? {
                low = low.min(*value);
                high = high.max(*value);
            }
        }
        let frequency_bound = frequency_bits.frequency_error(children.len()) + 1e-12;
        let value_bound = value_bits.value_error() * (high - low) + 1e-9;
        for (index, hand) in hands.iter().enumerate() {
            let stored = reader.frequencies(flop, number, *hand)?.found();
            let stored = stored.ok_or("the pack holds every decision of the flop")?;
            let exact = strategy.hand(index).ok_or("a hand")?;
            assert_eq!(stored.len(), exact.len());
            for (stored, exact) in stored.iter().zip(&exact) {
                assert!(
                    (stored - exact).abs() <= frequency_bound,
                    "{stored} and {exact}"
                );
            }
            let stored = reader.values(flop, number, *hand)?.found();
            let stored = stored.ok_or("the pack holds the values of every decision")?;
            let exact = values.hand(index).ok_or("a hand")?;
            for (stored, exact) in stored.iter().zip(&exact) {
                assert!(
                    (stored - exact).abs() <= value_bound,
                    "{stored} and {exact}"
                );
            }
            lookups += 1;
        }
    }
    Ok(lookups)
}

#[test]
fn a_resumed_job_gives_the_same_pack_byte_for_byte() -> TestResult {
    let directory = directory("resume")?;
    let (whole_pack, whole_report) = uninterrupted(&directory)?;

    // The same job in three slices of one flop, with another number of
    // threads in every slice.
    let pack = directory.join("sliced.pack");
    let work = with_suffix(&pack, ".work");
    let first = generate(TINY, &pack, "--max-flops 1")?;
    let output = result(&first)?;
    assert_eq!(output["complete"], json!(false));
    assert_eq!(output["pack"], Value::Null);
    assert_eq!(output["report"], Value::Null);
    assert_eq!(output["pack_bytes"], Value::Null);
    assert_eq!(output["work"], json!(work.to_string_lossy()));
    let flops = json!({
        "count": 3, "solved": 1, "solved_in_this_run": 1, "missed_target": 0, "missed": []
    });
    assert_eq!(output["flops"], flops);
    assert!(!pack.exists());
    assert_eq!(files(&work)?, ["4c7dKh.part", "job.json", "state.json"]);
    let lines: Vec<&str> = first.stderr.lines().collect();
    assert_eq!(lines.len(), 4, "{}", first.stderr);
    assert_eq!(lines[2], "1 of 3 flops solved");
    let hint = format!(
        "the job is not complete; go on with `reisko resume {}`",
        work.to_string_lossy()
    );
    assert_eq!(lines[3], hint);

    // The work directory holds the full job and the date.
    let job = Job::parse(TINY_TEXT)?;
    assert_eq!(fs::read_to_string(work.join("job.json"))?, job.to_json());
    let state: Value = serde_json::from_slice(&fs::read(work.join("state.json"))?)?;
    let expected = json!({
        "schema": 1,
        "kind": "work",
        "job_file": "tiny.json",
        "date": DATE,
        "solver_version": env!("CARGO_PKG_VERSION"),
    });
    assert_eq!(state, expected);

    let second = resume(&work, "--max-flops 1 --threads 1")?;
    let output = result(&second)?;
    assert_eq!(output["complete"], json!(false));
    assert_eq!(output["threads"], json!(1));
    assert_eq!(output["flops"]["solved"], json!(2));
    assert_eq!(output["flops"]["solved_in_this_run"], json!(1));
    let start = "tiny: 3 flops, 1 found in the work directory, 2 to solve with 1 thread";
    assert_eq!(second.stderr.lines().next(), Some(start));
    assert!(
        second.stderr.contains("\n[2/3] 3c8d8h: "),
        "{}",
        second.stderr
    );
    assert!(!pack.exists());

    let third = resume(&work, "--threads 3")?;
    let output = result(&third)?;
    assert_eq!(output["complete"], json!(true));
    assert_eq!(output["pack"], json!(pack.to_string_lossy()));
    assert_eq!(output["flops"]["solved"], json!(3));
    assert_eq!(output["flops"]["solved_in_this_run"], json!(1));
    assert!(
        third.stderr.contains("\n[3/3] 2c9cTc: "),
        "{}",
        third.stderr
    );
    assert!(!work.exists());

    // The pack and the report are the same bytes as those of the job that
    // ran through.
    assert_eq!(fs::read(&pack)?, whole_pack);
    assert_eq!(fs::read(with_suffix(&pack, ".report.json"))?, whole_report);

    // A resume of a job with all parts solves nothing and writes the pack.
    let pack = directory.join("kept.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--keep-work")?)?;
    assert_eq!(
        files(&work)?,
        [
            "2c9cTc.part",
            "3c8d8h.part",
            "4c7dKh.part",
            "job.json",
            "state.json"
        ]
    );
    refused(
        &resume(&work, "")?,
        1,
        "exists already; give --overwrite to replace it",
    );
    let again = resume(&work, "--overwrite")?;
    let output = result(&again)?;
    assert_eq!(output["flops"]["solved_in_this_run"], json!(0));
    assert_eq!(fs::read(&pack)?, whole_pack);
    assert!(!work.exists());
    Ok(())
}

#[test]
fn a_damaged_part_is_solved_again() -> TestResult {
    let directory = directory("damaged")?;
    let (whole_pack, _) = uninterrupted(&directory)?;

    let pack = directory.join("damaged.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--max-flops 2")?)?;

    // One byte of a block of the first part is changed, and the second
    // part is cut short.
    let first = work.join("4c7dKh.part");
    let mut bytes = fs::read(&first)?;
    let middle = bytes.len() / 2;
    bytes[middle] ^= 0x01;
    fs::write(&first, &bytes)?;
    let second = work.join("3c8d8h.part");
    let bytes = fs::read(&second)?;
    fs::write(&second, &bytes[..bytes.len() - 100])?;
    // A file that a stopped run left behind does not count.
    fs::write(work.join("2c9cTc.part.tmp"), b"half a part")?;

    let run = resume(&work, "")?;
    let output = result(&run)?;
    assert_eq!(output["complete"], json!(true));
    assert_eq!(output["flops"]["solved_in_this_run"], json!(3));
    let lines: Vec<&str> = run.stderr.lines().collect();
    for (line, flop) in lines.iter().zip(["4c7dKh", "3c8d8h"]) {
        let start = format!("{flop}: the part in the work directory cannot be used (");
        assert!(line.starts_with(&start), "{line}");
        assert!(line.ends_with("); the flop is solved again"), "{line}");
    }
    assert_eq!(
        lines[2],
        "tiny: 3 flops, 0 found in the work directory, 3 to solve with 2 threads"
    );
    assert_eq!(fs::read(&pack)?, whole_pack);
    assert!(!work.exists());

    // The part of one flop under the name of another is not used either.
    let pack = directory.join("swapped.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--max-flops 1")?)?;
    fs::copy(work.join("4c7dKh.part"), work.join("3c8d8h.part"))?;
    let run = resume(&work, "")?;
    result(&run)?;
    let reason = "3c8d8h: the part in the work directory cannot be used (it is not the part \
                  of this flop); the flop is solved again";
    assert_eq!(run.stderr.lines().next(), Some(reason));
    assert_eq!(fs::read(&pack)?, whole_pack);
    Ok(())
}

#[test]
fn a_work_directory_of_another_job_is_refused() -> TestResult {
    let directory = directory("other-job")?;
    let pack = directory.join("shared.pack");
    let work = with_suffix(&pack, ".work");
    let other = job_with_a_miss(&directory)?;
    result(&generate(&other, &pack, "--max-flops 1")?)?;
    let before = files(&work)?;

    // The tiny job with the work directory of the other job.
    let message = format!(
        "error: {}: the directory holds another job, tiny-miss; give another directory with \
         --work, or remove it\n",
        work.to_string_lossy()
    );
    let run = generate(TINY, &pack, "")?;
    assert_eq!(run.status, Some(1));
    assert_eq!(run.stdout, "");
    assert_eq!(run.stderr, message);
    assert_eq!(files(&work)?, before);
    assert!(!pack.exists());

    // The same job again: it is not started twice.
    let run = generate(&other, &pack, "")?;
    refused(
        &run,
        1,
        "this job was started before; go on with `reisko resume ",
    );
    assert_eq!(files(&work)?, before);

    // With a work directory of its own the tiny job runs, and the parts of
    // the other job are not used for it.
    let own = directory.join("own-directory");
    result(&generate_in(TINY, &pack, Some(&own), "--max-flops 1")?)?;
    fs::copy(work.join("4c7dKh.part"), own.join("3c8d8h.part"))?;
    fs::copy(work.join("4c7dKh.part"), own.join("4c7dKh.part"))?;
    // The name of this work directory does not say where the pack goes.
    let run = resume(&own, "")?;
    refused(
        &run,
        1,
        "the name does not end with .work; give the path of the pack with --out",
    );
    let run = resume_to(&own, Some(&pack), "")?;
    result(&run)?;
    let lines: Vec<&str> = run.stderr.lines().collect();
    let reasons = [
        "4c7dKh: the part in the work directory cannot be used (it is the part of another job)",
        "3c8d8h: the part in the work directory cannot be used (it is not the part of this flop)",
    ];
    for (line, reason) in lines.iter().zip(reasons) {
        assert!(line.starts_with(reason), "{line}");
    }
    let (whole_pack, _) = uninterrupted(&directory)?;
    assert_eq!(fs::read(&pack)?, whole_pack);

    // A directory that is not a work directory, and paths that do not
    // exist.
    let plain = directory.join("plain.work");
    fs::create_dir_all(&plain)?;
    fs::write(plain.join("notes.txt"), "not a job")?;
    refused(&resume(&plain, "")?, 1, "state.json");
    let run = generate(TINY, &directory.join("plain"), "")?;
    refused(
        &run,
        1,
        "the path exists and is not a work directory of this version",
    );
    assert_eq!(files(&plain)?, ["notes.txt"]);
    refused(
        &resume(&directory.join("missing.work"), "")?,
        1,
        "state.json",
    );

    // A work directory of another version of the tool.
    let old = directory.join("old.pack");
    let old_work = with_suffix(&old, ".work");
    result(&generate(TINY, &old, "--max-flops 1")?)?;
    let state = fs::read_to_string(old_work.join("state.json"))?;
    let version = format!("\"solver_version\": \"{}\"", env!("CARGO_PKG_VERSION"));
    assert!(state.contains(&version));
    fs::write(
        old_work.join("state.json"),
        state.replace(&version, "\"solver_version\": \"0.0.1\""),
    )?;
    refused(
        &resume(&old_work, "")?,
        1,
        "the directory was written by version 0.0.1",
    );
    Ok(())
}

#[test]
fn an_existing_pack_is_not_overwritten_without_a_flag() -> TestResult {
    let directory = directory("overwrite")?;
    let pack = directory.join("tiny.pack");
    fs::write(&pack, b"an earlier pack")?;

    let run = generate(TINY, &pack, "")?;
    let message = format!(
        "error: {} exists already; give --overwrite to replace it\n",
        pack.to_string_lossy()
    );
    assert_eq!(run.status, Some(1));
    assert_eq!(run.stdout, "");
    assert_eq!(run.stderr, message);
    // Nothing was started and nothing was changed.
    assert_eq!(fs::read(&pack)?, b"an earlier pack");
    assert_eq!(files(&directory)?, ["tiny.pack"]);

    let (whole_pack, _) = uninterrupted(&directory)?;
    result(&generate(TINY, &pack, "--overwrite")?)?;
    assert_eq!(fs::read(&pack)?, whole_pack);

    // The pack does not depend on the directory or on the name of the
    // pack, and another date gives another manifest.
    let other = directory.join("other-day.pack");
    let other_text = other.to_string_lossy().into_owned();
    let run = reisko_args(&[
        "generate",
        TINY,
        "--out",
        &other_text,
        "--date",
        "2027-01-01",
        "--threads",
        "2",
    ])?;
    result(&run)?;
    let bytes = fs::read(&other)?;
    assert_ne!(bytes, whole_pack);
    assert_eq!(
        PackReader::open(&other)?.manifest().info().generated(),
        "2027-01-01"
    );
    Ok(())
}

#[test]
fn a_flop_that_misses_the_target_is_stored_and_named() -> TestResult {
    let directory = directory("miss")?;
    let job = job_with_a_miss(&directory)?;
    let pack = directory.join("miss.pack");
    let run = generate(&job, &pack, "")?;
    let output = result(&run)?;

    // The job goes on, and the pack is written.
    assert_eq!(output["complete"], json!(true));
    let flops = json!({
        "count": 3, "solved": 3, "solved_in_this_run": 3, "missed_target": 1,
        "missed": ["4c7dKh"]
    });
    assert_eq!(output["flops"], flops);
    assert_eq!(output["exploitability_share"]["target"], json!(0.0009));
    let worst = number(&output, "/exploitability_share/worst")?;
    assert!(worst > 0.0009 && worst < 0.0012, "{worst}");

    // The progress line of the flop and the summary name it.
    let lines: Vec<&str> = run.stderr.lines().collect();
    assert!(lines[1].starts_with("[1/3] 4c7dKh: 0.104 percent of the pot after 10 iterations in "));
    assert!(lines[1].contains(", above the target of 0.090 percent; worst so far 0.104 percent;"));
    assert!(!lines[2].contains("above the target"), "{}", lines[2]);
    assert!(!lines[3].contains("above the target"), "{}", lines[3]);
    assert_eq!(
        lines[4],
        "3 of 3 flops solved; 1 missed the target of 0.090 percent: 4c7dKh"
    );

    // The manifest and the report hold what the flop reached.
    let reader = PackReader::open(&pack)?;
    let shares: Vec<f64> = reader
        .manifest()
        .info()
        .exploitabilities()
        .map(|(_, share)| share)
        .collect();
    assert_eq!(shares.iter().filter(|share| **share > 0.0009).count(), 1);
    let report: Value = serde_json::from_slice(&fs::read(with_suffix(&pack, ".report.json"))?)?;
    let reported = list(&report, "/flops")?;
    let converged: Vec<&Value> = reported.iter().map(|flop| &flop["converged"]).collect();
    assert_eq!(converged, [&json!(false), &json!(true), &json!(true)]);
    assert_eq!(reported[0]["flop"], json!("4c7dKh"));
    assert_eq!(reported[0]["iterations"], json!(10));
    assert_eq!(reported[0]["exploitability_share"], json!(worst));

    // A strict run stops at the flop, writes no pack and keeps the part.
    let strict = directory.join("strict.pack");
    let work = with_suffix(&strict, ".work");
    let run = generate(&job, &strict, "--strict")?;
    let message = format!(
        "error: the flop 4c7dKh reached 0.104 percent of the pot, above the target of 0.090 \
         percent; no pack is written with --strict, and the parts stay in {}",
        work.to_string_lossy()
    );
    assert_eq!(run.status, Some(1));
    assert_eq!(run.stdout, "");
    assert_eq!(run.stderr.lines().last(), Some(message.as_str()));
    assert_eq!(run.stderr.lines().count(), 3, "{}", run.stderr);
    assert!(!strict.exists());
    assert!(!with_suffix(&strict, ".report.json").exists());
    assert_eq!(files(&work)?, ["4c7dKh.part", "job.json", "state.json"]);

    // A strict resume fails on the part before it solves anything.
    let run = resume(&work, "--strict")?;
    assert_eq!(run.status, Some(1));
    assert_eq!(run.stderr.lines().last(), Some(message.as_str()));
    assert_eq!(run.stderr.lines().count(), 2, "{}", run.stderr);
    assert_eq!(files(&work)?, ["4c7dKh.part", "job.json", "state.json"]);

    // A resume without the flag finishes the job with the same pack.
    result(&resume(&work, "")?)?;
    assert_eq!(fs::read(&strict)?, fs::read(&pack)?);
    Ok(())
}

#[test]
fn invalid_jobs_and_command_lines_are_rejected() -> TestResult {
    let directory = directory("invalid")?;
    let pack = directory.join("never.pack");
    let jobs = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/jobs");

    // An invalid job is rejected before a work directory is made.
    let cases = [
        (
            "bad-range",
            "ranges.in_position: cannot parse range token \"AQx\"",
        ),
        (
            "low-memory",
            "solve.memory_limit: the flop 4c7dKh needs 9197776 bytes",
        ),
        ("missing", "missing.json: "),
    ];
    for (name, message) in cases {
        let run = generate(&format!("{jobs}/{name}.json"), &pack, "")?;
        refused(&run, 1, message);
        assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
    }
    // So is a pack in a directory that does not exist.
    let nowhere = directory.join("nowhere").join("tiny.pack");
    let run = generate(TINY, &nowhere, "")?;
    refused(
        &run,
        1,
        "tiny.pack: the directory of the pack does not exist",
    );
    assert_eq!(files(&directory)?, Vec::<String>::new());

    let out = pack.to_string_lossy().into_owned();
    let cases: [(&[&str], &str); 8] = [
        (&["generate", TINY], "--out <PACK>"),
        (&["generate", "--out", &out], "<JOB>"),
        (
            &["generate", TINY, "--out", &out, "--date", "2026-13-01"],
            "expected a date as YYYY-MM-DD",
        ),
        (
            &["generate", TINY, "--out", &out, "--date", "yesterday"],
            "'--date <DATE>'",
        ),
        (
            &["generate", TINY, "--out", &out, "--threads", "0"],
            "'--threads <COUNT>'",
        ),
        (
            &["generate", TINY, "--out", &out, "--max-flops", "0"],
            "'--max-flops <COUNT>'",
        ),
        (&["resume"], "<WORK>"),
        (
            &["resume", &out, "--date", DATE],
            "unexpected argument '--date'",
        ),
    ];
    for (arguments, message) in cases {
        let run = reisko_args(arguments)?;
        refused(&run, 2, "");
        assert!(run.stderr.contains(message), "{arguments:?}: {run:?}");
    }
    assert_eq!(files(&directory)?, Vec::<String>::new());
    Ok(())
}

/// Writes a part again with another statement and the same blocks.
fn restate_part(part: &Path, version: &str, date: &str) -> TestResult {
    let bytes = fs::read(part)?;
    let pack = Pack::parse(&bytes)?;
    let info: PackInfo = common::restated(pack.manifest().info(), version, date);
    let mut writer = PackWriter::new();
    for (key, block) in pack.blocks() {
        writer.add(key, block.to_vec())?;
    }
    fs::write(part, writer.finish(&info)?)?;
    Ok(())
}

#[test]
fn a_part_of_another_run_is_solved_again() -> TestResult {
    let directory = directory("foreign-part")?;
    let (whole_pack, whole_report) = uninterrupted(&directory)?;
    let version = env!("CARGO_PKG_VERSION");

    let pack = directory.join("foreign.pack");
    let work = with_suffix(&pack, ".work");
    // A finished run that keeps its work directory: the job, the state and
    // the parts of the three flops.
    result(&generate(TINY, &pack, "--keep-work")?)?;
    fs::remove_file(&pack)?;
    fs::remove_file(with_suffix(&pack, ".report.json"))?;
    assert_eq!(files(&work)?.len(), 5);

    // The same blocks under another solver version, under another date,
    // and with a block in an encoding that no version knows.
    restate_part(&work.join("4c7dKh.part"), "9.9.9", DATE)?;
    restate_part(&work.join("3c8d8h.part"), version, "1999-01-01")?;
    let third = work.join("2c9cTc.part");
    fs::write(
        &third,
        common::with_unknown_encoding(&fs::read(&third)?, 1)?,
    )?;
    for part in ["4c7dKh.part", "3c8d8h.part", "2c9cTc.part"] {
        Pack::parse(&fs::read(work.join(part))?)?;
    }

    let run = resume(&work, "")?;
    let output = result(&run)?;
    assert_eq!(output["flops"]["solved_in_this_run"], json!(3), "{run:?}");
    let lines: Vec<&str> = run.stderr.lines().collect();
    let another_run =
        "it is the part of another run: its solver version or its date is another one";
    for (line, (flop, reason)) in lines.iter().zip([
        ("4c7dKh", another_run),
        ("3c8d8h", another_run),
        (
            "2c9cTc",
            "it holds a block of another form: the block is stored in an encoding that this \
             version does not read",
        ),
    ]) {
        let expected = format!(
            "{flop}: the part in the work directory cannot be used ({reason}); the flop is \
             solved again"
        );
        assert_eq!(*line, expected);
    }
    // The pack and the report are those of one run.
    assert_eq!(fs::read(&pack)?, whole_pack);
    assert_eq!(fs::read(with_suffix(&pack, ".report.json"))?, whole_report);
    Ok(())
}

#[test]
fn the_name_of_the_job_file_is_checked() -> TestResult {
    let directory = directory("job-file-name")?;
    let pack = directory.join("named.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--max-flops 1")?)?;

    // A state file whose job file is not the name of a file is refused.
    // Its text would go into the manifest of the pack.
    let state_file = work.join("state.json");
    let state: Value = serde_json::from_str(&fs::read_to_string(&state_file)?)?;
    assert_eq!(state["job_file"], json!("tiny.json"));
    for name in [
        String::new(),
        String::from("../tiny.json"),
        String::from("tiny\n.json"),
        "x".repeat(231),
    ] {
        let mut changed = state.clone();
        changed["job_file"] = json!(name);
        fs::write(&state_file, serde_json::to_string(&changed)?)?;
        let run = resume(&work, "")?;
        refused(
            &run,
            1,
            "state.json names no valid job file: the name of the job file must have",
        );
        assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
        assert!(!pack.exists());
    }
    // A name of 230 bytes is the longest. It goes into the manifest.
    let longest = format!("{}.json", "x".repeat(225));
    let mut changed = state.clone();
    changed["job_file"] = json!(longest);
    fs::write(&state_file, serde_json::to_string(&changed)?)?;
    result(&resume(&work, "")?)?;
    assert_eq!(PackReader::open(&pack)?.manifest().info().job(), longest);

    // `generate` takes a job file with a space or a leading period in its
    // name, and refuses one with a control character before it starts.
    for name in ["a job.json", ".hidden.json"] {
        let job = directory.join(name);
        fs::copy(TINY, &job)?;
        let other = directory.join(format!("{name}.pack"));
        result(&generate(&job.to_string_lossy(), &other, "")?)?;
        assert_eq!(PackReader::open(&other)?.manifest().info().job(), name);
    }
    let tabbed = directory.join("a\tjob.json");
    fs::copy(TINY, &tabbed)?;
    let other = directory.join("tabbed.pack");
    let run = generate(&tabbed.to_string_lossy(), &other, "")?;
    refused(
        &run,
        1,
        "a\\tjob.json: the name of the job file must have 1 to 230 bytes and no control \
         character or path separator; rename the job file",
    );
    assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
    assert!(!other.exists());
    assert!(!with_suffix(&other, ".work").exists());
    Ok(())
}

#[test]
fn a_job_file_name_that_a_manifest_cannot_hold_is_refused_before_solving() -> TestResult {
    // The name of the job file goes into the manifest of the pack, which
    // holds no control characters. The run stops before it creates a work
    // directory or solves a flop.
    let directory = directory("generate-name")?;
    let job = directory.join("ti\tny.json");
    fs::copy(TINY, &job)?;
    let out = directory.join("tiny.pack");
    let run = generate(&job.to_string_lossy(), &out, "")?;
    // The message names the job file. Its wording is that of the check
    // that finds the name first.
    refused(&run, 1, "ny.json");
    assert!(!run.stderr.contains("solved"), "{run:?}");
    assert_eq!(files(&directory)?, ["ti\tny.json"]);
    Ok(())
}
