//! Tests of `reisko iterate`: the rounds of preflop and postflop solves in
//! a directory.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use reisko_ranges::{HandClass, HandRange};
use reisko_reader::PackReader;
use reisko_study::{FlopSample, Library};
use reisko_tree::Position;

use common::{DATE, REISKO, Run, TestResult, directory, list, number, reisko_args, result, text};
use serde_json::{Value, json};

/// A cheap iteration: 20 big blinds, the pot after a 4-bet and a call with
/// narrow ranges, a small tree and a rough target. `FLOPS` and `ROUNDS`
/// are filled in by the tests.
const CHEAP: &str = r#"{
  "schema": 1,
  "name": "cheap",
  "preflop": { "stacks": [2000, 2000], "target": 0.0001 },
  "postflop": {
    "tree": {
      "max_raises": 0,
      "sizes": {
        "flop": {
          "out_of_position": { "bets": [0.5], "raises": [] },
          "in_position": { "bets": [0.5], "raises": [] }
        },
        "turn": {
          "out_of_position": { "bets": [], "raises": [] },
          "in_position": { "bets": [], "raises": [] }
        },
        "river": {
          "out_of_position": { "bets": [], "raises": [] },
          "in_position": { "bets": [], "raises": [] }
        }
      }
    },
    "solve": { "target": 0.01, "max_iterations": 30 }
  },
  "flops": FLOPS,
  "lines": ["raise:250,raise:750,raise:1725,call"],
  "min_weight": 0.05,
  "rounds": ROUNDS,
  "target": 0,
  "data": { "license": "CC-BY-4.0", "generated_by": "Example Lab" }
}"#;

/// Two flops and four flops as a list.
const TWO: &str = "[\"Ks 7d 4c\", \"8h 8d 3c\"]";
const FOUR: &str = "[\"Ks 7d 4c\", \"8h 8d 3c\", \"Ts 9s 2s\", \"Ah Jd 5c\"]";

/// The node of the preflop tree at which the line of [`CHEAP`] reaches the
/// flop.
const NODE: u32 = 10;

/// Writes an iteration file into a directory and returns its path.
fn iteration(directory: &Path, flops: &str, rounds: u32) -> TestResult<String> {
    let written = CHEAP
        .replace("FLOPS", flops)
        .replace("ROUNDS", &rounds.to_string());
    let path = directory.join("cheap.json");
    fs::write(&path, written)?;
    Ok(path.to_string_lossy().into_owned())
}

/// Runs `reisko iterate` on a file and a directory with more arguments.
fn iterate(file: &str, work: &Path, more: &[&str]) -> TestResult<Run> {
    let work = work.to_string_lossy();
    let mut all = vec!["iterate", file, "--work", &work, "--json"];
    all.extend(more);
    if !more.contains(&"--threads") {
        all.extend(["--threads", "2"]);
    }
    if !more.contains(&"--date") {
        all.extend(["--date", DATE]);
    }
    reisko_args(&all)
}

/// Returns the files of a directory with their bytes.
fn files(directory: &Path) -> TestResult<BTreeMap<String, Vec<u8>>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        assert!(entry.file_type()?.is_file(), "{name} is not a file");
        found.insert(name, fs::read(entry.path())?);
    }
    Ok(found)
}

