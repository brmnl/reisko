//! Tests of `reisko generate` and `reisko resume`. They run the built
//! command on a tiny job.

mod common;

use std::fs;
use std::path::Path;

use common::{
    DATE, Run, TINY, TINY_TEXT, TestResult, directory, generate, generate_in, job_with_a_miss,
    list, number, reisko_args, result, solver_version, tiny_checked_every, with_suffix,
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

/// The text of the file `lock` of a work directory.
const MARK: &str = "reisko work directory\n";

/// Waits for a process that must end soon, and returns its exit status and
/// what it wrote to standard error. A process that does not end is killed.
fn ended(mut child: std::process::Child) -> TestResult<(Option<i32>, String)> {
    let waiting = std::time::Instant::now();
    while child.try_wait()?.is_none() {
        if waiting.elapsed().as_secs() >= 60 {
            child.kill()?;
            child.wait()?;
            return Err("the command did not end".into());
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let output = child.wait_with_output()?;
    Ok((output.status.code(), String::from_utf8(output.stderr)?))
}

/// Starts a shell that runs a script and then becomes `reisko` with the
/// given arguments, so that the script knows the number of the process.
/// The script reads the paths from its environment.
#[cfg(unix)]
fn after_script(
    script: &str,
    paths: &[(&str, &Path)],
    arguments: &[&str],
) -> TestResult<std::process::Output> {
    let mut command = std::process::Command::new("sh");
    command
        .args(["-c", &format!("{script} && exec \"$REISKO\" \"$@\""), "sh"])
        .args(arguments)
        .env("REISKO", common::REISKO);
    for (name, path) in paths {
        command.env(name, path);
    }
    Ok(command.output()?)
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
    assert_eq!(info.solver_version(), solver_version());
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
    assert_eq!(report["solver_version"], json!(solver_version()));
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
    assert_eq!(
        files(&work)?,
        ["4c7dKh.part", "job.json", "lock", "state.json"]
    );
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
        "solver_version": solver_version(),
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
            "lock",
            "state.json"
        ]
    );
    // Without its report the pack is not the complete output of the job,
    // and it is not replaced without the flag.
    let report = with_suffix(&pack, ".report.json");
    fs::remove_file(&report)?;
    refused(
        &resume(&work, "")?,
        1,
        "exists already; give --overwrite to replace it",
    );
    let again = resume(&work, "--overwrite")?;
    let output = result(&again)?;
    assert_eq!(output["flops"]["solved_in_this_run"], json!(0));
    assert_eq!(fs::read(&pack)?, whole_pack);
    assert_eq!(fs::read(&report)?, whole_report);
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

/// Returns the iterations of every flop of a report, in its order.
fn report_iterations(report: &[u8]) -> TestResult<Vec<u64>> {
    let report: Value = serde_json::from_slice(report)?;
    list(&report, "/flops")?
        .iter()
        .map(|flop| Ok(flop["iterations"].as_u64().ok_or("a count")?))
        .collect()
}

#[test]
fn a_pack_states_a_fixed_check_interval() -> TestResult {
    let directory = directory("check-interval")?;
    let every = tiny_checked_every(&directory, 1)?;

    // The tiny job with predicted checks: a flop is checked at its start
    // and next after 10 iterations, where every flop is at the target.
    let (predicted_pack, predicted_report) = uninterrupted(&directory)?;
    assert_eq!(report_iterations(&predicted_report)?, [10, 10, 10]);

    // The same job with a check after every iteration, in one run. Every
    // flop ends at the first iteration that reaches the target, which is
    // an earlier one, so the pack holds other numbers.
    let whole = directory.join("every.pack");
    let output = result(&generate(&every, &whole, "")?)?;
    assert_eq!(output["complete"], json!(true));
    let whole_pack = fs::read(&whole)?;
    let whole_report = fs::read(with_suffix(&whole, ".report.json"))?;
    let iterations = report_iterations(&whole_report)?;
    assert_eq!(iterations.len(), 3);
    assert!(
        iterations.iter().all(|count| (1..10).contains(count)),
        "{iterations:?}"
    );
    let fixed = Pack::parse(&whole_pack)?;
    let predicted = Pack::parse(&predicted_pack)?;
    assert_ne!(
        fixed.manifest().blocks_sha256(),
        predicted.manifest().blocks_sha256()
    );

    // The manifest of the pack states the interval. The manifest of the
    // tiny job does not have the field, and nothing else differs in the
    // settings of the two.
    let mut settings = fixed.manifest().info().settings().clone();
    assert_eq!(settings["solve"]["check_interval"], json!(1));
    let plain = predicted.manifest().info().settings();
    assert_eq!(plain["solve"].get("check_interval"), None);
    assert_eq!(
        plain["solve"],
        json!({
            "target": 0.005, "max_iterations": 200, "storage": "full", "memory_limit": 1 << 30
        })
    );
    settings["solve"]
        .as_object_mut()
        .ok_or("an object")?
        .remove("check_interval");
    assert_eq!(&settings, plain);
    Ok(())
}

#[test]
fn a_resumed_job_keeps_its_check_interval() -> TestResult {
    let directory = directory("check-interval-resumed")?;
    let every = tiny_checked_every(&directory, 1)?;
    let whole = directory.join("every.pack");
    result(&generate(&every, &whole, "")?)?;
    let whole_pack = fs::read(&whole)?;
    let whole_report = fs::read(with_suffix(&whole, ".report.json"))?;
    let (predicted_pack, _) = uninterrupted(&directory)?;

    // A run that stops after one flop: the work directory holds the job
    // with its interval.
    let pack = directory.join("resumed.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(&every, &pack, "--max-flops 1")?)?;
    let job: Value = serde_json::from_str(&fs::read_to_string(work.join("job.json"))?)?;
    assert_eq!(job["solve"]["check_interval"], json!(1));
    let before = files(&work)?;
    assert!(before.contains(&String::from("4c7dKh.part")), "{before:?}");

    // The job with another schedule is another job: it is not started in
    // this work directory, with predicted checks or with another interval.
    for other in [TINY.to_owned(), tiny_checked_every(&directory, 10)?] {
        let run = generate(&other, &pack, "")?;
        refused(
            &run,
            1,
            "the directory holds another job, tiny; give another directory with --work, or \
             remove it",
        );
        assert_eq!(files(&work)?, before);
        assert!(!pack.exists());
    }
    // The same job is not started twice.
    refused(
        &generate(&every, &pack, "")?,
        1,
        "this job was started before; go on with `reisko resume ",
    );

    // A part of the job with predicted checks, put into the directory
    // under the name of its flop, is not a part of this job. Its flop is
    // solved again.
    let other = directory.join("predicted.pack");
    let other_work = with_suffix(&other, ".work");
    result(&generate(TINY, &other, "--max-flops 2")?)?;
    fs::copy(other_work.join("3c8d8h.part"), work.join("3c8d8h.part"))?;

    // `resume` takes no job file: it goes on with the schedule of the job
    // in the work directory, and gives the pack and the report of one run.
    let run = resume(&work, "")?;
    let output = result(&run)?;
    assert_eq!(output["complete"], json!(true));
    assert_eq!(output["flops"]["solved_in_this_run"], json!(2));
    assert_eq!(
        run.stderr.lines().next(),
        Some(
            "3c8d8h: the part in the work directory cannot be used (it is the part of another \
             job); the flop is solved again"
        )
    );
    assert_eq!(fs::read(&pack)?, whole_pack);
    assert_eq!(fs::read(with_suffix(&pack, ".report.json"))?, whole_report);

    // The other way around: a part with a fixed interval in the work
    // directory of the job with predicted checks.
    result(&generate(
        &every,
        &directory.join("third.pack"),
        "--max-flops 3 --keep-work",
    )?)?;
    let third_work = directory.join("third.pack.work");
    fs::copy(
        third_work.join("2c9cTc.part"),
        other_work.join("2c9cTc.part"),
    )?;
    let run = resume(&other_work, "")?;
    let output = result(&run)?;
    assert_eq!(output["flops"]["solved_in_this_run"], json!(1));
    assert!(
        run.stderr
            .starts_with("2c9cTc: the part in the work directory cannot be used (it is the part"),
        "{}",
        run.stderr
    );
    assert_eq!(fs::read(&other)?, predicted_pack);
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
    refused(
        &resume(&plain, "")?,
        1,
        "the directory is not a work directory of this version: it has no file `lock` with the \
         mark of one",
    );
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
    let version = format!("\"solver_version\": \"{}\"", solver_version());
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

    // A work directory of the same version of the tool and of a solver with
    // other results: its state names the version of the tool alone, as the
    // tool wrote it before the revision of the results was part of it. The
    // parts in it were solved to other numbers, so the job is not finished
    // with them.
    let tool = env!("CARGO_PKG_VERSION");
    assert_ne!(solver_version(), tool);
    assert!(solver_version().starts_with(&format!("{tool}+results.")));
    fs::write(
        old_work.join("state.json"),
        state.replace(&version, &format!("\"solver_version\": \"{tool}\"")),
    )?;
    refused(
        &resume(&old_work, "")?,
        1,
        &format!(
            "the directory was written by version {tool} and this is version {}; a job is \
             finished with the version that started it",
            solver_version()
        ),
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
    assert_eq!(
        files(&work)?,
        ["4c7dKh.part", "job.json", "lock", "state.json"]
    );

    // A strict resume fails on the part before it solves anything.
    let run = resume(&work, "--strict")?;
    assert_eq!(run.status, Some(1));
    assert_eq!(run.stderr.lines().last(), Some(message.as_str()));
    assert_eq!(run.stderr.lines().count(), 2, "{}", run.stderr);
    assert_eq!(
        files(&work)?,
        ["4c7dKh.part", "job.json", "lock", "state.json"]
    );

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
    // A job has no number of threads. A job file with the field of an
    // earlier form is refused like every file with an unknown field, and
    // the message names the field.
    let old = directory.join("old.json");
    let with_threads = TINY_TEXT.replace(
        "\"max_iterations\": 200 }",
        "\"max_iterations\": 200, \"threads\": 4 }",
    );
    assert_ne!(with_threads, TINY_TEXT);
    fs::write(&old, with_threads)?;
    let old = old.to_string_lossy().into_owned();
    let unknown = "old.json: the job file cannot be read: unknown field `threads`, expected one \
                   of `target`, `max_iterations`, `check_interval`, `storage`, `memory_limit`";
    let run = generate(&old, &pack, "")?;
    refused(&run, 1, unknown);
    assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
    for command in ["estimate", "split"] {
        let parts = directory.join("parts").to_string_lossy().into_owned();
        let more: &[&str] = if command == "split" {
            &["--parts", "2", "--out-dir", &parts]
        } else {
            &[]
        };
        let all: Vec<&str> = [command, old.as_str()]
            .iter()
            .chain(more)
            .copied()
            .collect();
        let run = reisko_args(&all)?;
        refused(&run, 1, unknown);
    }
    fs::remove_file(&old)?;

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
    let version = solver_version();

    let pack = directory.join("foreign.pack");
    let work = with_suffix(&pack, ".work");
    // A finished run that keeps its work directory: the job, the state,
    // the lock and the parts of the three flops.
    result(&generate(TINY, &pack, "--keep-work")?)?;
    fs::remove_file(&pack)?;
    fs::remove_file(with_suffix(&pack, ".report.json"))?;
    assert_eq!(files(&work)?.len(), 6);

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
fn an_output_that_cannot_be_written_is_found_before_the_solve() -> TestResult {
    let directory = directory("output-path")?;

    // The path of the pack is a directory, also with --overwrite.
    let taken = directory.join("taken.pack");
    fs::create_dir_all(&taken)?;
    for arguments in ["", "--overwrite"] {
        let run = generate(TINY, &taken, arguments)?;
        refused(&run, 1, "taken.pack: the path of the pack is a directory");
        // Nothing was solved and nothing was left behind.
        assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
        assert_eq!(files(&directory)?, ["taken.pack"]);
    }

    // The directory of the pack cannot be written, and the work directory
    // is elsewhere.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let locked = directory.join("read-only");
        fs::create_dir_all(&locked)?;
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o555))?;
        let work = directory.join("elsewhere.work");
        let run = generate_in(TINY, &locked.join("tiny.pack"), Some(&work), "")?;
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755))?;
        // A user who may write everywhere does not see this error.
        if run.status != Some(0) {
            // The error names the file that could not be created.
            refused(&run, 1, "tiny.pack.report.json.");
            refused(&run, 1, ".tmp: ");
            assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
            assert!(!work.exists());
        }
    }
    Ok(())
}

