//! Tests of `reisko iterate`: the rounds of preflop and postflop solves in
//! a directory.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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
    let file = iteration(&directory, "{ \"sample\": 3, \"seed\": 5 }", 2)?;
    let work = directory.join("work");
    let output = result(&iterate(&file, &work, &[])?)?;
    assert_eq!(
        output["flops"],
        json!({ "count": 3, "population": 1755, "chosen": "sample", "seed": 5 })
    );
    let rounds = list(&output, "/rounds")?;
    assert_eq!(rounds.len(), 2);
    // The first round has no pack and no error.
    assert_eq!(rounds[0]["lines"][2]["sampling_error"], Value::Null);
    assert_eq!(rounds[0]["sampling"], Value::Null);
    let line = &rounds[1]["lines"][2];
    assert_eq!(line["flops"], json!(3));
    let largest = number(line, "/sampling_error/largest")?;
    let mean = number(line, "/sampling_error/mean")?;
    // Three flops of 1,755 leave a large error, in big blinds. The pot has
    // 34.5 big blinds.
    assert!(mean > 0.01 && mean <= largest, "{mean} {largest}");
    // A second evaluation with moved values shows what the error does to
    // the exploitability, and the rounds stop if it hides the rest: the
    // target of this iteration is 0.
    let moved = number(&rounds[1], "/sampling")?;
    let exploitability = number(&rounds[1], "/exploitability")?;
    assert!(moved > 0.0 && exploitability > 0.0);
    let expected = if exploitability <= moved {
        "sampling_error"
    } else {
        "round_limit"
    };
    assert_eq!(output["stopped"], json!(expected));
    assert_eq!(expected, "round_limit");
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
    refused(&run, "the command does not replace it; move it away");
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