/// Checks that two directories hold the same files, byte for byte.
fn assert_same_files(first: &Path, second: &Path) -> TestResult {
    let (first, second) = (files(first)?, files(second)?);
    assert_eq!(
        first.keys().collect::<Vec<_>>(),
        second.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &first {
        assert!(second.get(name) == Some(bytes), "{name} differs");
    }
    Ok(())
}

/// Returns the name of a file of a round of the line of [`CHEAP`].
fn line_file(round: u32, ending: &str) -> String {
    format!("round-{round:03}.line-{NODE}.{ending}")
}

/// Returns the mean and the largest number of a change of a round.
fn change(round: &Value, field: &str) -> TestResult<(f64, f64)> {
    Ok((
        number(round, &format!("/{field}/mean"))?,
        number(round, &format!("/{field}/largest"))?,
    ))
}

/// Writes the small case into a directory and returns its path: ten big
/// blinds and the pot after a raise and a call, one flop with a rough
/// target, and only the classes that mostly take the line. It is small
/// enough to run in every test run.
fn small_case(directory: &Path, rounds: u32, target: &str) -> TestResult<String> {
    let written = CHEAP
        .replace("[2000, 2000]", "[1000, 1000]")
        .replace("\"max_iterations\": 30", "\"max_iterations\": 8")
        .replace("FLOPS", "[\"Ks 7d 4c\"]")
        .replace(
            "[\"raise:250,raise:750,raise:1725,call\"]",
            "[\"raise:250,call\"]",
        )
        .replace("\"min_weight\": 0.05", "\"min_weight\": 0.5")
        .replace("ROUNDS", &rounds.to_string())
        .replace("\"target\": 0,", &format!("\"target\": {target},"));
    assert!(written.contains(&format!("\"target\": {target},")));
    let file = directory.join("small.json");
    fs::write(&file, written)?;
    Ok(file.to_string_lossy().into_owned())
}

/// Checks the lines of the small case: the first round is modeled, and
/// later rounds take the listed line from its pack and the other line from
/// the model.
fn check_lines(output: &Value, work: &Path) -> TestResult {
    let rounds = list(output, "/rounds")?;
    for line in list(&rounds[0], "/lines")? {
        assert_eq!(line["values"], json!("modeled"));
        assert_eq!(line["reason"], json!("first_round"));
        assert_eq!(line["pack"], Value::Null);
    }
    assert_eq!(text(&rounds[0], "/lines/0/next")?, "solve");
    assert_eq!(text(&rounds[0], "/lines/1/next")?, "not_listed");
    let lines = list(&rounds[rounds.len() - 1], "/lines")?;
    let names: Vec<&Value> = lines.iter().map(|line| &line["line"]).collect();
    assert_eq!(
        names,
        [&json!("raise:250,call"), &json!("raise:250,raise:750,call")]
    );
    let solved = &lines[0];
    assert_eq!(
        (&solved["pot"], &solved["stack"]),
        (&json!(500), &json!(750))
    );
    // With a smallest weight, some classes of the ranges have no value in
    // the pack, and the result says so.
    assert_eq!(solved["values"], json!("partly_solved"));
    assert_eq!(solved["reason"], Value::Null);
    assert_eq!(solved["flops"], json!(1));
    assert_eq!(solved["sampling_error"], Value::Null);
    let pack = text(solved, "/pack")?;
    assert!(work.join(pack).is_file(), "{pack}");
    let share = number(solved, "/modeled_share/0")?;
    assert!(share > 0.0 && share < 1.0, "{share}");
    assert_eq!(solved["next"], Value::Null);
    assert_eq!(lines[1]["values"], json!("modeled"));
    assert_eq!(lines[1]["reason"], json!("not_listed"));
    assert_eq!(lines[1]["modeled_share"], json!([1.0, 1.0]));
    Ok(())
}

/// Checks the mean strategy of the last round as its file holds it, in the
/// form of `solve preflop`: it is evaluated and not solved, and its numbers
/// are those of the round.
fn check_strategy(output: &Value) -> TestResult {
    let rounds = list(output, "/rounds")?;
    let last = &rounds[rounds.len() - 1];
    let path = text(output, "/strategy")?;
    assert!(
        path.ends_with(&format!("round-{:03}.mean.json", rounds.len())),
        "{path}"
    );
    let strategy: Value = serde_json::from_str(&fs::read_to_string(path)?)?;
    assert_eq!(strategy["kind"], json!("preflop"));
    assert_eq!(strategy["report"]["solver"], json!("evaluated"));
    assert_eq!(strategy["report"]["iterations"], json!(0));
    // The numbers of the file are in chips, with 100 chips to a big blind.
    let chips = number(&strategy, "/report/exploitability")?;
    assert!((chips / 100.0 - number(last, "/exploitability")?).abs() < 1e-12);
    for seat in 0..2 {
        let gain = number(&strategy, &format!("/report/gains/{seat}"))?;
        assert!((gain / 100.0 - number(last, &format!("/gains/{seat}"))?).abs() < 1e-12);
    }
    // It counts the line with a pack that lacks classes as modeled.
    assert_eq!(strategy["report"]["leaves"]["modeled"], json!(2));
    assert_eq!(strategy["tree"]["flops"], json!(2));
    // Its frequencies are those of a strategy: every class takes the
    // actions of a decision with a sum of one.
    let decisions = list(&strategy, "/decisions")?;
    assert!(decisions.len() >= 4, "{}", decisions.len());
    for decision in decisions {
        let actions = list(decision, "/frequencies")?;
        for class in 0..169 {
            let mut sum = 0.0;
            for action in actions {
                sum += number(action, &format!("/{class}"))?;
            }
            assert!((sum - 1.0).abs() < 1e-9, "{sum}");
        }
    }
    // The solution of the round itself is kept next to it.
    let solved: Value = serde_json::from_str(&fs::read_to_string(
        path.replace(".mean.json", ".preflop.json"),
    )?)?;
    assert_eq!(solved["report"]["solver"], json!("classes"));
    assert!(number(&solved, "/report/exploitability")? / 100.0 <= 0.000_1);
    Ok(())
}

#[test]
fn the_mean_strategy_of_a_small_case_is_measured_in_every_round() -> TestResult {
    let directory = directory("iterate-small")?;
    let file = small_case(&directory, 4, "0.01")?;
    let work = directory.join("work");
    let run = iterate(&file, &work, &[])?;
    let output = result(&run)?;
    assert_eq!(output["kind"], json!("iterate"));
    assert_eq!(output["complete"], json!(true));
    assert_eq!(output["target"], json!(0.01));
    assert_eq!(
        output["flops"],
        json!({ "count": 1, "population": 1, "chosen": "list", "seed": null })
    );
    let rounds = list(&output, "/rounds")?;
    assert_eq!(rounds.len(), 4);
    let mut measured = Vec::new();
    for (index, round) in rounds.iter().enumerate() {
        assert_eq!(round["round"], json!(index + 1));
        // The solve of the round reaches its own target.
        let solved = number(round, "/preflop/exploitability")?;
        assert!(solved > 0.0 && solved <= 0.000_1, "{solved}");
        assert_eq!(round["preflop"]["converged"], json!(true));
        // The exploitability of the mean strategy is the mean of what the
        // two seats gain with a best response.
        let exploitability = number(round, "/exploitability")?;
        let gains = [number(round, "/gains/0")?, number(round, "/gains/1")?];
        assert!(gains[0] >= 0.0 && gains[1] >= 0.0, "{gains:?}");
        assert!((exploitability - f64::midpoint(gains[0], gains[1])).abs() < 1e-12);
        measured.push(exploitability);
        assert_eq!(round["sampling"], Value::Null);
        if index == 0 {
            // The mean of one round is that round.
            assert!(
                (exploitability - solved).abs() < 1e-9,
                "{exploitability} {solved}"
            );
            assert_eq!(round["change"], Value::Null);
            assert_eq!(round["distance"], Value::Null);
            continue;
        }
        // The ranges of the mean strategy move by the share of the round
        // of the distance of the new solution.
        let (mean, largest) = change(round, "change")?;
        let (far, farthest) = change(round, "distance")?;
        let share = 1.0 / f64::from(u32::try_from(index + 1)?);
        assert!((mean - far * share).abs() < 1e-12 && (largest - farthest * share).abs() < 1e-12);
        assert!(mean > 0.0 && mean <= largest && largest <= 1.0);
    }
    // What was measured, and what the test pins: within the values of its
    // round, the mean strategy of this rough case is exploitable by 0.01
    // to 0.03 big blinds from the second round on. That does not fall over
    // the rounds, it is above the target of 0.01, and it stays within 0.05.
    // So the rounds stop at their limit, and the result says so. This is
    // not a case that converges.
    for exploitability in &measured[1..] {
        assert!((0.01..0.05).contains(exploitability), "{measured:?}");
    }
    assert!(measured[3] > measured[1], "{measured:?}");
    assert_eq!(output["stopped"], json!("round_limit"));
    assert_eq!(rounds[3]["stopped"], json!("round_limit"));
    // The flops of the last round were solved for the mean strategy of the
    // round before, and the result states how far its ranges are from it.
    assert_eq!(output["remaining_change"], rounds[3]["change"]);
    check_lines(&output, &work)?;
    check_strategy(&output)?;

    // A finished run answers without solving, as JSON and as text.
    let again = iterate(&file, &work, &[])?;
    assert_eq!(again.stderr, "");
    assert_eq!(again.stdout, run.stdout);
    let shown = reisko_args(&["iterate", &file, "--work", &work.to_string_lossy()])?;
    assert_eq!((shown.status, shown.stderr.as_str()), (Some(0), ""));
    for part in [
        "stopped: the limit of 4 rounds was reached, and the mean strategy is exploitable by more \
         than the target of 0.01 big blinds",
        "flops: a list of 1 flop, for which no sampling error is stated",
        "round  exploitability  gains by seat     change  largest  distance  largest  one error",
        "the flops of round 4 were solved for the mean strategy of the round before; the ranges \
         of the result are ",
        "  raise:250,call: pot 500, stack 750, ",
        "partly solved from round-",
        "  raise:250,raise:750,call: pot 1500, stack 250, ",
        "modeled (not listed)",
        "mean preflop strategy of all rounds: ",
    ] {
        assert!(shown.stdout.contains(part), "{part}: {}", shown.stdout);
    }
    Ok(())
}

#[test]
fn the_rounds_stop_when_the_mean_strategy_is_within_the_target() -> TestResult {
    // The small case with a target of 0.02 big blinds, which its mean
    // strategy is within in the second round.
    let directory = directory("iterate-target")?;
    let file = small_case(&directory, 4, "0.02")?;
    let work = directory.join("work");
    let output = result(&iterate(&file, &work, &[])?)?;
    assert_eq!(output["stopped"], json!("target"));
    let rounds = list(&output, "/rounds")?;
    assert_eq!(rounds.len(), 2);
    // The first round is within the target too, but it has no packs: its
    // exploitability is that of a solve within the model, and it does not
    // stop the rounds.
    assert!(number(&rounds[0], "/exploitability")? < 0.02);
    assert_eq!(rounds[0]["stopped"], Value::Null);
    let reached = number(&rounds[1], "/exploitability")?;
    assert!(reached > 0.01 && reached <= 0.02, "{reached}");
    assert_eq!(rounds[1]["stopped"], json!("target"));
    assert_eq!(output["remaining_change"], rounds[1]["change"]);
    let shown = reisko_args(&["iterate", &file, "--work", &work.to_string_lossy()])?;
    assert!(
        shown.stdout.contains(
            "stopped: the mean strategy is exploitable by at most the target of 0.02 big blinds"
        ),
        "{}",
        shown.stdout
    );
    Ok(())
}

/// Runs an iteration through in a directory and returns the rounds of its
/// result.
fn whole(file: &str, work: &Path) -> TestResult<Value> {
    let output = result(&iterate(file, work, &[])?)?;
    assert_eq!(output["complete"], json!(true));
    assert_eq!(output["stopped"], json!("round_limit"));
    Ok(output["rounds"].clone())
}

/// Waits until a file exists.
fn wait_for(path: &Path) {
    let waiting = std::time::Instant::now();
    while !path.exists() {
        let name = path.display();
        assert!(waiting.elapsed().as_secs() < 120, "{name} did not appear");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[test]
fn a_run_that_is_killed_goes_on_and_gives_the_same_files() -> TestResult {
    let directory = directory("iterate-killed")?;
    let file = iteration(&directory, FOUR, 3)?;
    let through = directory.join("through");
    let rounds = whole(&file, &through)?;

    // The process is killed while it solves the second flop of the first
    // round.
    let work = directory.join("killed");
    let mut child = Command::new(REISKO)
        .args(["iterate", &file, "--work"])
        .arg(&work)
        .args(["--threads", "1", "--json", "--date", DATE])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let pack_work: PathBuf = work.join(line_file(1, "pack.work"));
    wait_for(&pack_work.join("4c7dKh.part"));
    child.kill()?;
    child.wait()?;
    assert!(work.join("round-001.json").is_file());
    assert!(!work.join(line_file(1, "pack")).exists());
    assert!(!work.join("round-002.json").exists());

    // The same command goes on: it resumes the pack and solves the rest.
    let run = iterate(&file, &work, &["--threads", "4"])?;
    let output = result(&run)?;
    // The first pack goes on from the flops that the killed run saved.
    let first = run
        .stderr
        .lines()
        .find(|line| line.contains(" found in the work directory"))
        .ok_or("no line of a pack")?;
    assert!(first.starts_with("cheap.r001.n10: 4 flops, "), "{first}");
    assert!(!first.contains(" 0 found"), "{first}");
    assert!(
        !run.stderr.contains("round 1: preflop solved"),
        "{}",
        run.stderr
    );
    assert_eq!(output["complete"], json!(true));
    assert_eq!(output["rounds"], rounds);
    assert_same_files(&through, &work)?;
    Ok(())
}

#[test]
fn the_result_does_not_depend_on_the_threads_or_on_the_number_of_runs() -> TestResult {
    let directory = directory("iterate-deterministic")?;
    let file = iteration(&directory, TWO, 3)?;
    let through = directory.join("through");
    let rounds = whole(&file, &through)?;
    assert_eq!(rounds.as_array().map(Vec::len), Some(3));
    // The packs and their reports state the date of the first start.
    for round in 1..=2 {
        let pack = PackReader::open(through.join(line_file(round, "pack")))?;
        assert_eq!(pack.manifest().info().generated(), DATE);
        let report: Value = serde_json::from_str(&fs::read_to_string(
            through.join(line_file(round, "pack.report.json")),
        )?)?;
        assert_eq!(report["generated"], json!(DATE));
    }

    // One thread.
    let single = directory.join("single");
    let output = result(&iterate(&file, &single, &["--threads", "1"])?)?;
    assert_eq!(output["rounds"], rounds);
    assert_same_files(&through, &single)?;

    // One flop in every run: the run stops, says so and goes on.
    let sliced = directory.join("sliced");
    let mut runs = 0;
    let output = loop {
        let run = iterate(&file, &sliced, &["--max-flops", "1", "--threads", "4"])?;
        let output = result(&run)?;
        runs += 1;
        if output["complete"] == json!(true) {
            break output;
        }
        assert_eq!(output["stopped"], Value::Null);
        assert!(
            run.stderr.contains("the iteration is not complete"),
            "{}",
            run.stderr
        );
        assert!(runs < 10, "the runs do not end");
    };
    // Two rounds solve two flops each. The last run solves the last flop
    // and the last round.
    assert_eq!(runs, 4);
    assert_eq!(output["rounds"], rounds);
    assert_same_files(&through, &sliced)?;
    Ok(())
}

#[test]
fn the_flops_of_a_round_can_be_solved_elsewhere_and_merged() -> TestResult {
    let directory = directory("iterate-merged")?;
    let file = iteration(&directory, FOUR, 2)?;
    let through = directory.join("through");
    let rounds = whole(&file, &through)?;

    // The jobs of the round are written, and nothing is solved.
    let work = directory.join("work");
    let run = iterate(&file, &work, &["--jobs-only"])?;
    let output = result(&run)?;
    assert_eq!(output["complete"], json!(false));
    assert!(run.stderr.contains("needs the pack"), "{}", run.stderr);
    let job = work.join(line_file(1, "json"));
    let pack = work.join(line_file(1, "pack"));
    assert!(job.is_file() && !pack.exists());
    assert_eq!(
        fs::read(&job)?,
        fs::read(through.join(line_file(1, "json")))?
    );

    // The job is split, its parts are generated, and their packs are
    // merged to the path of the pack of the line.
    let parts = directory.join("parts");
    let job = job.to_string_lossy().into_owned();
    let run = |arguments: &[&str]| -> TestResult {
        let run = reisko_args(arguments)?;
        assert_eq!(run.status, Some(0), "{arguments:?}: {}", run.stderr);
        Ok(())
    };
    let parts_text = parts.to_string_lossy().into_owned();
    run(&["split", &job, "--parts", "2", "--out-dir", &parts_text])?;
    let mut packs = Vec::new();
    for part in 1..=2 {
        let part_job = parts.join(line_file(1, &format!("part-{part}-of-2.json")));
        let part_pack = parts
            .join(format!("{part}.pack"))
            .to_string_lossy()
            .into_owned();
        let part_job = part_job.to_string_lossy().into_owned();
        run(&["generate", &part_job, "--out", &part_pack, "--date", DATE])?;
        packs.push(part_pack);
    }
    let pack_text = pack.to_string_lossy().into_owned();
    run(&["merge", &job, &packs[0], &packs[1], "--out", &pack_text])?;

    // The command takes the merged pack and solves the next round.
    let run = iterate(&file, &work, &[])?;
    let output = result(&run)?;
    assert!(!run.stderr.contains("round 1: solving"), "{}", run.stderr);
    assert!(
        run.stderr.contains("round 2: preflop solved"),
        "{}",
        run.stderr
    );
    assert_eq!(output["complete"], json!(true));
    assert_eq!(output["rounds"], rounds);
    Ok(())
}

#[test]
fn a_sample_of_the_flops_states_its_sampling_error() -> TestResult {
    let directory = directory("iterate-sample")?;
    let file = iteration(&directory, "{ \"sample\": 12, \"seed\": 5 }", 2)?;
    let work = directory.join("work");
    let output = result(&iterate(&file, &work, &[])?)?;
    assert_eq!(
        output["flops"],
        json!({ "count": 12, "population": 1755, "chosen": "sample", "seed": 5 })
    );
    let rounds = list(&output, "/rounds")?;
    assert_eq!(rounds.len(), 2);
    // The first round has no pack and no error.
    assert_eq!(rounds[0]["lines"][2]["sampling_error"], Value::Null);
    assert_eq!(rounds[0]["sampling"], Value::Null);
    let line = &rounds[1]["lines"][2];
    assert_eq!(line["flops"], json!(12));
    let largest = number(line, "/sampling_error/largest")?;
    let mean = number(line, "/sampling_error/mean")?;
    // Twelve flops of 1,755 leave a large error, in big blinds. The pot has
    // 34.5 big blinds.
    assert!(mean > 0.01 && mean <= largest, "{mean} {largest}");
    // Every class has hands on two flops or more, and twelve flops are
    // enough for an error of about the right size.
    assert_eq!(line["sampling_error"]["without_error"], json!([[], []]));
    assert_eq!(line["sampling_error"]["small_sample"], json!(false));
    // A second evaluation with moved values shows what the error does to
    // the exploitability. The target of this iteration is 0, which is
    // further away than that.
    let moved = number(&rounds[1], "/sampling")?;
    let exploitability = number(&rounds[1], "/exploitability")?;
    assert!(moved > 0.0 && exploitability > moved);
    assert_eq!(output["stopped"], json!("round_limit"));
    // With a target just below that exploitability, the rest is within
    // what the sampling error moves: the rounds stop for that reason.
    assert!(exploitability > 0.000_08 && exploitability - 0.000_08 <= moved);
    let near = directory.join("near.json");
    let written = fs::read_to_string(&file)?.replace("\"target\": 0,", "\"target\": 0.00008,");
    assert!(written.contains("\"target\": 0.00008,"));
    fs::write(&near, written)?;
    let near = near.to_string_lossy().into_owned();
    let other = directory.join("near");
    let stopped = result(&iterate(&near, &other, &[])?)?;
    assert_eq!(stopped["stopped"], json!("sampling_error"));
    assert_eq!(
        stopped["rounds"][1]["exploitability"],
        rounds[1]["exploitability"]
    );
    let shown = reisko_args(&["iterate", &near, "--work", &other.to_string_lossy()])?;
    assert!(
        shown.stdout.contains(
            "stopped: the mean strategy is above the target of 0.00008 big blinds by no more \
             than one standard error of the values moves its exploitability"
        ),
        "{}",
        shown.stdout
    );
    // The lines without a pack state no error.
    assert_eq!(rounds[1]["lines"][0]["sampling_error"], Value::Null);
    Ok(())
}

#[test]
fn an_error_that_cannot_be_relied_on_is_named_and_stops_nothing() -> TestResult {
    let directory = directory("iterate-small-sample")?;
    // Three flops: the errors are stated with a warning, and they do not
    // carry a stop. The target is just below the exploitability, as in the
    // test of the sample of twelve flops.
    let written = CHEAP
        .replace("FLOPS", "{ \"sample\": 3, \"seed\": 5 }")
        .replace("ROUNDS", "2")
        .replace("\"target\": 0,", "\"target\": 0.00008,");
    let three = directory.join("three.json");
    fs::write(&three, &written)?;
    let three = three.to_string_lossy().into_owned();
    let work = directory.join("three");
    let output = result(&iterate(&three, &work, &[])?)?;
    let round = &output["rounds"][1];
    let error = &round["lines"][2]["sampling_error"];
    assert_eq!(error["small_sample"], json!(true));
    assert!(number(error, "/largest")? > 0.0);
    assert_eq!(round["sampling"], Value::Null);
    let exploitability = number(round, "/exploitability")?;
    assert!(
        exploitability > 0.000_08 && exploitability < 0.000_1,
        "{exploitability}"
    );
    assert_eq!(output["stopped"], json!("round_limit"));
    let shown = reisko_args(&["iterate", &three, "--work", &work.to_string_lossy()])?;
    assert!(
        shown.stdout.contains(
            "warning: the sample has fewer than 10 flops, and a stated error is too small"
        ),
        "{}",
        shown.stdout
    );

    // One flop: no error can be stated, and the output says so and names
    // the classes.
    let one = directory.join("one.json");
    fs::write(&one, written.replace("\"sample\": 3", "\"sample\": 1"))?;
    let one = one.to_string_lossy().into_owned();
    let work = directory.join("one");
    let output = result(&iterate(&one, &work, &[])?)?;
    let round = &output["rounds"][1];
    let error = &round["lines"][2]["sampling_error"];
    assert_eq!(error["largest"], Value::Null);
    assert_eq!(error["mean"], Value::Null);
    assert_eq!(error["small_sample"], json!(true));
    let named = list(error, "/without_error/0")?.len() + list(error, "/without_error/1")?.len();
    assert!(named >= 2, "{error}");
    assert_eq!(round["sampling"], Value::Null);
    assert_eq!(output["stopped"], json!("round_limit"));
    let shown = reisko_args(&["iterate", &one, "--work", &work.to_string_lossy()])?;
    assert!(
        shown
            .stdout
            .contains("no sampling error can be stated from this sample"),
        "{}",
        shown.stdout
    );
    Ok(())
}

/// Checks that a run failed with a message, and wrote nothing to standard
/// output.
fn refused(run: &Run, message: &str) {
    assert_eq!(run.status, Some(1), "{run:?}");
    assert_eq!(run.stdout, "");
    assert!(run.stderr.contains(message), "{}", run.stderr);
}

#[test]
fn a_directory_holds_one_iteration_and_nothing_is_replaced() -> TestResult {
    let directory = directory("iterate-directory")?;
    let file = iteration(&directory, TWO, 2)?;
    let work = directory.join("work");
    let run = iterate(&file, &work, &["--jobs-only"])?;
    assert_eq!(result(&run)?["complete"], json!(false));
    let before = files(&work)?;
    assert_eq!(
        before.keys().map(String::as_str).collect::<Vec<_>>(),
        [
            "iteration.json",
            "lock",
            "round-001.json",
            "round-001.line-10.json",
            "round-001.mean.json",
            "round-001.preflop.json",
            "state.json"
        ]
    );

    // Another iteration, and this one with another setting or date.
    let other = directory.join("other.json");
    fs::write(
        &other,
        fs::read_to_string(&file)?.replace("\"rounds\": 2", "\"rounds\": 3"),
    )?;
    let run = iterate(&other.to_string_lossy(), &work, &[])?;
    refused(
        &run,
        "the directory holds another iteration, cheap, or this one with other settings",
    );
    refused(
        &iterate(&file, &work, &["--date", "2026-12-25"])?,
        "the iteration was started with the date 2026-12-23",
    );

    // A file at the path of a pack that is not the pack of the line is
    // not replaced.
    let pack = work.join(line_file(1, "pack"));
    fs::write(&pack, b"not a pack")?;
    let run = iterate(&file, &work, &[])?;
    refused(
        &run,
        "it does not belong to the line raise:250,raise:750,raise:1725,call in round 1, and the \
         command neither uses nor removes it; move it away",
    );
    assert_eq!(fs::read(&pack)?, b"not a pack");
    fs::remove_file(&pack)?;
    assert_same_map(&before, &files(&work)?);

    // The commands of a job do not take the directory, and `iterate` takes
    // no directory with files of another kind.
    let work_text = work.to_string_lossy().into_owned();
    let run = reisko_args(&["resume", &work_text, "--out", &pack.to_string_lossy()])?;
    assert_eq!(run.status, Some(1), "{run:?}");
    assert_same_map(&before, &files(&work)?);
    let foreign = directory.join("foreign");
    fs::create_dir(&foreign)?;
    fs::write(foreign.join("notes.txt"), "notes")?;
    refused(
        &iterate(&file, &foreign, &[])?,
        "is not a work directory of this version",
    );
    assert_eq!(files(&foreign)?.len(), 1);

    // An invalid iteration file is refused with its field, before a
    // directory is created.
    let invalid = directory.join("invalid.json");
    fs::write(
        &invalid,
        fs::read_to_string(&file)?.replace("\"rounds\": 2", "\"rounds\": 0"),
    )?;
    let unused = directory.join("unused");
    refused(
        &iterate(&invalid.to_string_lossy(), &unused, &[])?,
        "invalid.json: rounds: the limit is from 1 to 999",
    );
    assert!(!unused.exists());
    let run = reisko_args(&[
        "iterate",
        &file,
        "--work",
        &work_text,
        "--jobs-only",
        "--max-flops",
        "1",
    ])?;
    assert_eq!(run.status, Some(2), "{run:?}");
    // A path that goes up from a directory that does not exist is refused,
    // and no directory is left behind.
    let up = directory.join("none").join("..").join("up");
    refused(
        &iterate(&file, &up, &[])?,
        "the path goes up with `..` from a directory that does not exist",
    );
    assert!(!directory.join("none").exists() && !directory.join("up").exists());
    Ok(())
}

/// Checks that two sets of files are the same.
fn assert_same_map(first: &BTreeMap<String, Vec<u8>>, second: &BTreeMap<String, Vec<u8>>) {
    assert_eq!(
        first.keys().collect::<Vec<_>>(),
        second.keys().collect::<Vec<_>>()
    );
    assert!(first == second, "a file changed");
}

#[test]
#[ignore = "takes about 8 minutes on four slow cores: every class of both players on three flops"]
fn the_mean_strategy_with_every_class_in_the_ranges_is_measured() -> TestResult {
    // Ten big blinds, the pot after a raise and a call, and every hand
    // class of both players in the ranges of the jobs. Every line with a
    // pack is then solved for all of its classes.
    let directory = directory("iterate-full")?;
    let written = CHEAP
        .replace("[2000, 2000]", "[1000, 1000]")
        .replace("\"max_iterations\": 30", "\"max_iterations\": 20")
        .replace("\"target\": 0.01", "\"target\": 0.02")
        .replace("FLOPS", "[\"Ks 7d 4c\", \"8h 8d 3c\", \"Ts 9s 2s\"]")
        .replace(
            "[\"raise:250,raise:750,raise:1725,call\"]",
            "[\"raise:250,call\"]",
        )
        .replace("\"min_weight\": 0.05", "\"min_weight\": 0")
        .replace("ROUNDS", "6")
        .replace("\"target\": 0,", "\"target\": 0.01,");
    let file = directory.join("full.json");
    fs::write(&file, written)?;
    let file = file.to_string_lossy().into_owned();
    let work = directory.join("work");
    let started = std::time::Instant::now();
    let output = result(&iterate(&file, &work, &["--threads", "4"])?)?;
    // The table of the run, for the report of a release.
    let shown = reisko_args(&["iterate", &file, "--work", &work.to_string_lossy()])?;
    eprintln!("{}after {} s", shown.stdout, started.elapsed().as_secs());
    let rounds = list(&output, "/rounds")?;
    let line = &rounds[rounds.len() - 1]["lines"][0];
    assert_eq!(line["values"], json!("solved"));
    assert_eq!(line["modeled_share"], json!([0.0, 0.0]));
    let measured: Vec<f64> = rounds
        .iter()
        .map(|round| number(round, "/exploitability"))
        .collect::<TestResult<_>>()?;
    // What was measured, and what the test pins: from the second round on
    // the exploitability of the mean strategy falls in every round, from
    // 0.139 to 0.036 big blinds in round 6. That is above the target of
    // 0.01, so the rounds stop at their limit. The test does not claim
    // that the loop converges.
    assert_eq!(measured.len(), 6);
    for pair in measured[1..].windows(2) {
        assert!(pair[1] < pair[0], "{measured:?}");
    }
    assert!(measured[5] < measured[1] / 3.0, "{measured:?}");
    assert!(measured[5] > 0.01, "{measured:?}");
    assert_eq!(output["stopped"], json!("round_limit"));
    Ok(())
}

/// Copies a directory with everything in it.
fn copy_all(from: &Path, to: &Path) -> TestResult {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_all(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Returns the names of the files of a round and a kind in a directory,
/// such as the jobs of the lines of round 1.
fn line_files(work: &Path, round: u32, ending: &str) -> TestResult<Vec<String>> {
    let start = format!("round-{round:03}.line-");
    let mut names = Vec::new();
    for entry in fs::read_dir(work)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        let node = name
            .strip_prefix(&start)
            .and_then(|rest| rest.strip_suffix(ending));
        if node.is_some_and(|node| node.bytes().all(|byte| byte.is_ascii_digit())) {
            names.push(name);
        }
    }
    names.sort();
    Ok(names)
}

/// What a killed run can leave under a temporary name, and entries that
/// only look like it.
const DEAD: [&str; 8] = [
    "iteration.json.999999.tmp",
    "state.json.4242.tmp",
    "round-001.json.1.tmp",
    "round-001.preflop.json.77.tmp",
    "round-001.mean.json.77.tmp",
    "round-001.line-10.json.1.tmp",
    "round-001.line-10.pack.5.tmp",
    "round-001.line-10.pack.report.json.5.tmp",
];

/// Puts the temporary files of a dead run into a directory, and four
/// entries that are not such files: a file of a user, a file of a user
/// with a temporary ending, and a directory and a link with the name of a
/// temporary file.
fn plant_leftovers(work: &Path) -> TestResult {
    for name in DEAD {
        fs::write(work.join(name), b"half a file")?;
    }
    fs::write(work.join("notes.txt"), b"notes")?;
    fs::write(work.join("notes.4711.tmp"), b"notes")?;
    fs::create_dir(work.join("round-003.json.1.tmp"))?;
    std::os::unix::fs::symlink("notes.txt", work.join("round-004.json.1.tmp"))?;
    Ok(())
}

/// Checks that the temporary files of a dead run are gone and that the
/// other entries are still there, and takes those away.
fn check_leftovers(work: &Path) -> TestResult {
    for name in DEAD {
        assert!(!work.join(name).exists(), "{name} is still there");
    }
    assert_eq!(fs::read(work.join("notes.txt"))?, b"notes");
    assert_eq!(fs::read(work.join("notes.4711.tmp"))?, b"notes");
    assert!(work.join("round-003.json.1.tmp").is_dir());
    assert!(fs::symlink_metadata(work.join("round-004.json.1.tmp"))?.is_symlink());
    fs::remove_file(work.join("notes.txt"))?;
    fs::remove_file(work.join("notes.4711.tmp"))?;
    fs::remove_dir(work.join("round-003.json.1.tmp"))?;
    fs::remove_file(work.join("round-004.json.1.tmp"))?;
    Ok(())
}

/// Changes a copy of a directory to what a run leaves at one point: the
/// directory, the name of the work directory of its pack and the name of
/// the report of the pack.
type Prepare = fn(&Path, &str, &str) -> TestResult;

#[test]
fn a_run_goes_on_from_every_point_at_which_a_run_can_stop() -> TestResult {
    let directory = directory("iterate-windows")?;
    let file = iteration(&directory, TWO, 2)?;
    let through = directory.join("through");
    let rounds = whole(&file, &through)?;

    // A run that stops after its first flop leaves the work directory of
    // its pack with one part.
    let base = directory.join("base");
    let stopped = result(&iterate(&file, &base, &["--max-flops", "1"])?)?;
    assert_eq!(stopped["complete"], json!(false));
    let pack = line_file(1, "pack");
    let pack_work = line_file(1, "pack.work");
    let report = line_file(1, "pack.report.json");
    assert!(base.join(&pack_work).join("state.json").is_file());
    assert!(!base.join(&pack).exists());
    // The pack and its report are written, and the work directory is
    // kept: what a run leaves that is killed after it wrote the report and
    // before it removed the work directory.
    let finished = reisko_args(&[
        "resume",
        &base.join(&pack_work).to_string_lossy(),
        "--out",
        &base.join(&pack).to_string_lossy(),
        "--keep-work",
        "--threads",
        "2",
    ])?;
    assert_eq!(finished.status, Some(0), "{finished:?}");
    assert!(base.join(&pack).is_file() && base.join(&report).is_file());
    assert!(base.join(&pack_work).join("state.json").is_file());

    // Every point of the end of a pack, each in a copy of that directory.
    let cases: [(&str, Prepare); 5] = [
        // Killed after the report was written.
        ("after-report", |_, _, _| Ok(())),
        // Killed after the pack was renamed into place, before the report.
        ("after-pack", |work, _, report| {
            fs::remove_file(work.join(report))?;
            Ok(())
        }),
        // Killed while the work directory was removed: the parts and the
        // state are gone.
        ("in-removal", |work, pack_work, _| {
            for entry in fs::read_dir(work.join(pack_work))? {
                let entry = entry?;
                if entry.file_name() != "lock" && entry.file_name() != "job.json" {
                    fs::remove_file(entry.path())?;
                }
            }
            Ok(())
        }),
        // Killed before the last file of the work directory was removed.
        ("bare", |work, pack_work, _| {
            for entry in fs::read_dir(work.join(pack_work))? {
                let entry = entry?;
                if entry.file_name() != "lock" {
                    fs::remove_file(entry.path())?;
                }
            }
            Ok(())
        }),
        // Killed after the lock file of the work directory was removed.
        ("empty", |work, pack_work, _| {
            for entry in fs::read_dir(work.join(pack_work))? {
                fs::remove_file(entry?.path())?;
            }
            Ok(())
        }),
    ];
    for (name, prepare) in cases {
        let work = directory.join(name);
        copy_all(&base, &work)?;
        prepare(&work, &pack_work, &report)?;
        plant_leftovers(&work)?;
        let output = result(&iterate(&file, &work, &[])?)?;
        assert_eq!(output["complete"], json!(true), "{name}");
        assert_eq!(output["rounds"], rounds, "{name}");
        check_leftovers(&work)?;
        // The whole directory is that of a run that was not stopped: the
        // report is there, and the work directory is gone.
        assert_same_files(&through, &work)?;
    }

    // Killed before the state of the iteration was written: the lock file
    // and two temporary files.
    let early = directory.join("early");
    fs::create_dir(&early)?;
    fs::copy(base.join("lock"), early.join("lock"))?;
    fs::write(early.join("iteration.json.999999.tmp"), b"half a file")?;
    fs::write(early.join("state.json.4242.tmp"), b"half a file")?;
    let output = result(&iterate(&file, &early, &[])?)?;
    assert_eq!(output["rounds"], rounds);
    assert_same_files(&through, &early)?;
    Ok(())
}

#[test]
fn a_work_directory_or_a_pack_of_another_job_is_refused() -> TestResult {
    let directory = directory("iterate-planted")?;
    let file = iteration(&directory, TWO, 2)?;
    // The same iteration with a rake of 20 percent in its template: its
    // jobs have the name and the ranges of the jobs of the first one.
    let raked = directory.join("raked.json");
    let written = fs::read_to_string(&file)?.replace(
        "\"solve\": { \"target\": 0.01, \"max_iterations\": 30 }",
        "\"rake\": { \"rate\": 0.2 }, \"solve\": { \"target\": 0.01, \"max_iterations\": 30 }",
    );
    assert!(written.contains("\"rate\": 0.2"));
    fs::write(&raked, written)?;
    let raked = raked.to_string_lossy().into_owned();
    let stopped = directory.join("stopped");
    assert_eq!(
        result(&iterate(&raked, &stopped, &["--max-flops", "1"])?)?["complete"],
        json!(false)
    );
    let finished = directory.join("finished");
    whole(&raked, &finished)?;
    // Three rounds of the first iteration: the pack of its second round.
    let longer = directory.join("longer.json");
    fs::write(
        &longer,
        fs::read_to_string(&file)?.replace("\"rounds\": 2", "\"rounds\": 3"),
    )?;
    let later = directory.join("later");
    whole(&longer.to_string_lossy(), &later)?;

    let work = directory.join("work");
    assert_eq!(
        result(&iterate(&file, &work, &["--jobs-only"])?)?["complete"],
        json!(false)
    );
    let before = files(&work)?;
    let pack = work.join(line_file(1, "pack"));
    let pack_work = work.join(line_file(1, "pack.work"));
    let check = |message: &str| -> TestResult {
        let run = iterate(&file, &work, &[])?;
        refused(&run, message);
        assert!(
            run.stderr
                .contains("neither uses nor removes it; move it away"),
            "{}",
            run.stderr
        );
        // The message does not point at options that the command lacks.
        for option in [
            "--overwrite",
            "give another directory with --work",
            "reisko resume",
        ] {
            assert!(!run.stderr.contains(option), "{}", run.stderr);
        }
        Ok(())
    };

    // The stopped work directory of the other iteration: it is not
    // resumed, and it stays as it is.
    let planted = stopped.join(line_file(1, "pack.work"));
    copy_all(&planted, &pack_work)?;
    check("the directory is the work directory of another job")?;
    assert_eq!(files(&pack_work)?, files(&planted)?);
    assert!(!pack.exists());
    fs::remove_dir_all(&pack_work)?;

    // The pack of the other iteration, and the pack of another round.
    for other in [
        finished.join(line_file(1, "pack")),
        later.join(line_file(2, "pack")),
    ] {
        fs::copy(&other, &pack)?;
        check("it is the pack of another job")?;
        assert_eq!(fs::read(&pack)?, fs::read(&other)?);
        fs::remove_file(&pack)?;
    }

    // The same directory without its state and its part, as a run of the
    // other iteration leaves it that was killed before its first flop: the
    // job of the line is not started over in it.
    copy_all(&planted, &pack_work)?;
    for entry in fs::read_dir(&pack_work)? {
        let entry = entry?;
        if entry.file_name() != "lock" && entry.file_name() != "job.json" {
            fs::remove_file(entry.path())?;
        }
    }
    let unstarted = files(&pack_work)?;
    assert_eq!(unstarted.len(), 2);
    check("the directory is the work directory of another job")?;
    assert_same_map(&unstarted, &files(&pack_work)?);
    assert!(!pack.exists());
    fs::remove_dir_all(&pack_work)?;

    // A file at the path of the report, and entries at the path of the
    // work directory that are not one.
    let report = work.join(line_file(1, "pack.report.json"));
    fs::write(&report, b"a report of something else")?;
    check("the path of the report of a pack is taken")?;
    fs::remove_file(&report)?;
    fs::write(&pack_work, b"a file")?;
    check("the path is not a directory")?;
    fs::remove_file(&pack_work)?;
    fs::create_dir(&pack_work)?;
    fs::write(pack_work.join("notes.txt"), b"notes")?;
    check("the directory is not the work directory of a pack")?;
    assert_eq!(fs::read(pack_work.join("notes.txt"))?, b"notes");
    fs::remove_dir_all(&pack_work)?;
    // A lone file `lock` without the mark of a work directory.
    fs::create_dir(&pack_work)?;
    fs::write(pack_work.join("lock"), b"hello")?;
    check("the directory is not the work directory of a pack")?;
    assert_eq!(fs::read(pack_work.join("lock"))?, b"hello");
    fs::remove_dir_all(&pack_work)?;

    // Nothing was written in between, and the run then goes through.
    assert_same_map(&before, &files(&work)?);
    let rounds = whole(&file, &directory.join("through"))?;
    assert_eq!(result(&iterate(&file, &work, &[])?)?["rounds"], rounds);
    assert_same_files(&directory.join("through"), &work)?;
    Ok(())
}

#[test]
fn a_finished_run_answers_only_with_the_files_that_it_names() -> TestResult {
    let directory = directory("iterate-finished")?;
    let file = iteration(&directory, TWO, 2)?;
    let work = directory.join("work");
    whole(&file, &work)?;
    let answer = iterate(&file, &work, &[])?;
    assert_eq!((answer.status, answer.stderr.as_str()), (Some(0), ""));

    // The solutions of the rounds: a file that is missing or is not the
    // one that the round wrote is named.
    for name in [
        "round-002.mean.json",
        "round-002.preflop.json",
        "round-001.mean.json",
    ] {
        let path = work.join(name);
        let kept = fs::read(&path)?;
        for bytes in [None, Some(&b"{}\n"[..])] {
            fs::remove_file(&path)?;
            if let Some(bytes) = bytes {
                fs::write(&path, bytes)?;
            }
            let run = iterate(&file, &work, &[])?;
            refused(&run, name);
            assert!(
                run.stderr
                    .contains("is missing or is not the file that round"),
                "{}",
                run.stderr
            );
            fs::write(&path, &kept)?;
        }
    }
    // The pack whose values the last round used.
    let pack = work.join(line_file(1, "pack"));
    let kept = fs::read(&pack)?;
    fs::remove_file(&pack)?;
    refused(
        &iterate(&file, &work, &[])?,
        "the pack is missing, and the result of the iteration names it",
    );
    fs::write(&pack, b"not a pack")?;
    refused(
        &iterate(&file, &work, &[])?,
        "the result of the iteration names this pack",
    );
    fs::write(&pack, &kept)?;
    let again = iterate(&file, &work, &[])?;
    assert_eq!(again.stdout, answer.stdout);
    Ok(())
}

/// What every refusal of a round file ends with.
const ROUND_HINT: &str = "; the command does not replace it, and it solves the round again after \
                          the file is moved away\n";

/// What the refusal of a round file with other bytes than its checksum
/// says is wrong.
const NOT_WRITTEN: &str = "the file is not what its round wrote: its bytes do not have the \
                           checksum that it states";

/// What the refusal of a file that does not read as the round file says
/// first.
const NOT_A_ROUND: &str = "the file is not the round file of this iteration: ";

/// Checks that a run refuses a round file with other bytes, and puts the
/// file back. The message is one line: the path of the file, what is
/// wrong, which starts with `wrong`, and the hint of [`ROUND_HINT`].
/// Nothing is solved or written.
fn refuses_round(file: &str, work: &Path, name: &str, bytes: &[u8], wrong: &str) -> TestResult {
    let path = work.join(name);
    let kept = fs::read(&path)?;
    assert!(kept != bytes, "{name} is not changed");
    fs::write(&path, bytes)?;
    let before = files(work)?;
    let run = iterate(file, work, &[])?;
    refused(&run, name);
    let start = format!("error: {}: {wrong}", path.display());
    assert!(run.stderr.starts_with(&start), "{}", run.stderr);
    assert!(run.stderr.ends_with(ROUND_HINT), "{}", run.stderr);
    assert_eq!(run.stderr.lines().count(), 1, "{}", run.stderr);
    assert_same_map(&before, &files(work)?);
    fs::write(&path, &kept)?;
    Ok(())
}

/// Checks that a run refuses a round file whose bytes were changed from
/// `from` to `to` at their first place, with the whole message of a file
/// that does not have its checksum, and puts the file back.
fn refuses_changed_round(file: &str, work: &Path, name: &str, from: &str, to: &str) -> TestResult {
    let kept = fs::read_to_string(work.join(name))?;
    let changed = kept.replacen(from, to, 1);
    assert_ne!(changed, kept, "{from} is not in {name}");
    // The changed file is still a round file by its fields.
    serde_json::from_str::<Value>(&changed)?;
    let whole = format!("{NOT_WRITTEN}{ROUND_HINT}");
    refuses_round(file, work, name, changed.as_bytes(), &whole)
}

/// Returns the CRC-32 of the standard, bit by bit. It is written out here
/// so that the test does not check the tool with the code of the tool.
fn plain_crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Checks that a round file ends with its checksum as the last field, and
/// that the checksum is the CRC-32 of every byte of the file before that
/// field, from the first byte on.
fn check_seal(path: &Path) -> TestResult {
    let bytes = fs::read(path)?;
    let text = std::str::from_utf8(&bytes)?;
    assert!(
        text.starts_with("{\"schema\":1,\"kind\":\"round\","),
        "{}",
        path.display()
    );
    let (body, rest) = text.rsplit_once(",\"checksum\":").ok_or("no checksum")?;
    let stated: u32 = rest.strip_suffix("}\n").ok_or("no end")?.parse()?;
    assert_eq!(stated, plain_crc32(body.as_bytes()), "{}", path.display());
    // The checksum is that of all these bytes and of no other part.
    assert_ne!(
        stated,
        plain_crc32(&body.as_bytes()[1..]),
        "{}",
        path.display()
    );
    assert_ne!(stated, plain_crc32(text.as_bytes()), "{}", path.display());
    Ok(())
}

#[test]
fn a_round_file_that_is_not_what_its_round_wrote_is_refused() -> TestResult {
    let directory = directory("iterate-round-file")?;
    let file = small_case(&directory, 2, "0")?;
    let through = directory.join("through");
    whole(&file, &through)?;

    // One changed digit in the ranges of the first round, before the
    // second round is solved: the run does not go on from it.
    let work = directory.join("work");
    result(&iterate(&file, &work, &["--jobs-only"])?)?;
    let first = "round-001.json";
    let reach = ("\"mean_reach\":[[[1.0,", "\"mean_reach\":[[[0.0,");
    refuses_changed_round(&file, &work, first, reach.0, reach.1)?;
    assert!(!work.join("round-002.json").exists());

    // The file states its checksum as its last field: the CRC-32 of the
    // bytes before the field, computed here without the code of the tool.
    assert_eq!(plain_crc32(b"123456789"), 0xCBF4_3926);
    check_seal(&work.join(first))?;

    // A run that is finished: a changed reason of the stop, a changed
    // exploitability, a changed checksum of a solution, a changed checksum
    // of the file, one more space and one more line, in the last round and
    // in the round before it.
    let answer = iterate(&file, &work, &[])?;
    assert_eq!(result(&answer)?["stopped"], json!("round_limit"));
    assert_same_files(&through, &work)?;
    let last = "round-002.json";
    let text = fs::read_to_string(work.join(last))?;
    let (_, rest) = text
        .split_once("},\"exploitability\":")
        .ok_or("no number")?;
    let (number, _) = rest.split_once(',').ok_or("no number")?;
    let exploitability = format!("}},\"exploitability\":{number},");
    let (_, rest) = text.rsplit_once(",\"checksum\":").ok_or("no checksum")?;
    let sealed = format!(",\"checksum\":{rest}");
    let (_, rest) = text.rsplit_once("\"solutions\":[").ok_or("no solutions")?;
    let (solution, _) = rest.split_once(',').ok_or("no solutions")?;
    let solutions = format!("\"solutions\":[{solution},");
    for (from, to) in [
        ("\"stopped\":\"round_limit\"", "\"stopped\":\"target\""),
        (exploitability.as_str(), "},\"exploitability\":0.001,"),
        (solutions.as_str(), "\"solutions\":[1,"),
        (sealed.as_str(), ",\"checksum\":1}\n"),
        ("\"plans\":", "\"plans\": "),
        (sealed.as_str(), &format!("{sealed}\n")),
    ] {
        refuses_changed_round(&file, &work, last, from, to)?;
    }
    refuses_changed_round(&file, &work, first, reach.0, reach.1)?;
    refuses_changed_round(
        &file,
        &work,
        first,
        "\"stopped\":null",
        "\"stopped\":\"target\"",
    )?;
    check_seal(&work.join(last))?;
    check_seal(&through.join(last))?;

    // A file that does not read as the round file is refused with the same
    // hint: a round file without the field of the checksum, as a build
    // before the checksum wrote it, a file that is cut short, an empty
    // file, a text that is no JSON, and the file of another round.
    let without = text.replacen(&sealed, "}\n", 1);
    assert_ne!(without, text);
    serde_json::from_str::<Value>(&without)?;
    let missing = format!("{NOT_A_ROUND}missing field `checksum` at line 1 column ");
    refuses_round(&file, &work, last, without.as_bytes(), &missing)?;
    let cut = &text.as_bytes()[..text.len() / 2];
    refuses_round(
        &file,
        &work,
        last,
        cut,
        &format!("{NOT_A_ROUND}EOF while parsing "),
    )?;
    let empty = format!("{NOT_A_ROUND}EOF while parsing a value at line 1 column 0{ROUND_HINT}");
    refuses_round(&file, &work, last, b"", &empty)?;
    let other = format!("{NOT_A_ROUND}expected ident at line 1 column 2{ROUND_HINT}");
    refuses_round(&file, &work, last, b"not a round\n", &other)?;
    let earlier = fs::read(work.join(first))?;
    let another = format!("{NOT_A_ROUND}it holds another round{ROUND_HINT}");
    refuses_round(&file, &work, last, &earlier, &another)?;
    let again = iterate(&file, &work, &[])?;
    assert_eq!(again.stdout, answer.stdout);

    // After a round file is moved away, the same command solves the round
    // again and writes the same file: a file with a valid checksum, and a
    // file without the field, which the hint is also for.
    for (name, bytes) in [(last, None), (first, None), (last, Some(&without))] {
        if let Some(bytes) = bytes {
            fs::write(work.join(name), bytes)?;
            refused(&iterate(&file, &work, &[])?, "missing field `checksum`");
        }
        fs::rename(work.join(name), directory.join("moved.json"))?;
        let again = iterate(&file, &work, &[])?;
        assert_eq!(again.stdout, answer.stdout, "{}", again.stderr);
        let round = format!("round {}: preflop solved", &name[8..9]);
        assert!(again.stderr.contains(&round), "{}", again.stderr);
        assert_same_files(&through, &work)?;
        check_seal(&work.join(name))?;
    }
    Ok(())
}

/// Checks that a run stopped at the work directory next to a pack that is
/// in place, with a message of this command, and that it solved nothing.
fn left_alone(run: &Run, reason: &str) {
    refused(run, reason);
    for part in [
        "is complete, and it is not the output of this work directory: ",
        "the command solves nothing here and neither uses nor removes the directory",
        "remove the directory to go on with the pack, or move the pack ",
        " away to solve the flops from the directory",
    ] {
        assert!(run.stderr.contains(part), "{part}: {}", run.stderr);
    }
    // No flop was solved, and the message names no option or command that
    // does not help here.
    for absent in [
        " to solve with ",
        ": solving the flops",
        "--overwrite",
        "--out",
        "--keep-work",
        "give another directory",
        "reisko resume",
        "reisko generate",
    ] {
        assert!(!run.stderr.contains(absent), "{absent}: {}", run.stderr);
    }
}

/// Removes every file of a work directory but its lock file and, if it is
/// kept, its job: what a run leaves that was killed before its first flop.
fn strip(pack_work: &Path, keep_job: bool) -> TestResult {
    for entry in fs::read_dir(pack_work)? {
        let entry = entry?;
        let kept = entry.file_name() == "lock" || (keep_job && entry.file_name() == "job.json");
        if !kept {
            fs::remove_file(entry.path())?;
        }
    }
    Ok(())
}

/// The directory of an iteration whose run stopped after the first flop of
/// its first pack, with a complete pack of the same job in place that came
/// from elsewhere.
struct NextToAPack {
    /// The directory of the iteration.
    work: PathBuf,
    /// The pack of the line of round 1, its work directory and its report.
    pack: PathBuf,
    pack_work: PathBuf,
    report: PathBuf,
    /// The bytes of the pack that was put in place.
    placed: Vec<u8>,
    /// The report of that pack where it was generated. It is not put in
    /// place.
    other_report: PathBuf,
}

impl NextToAPack {
    /// Runs the iteration of a file in a directory with `--max-flops 1`,
    /// so that the work directory of the pack holds one flop of two with
    /// the date of the iteration. Generates the pack of the same job
    /// elsewhere, with another date, and puts it in place without its
    /// report, as `reisko merge` does.
    fn set_up(directory: &Path, file: &str) -> TestResult<NextToAPack> {
        let work = directory.join("work");
        let stopped = result(&iterate(file, &work, &["--max-flops", "1"])?)?;
        assert_eq!(stopped["complete"], json!(false));
        let pack_work = work.join(line_file(1, "pack.work"));
        assert_eq!(parts(&pack_work)?, 1);
        let other = directory.join("other.pack");
        let job = work.join(line_file(1, "json"));
        let generated = reisko_args(&[
            "generate",
            &job.to_string_lossy(),
            "--out",
            &other.to_string_lossy(),
            "--date",
            "2026-07-07",
            "--threads",
            "2",
        ])?;
        assert_eq!(generated.status, Some(0), "{generated:?}");
        let stated = PackReader::open(&other)?;
        assert_eq!(stated.manifest().info().generated(), "2026-07-07");
        let placed = fs::read(&other)?;
        let pack = work.join(line_file(1, "pack"));
        fs::write(&pack, &placed)?;
        Ok(NextToAPack {
            report: work.join(line_file(1, "pack.report.json")),
            other_report: directory.join("other.pack.report.json"),
            work,
            pack,
            pack_work,
            placed,
        })
    }

    /// Checks that the pack has the bytes that were put in place, that the
    /// work directory holds the given files, and that no round was solved.
    fn unchanged(&self, pack_work: &BTreeMap<String, Vec<u8>>) -> TestResult {
        assert!(fs::read(&self.pack)? == self.placed, "the pack changed");
        assert_same_map(pack_work, &files(&self.pack_work)?);
        assert!(!self.work.join("round-002.json").exists());
        Ok(())
    }
}

/// Returns the number of parts in a work directory.
fn parts(pack_work: &Path) -> TestResult<usize> {
    let names = files(pack_work)?;
    let part = |name: &&String| Path::new(name).extension().is_some_and(|end| end == "part");
    Ok(names.keys().filter(part).count())
}

#[test]
fn a_pack_in_place_is_never_solved_again_or_replaced() -> TestResult {
    let directory = directory("iterate-in-place")?;
    let file = iteration(&directory, TWO, 2)?;
    let through = directory.join("through");
    let rounds = whole(&file, &through)?;
    let case = NextToAPack::set_up(&directory, &file)?;

    // Nothing is solved, the pack is not replaced, and the pack and the
    // directory stay as they are: with a plain run, with a run that only
    // writes jobs and with a run with a limit of flops.
    let before = files(&case.pack_work)?;
    let ways: [&[&str]; 3] = [&[], &["--jobs-only"], &["--max-flops", "1"]];
    let no_parts = "the pack has no report, and the directory does not hold every flop of the job";
    for more in ways {
        let run = iterate(&file, &case.work, more)?;
        left_alone(&run, no_parts);
        assert!(run.stderr.contains(" or move the pack away to "));
        case.unchanged(&before)?;
        assert!(!case.report.exists());
    }

    // The same with the report of the other pack next to it: the message
    // names no option to replace anything.
    fs::copy(&case.other_report, &case.report)?;
    let not_written = "the pack and its report are not what the directory wrote, because the \
                       date, the name of the job file or the report is another one";
    for more in ways {
        let run = iterate(&file, &case.work, more)?;
        left_alone(&run, not_written);
        let away = " or move the pack and its report away to ";
        assert!(run.stderr.contains(away), "{}", run.stderr);
        case.unchanged(&before)?;
        assert_eq!(fs::read(&case.report)?, fs::read(&case.other_report)?);
    }
    fs::remove_file(&case.report)?;

    // The two ways to go on that the message names. The second one first,
    // in a copy: the pack is moved away, and its flops are solved from the
    // directory as the stopped run left it.
    let second = directory.join("second");
    copy_all(&case.work, &second)?;
    fs::remove_file(second.join(line_file(1, "pack")))?;
    let output = result(&iterate(&file, &second, &[])?)?;
    assert_eq!(output["rounds"], rounds);
    assert_same_files(&through, &second)?;

    // The first one: the directory is removed, and the run goes on with
    // the pack as it is. It gives the same rounds, and the pack keeps its
    // bytes and gets no report.
    fs::remove_dir_all(&case.pack_work)?;
    let run = iterate(&file, &case.work, &[])?;
    let output = result(&run)?;
    let solving = ": solving the flops";
    assert!(!run.stderr.contains(solving), "{}", run.stderr);
    assert_eq!(output["complete"], json!(true));
    assert_eq!(output["rounds"], rounds);
    assert!(fs::read(&case.pack)? == case.placed, "the pack changed");
    assert!(!case.report.exists() && !case.pack_work.exists());
    Ok(())
}

#[test]
fn a_work_directory_next_to_a_pack_is_finished_only_if_the_pack_came_from_it() -> TestResult {
    let directory = directory("iterate-next-to-a-pack")?;
    let file = iteration(&directory, TWO, 2)?;
    let case = NextToAPack::set_up(&directory, &file)?;
    let run = || iterate(&file, &case.work, &[]);

    // The directory with every flop, and still of another date: its parts
    // do not give the bytes of the pack.
    let elsewhere = directory.join("elsewhere.pack");
    let finished = reisko_args(&[
        "resume",
        &case.pack_work.to_string_lossy(),
        "--out",
        &elsewhere.to_string_lossy(),
        "--keep-work",
        "--threads",
        "2",
    ])?;
    assert_eq!(finished.status, Some(0), "{finished:?}");
    assert_eq!(parts(&case.pack_work)?, 2);
    assert!(fs::read(&elsewhere)? != case.placed);
    let complete = files(&case.pack_work)?;
    left_alone(
        &run()?,
        "the pack has no report, and it is not the pack that the flops in the directory give",
    );
    case.unchanged(&complete)?;

    // Without its state, with the job: the pack has no report, so it is
    // not what the job in the directory wrote.
    strip(&case.pack_work, true)?;
    let stripped = files(&case.pack_work)?;
    assert_eq!(stripped.len(), 2);
    left_alone(
        &run()?,
        "the directory holds no state, and the pack and its report are not what a job in it wrote",
    );
    case.unchanged(&stripped)?;

    // The job of another setup in such a directory, next to the pack and
    // its report: it is refused as the directory of another job, with a
    // message of this command.
    let job_file = case.pack_work.join("job.json");
    let text = fs::read_to_string(&job_file)?;
    let changed = text.replace("\"max_iterations\": 30", "\"max_iterations\": 31");
    assert_ne!(changed, text);
    fs::write(&job_file, &changed)?;
    fs::copy(&case.other_report, &case.report)?;
    let other_job = run()?;
    refused(
        &other_job,
        "the directory is the work directory of another job",
    );
    for (part, there) in [
        ("neither uses nor removes it; move it away", true),
        ("reisko generate", false),
        ("--overwrite", false),
    ] {
        let found = other_job.stderr.contains(part);
        assert_eq!(found, there, "{part}: {}", other_job.stderr);
    }
    assert_eq!(fs::read_to_string(&job_file)?, changed);
    case.unchanged(&files(&case.pack_work)?)?;
    fs::remove_file(&case.report)?;

    // A lone file `lock` without the mark, and a link of that name to a
    // marked lock file outside: neither is the rest of a work directory,
    // so the run stops and both stay.
    let bare = "the directory is not the work directory of a pack";
    let lock = case.pack_work.join("lock");
    strip(&case.pack_work, false)?;
    let marked = fs::read(&lock)?;
    fs::write(&lock, b"hello")?;
    refused(&run()?, bare);
    assert_eq!(fs::read(&lock)?, b"hello");
    fs::remove_file(&lock)?;
    let outside = directory.join("outside-lock");
    fs::write(&outside, &marked)?;
    std::os::unix::fs::symlink(&outside, &lock)?;
    refused(&run()?, bare);
    assert!(fs::symlink_metadata(&lock)?.is_symlink());
    assert_eq!(fs::read(&outside)?, marked);
    assert!(fs::read(&case.pack)? == case.placed, "the pack changed");

    // The rest of a work directory that a killed run leaves is removed:
    // the lock file with the mark alone. The run then goes on with the
    // pack.
    fs::remove_file(&lock)?;
    fs::write(&lock, &marked)?;
    let output = result(&run()?)?;
    assert_eq!(output["complete"], json!(true));
    assert!(!case.pack_work.exists());
    assert!(fs::read(&case.pack)? == case.placed, "the pack changed");
    Ok(())
}

#[test]
fn a_single_round_claims_nothing_that_its_numbers_do_not_show() -> TestResult {
    let directory = directory("iterate-one-round")?;
    let shown = |file: &str, work: &Path| -> TestResult<(Value, String)> {
        let output = result(&iterate(file, work, &[])?)?;
        let text = reisko_args(&["iterate", file, "--work", &work.to_string_lossy()])?;
        assert_eq!((text.status, text.stderr.as_str()), (Some(0), ""));
        Ok((output, text.stdout))
    };

    // A limit of one round and a line that a second round would solve. The
    // one round is within the target of 0.01 big blinds, and it has no
    // pack: the text does not say that the strategy is above the target.
    let file = small_case(&directory, 1, "0.01")?;
    let (output, text) = shown(&file, &directory.join("one"))?;
    assert_eq!(output["stopped"], json!("round_limit"));
    assert_eq!(list(&output, "/rounds")?.len(), 1);
    assert!(number(&output, "/rounds/0/exploitability")? < 0.01);
    assert!(
        text.contains(
            "stopped: the limit of 1 round was reached; no pack valued a line in the last round, \
             so its exploitability is that of a solve within the model and is not compared with \
             the target of 0.01 big blinds\n"
        ),
        "{text}"
    );
    assert!(!text.contains("more than the target"), "{text}");
    assert!(!text.contains("1 rounds"), "{text}");

    // No line that can be solved: the reason is that, with a limit of one
    // round and with a limit of three.
    for rounds in [1, 3] {
        let written = fs::read_to_string(small_case(&directory, rounds, "0.01")?)?.replace(
            "\"min_weight\": 0.5",
            "\"min_weight\": 0.5, \"min_reach\": 1",
        );
        assert!(written.contains("\"min_reach\": 1"));
        let none = directory.join(format!("none-{rounds}.json"));
        fs::write(&none, written)?;
        let work = directory.join(format!("none-{rounds}"));
        let (output, text) = shown(&none.to_string_lossy(), &work)?;
        assert_eq!(output["stopped"], json!("no_lines"), "{rounds}");
        assert_eq!(output["rounds"][0]["stopped"], json!("no_lines"));
        assert_eq!(list(&output, "/rounds")?.len(), 1);
        assert!(
            text.contains("stopped: no line is solved, so a second round would repeat the first\n"),
            "{text}"
        );
        assert_eq!(line_files(&work, 1, ".json")?, Vec::<String>::new());
    }
    Ok(())
}

/// Writes the iteration of a file with a memory limit of a flop into the
/// directory of the file and returns its path.
fn with_limit(file: &str, name: &str, limit: &str) -> TestResult<String> {
    let written = fs::read_to_string(file)?.replace(
        "\"max_iterations\": 30 }",
        &format!("\"max_iterations\": 30, \"memory_limit\": {limit} }}"),
    );
    assert!(written.contains("\"memory_limit\""));
    let path = Path::new(file).with_file_name(name);
    fs::write(&path, written)?;
    Ok(path.to_string_lossy().into_owned())
}

/// The start of the message of a memory limit that the largest job of a
/// round does not fit.
const TOO_LOW: &str = "cannot be solved with every hand class in its ranges";

#[test]
fn the_memory_of_the_jobs_is_checked_before_a_directory_is_started() -> TestResult {
    let directory = directory("iterate-memory")?;
    let file = iteration(&directory, TWO, 2)?;
    // A limit that the job of a line with every hand class does not fit:
    // refused before a directory is created, with what to change.
    let low = with_limit(&file, "low.json", "1000000")?;
    let unused = directory.join("unused");
    let run = iterate(&low, &unused, &[])?;
    refused(&run, TOO_LOW);
    assert!(
        run.stderr
            .contains("raise postflop.solve.memory_limit, which may change between two runs"),
        "{}",
        run.stderr
    );
    assert!(
        run.stderr
            .contains("bytes, above the limit of 1000000 bytes"),
        "{}",
        run.stderr
    );
    assert!(!unused.exists());

    // A run that was killed before it wrote its state leaves the lock file
    // and the iteration. That is no started iteration, so the check still
    // comes first and nothing is written. A run with the file of the
    // directory takes it.
    let early = directory.join("early");
    result(&iterate(&file, &early, &["--jobs-only"])?)?;
    for name in files(&early)?.keys() {
        if !["lock", "iteration.json"].contains(&name.as_str()) {
            fs::remove_file(early.join(name))?;
        }
    }
    let before = files(&early)?;
    assert_eq!(before.len(), 2, "{:?}", before.keys());
    let run = iterate(&low, &early, &[])?;
    refused(&run, TOO_LOW);
    assert_same_map(&before, &files(&early)?);
    result(&iterate(&file, &early, &["--jobs-only"])?)?;
    assert!(early.join("state.json").is_file() && early.join("round-001.json").is_file());

    // In a directory with a started iteration, the check comes before the
    // first round that is not there: nothing is solved and no file of a
    // round changes. The directory has taken the iteration file by then.
    let work = directory.join("work");
    result(&iterate(&file, &work, &["--jobs-only"])?)?;
    let mut before = files(&work)?;
    let run = iterate(&low, &work, &[])?;
    refused(&run, TOO_LOW);
    assert!(!run.stderr.contains("solving"), "{}", run.stderr);
    let mut after = files(&work)?;
    let taken = after.remove("iteration.json").ok_or("no iteration")?;
    assert!(String::from_utf8(taken)?.contains("\"memory_limit\": 1000000"));
    before.remove("iteration.json");
    assert_same_map(&before, &after);

    // A run that is finished solves nothing, so it answers with a memory
    // limit that no job of a round fits. It opens the directory like every
    // run: the directory takes the iteration file, and the temporary file
    // of a killed run goes. No other file changes.
    let rounds = whole(&file, &work)?;
    let dead = work.join("round-002.json.4711.tmp");
    fs::write(&dead, b"left by a killed run")?;
    let mut before = files(&work)?;
    let answer = iterate(&low, &work, &[])?;
    assert_eq!((answer.status, answer.stderr.as_str()), (Some(0), ""));
    assert_eq!(result(&answer)?["rounds"], rounds);
    let mut after = files(&work)?;
    assert!(before.remove("round-002.json.4711.tmp").is_some() && !dead.exists());
    let taken = after.remove("iteration.json").ok_or("no iteration")?;
    assert!(String::from_utf8(taken)?.contains("\"memory_limit\": 1000000"));
    let held = before.remove("iteration.json").ok_or("no iteration")?;
    assert!(!String::from_utf8(held)?.contains("1000000"));
    assert_same_map(&before, &after);
    Ok(())
}

/// Returns the memory limit of a flop that a pack states in its job.
fn stated_limit(pack: &Path) -> TestResult<Value> {
    let pack = PackReader::open(pack)?;
    Ok(pack.manifest().info().settings()["solve"]["memory_limit"].clone())
}

#[test]
fn the_two_limits_of_an_iteration_may_change_between_two_runs() -> TestResult {
    let directory = directory("iterate-limits")?;
    let file = iteration(&directory, TWO, 2)?;
    // An iteration that was started goes on with another memory limit and
    // with another limit of the nodes of the preflop tree, and gives the
    // rounds of a run without the change.
    let through = directory.join("through");
    let rounds = whole(&file, &through)?;
    let work = directory.join("work");
    result(&iterate(&file, &work, &["--jobs-only"])?)?;
    let high = with_limit(&file, "high.json", "2147483648")?;
    let nodes = directory.join("nodes.json");
    fs::write(
        &nodes,
        fs::read_to_string(&high)?.replace(
            "\"target\": 0.0001 }",
            "\"target\": 0.0001, \"max_nodes\": 500 }",
        ),
    )?;
    let output = result(&iterate(&nodes.to_string_lossy(), &work, &[])?)?;
    assert_eq!(output["rounds"], rounds);
    let held = fs::read_to_string(work.join("iteration.json"))?;
    assert!(held.contains("2147483648") && held.contains("\"max_nodes\": 500"));
    // The round that was solved after the change has the files of a run
    // without it, byte for byte: no round file and no solution states one
    // of the two limits. The job that was written after the change states
    // the new memory limit, and so does its pack, which was started after
    // the change.
    let (plain, changed) = (files(&through)?, files(&work)?);
    assert_eq!(
        plain.keys().collect::<Vec<_>>(),
        changed.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &plain {
        let stated = name == "iteration.json" || name.starts_with(&line_file(1, ""));
        assert!(stated || changed.get(name) == Some(bytes), "{name} differs");
    }
    let (job, pack) = (line_file(1, "json"), line_file(1, "pack"));
    assert!(plain.get(&job) != changed.get(&job) && plain.get(&pack) != changed.get(&pack));
    assert!(fs::read_to_string(work.join(&job))?.contains("2147483648"));
    assert_eq!(stated_limit(&through.join(&pack))?, json!(1_u64 << 30));
    assert_eq!(stated_limit(&work.join(&pack))?, json!(1_u64 << 31));
    // Every solution states the number of nodes of the preflop tree as its
    // limit, whatever the limit of the iteration file is: 23 here.
    let tree = reisko_cli::Iteration::parse(&fs::read_to_string(&file)?)?;
    assert_eq!(tree.tree().len(), 23);
    for (directory, name) in [&through, &work].into_iter().flat_map(|directory| {
        [
            "round-001.preflop",
            "round-001.mean",
            "round-002.preflop",
            "round-002.mean",
        ]
        .map(|name| (directory, name))
    }) {
        let text = fs::read_to_string(directory.join(format!("{name}.json")))?;
        let solution: Value = serde_json::from_str(&text)?;
        assert_eq!(solution["settings"]["max_nodes"], json!(23), "{name}");
    }

    // The limit of the nodes alone may change too.
    let output = result(&iterate(&high, &work, &[])?)?;
    assert_eq!(output["rounds"], rounds);
    assert!(!fs::read_to_string(work.join("iteration.json"))?.contains("\"max_nodes\": 500"));
    // A run with the first file takes the pack with the other limit.
    let output = result(&iterate(&file, &work, &[])?)?;
    assert_eq!(output["rounds"], rounds);
    // A setting that changes a result may not change.
    let other = directory.join("other.json");
    fs::write(
        &other,
        fs::read_to_string(&high)?.replace("\"target\": 0,", "\"target\": 0.5,"),
    )?;
    refused(
        &iterate(&other.to_string_lossy(), &work, &[])?,
        "only preflop.max_nodes and postflop.solve.memory_limit may change between two runs",
    );

    // A pack whose generation was stopped before the change goes on from
    // its work directory, which holds the job of its start. It states the
    // old limit, next to a job file with the new one. It is the pack of a
    // run without the change, byte for byte, and it is taken.
    let resumed = directory.join("resumed");
    let output = result(&iterate(&file, &resumed, &["--max-flops", "1"])?)?;
    assert_eq!(output["complete"], json!(false));
    assert!(resumed.join(line_file(1, "pack.work")).is_dir());
    let written = fs::read_to_string(resumed.join(&job))?;
    assert!(
        written.contains("\"memory_limit\": 1073741824"),
        "{written}"
    );
    let output = result(&iterate(&high, &resumed, &[])?)?;
    assert_eq!(output["rounds"], rounds);
    let written = fs::read_to_string(resumed.join(&job))?;
    assert!(
        written.contains("\"memory_limit\": 2147483648"),
        "{written}"
    );
    assert_eq!(stated_limit(&resumed.join(&pack))?, json!(1_u64 << 30));
    let found = fs::read(resumed.join(&pack))?;
    assert!(plain.get(&pack) == Some(&found), "the pack differs");
    assert_eq!(result(&iterate(&file, &resumed, &[])?)?["rounds"], rounds);
    Ok(())
}

/// Writes an action of a preflop solution as a line writes it.
fn step_name(step: &Value) -> String {
    let action = step["action"].as_str().unwrap_or("");
    match step["amount"].as_u64() {
        Some(amount) => format!("{action}:{amount}"),
        None => action.to_owned(),
    }
}

/// Returns the numbers of an action at the decision that a line of actions
/// leads to, by hand class, from a preflop solution: its `frequencies` or
/// its `values`.
fn of_action(solution: &Value, line: &[&str], action: &str, what: &str) -> TestResult<Vec<f64>> {
    for decision in list(solution, "/decisions")? {
        let led: Vec<String> = list(decision, "/line")?.iter().map(step_name).collect();
        if led != line {
            continue;
        }
        let place = list(decision, "/actions")?
            .iter()
            .position(|step| step_name(step) == action)
            .ok_or("no such action")?;
        return common::numbers(decision, &format!("/{what}/{place}"));
    }
    Err(format!("no decision after {line:?}").into())
}

#[test]
fn the_job_of_a_line_has_the_range_of_each_seat_in_its_place() -> TestResult {
    // Ten big blinds, the pot after a raise and a call, and every class in
    // the ranges. The jobs are written and nothing is solved.
    let directory = directory("iterate-seats")?;
    let written = CHEAP
        .replace("[2000, 2000]", "[1000, 1000]")
        .replace("FLOPS", "[\"Ks 7d 4c\"]")
        .replace(
            "[\"raise:250,raise:750,raise:1725,call\"]",
            "[\"raise:250,call\"]",
        )
        .replace("\"min_weight\": 0.05", "\"min_weight\": 0")
        .replace("ROUNDS", "2");
    let file = directory.join("seats.json");
    fs::write(&file, written)?;
    let work = directory.join("work");
    result(&iterate(&file.to_string_lossy(), &work, &["--jobs-only"])?)?;
    let solution: Value =
        serde_json::from_str(&fs::read_to_string(work.join("round-001.preflop.json"))?)?;
    // The small blind, seat 0, raises, and the big blind, seat 1, calls.
    let raised = of_action(&solution, &[], "raise:250", "frequencies")?;
    let called = of_action(&solution, &["raise:250"], "call", "frequencies")?;
    let weights = |reach: &[f64]| -> Vec<f64> {
        let largest = reach.iter().copied().fold(0.0, f64::max);
        reach
            .iter()
            .map(|weight| ((weight / largest * 10_000.0).round() / 10_000.0).max(0.000_1))
            .collect()
    };
    let jobs = line_files(&work, 1, ".json")?;
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    let job: Value = serde_json::from_str(&fs::read_to_string(work.join(&jobs[0]))?)?;
    assert_eq!((&job["pot"], &job["stack"]), (&json!(500), &json!(750)));
    let classes: Vec<HandClass> = list(&solution, "/hands")?
        .iter()
        .map(|name| name.as_str().unwrap_or("").parse())
        .collect::<Result<_, _>>()?;
    let mut apart = 0.0_f64;
    // After the flop the big blind is out of position.
    for (position, expected, other) in [
        ("out_of_position", weights(&called), weights(&raised)),
        ("in_position", weights(&raised), weights(&called)),
    ] {
        let range: HandRange = text(&job, &format!("/ranges/{position}"))?.parse()?;
        for ((class, expected), other) in classes.iter().zip(&expected).zip(&other) {
            let found = range.class_weight(*class);
            assert!(
                (found - expected).abs() < 1e-9,
                "{position} {class}: {found} {expected}"
            );
            apart = apart.max((expected - other).abs());
        }
    }
    // The two ranges differ, so exchanged ranges would fail above.
    assert!(apart > 0.5, "{apart}");
    Ok(())
}

#[test]
fn lines_with_the_same_pot_and_stack_stay_modeled_and_say_so() -> TestResult {
    // With limping and no growth per caller, a limp, a raise to 250 and a
    // call give the pot and the stacks of a raise to 250 and a call.
    let directory = directory("iterate-limp")?;
    let written = CHEAP
        .replace(
            "{ \"stacks\": [2000, 2000], \"target\": 0.0001 }",
            "{ \"stacks\": [2000, 2000], \"target\": 0.0001, \"limp\": true, \"per_caller\": 0 }",
        )
        .replace("FLOPS", TWO)
        .replace("[\"raise:250,raise:750,raise:1725,call\"]", "\"all\"")
        .replace("ROUNDS", "2");
    assert!(written.contains("\"limp\": true") && written.contains("\"lines\": \"all\""));
    let file = directory.join("limp.json");
    fs::write(&file, written)?;
    let work = directory.join("work");
    let output = result(&iterate(&file.to_string_lossy(), &work, &["--jobs-only"])?)?;
    let lines = list(&output, "/rounds/0/lines")?;
    let place = |line: &Value| (line["pot"].as_u64(), line["stack"].as_u64());
    let (mut solved, mut shared) = (0, 0);
    for line in lines {
        // A line shares its pot and stack if another line has both.
        let same = lines.iter().filter(|other| place(other) == place(line));
        let together = same.count() > 1;
        let next = text(line, "/next")?;
        assert_eq!(next == "same_pot_and_stack", together, "{line}");
        if ["raise:250,call", "call,raise:250,call"].contains(&text(line, "/line")?) {
            assert!(together, "{line}");
            assert_eq!((&line["pot"], &line["stack"]), (&json!(500), &json!(1750)));
        }
        solved += usize::from(next == "solve");
        shared += usize::from(together);
    }
    assert!(
        solved >= 1 && shared >= 4,
        "{solved} solved, {shared} shared"
    );
    assert_eq!(solved + shared, lines.len());
    // A job is written for every line that is solved, and for no other.
    assert_eq!(line_files(&work, 1, ".json")?.len(), solved);
    Ok(())
}

#[test]
fn a_line_with_unequal_stacks_an_ante_and_rake_gets_the_values_of_its_pack() -> TestResult {
    // Stacks of 1,500 and 1,000, an ante of 10, and a rake of 5 percent
    // with a cap of 40 after the flop. After a raise to 250, a raise to
    // 750 and a call, both seats have put in 760: the pot is 1,520 and the
    // smaller stack is 240.
    let directory = directory("iterate-unequal")?;
    let written = CHEAP
        .replace(
            "{ \"stacks\": [2000, 2000], \"target\": 0.0001 }",
            "{ \"stacks\": [1500, 1000], \"ante\": 10, \"target\": 0.0001 }",
        )
        .replace(
            "\"solve\": { \"target\": 0.01, \"max_iterations\": 30 }",
            "\"rake\": { \"rate\": 0.05, \"cap\": 40 }, \
             \"solve\": { \"target\": 0.01, \"max_iterations\": 30 }",
        )
        .replace("FLOPS", "[\"Ks 7d 4c\"]")
        .replace(
            "[\"raise:250,raise:750,raise:1725,call\"]",
            "[\"raise:250,raise:750,call\"]",
        )
        .replace("ROUNDS", "2");
    assert!(written.contains("\"ante\": 10") && written.contains("\"cap\": 40"));
    let file = directory.join("unequal.json");
    fs::write(&file, written)?;
    let work = directory.join("work");
    let output = result(&iterate(&file.to_string_lossy(), &work, &[])?)?;
    let line = list(&output, "/rounds/1/lines")?
        .iter()
        .find(|line| line["line"] == json!("raise:250,raise:750,call"))
        .ok_or("the line")?;
    assert_eq!((&line["pot"], &line["stack"]), (&json!(1520), &json!(240)));
    let jobs = line_files(&work, 1, ".json")?;
    let job: Value = serde_json::from_str(&fs::read_to_string(work.join(&jobs[0]))?)?;
    assert_eq!((&job["pot"], &job["stack"]), (&json!(1520), &json!(240)));
    assert_eq!(job["rake"], json!({ "rate": 0.05, "cap": 40 }));

    // The values of the pack, read without the command, and the preflop
    // solution of the second round. The small blind calls the raise to 750
    // and is in position after the flop: the value of its call is the
    // value of its class in the pack, less the 760 chips that it put in.
    let pack = work.join(text(line, "/pack")?);
    let library = Library::new(PackReader::open(&pack)?)?;
    let values = library.class_values(FlopSample::new(1, 1).ok_or("a sample")?)?;
    let solution: Value =
        serde_json::from_str(&fs::read_to_string(work.join("round-002.preflop.json"))?)?;
    let found = of_action(&solution, &["raise:250", "raise:750"], "call", "values")?;
    let mut checked = 0;
    for (name, found) in list(&solution, "/hands")?.iter().zip(found) {
        let class: HandClass = name.as_str().unwrap_or("").parse()?;
        let Some(stored) = values.value(Position::InPosition, class) else {
            continue;
        };
        assert!(
            (found - (stored - 760.0)).abs() < 1e-6,
            "{class}: {found} {stored}"
        );
        checked += 1;
    }
    assert!(checked >= 10, "{checked}");
    Ok(())
}