#[test]
fn files_next_to_the_pack_are_not_replaced_without_a_flag() -> TestResult {
    let directory = directory("neighbors")?;
    let pack = directory.join("tiny.pack");
    let report = with_suffix(&pack, ".report.json");

    // A report without its pack is refused at the start, like a pack.
    fs::write(&report, b"an earlier report")?;
    let run = generate(TINY, &pack, "")?;
    let message = format!(
        "error: {} exists already; give --overwrite to replace it\n",
        report.to_string_lossy()
    );
    assert_eq!(
        (run.status, run.stderr.as_str()),
        (Some(1), message.as_str())
    );
    assert_eq!(fs::read(&report)?, b"an earlier report");
    assert_eq!(files(&directory)?, ["tiny.pack.report.json"]);
    fs::remove_file(&report)?;

    // A file with the name that an earlier version wrote the pack under
    // first is not touched. Temporary files have a name of their process.
    let neighbor = with_suffix(&pack, ".tmp");
    fs::write(&neighbor, b"not ours")?;
    result(&generate(TINY, &pack, "")?)?;
    assert_eq!(fs::read(&neighbor)?, b"not ours");
    assert_eq!(
        files(&directory)?,
        ["tiny.pack", "tiny.pack.report.json", "tiny.pack.tmp"]
    );

    Ok(())
}

#[test]
fn a_pack_that_appears_during_a_run_is_not_replaced() -> TestResult {
    let directory = directory("appears")?;
    let pack = directory.join("late.pack");
    let work = with_suffix(&pack, ".work");

    // The tiny job with six flops, so that the run goes on for a while
    // after its first flop.
    let job = six_flops(&directory)?;

    // The run starts without a pack in its way. When its first flop is
    // solved, five flops are left, and a pack appears under its name.
    let child = start_generate(&job, &pack)?;
    wait_for(&work.join("4c7dKh.part"));
    fs::write(&pack, b"appeared")?;
    let output = child.wait_with_output()?;

    let stderr = String::from_utf8(output.stderr)?;
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert_eq!(String::from_utf8(output.stdout)?, "");
    let message = format!(
        "error: {} exists already; give --overwrite to replace it",
        pack.to_string_lossy()
    );
    assert_eq!(stderr.lines().last(), Some(message.as_str()));
    // The pack that appeared is as it was, no temporary file is left, and
    // the solved flops are kept for a resume.
    assert_eq!(fs::read(&pack)?, b"appeared");
    assert_eq!(
        files(&directory)?,
        ["late.pack", "late.pack.work", "six.json"]
    );
    // The job, the state, the lock and the parts of the six flops.
    assert_eq!(files(&work)?.len(), 9);
    let output = result(&resume(&work, "--overwrite")?)?;
    assert_eq!(output["flops"]["solved_in_this_run"], json!(0));
    assert_eq!(output["complete"], json!(true));
    assert_eq!(Pack::parse(&fs::read(&pack)?)?.entries().len(), 6 * 8);
    Ok(())
}

#[test]
fn resume_takes_a_work_directory_with_a_separator_at_its_end() -> TestResult {
    let directory = directory("trailing-separator")?;
    let (whole_pack, _) = uninterrupted(&directory)?;
    let pack = directory.join("slash.pack");
    result(&generate(TINY, &pack, "--max-flops 1")?)?;
    let work = format!("{}/", with_suffix(&pack, ".work").to_string_lossy());
    let run = reisko_args(&["resume", &work, "--threads", "2"])?;
    let output = result(&run)?;
    assert_eq!(output["complete"], json!(true), "{run:?}");
    assert_eq!(output["pack"], json!(pack.to_string_lossy()));
    assert_eq!(fs::read(&pack)?, whole_pack);

    // A name without the ending still needs --out.
    let other = directory.join("other");
    result(&generate_in(
        TINY,
        &directory.join("o.pack"),
        Some(&other),
        "--max-flops 1",
    )?)?;
    let work = format!("{}/", other.to_string_lossy());
    let run = reisko_args(&["resume", &work, "--threads", "2"])?;
    refused(&run, 1, "the name does not end with .work");
    Ok(())
}

#[test]
fn a_work_directory_is_used_by_one_run_at_a_time() -> TestResult {
    let directory = directory("locked")?;
    let pack = directory.join("locked.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--max-flops 1")?)?;

    // This test holds the lock that a run takes.
    let lock = fs::File::options().write(true).open(work.join("lock"))?;
    lock.try_lock()?;
    let before = files(&work)?;
    let run = resume(&work, "")?;
    let message = format!(
        "error: {}: the work directory is in use by another run\n",
        work.to_string_lossy()
    );
    assert_eq!((run.status, run.stdout.as_str()), (Some(1), ""));
    assert_eq!(run.stderr, message);
    let run = generate(TINY, &pack, "")?;
    assert_eq!(
        (run.status, run.stderr.as_str()),
        (Some(1), message.as_str())
    );
    assert_eq!(files(&work)?, before);
    assert!(!pack.exists());

    // When the lock is dropped, as it is when a process ends, the job goes
    // on. The file of the lock stays and is no lock by itself.
    drop(lock);
    assert!(work.join("lock").exists());
    // Another test of this program can start a command at the same time.
    // Between its fork and the start of that command, the new process has
    // a copy of the lock, so the lock can outlive the drop for a moment.
    let mut run = resume(&work, "")?;
    for _ in 0..500 {
        if run.status == Some(0) {
            break;
        }
        assert_eq!(run.stderr, message);
        std::thread::sleep(std::time::Duration::from_millis(10));
        run = resume(&work, "")?;
    }
    result(&run)?;
    assert!(pack.exists());
    assert!(!work.exists());
    Ok(())
}

#[test]
fn a_run_that_stopped_before_its_state_was_written_starts_again() -> TestResult {
    let directory = directory("unstarted")?;
    let (whole_pack, _) = uninterrupted(&directory)?;

    // A work directory as a run leaves it that stops after it wrote the
    // job: no state file yet.
    let pack = directory.join("stopped.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--max-flops 1")?)?;
    // The lock file has the mark of a work directory.
    assert_eq!(fs::read_to_string(work.join("lock"))?, MARK);
    fs::remove_file(work.join("state.json"))?;
    // With a part and without the state, the directory is a dead end that
    // nothing replaces: the part is not thrown away.
    let run = resume(&work, "")?;
    refused(
        &run,
        1,
        "the directory has no state.json; it cannot be finished",
    );
    let run = generate(TINY, &pack, "")?;
    refused(
        &run,
        1,
        "the path exists and is not a work directory of this version",
    );
    assert_eq!(files(&work)?, ["4c7dKh.part", "job.json", "lock"]);
    fs::remove_file(work.join("4c7dKh.part"))?;

    // `resume` cannot go on without the state, and says what to do.
    let run = resume(&work, "")?;
    refused(&run, 1, "the directory has no state.json");
    refused(&run, 1, "start the job again with `reisko generate`");
    assert_eq!(files(&work)?, ["job.json", "lock"]);

    // `generate` of the same job uses the directory.
    result(&generate(TINY, &pack, "")?)?;
    assert_eq!(fs::read(&pack)?, whole_pack);
    assert!(!work.exists());

    // An empty directory is used too.
    let pack = directory.join("empty.pack");
    fs::create_dir_all(with_suffix(&pack, ".work"))?;
    result(&generate(TINY, &pack, "")?)?;
    assert_eq!(fs::read(&pack)?, whole_pack);

    // What a run leaves that is killed while it writes the job or the
    // state, or while it removes the directory: the lock file with the
    // mark, and temporary files with the number of that run. `resume` says
    // to start again, and `generate` then does, also for another job.
    let other = job_with_a_miss(&directory)?;
    let leftovers: [&[&str]; 4] = [
        &[],
        &["job.json.4711.tmp"],
        &["job.json", "state.json.4711.tmp"],
        &["job.json", "job.json.tmp", "state.json.tmp"],
    ];
    for (round, names) in leftovers.iter().enumerate() {
        let pack = directory.join(format!("killed-{round}.pack"));
        let work = with_suffix(&pack, ".work");
        fs::create_dir_all(&work)?;
        fs::write(work.join("lock"), MARK)?;
        for name in *names {
            fs::copy(&other, work.join(name))?;
        }
        let before = files(&work)?;
        let run = resume(&work, "")?;
        refused(&run, 1, "the directory has no state.json");
        refused(&run, 1, "start the job again with `reisko generate`");
        assert_eq!(files(&work)?, before);
        result(&generate(TINY, &pack, "")?)?;
        assert_eq!(fs::read(&pack)?, whole_pack, "{names:?}");
        assert!(!work.exists(), "{names:?}");
    }

    // What a run leaves that is killed between creating the lock file and
    // writing the mark: an empty lock file and nothing else. It is taken
    // like an empty directory.
    let pack = directory.join("unmarked.pack");
    let work = with_suffix(&pack, ".work");
    fs::create_dir_all(&work)?;
    fs::write(work.join("lock"), "")?;
    let run = resume(&work, "")?;
    refused(&run, 1, "the directory has no state.json");
    refused(&run, 1, "start the job again with `reisko generate`");
    assert_eq!(files(&work)?, ["lock"]);
    assert_eq!(fs::read(work.join("lock"))?, b"");
    result(&generate(TINY, &pack, "")?)?;
    assert_eq!(fs::read(&pack)?, whole_pack);
    assert!(!work.exists());

    // A directory with other files is not used.
    let pack = directory.join("notes.pack");
    let work = with_suffix(&pack, ".work");
    fs::create_dir_all(&work)?;
    fs::write(work.join("notes.txt"), "not a job")?;
    let run = generate(TINY, &pack, "")?;
    refused(
        &run,
        1,
        "the path exists and is not a work directory of this version",
    );
    assert_eq!(files(&work)?, ["notes.txt"]);
    Ok(())
}

#[test]
fn a_message_quotes_a_bounded_part_of_a_state_file() -> TestResult {
    let directory = directory("long-state")?;
    let pack = directory.join("long.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--max-flops 1")?)?;
    // A state file whose schema is a long text, and one with a long
    // version. Both are within the size of a state file.
    let long = "x".repeat(3_000);
    let state = fs::read_to_string(work.join("state.json"))?;
    let version = format!("\"solver_version\": \"{}\"", solver_version());
    for (changed, start) in [
        (
            state.replace("\"schema\": 1", &format!("\"schema\": \"{long}\"")),
            "state.json cannot be read: invalid type: string \"xxx",
        ),
        (
            state.replace(&version, &format!("\"solver_version\": \"{long}\"")),
            "the directory was written by version xxx",
        ),
    ] {
        assert_ne!(changed, state);
        fs::write(work.join("state.json"), changed)?;
        let run = resume(&work, "")?;
        refused(&run, 1, start);
        assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
        assert!(run.stderr.len() < 600, "{}", run.stderr.len());
    }
    Ok(())
}

/// Writes the tiny job with six flops into a directory and returns its
/// path. A run of it with one thread goes on for a while after its first
/// flop.
fn six_flops(directory: &Path) -> TestResult<String> {
    let flops = "\"flops\": [\"Ks 7d 4c\", \"2c 3d 4h\", \"2c 3d 5h\", \"2c 3d 6h\", \"2c 4d 6h\", \
                 \"2c 5d 7h\"]";
    let text = TINY_TEXT.replace(
        "\"flops\": [\"Ks 7d 4c\", \"8h 8d 3c\", \"Ts 9s 2s\"]",
        flops,
    );
    assert_eq!(Job::parse(&text)?.flops().len(), 6);
    let job = directory.join("six.json");
    fs::write(&job, text)?;
    Ok(job.to_string_lossy().into_owned())
}

/// Starts `reisko generate` with one thread and returns the process.
fn start_generate(job: &str, pack: &Path) -> TestResult<std::process::Child> {
    Ok(std::process::Command::new(common::REISKO)
        .args(["generate", job, "--out"])
        .arg(pack)
        .args(["--date", DATE, "--threads", "1"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?)
}

/// Starts a command with one thread, the date of the tests and a pack, and
/// returns the process.
fn start(command: &[&str], pack: &Path) -> TestResult<std::process::Child> {
    Ok(std::process::Command::new(common::REISKO)
        .args(command)
        .arg("--out")
        .arg(pack)
        .args(["--threads", "1"])
        .args(if command[0] == "generate" {
            &["--date", DATE][..]
        } else {
            &[]
        })
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?)
}

/// Waits until a file exists.
fn wait_for(path: &Path) {
    let waiting = std::time::Instant::now();
    while !path.exists() {
        let name = path.display();
        assert!(waiting.elapsed().as_secs() < 60, "{name} did not appear");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn a_run_replaces_what_an_earlier_process_of_its_number_left_behind() -> TestResult {
    let directory = directory("own-leftovers")?;
    let pack = directory.join("left.pack");
    let work = with_suffix(&pack, ".work");
    let job = six_flops(&directory)?;
    let flops: Vec<String> = Job::parse(&fs::read_to_string(&job)?)?
        .flops()
        .iter()
        .map(|[first, second, third]| format!("{first}{second}{third}"))
        .collect();

    // A killed run leaves temporary files with its process number. A later
    // run can get the same number, as it does in a container. Here the
    // files appear under the number of the run while it solves its first
    // flops: the temporary files of the parts that are still to write, of
    // the pack and of its report.
    let child = start_generate(&job, &pack)?;
    let pid = child.id();
    wait_for(&work.join(format!("{}.part", flops[0])));
    let mut planted = vec![
        work.join(format!("output.{pid}.tmp")),
        with_suffix(&pack, &format!(".{pid}.tmp")),
        with_suffix(&pack, &format!(".report.json.{pid}.tmp")),
    ];
    planted.extend(
        flops[3..]
            .iter()
            .map(|flop| work.join(format!("{flop}.part.{pid}.tmp"))),
    );
    for file in &planted {
        fs::write(file, b"left behind")?;
    }
    let output = child.wait_with_output()?;
    let stderr = String::from_utf8(output.stderr)?;
    assert_eq!(output.status.code(), Some(0), "{stderr}");

    // The run wrote its pack and left nothing behind.
    Pack::parse(&fs::read(&pack)?)?;
    assert_eq!(
        files(&directory)?,
        ["left.pack", "left.pack.report.json", "six.json"]
    );
    Ok(())
}

#[test]
fn temporary_files_of_other_processes_are_not_touched() -> TestResult {
    let directory = directory("other-leftovers")?;
    let pack = directory.join("tiny.pack");
    // Files with the number of another process, which may be alive.
    let others = [
        "tiny.pack.99999991.tmp",
        "tiny.pack.report.json.99999991.tmp",
    ];
    for name in others {
        fs::write(directory.join(name), b"of another process")?;
    }
    result(&generate(TINY, &pack, "")?)?;
    for name in others {
        assert_eq!(fs::read(directory.join(name))?, b"of another process");
    }
    // The run itself left nothing next to the pack.
    assert_eq!(files(&directory)?.len(), 4, "{:?}", files(&directory)?);
    Ok(())
}

#[cfg(unix)]
#[test]
fn the_pack_is_written_inside_the_work_directory_first() -> TestResult {
    use std::os::unix::fs::PermissionsExt;
    let directory = directory("staging")?;
    let pack = directory.join("staged.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--keep-work")?)?;
    fs::remove_file(&pack)?;
    fs::remove_file(with_suffix(&pack, ".report.json"))?;

    // No file can be created in the work directory, and the directory of
    // the pack can be written. The temporary file of the pack belongs into
    // the work directory, so the run fails and writes no pack.
    fs::set_permissions(&work, fs::Permissions::from_mode(0o555))?;
    let run = resume(&work, "")?;
    fs::set_permissions(&work, fs::Permissions::from_mode(0o755))?;
    // A user who may write everywhere does not see this error.
    if run.status != Some(0) {
        // The error names the file that could not be written, which is
        // in the work directory, and not the pack.
        refused(&run, 1, "staged.pack.work/output.");
        refused(&run, 1, ".tmp: ");
        assert!(!pack.exists());
        assert_eq!(files(&directory)?, ["staged.pack.work"]);
        result(&resume(&work, "")?)?;
    }
    assert!(pack.exists());
    Ok(())
}

#[test]
fn a_directory_with_other_files_is_no_work_directory() -> TestResult {
    let directory = directory("foreign-files")?;
    let (whole_pack, _) = uninterrupted(&directory)?;

    // A directory with a file that ends like a temporary file, with the
    // name of a part of another flop, or with a temporary name of another
    // file is not adopted, and nothing in it is touched.
    for name in ["notes.tmp", "AsKsQs.part", "notes.1234.tmp"] {
        let pack = directory.join(format!("{name}.pack"));
        let work = with_suffix(&pack, ".work");
        fs::create_dir_all(&work)?;
        fs::write(work.join(name), b"kept")?;
        let run = generate(TINY, &pack, "")?;
        refused(
            &run,
            1,
            "the path exists and is not a work directory of this version",
        );
        assert_eq!(files(&work)?, [name]);
        assert_eq!(fs::read(work.join(name))?, b"kept");
        assert!(!pack.exists());
    }

    // Files that appear in a work directory while a job is in it stay when
    // the job is finished, and so does the directory. The files of the job
    // are removed, with the temporary files of earlier runs.
    let pack = directory.join("mixed.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--max-flops 1")?)?;
    let kept = ["AsKsQs.part", "notes.1234.tmp", "notes.tmp", "notes.txt"];
    for name in kept {
        fs::write(work.join(name), b"kept")?;
    }
    for name in ["3c8d8h.part.1234.tmp", "state.json.tmp", "output.1234.tmp"] {
        fs::write(work.join(name), b"left by an earlier run")?;
    }
    let run = resume(&work, "")?;
    let output = result(&run)?;
    assert_eq!(fs::read(&pack)?, whole_pack);
    assert_eq!(files(&work)?, kept);
    for name in kept {
        assert_eq!(fs::read(work.join(name))?, b"kept");
    }
    // The run says that the directory is left, and why.
    assert_eq!(output["work"], json!(work.to_string_lossy()));
    let warning = format!(
        "warning: {}: the work directory is left behind: AsKsQs.part is not a file of the run",
        work.to_string_lossy()
    );
    assert_eq!(run.stderr.lines().last(), Some(warning.as_str()));
    Ok(())
}

#[test]
fn the_path_of_the_report_is_checked_before_the_solve() -> TestResult {
    let directory = directory("report-path")?;

    // A directory where the report goes, also with --overwrite.
    let pack = directory.join("tiny.pack");
    let report = with_suffix(&pack, ".report.json");
    fs::create_dir_all(&report)?;
    for arguments in ["", "--overwrite"] {
        let run = generate(TINY, &pack, arguments)?;
        refused(
            &run,
            1,
            "tiny.pack.report.json: the path of the report of the pack is a directory",
        );
        // Nothing was solved and nothing was written.
        assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
        assert_eq!(files(&directory)?, ["tiny.pack.report.json"]);
    }
    fs::remove_dir(&report)?;

    // A name of the pack with which the name of a file next to it is
    // longer than a file name can be: 236 bytes, and 12 more for the
    // report, and the temporary name of that.
    let long = directory.join(format!("{}.pack", "p".repeat(231)));
    let run = generate(TINY, &long, "")?;
    refused(&run, 1, &"p".repeat(231));
    assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
    assert_eq!(files(&directory)?.len(), 0, "{:?}", files(&directory)?);
    Ok(())
}

#[test]
fn of_two_runs_that_start_together_one_gets_the_work_directory() -> TestResult {
    let directory = directory("race")?;
    let job = six_flops(&directory)?;
    let whole = directory.join("whole.pack");
    result(&generate(&job, &whole, "")?)?;
    let whole_pack = fs::read(&whole)?;

    for round in 0..4 {
        let pack = directory.join(format!("race-{round}.pack"));
        let work = with_suffix(&pack, ".work");
        // Two real processes with the same job, pack and work directory.
        let first = start_generate(&job, &pack)?;
        let second = start_generate(&job, &pack)?;
        let outputs = [first.wait_with_output()?, second.wait_with_output()?];

        let won: Vec<&std::process::Output> = outputs
            .iter()
            .filter(|output| output.status.code() == Some(0))
            .collect();
        let lost: Vec<&std::process::Output> = outputs
            .iter()
            .filter(|output| output.status.code() == Some(1))
            .collect();
        assert_eq!(
            (won.len(), lost.len()),
            (1, 1),
            "round {round}: {outputs:?}"
        );
        // The one that lost says why in one line and writes no result.
        assert_eq!(lost[0].stdout, b"", "round {round}");
        assert_eq!(
            String::from_utf8(lost[0].stderr.clone())?,
            format!(
                "error: {}: the work directory is in use by another run\n",
                work.to_string_lossy()
            ),
            "round {round}"
        );
        // The one that won wrote the pack of one run, and removed the work
        // directory.
        let output: Value = serde_json::from_slice(&won[0].stdout)?;
        assert_eq!(output["complete"], json!(true));
        assert_eq!(output["flops"]["solved_in_this_run"], json!(6));
        assert_eq!(fs::read(&pack)?, whole_pack, "round {round}");
        assert!(!work.exists(), "round {round}");
    }
    Ok(())
}

#[test]
fn a_directory_without_the_mark_is_not_touched() -> TestResult {
    let directory = directory("unmarked")?;
    let foreign = "the path exists and is not a work directory of this version";
    let no_mark = "is not a work directory of this version: it has no file `lock` with the mark";

    // The job file of the user in a directory, which is given as the work
    // directory. It is not a leftover of a run: no file `lock` says so.
    let own = directory.join("own");
    fs::create_dir_all(&own)?;
    let job = own.join("job.json");
    fs::copy(TINY, &job)?;
    let pack = directory.join("own.pack");
    let run = generate_in(&job.to_string_lossy(), &pack, Some(&own), "")?;
    refused(&run, 1, foreign);
    assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
    assert_eq!(files(&own)?, ["job.json"]);
    assert_eq!(fs::read(&job)?, fs::read(TINY)?);
    assert!(!pack.exists());

    // Directories that are not of a run: with a state file of something
    // else, with a lock file of another content, and with the mark next
    // to a file that no run writes. No file is created or changed in them.
    let cases: [(&str, &[(&str, &str)]); 5] = [
        ("state", &[("state.json", "{}")]),
        ("empty-lock", &[("job.json", "{}"), ("lock", "")]),
        ("other-lock", &[("lock", "reisko work directory\nmore\n")]),
        ("short-lock", &[("lock", "reisko work directory")]),
        ("notes", &[("lock", MARK), ("notes.txt", "kept")]),
    ];
    for (name, entries) in cases {
        let pack = directory.join(format!("{name}.pack"));
        let work = with_suffix(&pack, ".work");
        fs::create_dir_all(&work)?;
        for (file, text) in entries {
            fs::write(work.join(file), text)?;
        }
        let before = files(&work)?;
        let run = generate(TINY, &pack, "")?;
        refused(&run, 1, foreign);
        let run = resume(&work, "")?;
        assert_eq!(run.status, Some(1), "{name}: {run:?}");
        if name != "notes" {
            refused(&run, 1, no_mark);
        }
        assert_eq!(files(&work)?, before, "{name}");
        for (file, text) in entries {
            assert_eq!(fs::read_to_string(work.join(file))?, *text, "{name}");
        }
        assert!(!pack.exists());
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_lock_that_is_not_a_regular_file_is_not_opened() -> TestResult {
    let directory = directory("lock-kinds")?;
    let elsewhere = directory.join("elsewhere");
    fs::create_dir_all(&elsewhere)?;
    let foreign = "the path exists and is not a work directory of this version";

    // A link of the name `lock` to a file that does not exist: the file is
    // not created. A link to a file with the mark is not followed either.
    let marked = elsewhere.join("marked");
    fs::write(&marked, MARK)?;
    for (name, target) in [
        ("dangling", elsewhere.join("missing")),
        ("linked", marked.clone()),
    ] {
        let pack = directory.join(format!("{name}.pack"));
        let work = with_suffix(&pack, ".work");
        fs::create_dir_all(&work)?;
        std::os::unix::fs::symlink(&target, work.join("lock"))?;
        let run = generate(TINY, &pack, "")?;
        refused(&run, 1, foreign);
        assert_eq!(run.status, resume(&work, "")?.status);
        assert_eq!(files(&work)?, ["lock"]);
        assert!(fs::symlink_metadata(work.join("lock"))?.is_symlink());
        assert_eq!(files(&elsewhere)?, ["marked"]);
        assert_eq!(fs::read_to_string(&marked)?, MARK);
    }

    // A work directory that is a link to nothing is no work directory, and
    // it is not in use by anyone. Nothing is created where it leads.
    let pack = directory.join("nowhere.pack");
    let work = with_suffix(&pack, ".work");
    std::os::unix::fs::symlink(elsewhere.join("missing"), &work)?;
    let run = generate(TINY, &pack, "")?;
    refused(&run, 1, foreign);
    assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
    assert!(fs::symlink_metadata(&work)?.is_symlink());
    assert_eq!(files(&elsewhere)?, ["marked"]);
    assert!(!pack.exists());

    // A pipe of the name `lock`: a command that opened it would wait for a
    // writer and never end.
    let pack = directory.join("pipe.pack");
    let work = with_suffix(&pack, ".work");
    fs::create_dir_all(&work)?;
    let made = std::process::Command::new("mkfifo")
        .arg(work.join("lock"))
        .status()?;
    assert!(made.success());
    let job = directory.join("tiny.json");
    fs::copy(TINY, &job)?;
    let (status, stderr) = ended(start_generate(&job.to_string_lossy(), &pack)?)?;
    assert_eq!(status, Some(1), "{stderr}");
    assert!(stderr.contains(foreign), "{stderr}");
    let resumed = std::process::Command::new(common::REISKO)
        .arg("resume")
        .arg(&work)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?;
    let (status, stderr) = ended(resumed)?;
    assert_eq!(status, Some(1), "{stderr}");
    assert_eq!(files(&work)?, ["lock"]);
    Ok(())
}

#[cfg(unix)]
#[test]
fn the_check_of_the_output_follows_no_link() -> TestResult {
    let directory = directory("probe-link")?;
    let out = directory.join("out");
    fs::create_dir_all(&out)?;
    let victim = directory.join("victim.txt");
    fs::write(&victim, "kept")?;
    let pack = out.join("tiny.pack");

    // A link waits at the name of the file that checks the output: the
    // temporary name of the report next to the pack. The run creates that
    // file, and it removes the link first. A second link waits at the
    // temporary name of the pack. The pack comes from the work directory
    // here, so the run does not write under that name. It removes the name
    // at its end, as a leftover of its number, and does not follow it.
    let script = "ln -s \"$VICTIM\" \"$PACK.report.json.$$.tmp\" && \
                  ln -s \"$VICTIM\" \"$PACK.$$.tmp\"";
    let pack_text = pack.to_string_lossy();
    let output = after_script(
        script,
        &[("VICTIM", &victim), ("PACK", &pack)],
        &["generate", TINY, "--out", &pack_text, "--date", DATE],
    )?;
    let stderr = String::from_utf8(output.stderr)?;
    assert_eq!(output.status.code(), Some(0), "{stderr}");
    // Nothing was written through a link, and both links are gone.
    assert_eq!(fs::read_to_string(&victim)?, "kept");
    assert_eq!(files(&out)?, ["tiny.pack", "tiny.pack.report.json"]);
    Ok(())
}

#[test]
fn a_pack_that_cannot_be_replaced_keeps_its_report() -> TestResult {
    let directory = directory("overwrite-order")?;
    let pack = directory.join("order.pack");
    let report = with_suffix(&pack, ".report.json");
    let work = with_suffix(&pack, ".work");
    // A pack of another job with its report is at the path.
    result(&generate(TINY, &pack, "")?)?;
    let old_report = fs::read(&report)?;

    // A run replaces both. When its first flop is solved, a directory
    // takes the place of the pack, so the new pack cannot be put there.
    // Only the pack is in the way: the report could be written.
    let job = six_flops(&directory)?;
    let child = start(&["generate", &job, "--overwrite"], &pack)?;
    wait_for(&work.join("4c7dKh.part"));
    fs::remove_file(&pack)?;
    fs::create_dir(&pack)?;
    let output = child.wait_with_output()?;

    let stderr = String::from_utf8(output.stderr)?;
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert_eq!(output.stdout, b"");
    // The error names the path that could not be written.
    let error = stderr.lines().last().ok_or("an error")?;
    let start = format!("error: {}: ", pack.to_string_lossy());
    assert!(error.starts_with(&start), "{stderr}");
    // The pack is written first. The report of the pack that was there is
    // not replaced and not removed before the new pack is in place.
    assert_eq!(fs::read(&report)?, old_report);
    assert!(pack.is_dir());
    // The solved flops are kept.
    assert_eq!(files(&work)?.len(), 9);
    Ok(())
}

#[test]
fn a_work_directory_that_cannot_be_removed_is_a_warning() -> TestResult {
    let directory = directory("left-behind")?;
    let (whole_pack, whole_report) = uninterrupted(&directory)?;
    let pack = directory.join("left.pack");
    let report = with_suffix(&pack, ".report.json");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--max-flops 1")?)?;

    // A directory with the name of a temporary file of an earlier run.
    // The run cannot remove it as a file.
    let in_the_way = work.join("output.99999991.tmp");
    fs::create_dir_all(&in_the_way)?;
    let run = resume(&work, "")?;
    // The pack is in place, so the run succeeded.
    let output = result(&run)?;
    assert_eq!(fs::read(&pack)?, whole_pack);
    assert_eq!(fs::read(&report)?, whole_report);
    assert_eq!(output["complete"], json!(true));
    // The result names the work directory that is left, and a warning
    // names the entry in the way.
    assert_eq!(output["work"], json!(work.to_string_lossy()));
    let warning = format!(
        "warning: {}: the work directory is left behind: output.99999991.tmp cannot be removed: ",
        work.to_string_lossy()
    );
    let last = run.stderr.lines().last().ok_or("a warning")?;
    assert!(last.starts_with(&warning), "{run:?}");
    assert!(!run.stderr.contains("error: "), "{run:?}");
    // The removal stopped at the entry. The state, the job and the lock
    // file go last, so the directory is still a work directory.
    assert_eq!(
        files(&work)?,
        ["job.json", "lock", "output.99999991.tmp", "state.json"]
    );
    fs::remove_dir(&in_the_way)?;
    let output = result(&resume(&work, "--overwrite")?)?;
    assert_eq!(output["work"], Value::Null);
    assert_eq!(fs::read(&pack)?, whole_pack);
    assert!(!work.exists());
    Ok(())
}

#[test]
fn a_lock_that_is_held_for_a_moment_does_not_stop_a_run() -> TestResult {
    let directory = directory("short-lock")?;
    let pack = directory.join("short.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--keep-work")?)?;

    // A run that looks at a work directory, as a refused `generate` does,
    // holds its lock for a moment. Here this test holds it while a
    // `resume` starts, and drops it a moment later.
    for _ in 0..3 {
        let lock = fs::File::options().write(true).open(work.join("lock"))?;
        lock.try_lock()?;
        let child = std::process::Command::new(common::REISKO)
            .arg("resume")
            .arg(&work)
            .args(["--overwrite", "--keep-work", "--threads", "1"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        std::thread::sleep(std::time::Duration::from_millis(80));
        drop(lock);
        let (status, stderr) = ended(child)?;
        assert_eq!(status, Some(0), "{stderr}");
        assert!(!stderr.contains("in use"), "{stderr}");
    }
    Ok(())
}

#[test]
fn a_work_directory_at_the_path_of_the_pack_is_refused_at_the_start() -> TestResult {
    let directory = directory("work-is-pack")?;
    let pack = directory.join("tiny.pack");
    let report = with_suffix(&pack, ".report.json");
    let dotted = directory.join(".").join("tiny.pack");
    for (work, what) in [
        (&pack, "pack"),
        (&dotted, "pack"),
        (&report, "report of the pack"),
    ] {
        let run = generate_in(TINY, &pack, Some(work), "")?;
        let reason = format!(
            "the work directory has the path of the {what}; give another directory with --work"
        );
        refused(&run, 1, &reason);
        // Nothing was solved and nothing was created.
        assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
        assert_eq!(files(&directory)?.len(), 0, "{:?}", files(&directory)?);
    }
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

#[test]
fn a_work_directory_that_is_exchanged_stops_the_run() -> TestResult {
    let directory = directory("exchanged")?;
    let pack = directory.join("moved.pack");
    let work = with_suffix(&pack, ".work");
    let job = six_flops(&directory)?;

    // The run has solved its first flop. Its work directory is moved away,
    // and another directory takes its place, with files of a user. One of
    // them has the name of a part that the run would write.
    let child = start(&["generate", &job], &pack)?;
    wait_for(&work.join("4c7dKh.part"));
    let moved = directory.join("moved-away");
    fs::rename(&work, &moved)?;
    fs::create_dir(&work)?;
    let own = [
        ("2c5d7h.part", "the file of a user\n"),
        ("notes.txt", "kept"),
    ];
    for (name, text) in own {
        fs::write(work.join(name), text)?;
    }
    let output = child.wait_with_output()?;

    // The run stops before it writes its next part, with one error line.
    let stderr = String::from_utf8(output.stderr)?;
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert_eq!(output.stdout, b"");
    let error = format!(
        "error: {}: the work directory was moved or replaced while the run used it; the run \
         stops and leaves what is at the path now as it is",
        work.to_string_lossy()
    );
    assert_eq!(stderr.lines().last(), Some(error.as_str()));
    assert_eq!(stderr.matches("error: ").count(), 1, "{stderr}");
    // Nothing is written into the directory that is there now.
    assert_eq!(files(&work)?, ["2c5d7h.part", "notes.txt"]);
    for (name, text) in own {
        assert_eq!(fs::read_to_string(work.join(name))?, text);
    }
    // The directory of the run holds what it held when it was moved: the
    // files of the job and the parts that were written by then.
    let held = files(&moved)?;
    for name in ["4c7dKh.part", "job.json", "lock", "state.json"] {
        assert!(held.contains(&String::from(name)), "{held:?}");
    }
    assert!(!held.contains(&String::from("notes.txt")), "{held:?}");
    assert!(held.len() < 9, "{held:?}");
    assert!(!pack.exists());
    Ok(())
}

#[test]
fn the_pack_and_the_work_directory_are_kept_apart() -> TestResult {
    let directory = directory("places")?;
    let inside = "is inside the work directory; give a path outside of it with --out";
    let up = "the path goes up with `..` from a directory that does not exist";
    let cases: [(&str, &str, &str, &str); 7] = [
        // A pack under a name that the run owns in its work directory.
        ("w/state.json", "w", "the path of the pack", ""),
        ("w/lock", "w", "the path of the pack", ""),
        ("w/deep/x.pack", "w", "the path of the pack", ""),
        // The same place, written in another way. Where a path leads that
        // goes up from a directory that is not there is not known.
        (
            "d/x.pack",
            "d/sub/../x.pack",
            "has the path of the pack",
            up,
        ),
        ("d/x.pack", "d/./x.pack", "has the path of the pack", ""),
        // A work directory below the pack or its report.
        ("x.pack", "x.pack/sub", "is below the path of the pack", ""),
        (
            "x.pack",
            "x.pack.report.json/sub",
            "is below the path of the report of the pack",
            "",
        ),
    ];
    for (out, work, with_directories, without) in cases {
        for made in [false, true] {
            // With the directories in place, and without them.
            if made {
                fs::create_dir_all(directory.join("w/deep"))?;
                fs::create_dir_all(directory.join("d/sub"))?;
            }
            let reason = if made || without.is_empty() {
                with_directories
            } else {
                without
            };
            let before = files(&directory)?;
            let (out, work) = (directory.join(out), directory.join(work));
            let run = generate_in(TINY, &out, Some(&work), "")?;
            refused(&run, 1, reason);
            if reason.starts_with("the path of") {
                refused(&run, 1, inside);
            }
            // Nothing was solved and nothing was created.
            assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
            assert_eq!(files(&directory)?, before, "{run:?}");
        }
        fs::remove_dir_all(directory.join("w"))?;
        fs::remove_dir_all(directory.join("d"))?;
    }

    // The same place through a link.
    #[cfg(unix)]
    {
        let real = directory.join("real");
        fs::create_dir_all(&real)?;
        std::os::unix::fs::symlink(&real, directory.join("link"))?;
        let work = directory.join("link").join("x.pack");
        let run = generate_in(TINY, &real.join("x.pack"), Some(&work), "")?;
        refused(&run, 1, "has the path of the pack");
        assert_eq!(files(&real)?.len(), 0);

        // A path that goes up from a directory that does not exist, and
        // then through a link to the work directory. With the flag the run
        // would write its pack under the name of one of its parts, and
        // remove it with its own files.
        fs::create_dir_all(real.join("w"))?;
        let work = directory.join("missing/../link/w");
        let pack = real.join("w").join("4c7dKh.part");
        let run = generate_in(TINY, &pack, Some(&work), "--overwrite")?;
        refused(&run, 1, up);
        assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
        assert!(!directory.join("missing").exists());
        assert_eq!(files(&real.join("w"))?.len(), 0);
        fs::remove_dir(real.join("w"))?;
    }

    // `resume` refuses a pack inside its work directory too, also with the
    // flag, and leaves the files of the directory as they are.
    let pack = directory.join("kept.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--keep-work")?)?;
    let before = files(&work)?;
    for name in ["state.json", "lock", "new.pack"] {
        let state = fs::read(work.join("state.json"))?;
        let run = resume_to(&work, Some(&work.join(name)), "--overwrite")?;
        refused(&run, 1, "the path of the pack is inside the work directory");
        assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
        assert_eq!(files(&work)?, before);
        assert_eq!(fs::read(work.join("state.json"))?, state);
        assert_eq!(fs::read_to_string(work.join("lock"))?, MARK);
    }
    Ok(())
}

/// Starts `reisko resume` of a work directory and returns the process.
fn start_resume(work: &Path, more: &[&str]) -> TestResult<std::process::Child> {
    Ok(std::process::Command::new(common::REISKO)
        .arg("resume")
        .arg(work)
        .args(["--threads", "2"])
        .args(more)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()?)
}

#[cfg(unix)]
#[test]
fn a_file_of_a_work_directory_that_is_not_regular_is_not_read() -> TestResult {
    let directory = directory("kinds")?;
    let (whole_pack, _) = uninterrupted(&directory)?;
    let pipe = |path: &Path| -> TestResult {
        fs::remove_file(path)?;
        let made = std::process::Command::new("mkfifo").arg(path).status()?;
        assert!(made.success());
        Ok(())
    };

    // A pipe with the name of a part, a link with the name of another part
    // to a file with the bytes of a part, and a part that is larger than a
    // part of the job can be. None is read: a command that opened the pipe
    // would wait for a writer and never end. The flops are solved again.
    let pack = directory.join("parts.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--keep-work")?)?;
    fs::remove_file(&pack)?;
    fs::remove_file(with_suffix(&pack, ".report.json"))?;
    let aside = directory.join("aside.part");
    fs::rename(work.join("3c8d8h.part"), &aside)?;
    std::os::unix::fs::symlink(&aside, work.join("3c8d8h.part"))?;
    pipe(&work.join("4c7dKh.part"))?;
    let large = fs::File::options()
        .write(true)
        .open(work.join("2c9cTc.part"))?;
    large.set_len(64 << 20)?;
    drop(large);
    let (status, stderr) = ended(start_resume(&work, &[])?)?;
    assert_eq!(status, Some(0), "{stderr}");
    for reason in [
        "4c7dKh: the part in the work directory cannot be used (it is not a regular file)",
        "3c8d8h: the part in the work directory cannot be used (it is not a regular file)",
        "2c9cTc: the part in the work directory cannot be used (the file is longer than expected)",
    ] {
        assert!(stderr.contains(reason), "{reason}: {stderr}");
    }
    assert!(stderr.contains("0 found in the work directory, 3 to solve"));
    assert_eq!(fs::read(&pack)?, whole_pack);
    assert!(!work.exists());

    // A pipe with the name of the state or of the job: the commands end
    // with an error and do not wait.
    for name in ["state.json", "job.json"] {
        let pack = directory.join(format!("{name}.pack"));
        let work = with_suffix(&pack, ".work");
        result(&generate(TINY, &pack, "--max-flops 1")?)?;
        pipe(&work.join(name))?;
        let (status, stderr) = ended(start_resume(&work, &[])?)?;
        assert_eq!(status, Some(1), "{stderr}");
        let error = format!("{name}: it is not a regular file");
        assert!(stderr.contains(&error), "{stderr}");
        let job = directory.join("tiny.json");
        fs::copy(TINY, &job)?;
        let (status, stderr) = ended(start_generate(&job.to_string_lossy(), &pack)?)?;
        assert_eq!(status, Some(1), "{stderr}");
        assert!(!pack.exists());
        assert_eq!(files(&work)?.len(), 4);
    }
    Ok(())
}

#[test]
fn a_job_whose_pack_is_in_place_is_finished_without_a_solve() -> TestResult {
    let directory = directory("in-place")?;
    let (whole_pack, whole_report) = uninterrupted(&directory)?;
    let complete = "and its report are complete; nothing is solved or written";

    // What a run leaves that is killed while it removes its work
    // directory: the pack and the report are complete, the parts are gone,
    // and then the state is gone too.
    for (round, gone) in [&["state.json"][..], &[]].iter().enumerate() {
        let pack = directory.join(format!("done-{round}.pack"));
        let report = with_suffix(&pack, ".report.json");
        let work = with_suffix(&pack, ".work");
        result(&generate(TINY, &pack, "--keep-work")?)?;
        for name in ["2c9cTc.part", "3c8d8h.part", "4c7dKh.part"] {
            fs::remove_file(work.join(name))?;
        }
        for name in *gone {
            fs::remove_file(work.join(name))?;
        }
        // `generate` does not replace the pack and says so.
        refused(
            &generate(TINY, &pack, "")?,
            1,
            "exists already; give --overwrite to replace it",
        );
        // `resume` sees that the pack of the job is in place. It solves
        // nothing, writes nothing and removes the directory.
        let run = resume(&work, "")?;
        let output = result(&run)?;
        assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
        assert!(run.stderr.contains(complete), "{run:?}");
        assert_eq!(output["complete"], json!(true));
        assert_eq!(output["work"], Value::Null);
        assert_eq!(output["pack"], json!(pack.to_string_lossy()));
        assert_eq!(output["report"], json!(report.to_string_lossy()));
        assert_eq!(output["pack_bytes"], json!(whole_pack.len()));
        assert_eq!(output["flops"]["solved"], json!(3));
        assert_eq!(output["flops"]["solved_in_this_run"], json!(0));
        assert_eq!(output["flops"]["missed"], json!([]));
        assert_eq!(fs::read(&pack)?, whole_pack);
        assert_eq!(fs::read(&report)?, whole_report);
        assert!(!work.exists());
    }

    // A work directory that was kept is finished in the same way, with
    // the flag or without it.
    let pack = directory.join("kept.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--keep-work")?)?;
    let run = resume(&work, "--keep-work --overwrite")?;
    let output = result(&run)?;
    assert!(run.stderr.contains(complete), "{run:?}");
    assert_eq!(output["work"], json!(work.to_string_lossy()));
    assert_eq!(files(&work)?.len(), 6);

    // A pack whose report does not agree with it is not the output of the
    // job. It is treated as any file at the path.
    let report = with_suffix(&pack, ".report.json");
    let own_report = fs::read(&report)?;
    fs::write(
        &report,
        String::from_utf8(own_report)?.replace(DATE, "2027-01-01"),
    )?;
    refused(&resume(&work, "--keep-work")?, 1, "exists already");
    // With the flag both are written again from the parts.
    let output = result(&resume(&work, "--overwrite")?)?;
    assert_eq!(output["flops"]["solved_in_this_run"], json!(0));
    assert_eq!(fs::read(&pack)?, whole_pack);
    assert_eq!(fs::read(&report)?, whole_report);

    // Without a state and without the pack of the job, nothing was solved.
    let pack = directory.join("none.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--keep-work")?)?;
    for name in ["2c9cTc.part", "3c8d8h.part", "4c7dKh.part", "state.json"] {
        fs::remove_file(work.join(name))?;
    }
    fs::write(&pack, b"not a pack")?;
    let run = resume(&work, "")?;
    refused(
        &run,
        1,
        "the directory has no state.json and holds no solved flop",
    );
    assert_eq!(files(&work)?, ["job.json", "lock"]);
    Ok(())
}

#[test]
fn a_hint_names_a_command_that_works() -> TestResult {
    let directory = directory("hints")?;
    let (whole_pack, _) = uninterrupted(&directory)?;
    let pack = directory.join("hint.pack");
    let work = directory.join("mywork");
    let command = format!(
        "`reisko resume {} --out {}`",
        work.to_string_lossy(),
        pack.to_string_lossy()
    );

    // The name of the work directory does not give the pack, so the hint
    // names it.
    let run = generate_in(TINY, &pack, Some(&work), "--max-flops 1")?;
    result(&run)?;
    let hint = format!("the job is not complete; go on with {command}");
    assert_eq!(run.stderr.lines().last(), Some(hint.as_str()));
    let run = generate_in(TINY, &pack, Some(&work), "")?;
    refused(
        &run,
        1,
        &format!("this job was started before; go on with {command}, or remove"),
    );
    // Without the pack the command fails, and with it the job goes on.
    let run = resume(&work, "")?;
    refused(&run, 1, "the name does not end with .work");
    let run = resume_to(&work, Some(&pack), "--max-flops 1")?;
    result(&run)?;
    assert_eq!(run.stderr.lines().last(), Some(hint.as_str()));
    result(&resume_to(&work, Some(&pack), "")?)?;
    assert_eq!(fs::read(&pack)?, whole_pack);

    // The name of the usual work directory gives the pack.
    let pack = directory.join("usual.pack");
    let work = with_suffix(&pack, ".work");
    let run = generate(TINY, &pack, "--max-flops 1")?;
    let hint = format!(
        "the job is not complete; go on with `reisko resume {}`",
        work.to_string_lossy()
    );
    assert_eq!(run.stderr.lines().last(), Some(hint.as_str()));
    let started = format!(
        "this job was started before; go on with `reisko resume {}`, or remove",
        work.to_string_lossy()
    );
    refused(&generate(TINY, &pack, "")?, 1, &started);
    Ok(())
}

#[cfg(unix)]
#[test]
fn a_link_that_leads_nowhere_is_not_replaced_without_a_flag() -> TestResult {
    let directory = directory("dangling")?;
    let nowhere = directory.join("missing");
    for name in ["tiny.pack", "tiny.pack.report.json"] {
        let pack = directory.join("tiny.pack");
        let link = directory.join(name);
        std::os::unix::fs::symlink(&nowhere, &link)?;
        let run = generate(TINY, &pack, "")?;
        let message = format!(
            "error: {} exists already; give --overwrite to replace it\n",
            link.to_string_lossy()
        );
        assert_eq!(
            (run.status, run.stderr.as_str()),
            (Some(1), message.as_str())
        );
        // Nothing was solved, and the link is as it was.
        assert_eq!(files(&directory)?, [name]);
        assert!(fs::symlink_metadata(&link)?.is_symlink());
        assert!(!nowhere.exists());

        // With the flag the link is replaced, and nothing is written
        // through it.
        result(&generate(TINY, &pack, "--overwrite")?)?;
        assert!(fs::symlink_metadata(&link)?.is_file());
        assert!(!nowhere.exists());
        fs::remove_file(&pack)?;
        fs::remove_file(with_suffix(&pack, ".report.json"))?;
    }
    Ok(())
}

#[test]
fn the_name_of_the_job_file_is_checked_before_the_path_of_the_pack() -> TestResult {
    let directory = directory("name-first")?;
    let job = directory.join("a\tjob.json");
    fs::copy(TINY, &job)?;
    // The directory of the pack does not exist, so the check of the path
    // of the pack fails too. The name of the job file comes first, and it
    // is what the error is about. The file that checks the path is created
    // after both.
    let pack = directory.join("missing").join("tiny.pack");
    let run = generate(&job.to_string_lossy(), &pack, "")?;
    refused(
        &run,
        1,
        "a\\tjob.json: the name of the job file must have 1 to 230 bytes",
    );
    assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
    assert_eq!(files(&directory)?, ["a\tjob.json"]);
    // With a name that passes, the path of the pack is what is refused.
    let run = generate(TINY, &pack, "")?;
    refused(&run, 1, "the directory of the pack does not exist");
    Ok(())
}

#[test]
fn a_run_that_waited_for_a_removed_directory_says_so() -> TestResult {
    let directory = directory("removed-lock")?;
    let pack = directory.join("gone.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--max-flops 1")?)?;

    // A run that finishes removes the lock file while it holds the lock.
    // This test does the same while a `resume` waits for the lock. The
    // lock that the `resume` then gets is on a file that the directory
    // does not have any more, and it is not the lock of the directory.
    let message = format!(
        "error: {}: another run removed the work directory while this run waited for it\n",
        work.to_string_lossy()
    );
    let mut seen = false;
    for attempt in 0..20_u64 {
        let lock = fs::File::options().write(true).open(work.join("lock"))?;
        lock.try_lock()?;
        let child = start_resume(&work, &[])?;
        // The `resume` waits for about a quarter of a second from the
        // moment at which it finds the lock held. How long it takes to get
        // there depends on the machine, so the pause varies.
        std::thread::sleep(std::time::Duration::from_millis(60 + 20 * (attempt % 8)));
        fs::remove_file(work.join("lock"))?;
        drop(lock);
        let (status, stderr) = ended(child)?;
        // Whatever the timing, the run never goes on in the directory.
        assert_eq!(status, Some(1), "{stderr}");
        assert_eq!(files(&work)?, ["4c7dKh.part", "job.json", "state.json"]);
        assert!(!pack.exists());
        fs::write(work.join("lock"), MARK)?;
        if stderr == message {
            seen = true;
            break;
        }
        // The `resume` came after the removal, or gave up before it.
        let early = stderr.contains("it has no file `lock` with the mark of one");
        let late = stderr.contains("the work directory is in use by another run");
        assert!(early || late, "{stderr}");
    }
    assert!(seen, "no attempt met the moment in which the run waited");
    Ok(())
}

#[test]
fn a_run_that_is_killed_is_finished_by_resume() -> TestResult {
    let directory = directory("killed")?;
    let job = six_flops(&directory)?;
    let whole = directory.join("whole.pack");
    result(&generate(&job, &whole, "")?)?;

    // The process is killed while it solves its second flop.
    let pack = directory.join("killed.pack");
    let work = with_suffix(&pack, ".work");
    let mut child = start(&["generate", &job], &pack)?;
    wait_for(&work.join("4c7dKh.part"));
    child.kill()?;
    child.wait()?;
    assert!(!pack.exists());
    let left = files(&work)?;
    assert!(left.contains(&String::from("state.json")), "{left:?}");

    // `resume` goes on from the parts and gives the pack of one run.
    let output = result(&resume(&work, "")?)?;
    assert_eq!(output["complete"], json!(true));
    let solved = output["flops"]["solved_in_this_run"]
        .as_u64()
        .ok_or("a count")?;
    assert!((1..=5).contains(&solved), "{solved}");
    assert_eq!(fs::read(&pack)?, fs::read(&whole)?);
    assert_eq!(
        fs::read(with_suffix(&pack, ".report.json"))?,
        fs::read(with_suffix(&whole, ".report.json"))?
    );
    assert!(!work.exists());
    Ok(())
}

#[test]
fn a_pack_of_another_run_is_not_taken_for_the_output_of_the_job() -> TestResult {
    let directory = directory("other-run")?;
    // A work directory of the tiny job with two solved flops.
    let pack = directory.join("own.pack");
    let report = with_suffix(&pack, ".report.json");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--max-flops 2")?)?;
    let before = files(&work)?;
    assert_eq!(before.len(), 5);
    let parts = [
        fs::read(work.join("4c7dKh.part"))?,
        fs::read(work.join("3c8d8h.part"))?,
    ];

    // Three other runs, each with a pack and a report that agree with each
    // other. Each differs from the job of the work directory in one thing
    // only: the date, the name of the job file, or the ranges under the
    // same name of the job.
    let run_of = |job: &Path, out: &Path, date: &str| -> TestResult {
        let (job, out) = (job.to_string_lossy(), out.to_string_lossy());
        let all = [
            "generate",
            &job,
            "--out",
            &out,
            "--date",
            date,
            "--threads",
            "2",
        ];
        assert_eq!(common::reisko_args(&all)?.status, Some(0));
        Ok(())
    };
    let named = directory.join("named");
    let ranged = directory.join("ranged");
    fs::create_dir_all(&named)?;
    fs::create_dir_all(&ranged)?;
    fs::copy(TINY, named.join("other-name.json"))?;
    let changed = TINY_TEXT.replace("\"QQ-JJ, AQs\"", "\"QQ-TT, AQs\"");
    assert_ne!(changed, TINY_TEXT);
    fs::write(ranged.join("tiny.json"), changed)?;
    let others = [
        ("date", std::path::PathBuf::from(TINY), "2027-01-01"),
        ("name", named.join("other-name.json"), DATE),
        ("ranges", ranged.join("tiny.json"), DATE),
    ];
    for (what, job, date) in others {
        let other = directory.join(format!("{what}.pack"));
        run_of(&job, &other, date)?;
        // The pack and the report of the other run are at the path of the
        // pack of the work directory.
        fs::copy(&other, &pack)?;
        fs::copy(with_suffix(&other, ".report.json"), &report)?;
        // They pass the checks of a pack with its report.
        let verified = common::reisko_args(&["verify", &pack.to_string_lossy(), "--sample", "0"])?;
        assert_eq!(verified.status, Some(0), "{what}: {verified:?}");

        // `resume` does not take them for the output of its job: it does
        // not finish, and it leaves the directory with its parts.
        let run = resume(&work, "")?;
        refused(&run, 1, "exists already; give --overwrite to replace it");
        assert_eq!(run.stderr.lines().count(), 1, "{what}: {run:?}");
        assert_eq!(files(&work)?, before, "{what}");
        assert_eq!(fs::read(work.join("4c7dKh.part"))?, parts[0], "{what}");
        assert_eq!(fs::read(work.join("3c8d8h.part"))?, parts[1], "{what}");
        assert_eq!(fs::read(&pack)?, fs::read(&other)?, "{what}");
    }
    Ok(())
}

#[test]
fn a_directory_with_nothing_but_its_lock_is_not_finished_by_a_guess() -> TestResult {
    let directory = directory("lock-only")?;
    let (whole_pack, _) = uninterrupted(&directory)?;

    // What a run leaves that is stopped at the very end of the removal:
    // the complete pack with its report, and a directory with the lock
    // file. The directory does not say which job it was for.
    let pack = directory.join("last.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "")?)?;
    fs::create_dir_all(&work)?;
    fs::write(work.join("lock"), MARK)?;
    let run = resume(&work, "")?;
    let message = format!(
        "error: {}: the directory holds nothing but its lock file, and {} exists; a run may \
         have written that pack and stopped while it removed the directory; check the pack with \
         `reisko verify`, and remove the directory if the pack is complete\n",
        work.to_string_lossy(),
        pack.to_string_lossy()
    );
    assert_eq!((run.status, run.stdout.as_str()), (Some(1), ""));
    assert_eq!(run.stderr, message);
    // Nothing is removed and nothing is written.
    assert_eq!(files(&work)?, ["lock"]);
    assert_eq!(fs::read(&pack)?, whole_pack);
    // `generate` does not replace the pack, and says so.
    refused(&generate(TINY, &pack, "")?, 1, "exists already");
    assert_eq!(files(&work)?, ["lock"]);

    // Without anything at the path of the pack, the directory is one in
    // which no flop was solved.
    fs::remove_file(&pack)?;
    let run = resume(&work, "")?;
    refused(
        &run,
        1,
        "the directory has no state.json and holds no solved flop",
    );
    Ok(())
}

#[test]
fn a_run_that_waited_for_an_empty_lock_looks_at_the_directory_again() -> TestResult {
    let directory = directory("empty-lock-race")?;
    // The files of a run of the tiny job that solved one flop.
    let first = directory.join("first.pack");
    let first_work = with_suffix(&first, ".work");
    result(&generate(TINY, &first, "--max-flops 1")?)?;
    let names = ["4c7dKh.part", "job.json", "state.json"];
    // Another job, which a second run starts in the same directory.
    let quick = directory.join("quick.json");
    fs::write(
        &quick,
        TINY_TEXT.replace("\"name\": \"tiny\"", "\"name\": \"quick\""),
    )?;
    let quick = quick.to_string_lossy().into_owned();
    let second = directory.join("second.pack");

    let other_job = "the directory holds another job, tiny";
    let in_use = "the work directory is in use by another run";
    let mut seen = 0;
    for attempt in 0..12_u64 {
        // A directory with nothing but an empty lock file. This test is
        // the first run: it holds the lock, as a run does that takes such
        // a directory.
        let work = directory.join(format!("shared-{attempt}.work"));
        fs::create_dir(&work)?;
        let work_text = work.to_string_lossy().into_owned();
        let mut lock = fs::File::options()
            .write(true)
            .create_new(true)
            .open(work.join("lock"))?;
        lock.try_lock()?;
        // The second run finds the empty lock file and waits for the lock.
        let child = start(
            &["generate", &quick, "--work", &work_text, "--max-flops", "1"],
            &second,
        )?;
        std::thread::sleep(std::time::Duration::from_millis(40 + 20 * (attempt % 8)));
        // The first run writes the mark, starts its job, solves a flop and
        // ends.
        std::io::Write::write_all(&mut lock, MARK.as_bytes())?;
        for name in names {
            fs::copy(first_work.join(name), work.join(name))?;
        }
        drop(lock);
        let (status, stderr) = ended(child)?;

        // Whatever the timing, the second run does not take the directory:
        // it sees the job of the first run, or the lock that is held.
        assert_eq!(status, Some(1), "{stderr}");
        assert!(!stderr.contains("cannot be used"), "{stderr}");
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
        assert!(
            stderr.contains(other_job) || stderr.contains(in_use),
            "{stderr}"
        );
        assert_eq!(
            files(&work)?,
            ["4c7dKh.part", "job.json", "lock", "state.json"]
        );
        for name in names {
            assert_eq!(fs::read(work.join(name))?, fs::read(first_work.join(name))?);
        }
        assert!(!second.exists());
        if stderr.contains(other_job) {
            seen += 1;
        }
        if seen == 3 {
            break;
        }
    }
    assert!(seen > 0, "no attempt got past the lock");
    Ok(())
}

#[test]
fn a_directory_with_the_name_of_a_part_stops_the_run_before_it_solves() -> TestResult {
    let directory = directory("part-directory")?;
    let (whole_pack, _) = uninterrupted(&directory)?;
    let pack = directory.join("blocked.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--max-flops 1")?)?;

    // A directory has the name of the part of a flop that is still to
    // solve. A part cannot take its place. The run says so before it
    // solves anything, and not after the solve of the flop.
    let in_the_way = work.join("3c8d8h.part");
    fs::create_dir(&in_the_way)?;
    for _ in 0..2 {
        let run = resume(&work, "")?;
        let message = format!(
            "error: {}: a directory has the name of the part of the flop 3c8d8h, so the part \
             cannot be written; remove the directory\n",
            in_the_way.to_string_lossy()
        );
        assert_eq!((run.status, run.stdout.as_str()), (Some(1), ""));
        assert_eq!(run.stderr, message);
        assert_eq!(
            files(&work)?,
            [
                "3c8d8h.part",
                "4c7dKh.part",
                "job.json",
                "lock",
                "state.json"
            ]
        );
    }
    // Without the directory the job goes on.
    fs::remove_dir(&in_the_way)?;
    result(&resume(&work, "")?)?;
    assert_eq!(fs::read(&pack)?, whole_pack);
    Ok(())
}

#[test]
fn a_strict_resume_of_a_pack_in_place_says_that_the_pack_is_there() -> TestResult {
    let directory = directory("strict-in-place")?;
    let job = job_with_a_miss(&directory)?;
    let pack = directory.join("miss.pack");
    let work = with_suffix(&pack, ".work");
    // A run without the flag writes the pack with the flop that missed.
    let first = result(&generate(&job, &pack, "--keep-work")?)?;
    let missed = list(&first, "/flops/missed")?;
    let flop = missed
        .first()
        .and_then(Value::as_str)
        .ok_or("a flop that missed")?;
    let written = fs::read(&pack)?;

    let run = resume(&work, "--strict")?;
    let reason = format!("miss.pack: the pack is complete, and its flop {flop} reached");
    refused(&run, 1, &reason);
    refused(&run, 1, "with --strict the work directory");
    assert!(!run.stderr.contains("no pack is written"), "{run:?}");
    // The pack and the work directory are as they were.
    assert_eq!(fs::read(&pack)?, written);
    assert_eq!(files(&work)?.len(), 6);
    // Without the flag the job is finished.
    let output = result(&resume(&work, "")?)?;
    assert_eq!(output["flops"]["missed"], first["flops"]["missed"]);
    assert!(!work.exists());
    Ok(())
}

#[test]
fn a_work_directory_of_a_job_with_a_number_of_threads_is_refused() -> TestResult {
    let directory = directory("old-work")?;
    let pack = directory.join("old.pack");
    let work = with_suffix(&pack, ".work");
    result(&generate(TINY, &pack, "--max-flops 1")?)?;

    // The work directory of an earlier form of the job: its `job.json`
    // holds a number of threads. A job is finished by the version that
    // started it, so the directory is refused, and the message names the
    // field.
    let job_file = work.join("job.json");
    let job = fs::read_to_string(&job_file)?;
    let old = job.replace(
        "\"memory_limit\": 1073741824",
        "\"memory_limit\": 1073741824,\n    \"threads\": 1",
    );
    assert_ne!(old, job);
    fs::write(&job_file, &old)?;
    let before = files(&work)?;
    let run = resume(&work, "")?;
    refused(
        &run,
        1,
        "job.json: the job file cannot be read: unknown field `threads`",
    );
    assert_eq!(run.stderr.lines().count(), 1, "{run:?}");
    // Nothing is solved and nothing is removed.
    assert_eq!(files(&work)?, before);
    assert_eq!(fs::read_to_string(&job_file)?, old);
    assert!(!pack.exists());
    // `generate` does not take the directory either.
    let run = generate(TINY, &pack, "")?;
    refused(
        &run,
        1,
        "the path exists and is not a work directory of this version",
    );
    assert_eq!(files(&work)?, before);
    Ok(())
}
